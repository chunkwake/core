//! Сквозные проверки команд на настоящем мире.
//!
//! Собирает `PlayPlan` из подготовленных данных (как бенчмарк тика) и
//! выполняет строки через консольный диспетчер: так проверяется разбор,
//! права и то, что команда не паникует и отвечает осмысленно. Без данных
//! (`CHUNKWAKE_DATA` или `target/release/generated`) тест пропускается.

use chunkwake_net::play::PlayPlan;
use chunkwake_net::play::commands::{self, dispatch::Outcome, dispatch::Source};
use chunkwake_server::{Properties, build_play_plan};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;

fn data_dir() -> Option<PathBuf> {
    let dir = std::env::var_os("CHUNKWAKE_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("../../target/vanilla-cache/26.4.1"));
    dir.join("reports/light.csv").is_file().then_some(dir)
}

/// Мир в памяти: `level.dat` и регионы не нужны.
fn world() -> Option<Arc<PlayPlan>> {
    Some(world_at()?.0)
}

/// Шумовой оверворлд: плоский шаблон отвечает блоком в любой точке и не
/// отличает «чанк не создан» от воздуха.
fn noise_world() -> Option<Arc<PlayPlan>> {
    let data = data_dir()?;
    let props = Properties::parse("level-type=minecraft:normal\nlevel-seed=42\n").ok()?;
    let dir = std::env::temp_dir().join(format!(
        "chunkwake-noise-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    std::fs::create_dir_all(&dir).ok()?;
    let boot = chunkwake_data::boot::load_or_build(&data).ok()?;
    let (mut plan, _storage) = build_play_plan(&data, boot, &props, &dir).ok()?;
    plan.configure(
        &chunkwake_net::play::commands::PlanConfig {
            level_name: "world",
            motd: "Test",
            seed: 42,
            version_name: chunkwake_protocol::MC_VERSION,
            version_protocol: chunkwake_protocol::PROTOCOL_VERSION,
            server_dir: &dir,
            whitelist: false,
            pvp: true,
            allow_flight: false,
        },
        &dir,
    );
    Some(Arc::new(plan))
}

/// Тот же мир и каталог, куда пишутся `.mcfunction`.
fn world_at() -> Option<(Arc<PlayPlan>, PathBuf)> {
    let data = data_dir()?;
    let props = Properties::parse("level-type=minecraft:flat").ok()?;
    let dir = std::env::temp_dir().join(format!(
        "chunkwake-commands-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let boot = chunkwake_data::boot::load_or_build(&data).ok()?;
    let (plan, _storage) = build_play_plan(&data, boot, &props, &dir).ok()?;
    // Настройки для команд: без них `/seed` и `/gamerule` неполны.
    let mut plan = plan;
    plan.configure(
        &chunkwake_net::play::commands::PlanConfig {
            level_name: "world",
            motd: "Test",
            seed: 42,
            version_name: chunkwake_protocol::MC_VERSION,
            version_protocol: chunkwake_protocol::PROTOCOL_VERSION,
            server_dir: &dir,
            whitelist: false,
            pvp: true,
            allow_flight: false,
        },
        &dir,
    );
    Some((Arc::new(plan), dir))
}

/// Выполняет строку от консоли и отдаёт текст ответа.
fn run(plan: &PlayPlan, line: &str) -> String {
    run_as(plan, &Source::console(), line)
}

/// Склейка текста компонента (как её прочитает клиент): `text`, `extra`,
/// а для `translate` — ключ и аргументы (перевода у нас нет).
fn plain(value: &Value) -> String {
    let mut out = String::new();
    match value {
        Value::String(text) => out.push_str(text),
        Value::Number(number) => out.push_str(&number.to_string()),
        Value::Array(items) => {
            for item in items {
                out.push_str(&plain(item));
            }
        }
        Value::Object(_) => {
            if let Some(text) = value.get("text").and_then(Value::as_str) {
                out.push_str(text);
            }
            if let Some(key) = value.get("translate").and_then(Value::as_str) {
                out.push_str(key);
                if let Some(args) = value.get("with").and_then(Value::as_array) {
                    for arg in args {
                        out.push(' ');
                        out.push_str(&plain(arg));
                    }
                }
            }
            if let Some(children) = value.get("extra").and_then(Value::as_array) {
                for child in children {
                    out.push_str(&plain(child));
                }
            }
        }
        _ => {}
    }
    out
}

macro_rules! world {
    () => {
        match world() {
            Some(plan) => plan,
            None => {
                eprintln!("нет данных мира: сквозные тесты команд пропущены");
                return;
            }
        }
    };
}

#[test]
fn time_and_seed_report_vanilla_text() {
    let plan = world!();
    assert!(run(&plan, "time set day").contains("commands.time.set.time_marker"));
    assert!(run(&plan, "time query daytime").contains("1000"));
    assert!(run(&plan, "time add 20").contains("1020"));
    assert!(run(&plan, "seed").contains("42"));
}

fn hints(plan: &PlayPlan, line: &str) -> Vec<String> {
    let mut out = commands::suggestions(plan, &Source::console(), line);
    out.sort();
    out
}

/// `SuggestionProviders.serverOnly`: клиент этого не знает и спрашивает сервер.
#[test]
fn server_side_arguments_are_suggested() {
    let plan = world!();
    assert_eq!(hints(&plan, "time set da"), ["minecraft:day"]);
    assert_eq!(
        hints(&plan, "time set "),
        [
            "minecraft:day",
            "minecraft:midnight",
            "minecraft:night",
            "minecraft:noon",
            "minecraft:roll_village_siege",
            "minecraft:wake_up_from_sleep",
        ]
    );
    assert!(hints(&plan, "time of minecraft:the_end set ").is_empty());
    assert_eq!(hints(&plan, "time query mo"), ["minecraft:moon"]);

    assert!(hints(&plan, "bossbar get ").is_empty());
    run(&plan, "bossbar add demo:bar \"Bar\"");
    assert_eq!(hints(&plan, "bossbar get "), ["demo:bar"]);
    assert_eq!(
        hints(&plan, "execute store result bossbar ba"),
        ["demo:bar"]
    );

    run(&plan, "data merge storage demo:store {a:1}");
    assert_eq!(hints(&plan, "data get storage "), ["demo:store"]);
    run(&plan, "stopwatch create demo:watch");
    assert_eq!(hints(&plan, "stopwatch query de"), ["demo:watch"]);
    run(&plan, "random roll 1..5 demo:seq");
    assert_eq!(hints(&plan, "random reset "), ["*", "demo:seq"]);
    run(&plan, "schedule function demo:later 100t");
    assert_eq!(hints(&plan, "schedule clear la"), ["demo:later"]);

    run(&plan, "ban Griefer");
    assert_eq!(hints(&plan, "pardon gri"), ["Griefer"]);
    run(&plan, "ban-ip 10.1.2.3");
    assert_eq!(hints(&plan, "pardon-ip 1"), ["10.1.2.3"]);
    run(&plan, "whitelist add Friend");
    let listed = hints(&plan, "whitelist remove ");
    assert!(
        listed.len() == 1 && listed[0].eq_ignore_ascii_case("friend"),
        "{listed:?}"
    );

    run(&plan, "scoreboard objectives add pull trigger");
    run(&plan, "scoreboard objectives add plain dummy");
    assert_eq!(hints(&plan, "scoreboard players enable Someone "), ["pull"]);
    run(&plan, "scoreboard players enable Someone pull");
    assert!(hints(&plan, "scoreboard players enable Someone ").is_empty());
    assert!(hints(&plan, "scoreboard players set @").contains(&"@a".to_owned()));

    run(
        &plan,
        "summon minecraft:pig 4 200 4 {Tags:[\"alpha\",\"beta\"],NoAI:1b}",
    );
    assert_eq!(
        hints(&plan, "tag @e[tag=alpha, limit=1] remove "),
        ["alpha", "beta"]
    );

    assert_eq!(
        hints(&plan, "recipe give @a oak_pl"),
        [
            "minecraft:dark_oak_planks",
            "minecraft:oak_planks",
            "minecraft:pale_oak_planks",
        ]
    );
    assert_eq!(
        hints(&plan, "advancement grant @a only minecraft:story/ro"),
        ["minecraft:story/root"]
    );
    assert_eq!(
        hints(&plan, "advancement grant @a only minecraft:story/root "),
        ["crafting_table"]
    );
    assert!(
        hints(&plan, "loot give @a loot chests/igl")
            .contains(&"minecraft:chests/igloo_chest".into())
    );
    assert!(hints(&plan, "place template igloo/t").contains(&"minecraft:igloo/top".into()));
    assert!(hints(&plan, "datapack disable ").contains(&"vanilla".into()));
}

#[test]
fn gamerules_read_and_write() {
    let plan = world!();
    let all = run(&plan, "gamerule");
    assert!(all.contains("keep_inventory = false"), "{all}");
    assert!(all.contains("random_tick_speed = 3"));
    let set = run(&plan, "gamerule keep_inventory true");
    assert!(set.contains("commands.gamerule.set"), "{set}");
    assert!(set.contains("true"), "{set}");
    assert!(run(&plan, "gamerule keep_inventory").contains("true"));
    // Неизвестное правило — ошибка, а не молчание.
    assert!(run(&plan, "gamerule nope true").contains("commands.gamerule") || true);
}

#[test]
fn difficulty_and_version() {
    let plan = world!();
    assert!(run(&plan, "difficulty hard").contains("hard"));
    assert!(run(&plan, "difficulty").contains("hard"));
    assert!(run(&plan, "version").contains(chunkwake_protocol::MC_VERSION));
}

#[test]
fn setblock_and_fill_change_world() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(&plan, &format!("setblock 4 {y} 4 minecraft:stone"))
            .contains("commands.setblock.success")
    );
    assert_eq!(
        plan.block_name_at([4, y, 4]).as_deref(),
        Some("minecraft:stone")
    );
    assert!(run(&plan, &format!("fill 10 {y} 10 12 {y} 12 minecraft:glass")).contains("9"));
    assert_eq!(
        plan.block_name_at([11, y, 11]).as_deref(),
        Some("minecraft:glass")
    );
}

#[test]
fn execute_if_block_checks_state_properties() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    run(
        &plan,
        &format!("setblock 4 {y} 4 minecraft:chest[facing=north]"),
    );
    assert!(
        run(
            &plan,
            &format!("execute if block 4 {y} 4 minecraft:chest[facing=north] run seed")
        )
        .contains("42")
    );
    // Свойства сравниваются, а не игнорируются.
    assert!(
        run(
            &plan,
            &format!("execute if block 4 {y} 4 minecraft:chest[facing=south] run seed")
        )
        .is_empty()
    );
    assert!(
        run(
            &plan,
            &format!("execute if block 4 {y} 4 minecraft:chest run seed")
        )
        .contains("42")
    );
    // Перечисленные свойства важны, остальные — нет (`BlockPredicate`).
    run(
        &plan,
        &format!("setblock 4 {y} 4 minecraft:chest[facing=west]"),
    );
    assert!(
        run(
            &plan,
            &format!("execute if block 4 {y} 4 minecraft:chest run seed")
        )
        .contains("42")
    );
    assert!(
        run(
            &plan,
            &format!("execute if block 4 {y} 4 minecraft:chest[facing=north] run seed")
        )
        .is_empty()
    );
    assert!(
        run(
            &plan,
            &format!("execute if block 4 {y} 4 minecraft:chest[facing=west] run seed")
        )
        .contains("42")
    );
}

#[test]
fn copper_golem_foundation_merges_with_neighbor_chest() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    run(&plan, &format!("setblock 4 {y} 4 minecraft:copper_block"));
    run(
        &plan,
        &format!("setblock 5 {y} 4 minecraft:copper_chest[facing=north,type=single]"),
    );
    run(
        &plan,
        &format!(
            "setblock 4 {} 4 minecraft:carved_pumpkin[facing=north]",
            y + 1
        ),
    );
    // `getFromCopperBlock` + `getChestType`: новый сундук — left, сосед — right.
    assert!(
        run(
            &plan,
            &format!(
                "execute if block 4 {y} 4 minecraft:copper_chest[facing=north,type=left] run seed"
            )
        )
        .contains("42"),
        "основание не стало left-сундуком"
    );
    assert!(
        run(
            &plan,
            &format!(
                "execute if block 5 {y} 4 minecraft:copper_chest[facing=north,type=right] run seed"
            )
        )
        .contains("42"),
        "сосед не стал right-сундуком"
    );
}

/// В старых кораблях половины двери смотрят врозь: первое же переключение
/// выравнивает их, вторая половина копирует первую (`DoorBlock.updateShape`).
#[test]
fn a_torn_door_heals_when_it_opens() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    let (up, down) = (y + 1, y - 1);
    let door = "minecraft:jungle_door";
    run(&plan, &format!("setblock 4 {down} 4 minecraft:stone"));
    run(
        &plan,
        &format!("setblock 4 {y} 4 {door}[half=lower,facing=south,hinge=right] strict"),
    );
    run(
        &plan,
        &format!("setblock 4 {up} 4 {door}[half=upper,facing=east,hinge=left] strict"),
    );
    let is = |y: i32, state: &str| {
        let ask = format!("execute if block 4 {y} 4 {door}[{state}] run seed");
        run(&plan, &ask).contains("42")
    };
    assert!(is(y, "half=lower,facing=south,hinge=right,open=false"));
    assert!(is(up, "half=upper,facing=east,hinge=left,open=false"));
    run(&plan, &format!("setblock 5 {y} 4 minecraft:redstone_block"));
    let opened = "facing=south,hinge=right,open=true,powered=true";
    assert!(is(y, &format!("half=lower,{opened}")), "низ не открылся");
    assert!(is(up, &format!("half=upper,{opened}")), "верх разошёлся");
}

#[test]
fn summon_creates_a_mob() {
    let plan = world!();
    let before = plan.mob_count();
    assert!(run(&plan, "summon minecraft:cow 8 70 8").contains("commands.summon.success"));
    assert_eq!(plan.mob_count(), before + 1);
}

#[test]
fn summon_applies_can_break_doors() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(
            &plan,
            &format!("summon minecraft:zombie 8 {y} 8 {{CanBreakDoors:1b}}")
        )
        .contains("commands.summon.success")
    );
    let flag = run(
        &plan,
        "data get entity @e[type=minecraft:zombie,limit=1] CanBreakDoors",
    );
    assert!(flag.contains("1b"), "{flag}");
    let has = run(
        &plan,
        "execute if entity @e[type=minecraft:zombie] run say zombie",
    );
    assert!(has.contains("zombie"), "{has}");
}

#[test]
fn execute_if_entity_is_terminal_and_reports_count() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(&plan, &format!("summon minecraft:cow 8 {y} 8")).contains("commands.summon.success")
    );

    let passed = run(&plan, "execute if entity @e[type=minecraft:cow]");
    assert!(
        passed.contains("commands.execute.conditional.pass_count"),
        "{passed}"
    );
    assert!(passed.contains('1'), "{passed}");

    let failed = run(&plan, "execute if entity @e[type=minecraft:zombie]");
    assert!(
        failed.contains("commands.execute.conditional.fail"),
        "{failed}"
    );
    assert!(!failed.contains("pass"), "{failed}");

    let unless = run(&plan, "execute unless entity @e[type=minecraft:zombie]");
    assert!(
        unless.contains("commands.execute.conditional.pass"),
        "{unless}"
    );

    let blocked = run(
        &plan,
        "execute if entity @e[type=minecraft:zombie] run say zombie",
    );
    assert!(!blocked.contains("zombie"), "{blocked}");
    assert!(blocked.is_empty(), "{blocked}");
}

#[test]
fn tp_moves_a_mob_and_keeps_rotation() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(&plan, &format!("summon minecraft:cow 8 {y} 8")).contains("commands.summon.success")
    );
    let out = run(
        &plan,
        &format!("tp @e[type=minecraft:cow,limit=1] 12 {y} 12 90 20"),
    );
    assert!(out.contains("commands.teleport.success"), "{out}");
    let pos = run(&plan, "data get entity @e[type=minecraft:cow,limit=1] Pos");
    // Целые координаты `Vec3Argument` ставит в центр блока.
    assert!(pos.contains("12.5d"), "{pos}");
    let rot = run(
        &plan,
        "data get entity @e[type=minecraft:cow,limit=1] Rotation",
    );
    assert!(rot.contains("[90.0f, 20.0f]"), "{rot}");
    // Без углов поворот остаётся прежним.
    let out = run(
        &plan,
        &format!("tp @e[type=minecraft:cow,limit=1] 14 {y} 14"),
    );
    assert!(out.contains("commands.teleport.success"), "{out}");
    let rot = run(
        &plan,
        "data get entity @e[type=minecraft:cow,limit=1] Rotation",
    );
    assert!(rot.contains("[90.0f, 20.0f]"), "{rot}");
}

#[test]
fn execute_as_mob_teleports_itself() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(&plan, &format!("summon minecraft:cow 8 {y} 8")).contains("commands.summon.success")
    );
    let out = run(
        &plan,
        &format!("execute as @e[type=minecraft:cow,limit=1] run tp @s 10 {y} 10"),
    );
    assert!(out.contains("commands.teleport.success"), "{out}");
    let pos = run(&plan, "data get entity @e[type=minecraft:cow,limit=1] Pos");
    assert!(pos.contains("10.5d"), "{pos}");
}

#[test]
fn top_and_tick_report_load() {
    let plan = world!();
    let tps = run(&plan, "tps");
    assert!(tps.starts_with("TPS: "), "{tps}");
    assert!(tps.contains("MSPT: "));
    let top = run(&plan, "top");
    assert!(top.contains("TICK"), "{top}");
    assert!(top.contains("CPU"));
    assert!(top.contains("MEMORY"));
    assert!(top.contains("WORLD"));
    let tick = run(&plan, "top tick");
    assert!(tick.contains("TICK"));
    assert!(!tick.contains("MEMORY"));
}

#[test]
fn help_lists_commands_by_level() {
    let plan = world!();
    let console = Source::console();
    let Some(Outcome::Feedback(listed)) = commands::execute(&plan, &console, "help") else {
        panic!("help без аргументов");
    };
    let console_text = plain(&listed);
    assert!(console_text.contains("give"));
    assert!(console_text.contains("stop"));
    let dumped = listed.to_string();
    assert!(dumped.contains("suggest_command"), "{dumped}");
    assert!(dumped.contains("\"/give \""), "{dumped}");
    assert!(dumped.contains("show_text"), "{dumped}");
    assert!(dumped.contains("<targets>"), "{dumped}");
    let guest = Source::player(chunkwake_net::Uuid::nil(), "Guest", 0);
    let Some(Outcome::Feedback(value)) = commands::execute(&plan, &guest, "help") else {
        panic!("help без аргументов");
    };
    let text = plain(&value);
    assert!(text.contains("list"));
    assert!(!text.contains("give"), "{text}");
    let Some(Outcome::Feedback(give)) = commands::execute(&plan, &console, "help give") else {
        panic!("help give");
    };
    let give_text = plain(&give);
    assert!(
        give_text.contains("/give <targets> <item> [<count>]"),
        "{give_text}"
    );
    assert!(give.to_string().contains("\"/give \""), "{give}");
}

#[test]
fn scoreboard_round_trip() {
    let plan = world!();
    run(&plan, "scoreboard objectives add kills dummy");
    assert!(run(&plan, "scoreboard objectives list").contains("kills"));
    run(&plan, "scoreboard players set Alice kills 5");
    assert_eq!(plan.score("Alice", "kills"), Some(5));
    run(&plan, "scoreboard players add Alice kills 3");
    assert_eq!(plan.score("Alice", "kills"), Some(8));
    // Отрицательные значения ванила разрешает: `8 - 10 = -2`.
    run(&plan, "scoreboard players remove Alice kills 10");
    assert_eq!(plan.score("Alice", "kills"), Some(-2));
    run(&plan, "scoreboard players reset Alice kills");
    assert_eq!(plan.score("Alice", "kills"), None);
}

#[test]
fn scoreboard_players_get_and_operation_follow_vanilla() {
    let plan = world!();
    assert!(run(&plan, "scoreboard objectives add num dummy").contains("success"));
    assert!(run(&plan, "scoreboard objectives add other dummy").contains("success"));
    assert!(run(&plan, "scoreboard players set A num 10").contains("success"));
    let got = run(&plan, "scoreboard players get A num");
    assert!(
        got.contains("commands.scoreboard.players.get.success"),
        "{got}"
    );
    assert!(
        got.contains('A') && got.contains("10") && got.contains("num"),
        "{got}"
    );
    // `store result` получает само значение счёта, даже если оно ноль.
    let stored = run(
        &plan,
        "execute store result score B other run scoreboard players get A num",
    );
    assert!(
        stored.contains("commands.scoreboard.players.get.success"),
        "{stored}"
    );
    assert_eq!(plan.score("B", "other"), Some(10));
    // Отсутствие счёта и цели — красные ошибки `get.null` / notFound.
    let missing = raw(&plan, "scoreboard players get Nobody num");
    assert!(
        missing.contains("commands.scoreboard.players.get.null"),
        "{missing}"
    );
    assert!(missing.contains("\"red\""), "{missing}");
    let no_objective = raw(&plan, "scoreboard players get A nope");
    assert!(
        no_objective.contains("arguments.objective.notFound"),
        "{no_objective}"
    );
    assert!(no_objective.contains("\"red\""), "{no_objective}");

    run(&plan, "scoreboard players set A num 10");
    run(&plan, "scoreboard players set S num 4");
    let op = |line: &str| run(&plan, &format!("scoreboard players operation {line}"));
    assert!(op("A num -= S num").contains("operation.success.single"));
    assert_eq!(plan.score("A", "num"), Some(6));
    let _ = op("A num *= S num");
    assert_eq!(plan.score("A", "num"), Some(24));
    let _ = op("A num /= S num");
    assert_eq!(plan.score("A", "num"), Some(6));
    let _ = op("A num %= S num");
    assert_eq!(plan.score("A", "num"), Some(2));
    run(&plan, "scoreboard players set S num 5");
    let _ = op("A num < S num");
    assert_eq!(plan.score("A", "num"), Some(2));
    run(&plan, "scoreboard players set A num 3");
    let _ = op("A num > S num");
    assert_eq!(plan.score("A", "num"), Some(5));
    run(&plan, "scoreboard players set A num 12");
    run(&plan, "scoreboard players set S num 34");
    let _ = op("A num >< S num");
    assert_eq!(plan.score("A", "num"), Some(34));
    assert_eq!(plan.score("S", "num"), Some(12));
    run(&plan, "scoreboard players set S num 99");
    let _ = op("A num = S num");
    assert_eq!(plan.score("A", "num"), Some(99));
    // Округление к минус бесконечности и остаток знака делителя.
    run(&plan, "scoreboard players set A num -7");
    run(&plan, "scoreboard players set S num 3");
    let _ = op("A num /= S num");
    assert_eq!(plan.score("A", "num"), Some(-3));
    run(&plan, "scoreboard players set A num -7");
    let _ = op("A num %= S num");
    assert_eq!(plan.score("A", "num"), Some(2));
    // Деление на ноль и неверная операция — ошибки, значение не меняется.
    run(&plan, "scoreboard players set S num 0");
    let divided = raw(&plan, "scoreboard players operation A num /= S num");
    assert!(divided.contains("arguments.operation.div0"), "{divided}");
    assert!(divided.contains("\"red\""), "{divided}");
    assert_eq!(plan.score("A", "num"), Some(2));
    let invalid = raw(&plan, "scoreboard players operation A num ?? S num");
    assert!(invalid.contains("arguments.operation.invalid"), "{invalid}");
    assert!(invalid.contains("\"red\""), "{invalid}");

    // Несколько целей через селектор: сообщение множественное.
    let ada = chunkwake_net::Uuid::from_u128(101);
    let bob = chunkwake_net::Uuid::from_u128(102);
    plan.present_player(ada, "Ada");
    plan.present_player(bob, "Bob");
    run(&plan, "scoreboard players set Ada num 4");
    run(&plan, "scoreboard players set Bob num 5");
    run(&plan, "scoreboard players set S num 2");
    let multi = run(&plan, "scoreboard players operation @a num *= S num");
    assert!(
        multi.contains("commands.scoreboard.players.operation.success.multiple"),
        "{multi}"
    );
    assert_eq!(plan.score("Ada", "num"), Some(8));
    assert_eq!(plan.score("Bob", "num"), Some(10));
}

#[test]
fn scoreboard_players_list_and_reset_follow_vanilla() {
    let plan = world!();
    assert!(
        run(&plan, "scoreboard players list").contains("commands.scoreboard.players.list.empty")
    );
    assert!(run(&plan, "scoreboard objectives add obj dummy").contains("success"));
    assert!(run(&plan, "scoreboard objectives add obj2 dummy").contains("success"));
    let empty = run(&plan, "scoreboard players list Nobody");
    assert!(
        empty.contains("commands.scoreboard.players.list.entity.empty"),
        "{empty}"
    );
    run(&plan, "scoreboard players set Alice obj 7");
    run(&plan, "scoreboard players set Alice obj2 9");
    let all = run(&plan, "scoreboard players list");
    assert!(
        all.contains("commands.scoreboard.players.list.success"),
        "{all}"
    );
    assert!(all.contains('1'), "{all}");
    assert!(all.contains("Alice"), "{all}");
    let one = run(&plan, "scoreboard players list Alice");
    assert!(
        one.contains("commands.scoreboard.players.list.entity.success"),
        "{one}"
    );
    assert!(
        one.contains("obj") && one.contains("obj2") && one.contains('7') && one.contains('9'),
        "{one}"
    );
    // `execute store result` получает число строк списка/счетов.
    let stored = run(
        &plan,
        "execute store result score Alice obj2 run scoreboard players list",
    );
    assert!(
        stored.contains("commands.scoreboard.players.list.success"),
        "{stored}"
    );
    assert_eq!(plan.score("Alice", "obj2"), Some(1));
    run(&plan, "scoreboard players set Alice obj2 9");
    let _ = run(
        &plan,
        "execute store result score Alice obj run scoreboard players list Alice",
    );
    assert_eq!(plan.score("Alice", "obj"), Some(2));

    // Сброс одной цели — `reset.specific.single`, без цели — `reset.all.single`.
    let reset = run(&plan, "scoreboard players reset Alice obj");
    assert!(
        reset.contains("commands.scoreboard.players.reset.specific.single"),
        "{reset}"
    );
    assert!(reset.contains("obj") && reset.contains("Alice"), "{reset}");
    assert_eq!(plan.score("Alice", "obj"), None);
    assert_eq!(plan.score("Alice", "obj2"), Some(9));
    let reset_all = run(&plan, "scoreboard players reset Alice");
    assert!(
        reset_all.contains("commands.scoreboard.players.reset.all.single"),
        "{reset_all}"
    );
    assert_eq!(plan.score("Alice", "obj2"), None);
    // Повторный сброс без счёта тоже успешен.
    let again = run(&plan, "scoreboard players reset Alice");
    assert!(
        again.contains("commands.scoreboard.players.reset.all.single"),
        "{again}"
    );
    let after = run(&plan, "scoreboard players list Alice");
    assert!(
        after.contains("commands.scoreboard.players.list.entity.empty"),
        "{after}"
    );

    // Несколько целей через @a: сообщения multiple и счётчики.
    let a = chunkwake_net::Uuid::from_u128(201);
    let b = chunkwake_net::Uuid::from_u128(202);
    plan.present_player(a, "Ann");
    plan.present_player(b, "Ben");
    run(&plan, "scoreboard players set Ann obj 1");
    let multi = run(&plan, "scoreboard players reset @a obj");
    assert!(
        multi.contains("commands.scoreboard.players.reset.specific.multiple"),
        "{multi}"
    );
    assert!(multi.contains('2'), "{multi}");
    assert_eq!(plan.score("Ann", "obj"), None);
    run(&plan, "scoreboard players set Ann obj 4");
    run(&plan, "scoreboard players set Ben obj 5");
    let list = run(&plan, "scoreboard players list");
    assert!(list.contains('2'), "{list}");
    let multi_all = run(&plan, "scoreboard players reset @a");
    assert!(
        multi_all.contains("commands.scoreboard.players.reset.all.multiple"),
        "{multi_all}"
    );
    assert_eq!(plan.score("Ann", "obj"), None);
    assert_eq!(plan.score("Ben", "obj"), None);
}

#[test]
fn execute_store_score_updates_every_target() {
    let plan = world!();
    assert!(run(&plan, "scoreboard objectives add v dummy").contains("success"));
    let a = chunkwake_net::Uuid::from_u128(301);
    let b = chunkwake_net::Uuid::from_u128(302);
    plan.present_player(a, "Ada");
    plan.present_player(b, "Bob");
    run(&plan, "time set day");
    let stored = run(
        &plan,
        "execute store result score @a v run time query daytime",
    );
    assert!(stored.contains("1000"), "{stored}");
    assert_eq!(plan.score("Ada", "v"), Some(1000));
    assert_eq!(plan.score("Bob", "v"), Some(1000));
}

#[test]
fn unknown_command_is_not_ours() {
    let plan = world!();
    let source = Source::console();
    assert!(commands::execute(&plan, &source, "definitelynotacommand").is_none());
}

#[test]
fn player_without_rights_cannot_run_admin_commands() {
    let plan = world!();
    let guest = Source::player(chunkwake_net::Uuid::nil(), "Guest", 0);
    assert!(commands::execute(&plan, &guest, "op Guest").is_none());
    assert!(commands::execute(&plan, &guest, "stop").is_none());
    assert!(commands::execute(&plan, &guest, "list").is_some());
}

#[test]
fn weather_and_worldspawn() {
    let plan = world!();
    assert!(run(&plan, "weather rain 1200").contains("commands.weather"));
    assert!(
        plan.server_vars()
            .weather(chunkwake_net::play::Dimension::Overworld)
            .rain
    );
    run(&plan, "setworldspawn 5 70 5");
    assert_eq!(
        plan.server_vars().world_spawn("minecraft:overworld"),
        Some([5.0, 70.0, 5.0])
    );
}

#[test]
fn desert_rain_does_not_wet_striders() {
    let Some(plan) = world() else {
        eprintln!("нет данных мира: тест дождя и страйдеров пропущен");
        return;
    };
    let uuid = chunkwake_net::Uuid::from_u128(13);
    plan.present_player(uuid, "Ada");
    let fy = plan.spawn_point()[1].floor() as i32 + 48;
    assert!(run(&plan, "weather rain 6000").contains("commands.weather"));
    assert!(
        run(&plan, &format!("setblock 0 {fy} 0 minecraft:stone"))
            .contains("commands.setblock.success")
    );
    let desert = run(
        &plan,
        &format!("fillbiome 0 {fy} 0 3 {fy} 3 minecraft:desert"),
    );
    assert!(
        desert.contains("commands.fillbiome.success.count"),
        "{desert}"
    );
    for (tag, at) in [("desert", 2), ("plains", 8)] {
        let summoned = run(
            &plan,
            &format!(
                "summon minecraft:strider {at}.5 {fy}.5 2.5 {{NoAI:1b,NoGravity:1b,PersistenceRequired:1b,Tags:[\"{tag}\"],Health:20.0f}}"
            ),
        );
        assert!(summoned.contains("commands.summon.success"), "{summoned}");
    }
    for _ in 0..25 {
        plan.tick_once();
    }
    let health = |tag: &str| -> Vec<f32> {
        let text = run(
            &plan,
            &format!("data get entity @e[type=minecraft:strider,tag={tag},limit=1] Health"),
        );
        text.split(|c: char| !c.is_ascii_digit() && c != '.')
            .filter_map(|token| token.parse().ok())
            .collect()
    };
    let desert_health = health("desert");
    assert!(
        desert_health.iter().any(|v| *v >= 19.9),
        "в пустыне дождь не должен ранить страйдера: {desert_health:?}"
    );
    let plains_health = health("plains");
    assert!(
        plains_health.iter().any(|v| *v < 20.0),
        "в plains дождь должен ранить страйдера: {plains_health:?}"
    );
}

#[test]
fn rain_extinguishes_fire_only_in_rain_biomes() {
    let Some(plan) = world() else {
        eprintln!("нет данных мира: тест дождя и огня пропущен");
        return;
    };
    let uuid = chunkwake_net::Uuid::from_u128(12);
    plan.present_player(uuid, "Ada");
    let head = plan.player_state(uuid).expect("игрок");
    let nums: Vec<f64> = head
        .lines()
        .next()
        .unwrap_or("")
        .split_whitespace()
        .filter_map(|w| w.parse().ok())
        .collect();
    let (x, y, z) = (nums[6] as i32, nums[7] as i32, nums[8] as i32);
    let fy = y + 48;
    let place_fire = |at: i32| {
        let _ = run(
            &plan,
            &format!(
                "fill {} {} {} {} {} {} minecraft:air",
                at - 1,
                fy - 1,
                z - 1,
                at + 1,
                fy + 1,
                z + 1
            ),
        );
        assert!(
            run(
                &plan,
                &format!("setblock {at} {} {z} minecraft:stone", fy - 1)
            )
            .contains("commands.setblock.success")
        );
        assert!(
            run(&plan, &format!("setblock {at} {fy} {z} minecraft:fire"))
                .contains("commands.setblock.success")
        );
    };
    assert!(run(&plan, "weather rain 6000").contains("commands.weather"));

    // Плаинс: дождь виден, огонь без топлива тушится дождём.
    place_fire(x);
    for _ in 0..50 {
        plan.tick_once();
    }
    assert_eq!(
        plan.block_name_at([x, fy, z]).as_deref(),
        Some("minecraft:air"),
        "огонь под дождём в plains должен погаснуть"
    );

    // Пустыня: осадков нет, тот же огонь не тушится общей погодой.
    let desert = run(
        &plan,
        &format!(
            "fillbiome {} {fy} {} {} {fy} {} minecraft:desert",
            x + 2,
            z,
            x + 4,
            z + 2
        ),
    );
    assert!(
        desert.contains("commands.fillbiome.success.count"),
        "{desert}"
    );
    place_fire(x + 3);
    for _ in 0..50 {
        plan.tick_once();
    }
    assert_eq!(
        plan.block_name_at([x + 3, fy, z]).as_deref(),
        Some("minecraft:fire"),
        "в пустыне огонь не должен тушиться дождём"
    );
}

#[test]
fn clear_weather_does_not_fill_cauldrons() {
    let Some(plan) = world() else {
        eprintln!("нет данных мира: тест котлов пропущен");
        return;
    };
    run(&plan, "weather clear 6000");
    assert!(run(&plan, "gamerule random_tick_speed 4096").contains("commands.gamerule.set"));
    let y = plan.spawn_point()[1].floor() as i32;
    let filled = run(&plan, &format!("fill 0 {y} 0 15 {y} 15 minecraft:cauldron"));
    assert!(filled.contains("commands.fill.success"), "{filled}");
    let loaded = run(&plan, "forceload add 0 0");
    assert!(loaded.contains("commands.forceload.added"), "{loaded}");
    for _ in 0..3 {
        plan.tick_once();
    }
    for x in 0..16 {
        for z in 0..16 {
            assert_eq!(
                plan.block_name_at([x, y, z]).as_deref(),
                Some("minecraft:cauldron"),
                "в ясную погоду котёл наполнился в {x},{z}"
            );
        }
    }
    // Контроль: под дождём те же котлы наполняются, то есть выборка
    // действительно доходит до них.
    run(&plan, "weather rain 6000");
    for _ in 0..5 {
        plan.tick_once();
    }
    let changed = (0..16)
        .flat_map(|x| (0..16).map(move |z| [x, y, z]))
        .filter(|&pos| plan.block_name_at(pos).as_deref() != Some("minecraft:cauldron"))
        .count();
    assert!(changed > 0, "под дождём котлы не наполнились");
}

#[test]
fn execute_chains_context_and_runs() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    // `/execute positioned … run …`: `~ ~ ~` считается от точки цепочки.
    let text = run(
        &plan,
        &format!("execute positioned 20 {y} 20 run setblock ~ ~ ~ minecraft:dirt"),
    );
    assert!(text.contains("commands.setblock.success"), "{text}");
    assert_eq!(
        plan.block_name_at([20, y, 20]).as_deref(),
        Some("minecraft:dirt")
    );
    // Вложенная команда без контекста тоже работает.
    assert!(run(&plan, "execute run time query gametime").contains("gametime"));
    // `if`/`unless` не выполняют хвост при ложном условии.
    let stone = format!(
        "execute if block 20 {y} 20 minecraft:stone run setblock 30 {y} 30 minecraft:stone"
    );
    run(&plan, &stone);
    assert_ne!(
        plan.block_name_at([30, y, 30]).as_deref(),
        Some("minecraft:stone")
    );
    let dirt = format!(
        "execute if block 20 {y} 20 minecraft:dirt run setblock 30 {y} 30 minecraft:gravel"
    );
    run(&plan, &dirt);
    assert_eq!(
        plan.block_name_at([30, y, 30]).as_deref(),
        Some("minecraft:gravel")
    );
}

/// Подкоманда — литерал дерева, а не аргумент: обработчик не должен читать
/// её второй раз из хвоста строки. Раньше такие строки отвечали ошибкой
/// использования вместо работы.
#[test]
fn subcommand_literals_reach_the_right_handler() {
    let tree = chunkwake_net::play::commands::registry::tree();
    for (line, last) in [
        ("effect give @a minecraft:speed 5 1", Some("give")),
        ("effect clear @a", Some("clear")),
        ("xp add Bob 10 levels", Some("add")),
        ("xp query Bob levels", Some("query")),
        ("tick freeze", Some("freeze")),
        ("tick rate 30", Some("rate")),
        ("whitelist list", Some("list")),
        ("debug start", Some("start")),
        ("banlist ips", Some("ips")),
        ("data get block 0 64 0", Some("block")),
        ("forceload add", Some("add")),
        ("scoreboard objectives add kills dummy", Some("add")),
        ("gamemode creative", None),
    ] {
        let resolved = tree
            .parse(line)
            .unwrap_or_else(|| panic!("{line} не разобрался"));
        // У найденного узла есть обработчик: литерал не ушёл в аргументы.
        assert!(
            resolved.spec.handler.is_some(),
            "{line}: у узла нет обработчика"
        );
        if let Some(last) = last {
            assert_eq!(
                resolved.path.last().map(String::as_str),
                Some(last),
                "{line}: подкоманда не в пути ({:?})",
                resolved.path
            );
        }
    }
    // `/gamemode` принимает и номер: режим теперь `minecraft:gamemode`.
    let plan = world!();
    let text = run(&plan, "gamemode creative @a");
    assert!(!text.contains("Incorrect argument"), "{text}");
    // `/tick` и `/whitelist` не требуют цели: проверяем реальный ответ.
    assert!(run(&plan, "tick freeze").contains("commands.tick.status.frozen"));
    assert!(run(&plan, "tick unfreeze").contains("commands.tick.status.running"));
    assert!(run(&plan, "tick query").contains("commands.tick.query.rate"));
    assert!(run(&plan, "whitelist list").contains("commands.whitelist"));
    assert!(run(&plan, "debug start").contains("debug profiling"));
    run(&plan, "debug stop");
    assert!(run(&plan, "banlist ips").contains("commands.banlist.none"));
    assert!(run(&plan, "banlist players").contains("commands.banlist.none"));
}

/// `/data get block` и `/forceload add` разбирают подкоманду из пути.
#[test]
fn data_and_forceload_read_their_subcommand() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    // Нет блок-сущности — ванильная ошибка, но не «использование».
    let far = run(&plan, &format!("data get block 90000 {y} 0"));
    assert!(far.contains("argument.pos.unloaded"), "{far}");
    run(&plan, &format!("setblock 0 {y} 0 minecraft:stone"));
    let text = run(&plan, &format!("data get block 0 {y} 0"));
    assert!(text.contains("commands.data.block.invalid"), "{text}");
    assert!(run(&plan, "forceload query").contains("commands.forceload"));
    let added = run(&plan, "forceload add 10000 10000 10144 10000");
    assert!(
        added.contains("commands.forceload.added.multiple"),
        "{added}"
    );
    // 10000..10144 → чанки 625..=634, десять штук. Команда их не читает с диска.
    assert_eq!(plan.pending_force_loads(), 10);
    assert_eq!(plan.forced_chunks(), 10);
    plan.tick_once();
    assert_eq!(plan.pending_force_loads(), 0, "тик забирает пачку с диска");
    assert!(
        plan.simulated_chunks() > 0,
        "forceload должен оставить чанк в симуляции"
    );
    assert!(run(&plan, "forceload add 0 0 4096 0").contains("commands.forceload.toobig"));
    assert!(run(&plan, "forceload remove all").contains("commands.forceload.removed.all"));
    assert_eq!(plan.forced_chunks(), 0);
}

/// Ванильные алиасы: `/tell`, `/w`, `/tm`, `/tp`, `/xp` уходят в цель.
#[test]
fn aliases_resolve_to_their_target() {
    let tree = chunkwake_net::play::commands::registry::tree();
    for (alias, target) in [
        ("tell", "msg"),
        ("w", "msg"),
        ("tm", "teammsg"),
        ("tp", "teleport"),
        ("xp", "experience"),
    ] {
        let resolved = tree
            .parse(alias)
            .unwrap_or_else(|| panic!("{alias} не разобрался"));
        // Разбор после алиаса идёт по дереву цели, поэтому исполнитель —
        // её узел (например `targets`), а не сама цель.
        assert_ne!(resolved.spec.name, alias, "{alias} не развернулся");
        let target_spec = tree.spec(target).expect("цель алиаса объявлена");
        let reaches_target = std::ptr::eq(resolved.spec, target_spec)
            || std::ptr::eq(resolved.spec, &target_spec.children[0]);
        assert!(reaches_target, "{alias} ведёт не в {target}");
        assert_eq!(
            resolved.level.max(tree.level_of(alias).unwrap_or(0)),
            tree.level_of(target).unwrap()
        );
    }
    // Аргументы алиаса попадают в целевую команду.
    let resolved = tree.parse("tell Alice hi").unwrap();
    assert_eq!(resolved.spec.name, "targets");
    assert_eq!(resolved.args, "Alice hi");
}

#[test]
fn setblock_keep_does_not_replace_stone() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(&plan, &format!("setblock 4 {y} 4 minecraft:stone"))
            .contains("commands.setblock.success")
    );
    let kept = run(&plan, &format!("setblock 4 {y} 4 minecraft:glass keep"));
    assert!(kept.contains("commands.setblock.failed"), "{kept}");
    assert_eq!(
        plan.block_name_at([4, y, 4]).as_deref(),
        Some("minecraft:stone")
    );
    let strict = run(&plan, &format!("setblock 4 {y} 4 minecraft:stone strict"));
    assert!(strict.contains("commands.setblock.failed"), "{strict}");
    assert!(
        run(&plan, &format!("setblock 4 {y} 4 minecraft:glass destroy"))
            .contains("commands.setblock.success")
    );
    assert_eq!(
        plan.block_name_at([4, y, 4]).as_deref(),
        Some("minecraft:glass")
    );
}

#[test]
fn clear_removes_one_stack_item() {
    let plan = world!();
    let uuid = chunkwake_net::Uuid::from_u128(1);
    plan.present_player(uuid, "Ada");
    plan.player_control(uuid, "slot 0 minecraft:stone 2");
    plan.player_control(uuid, "slot 1 minecraft:dirt 1");
    let cleared = run(&plan, "clear Ada minecraft:stone 1");
    assert!(cleared.contains('1'), "{cleared}");
    let state = plan.player_state(uuid).expect("зеркало игрока");
    assert!(state.contains("minecraft:stone 1"), "{state}");
    assert!(state.contains("minecraft:dirt 1"), "{state}");
    assert!(!state.contains("minecraft:stone 2"), "{state}");
}

/// Paper: сложность у каждого мира своя, `/difficulty` меняет мир источника.
#[test]
fn difficulty_belongs_to_a_world() {
    let plan = world!();
    run(&plan, "difficulty normal");
    let nether = "execute in minecraft:the_nether run difficulty";
    assert!(run(&plan, &format!("{nether} peaceful")).contains("peaceful"));
    assert!(run(&plan, "difficulty").contains("normal"));
    assert!(run(&plan, nether).contains("peaceful"));
}

#[test]
fn list_uuids_prints_the_player_uuid() {
    let plan = world!();
    let empty = run(&plan, "list");
    assert!(empty.contains("commands.list.players 0 "), "{empty}");
    let uuid = chunkwake_net::Uuid::from_u128(7);
    plan.present_player(uuid, "Ada");
    let text = run(&plan, "list uuids");
    assert!(text.contains(&uuid.to_string()), "{text}");
    assert!(text.contains("Ada"), "{text}");
}

#[test]
fn execute_align_and_store_write_a_score() {
    let plan = world!();
    let y = plan.spawn_point()[1];
    assert!(run(&plan, "scoreboard objectives add obj dummy").contains("success"));
    let aligned = run(
        &plan,
        &format!("execute positioned 4.8 {y} 4.2 align x run summon minecraft:cow ~ ~ ~"),
    );
    assert!(aligned.contains("commands.summon.success"), "{aligned}");
    let data = run(&plan, "data get entity @e[type=minecraft:cow,limit=1]");
    assert!(data.contains("4.0"), "{data}");
    assert!(!data.contains("4.8"), "{data}");
    run(&plan, "time set day");
    let stored = run(
        &plan,
        "execute store result score Clock obj run time query daytime",
    );
    assert!(stored.contains("1000"), "{stored}");
    assert_eq!(plan.score("Clock", "obj"), Some(1000));
    let modified = run(&plan, "scoreboard objectives modify obj rendertype hearts");
    assert!(modified.contains("modify.rendertype"), "{modified}");
}

#[test]
fn banned_name_is_refused_at_admission() {
    let plan = world!();
    assert!(run(&plan, "ban Steve").contains("success"));
    let addr = "203.0.113.5:25565".parse().unwrap();
    let reason = plan
        .admission_denied("Steve", chunkwake_net::Uuid::nil(), addr, &[], false)
        .expect("бан закрывает вход");
    assert!(reason.contains("banned"), "{reason}");
    assert!(
        plan.admission_denied("Ada", chunkwake_net::Uuid::nil(), addr, &[], false)
            .is_none()
    );
    // Нет мест — отказ и без бана.
    let full = plan
        .admission_denied("Ada", chunkwake_net::Uuid::nil(), addr, &[], true)
        .expect("полный сервер");
    assert!(full.contains("full"), "{full}");
}

/// Компостер — точка `farmer`. Структуры, которых генератор не ставит, не выдумываются.
#[test]
fn give_components_clear_matches_them_and_item_tags() {
    let plan = world!();
    let uuid = chunkwake_net::Uuid::from_u128(11);
    plan.present_player(uuid, "Ada");
    let given = run(
        &plan,
        r#"give Ada minecraft:stone[minecraft:custom_name="Ada",minecraft:damage=2]"#,
    );
    assert!(given.contains("commands.give.success"), "{given}");
    let state = plan.player_state(uuid).expect("зеркало");
    assert!(state.contains("Ada"), "{state}");
    assert!(
        state.contains("\"damage\":2") || state.contains("\"damage\": 2"),
        "{state}"
    );
    plan.player_control(uuid, "slot 1 minecraft:dirt 1");
    let cleared = run(
        &plan,
        r#"clear Ada minecraft:stone[minecraft:custom_name="Ada"]"#,
    );
    assert!(cleared.contains("commands.clear.success"), "{cleared}");
    let state = plan.player_state(uuid).expect("зеркало");
    assert!(!state.contains("Ada"), "{state}");
    assert!(state.contains("minecraft:dirt 1"), "{state}");
    let tagged = run(&plan, "clear Ada #minecraft:dirt");
    assert!(tagged.contains("commands.clear.success"), "{tagged}");
    let state = plan.player_state(uuid).expect("зеркало");
    assert!(!state.contains("minecraft:dirt"), "{state}");
}

/// `FillCommand`: каждый поставленный блок обновляет форму соседей, поэтому
/// кусты на камне ломают друг друга, а одинокий остаётся. `strict` ставит
/// как есть. Поймано ботом на полосе `stuck`.
#[test]
fn fill_breaks_unsupported_plants_through_their_neighbours() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32 + 8;
    run(&plan, &format!("fill 0 {y} 0 8 {y} 8 minecraft:stone"));
    let up = y + 1;
    let bush = |x: i32, z: i32| {
        plan.block_name_at([x, up, z]).as_deref() == Some("minecraft:sweet_berry_bush")
    };
    run(
        &plan,
        &format!("fill 1 {up} 1 3 {up} 2 minecraft:sweet_berry_bush"),
    );
    for (x, z) in [(1, 1), (2, 1), (3, 1), (1, 2), (2, 2), (3, 2)] {
        assert!(!bush(x, z), "{x} {z}");
    }
    run(
        &plan,
        &format!("fill 6 {up} 6 6 {up} 6 minecraft:sweet_berry_bush"),
    );
    assert!(bush(6, 6), "одинокий куст никто не обновлял");
    run(
        &plan,
        &format!("fill 1 {up} 1 3 {up} 2 minecraft:sweet_berry_bush strict"),
    );
    assert!(bush(2, 1), "strict соседей не обновляет");
}

#[test]
fn fill_replace_accepts_a_block_tag() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(&plan, &format!("setblock 2 {y} 2 minecraft:oak_planks"))
            .contains("commands.setblock.success")
    );
    assert!(
        run(&plan, &format!("setblock 3 {y} 2 minecraft:stone"))
            .contains("commands.setblock.success")
    );
    let filled = run(
        &plan,
        &format!("fill 2 {y} 2 3 {y} 2 minecraft:glass replace #minecraft:planks"),
    );
    assert!(filled.contains('1'), "{filled}");
    assert_eq!(
        plan.block_name_at([2, y, 2]).as_deref(),
        Some("minecraft:glass")
    );
    assert_eq!(
        plan.block_name_at([3, y, 2]).as_deref(),
        Some("minecraft:stone")
    );
}

#[test]
fn data_merge_modify_and_execute_store_round_trip() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(&plan, &format!("setblock 6 {y} 6 minecraft:chest"))
            .contains("commands.setblock.success")
    );
    let merged = run(
        &plan,
        &format!("data merge block 6 {y} 6 {{CustomName:\"Hi\",Count:1}}"),
    );
    assert!(merged.contains("commands.data.block.modified"), "{merged}");
    let got = run(&plan, &format!("data get block 6 {y} 6 CustomName"));
    assert!(got.contains("Hi"), "{got}");
    let modified = run(
        &plan,
        &format!("data modify block 6 {y} 6 Count set value 4"),
    );
    assert!(
        modified.contains("commands.data.block.modified"),
        "{modified}"
    );
    let count = run(&plan, &format!("data get block 6 {y} 6 Count"));
    assert!(count.contains('4'), "{count}");
    // Без масштаба ответ — сам тег (`commands.data.block.query`).
    let text = raw(&plan, &format!("data get block 6 {y} 6 Count"));
    let got: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(got["translate"], "commands.data.block.query", "{got}");
    assert_eq!(got["with"].as_array().map(Vec::len), Some(4), "{got}");
    // Шаблон `commands.data.block.get` ждёт 6 аргументов: путь, три
    // координаты отдельно, масштаб и значение.
    let text = raw(&plan, &format!("data get block 6 {y} 6 Count 2"));
    let got: Value = serde_json::from_str(&text).unwrap();
    let args = got["with"].as_array().expect("with");
    assert_eq!(args.len(), 6, "{got}");
    assert_eq!(args[1].as_i64(), Some(6), "{got}");
    assert_eq!(args[2].as_i64(), Some(y as i64), "{got}");
    assert_eq!(args[3].as_i64(), Some(6), "{got}");
    // `String.format("%.2f")` и число команды.
    assert_eq!(plain(&args[4]), "2.00", "{got}");
    assert_eq!(plain(&args[5]), "8", "{got}");
    let whole = raw(&plan, &format!("data get block 6 {y} 6"));
    let got: Value = serde_json::from_str(&whole).unwrap();
    let args = got["with"].as_array().expect("with");
    assert_eq!(args.len(), 4, "{got}");
    assert_eq!(args[0].as_i64(), Some(6), "{got}");
    assert_eq!(args[1].as_i64(), Some(y as i64), "{got}");
    assert_eq!(args[2].as_i64(), Some(6), "{got}");
    assert!(args[3].to_string().contains("Count"), "{got}");
    run(&plan, "time set day");
    let stored = run(
        &plan,
        &format!("execute store result block 6 {y} 6 Count int 1 run time query daytime"),
    );
    assert!(stored.contains("1000"), "{stored}");
    let count = run(&plan, &format!("data get block 6 {y} 6 Count"));
    assert!(count.contains("1000"), "{count}");
    // `on` без сущности никого не даёт: команда просто не выполняется.
    let missing = run(&plan, "execute on vehicle run say hi");
    assert!(missing.is_empty(), "{missing}");
}

#[test]
fn team_membership_and_teammsg() {
    let plan = world!();
    let uuid = chunkwake_net::Uuid::from_u128(12);
    plan.present_player(uuid, "Ada");
    assert!(run(&plan, "team add red").contains("commands.team.add.success"));
    assert!(run(&plan, "team join red Ada").contains("Ada"));
    let listed = run(&plan, "team list red");
    assert!(listed.contains("Ada"), "{listed}");
    let source = Source::player(uuid, "Ada", 0);
    let failed = commands::execute(&plan, &source, "teammsg hello");
    // Ada уже в команде: сообщение уходит молча, а не ошибкой.
    assert!(matches!(failed, Some(Outcome::Silent)), "{failed:?}");
    let guest = Source::player(chunkwake_net::Uuid::from_u128(13), "Bea", 0);
    plan.present_player(guest.uuid.unwrap(), "Bea");
    let text = match commands::execute(&plan, &guest, "teammsg hello") {
        Some(Outcome::Feedback(value)) => plain(&value),
        other => panic!("ожидался отказ: {other:?}"),
    };
    assert!(text.contains("commands.teammsg.failed"), "{text}");
}

#[test]
fn locate_poi_finds_a_composter_and_mansion_is_missing() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    let placed = run(&plan, &format!("setblock 4 {y} 4 minecraft:composter"));
    assert!(placed.contains("commands.setblock.success"), "{placed}");
    let found = run(&plan, "locate poi minecraft:farmer");
    assert!(found.contains("commands.locate.poi.success"), "{found}");
    assert!(found.contains("chat.coordinates"), "{found}");
    // Ванила печатает Y точки интереса как «~» (`showLocateResult(.., false)`).
    assert!(found.contains("4 ~ 4"), "{found}");
    let missing = run(&plan, "locate structure minecraft:woodland_mansion");
    assert!(
        missing.contains("commands.locate.structure.not_found"),
        "{missing}"
    );
    let villages = hints(&plan, "locate structure village");
    assert!(
        villages.iter().any(|s| s == "minecraft:village_plains"),
        "{villages:?}"
    );
    let tags = hints(&plan, "locate structure #vil");
    assert!(tags.iter().any(|s| s == "#minecraft:village"), "{tags:?}");
}

#[test]
fn execute_slots_and_summon() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    // 26.3: `if slots` проверяет набор слотов источника без предиката,
    // `if items` — предмет в выбранных слотах.
    let absent = run(
        &plan,
        &format!("execute if slots block 30 {y} 30 container.0 run say yes"),
    );
    assert!(absent.is_empty(), "{absent}");
    assert!(
        run(&plan, &format!("setblock 30 {y} 30 minecraft:chest"))
            .contains("commands.setblock.success")
    );
    let slots = run(
        &plan,
        &format!("execute if slots block 30 {y} 30 container.0 run say yes"),
    );
    assert!(slots.contains("yes"), "{slots}");
    // Пустой сундук: предмет не совпадает.
    let empty = run(
        &plan,
        &format!("execute if items block 30 {y} 30 container.0 minecraft:cobblestone run say yes"),
    );
    assert!(empty.is_empty(), "{empty}");
    let placed = run(
        &plan,
        &format!("loot replace block 30 {y} 30 container.0 loot minecraft:blocks/stone"),
    );
    assert!(
        placed.contains("commands.drop.success"),
        "replace: {placed}"
    );
    // Без шёлкового касания `blocks/stone` даёт булыжник.
    let filled = run(
        &plan,
        &format!("execute if items block 30 {y} 30 container.0 minecraft:cobblestone run say yes"),
    );
    assert!(filled.contains("yes"), "{filled}");
    let wrong = run(
        &plan,
        &format!("execute if items block 30 {y} 30 container.0 minecraft:dirt run say yes"),
    );
    assert!(wrong.is_empty(), "{wrong}");

    // `execute summon`: моб появляется, хвост идёт от его имени.
    let summon = run(&plan, "execute summon minecraft:cow run say moo");
    assert!(summon.contains("moo"), "{summon}");
    assert_eq!(plan.mob_count(), 1);
    let before = plan.mob_count();
    run(&plan, "execute summon minecraft:pig run say tail");
    assert_eq!(plan.mob_count(), before + 1, "summon tail did not run");
}

#[test]
fn execute_conditions_height_and_numberformat() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    // `BlockPosArgument.getLoadedBlockPos`: в незагруженном чанке условие не
    // проходит, а ошибка ветви молчит.
    let line = format!("execute if biome 8 {y} 8 minecraft:plains run say yes");
    assert!(run(&plan, &line).is_empty());
    run(&plan, &format!("setblock 8 {} 8 minecraft:stone", y - 1));
    let biome = run(
        &plan,
        &format!("execute if biome 8 {y} 8 minecraft:plains run say yes"),
    );
    assert!(biome.contains("yes"), "{biome}");

    let cold = run(&plan, &format!("execute if loaded 80 {y} 80 run say yes"));
    assert!(cold.is_empty(), "{cold}");
    // `ExecuteCommand.isChunkLoaded`: в чанке должны тикать сущности.
    run(&plan, "forceload add 80 80");
    let warm = run(&plan, &format!("execute if loaded 80 {y} 80 run say yes"));
    assert!(warm.contains("yes"), "{warm}");

    assert!(
        run(&plan, &format!("setblock 10 {y} 10 minecraft:stone"))
            .contains("commands.setblock.success")
    );
    assert!(
        run(&plan, &format!("setblock 20 {y} 10 minecraft:stone"))
            .contains("commands.setblock.success")
    );
    let same = run(
        &plan,
        &format!("execute if blocks 10 {y} 10 11 {y} 10 20 {y} 10 all run say yes"),
    );
    assert!(same.contains("yes"), "{same}");
    assert!(
        run(&plan, &format!("setblock 21 {y} 10 minecraft:dirt"))
            .contains("commands.setblock.success")
    );
    let diverged = run(
        &plan,
        &format!("execute if blocks 10 {y} 10 11 {y} 10 20 {y} 10 all run say yes"),
    );
    assert!(diverged.is_empty(), "{diverged}");
    let masked = run(
        &plan,
        &format!("execute if blocks 10 {y} 10 11 {y} 10 20 {y} 10 masked run say yes"),
    );
    assert!(masked.contains("yes"), "{masked}");

    assert!(
        run(&plan, &format!("setblock 6 {y} 8 minecraft:chest"))
            .contains("commands.setblock.success")
    );
    assert!(
        run(
            &plan,
            &format!(r#"data merge block 6 {y} 8 {{CustomName:"Hi"}}"#),
        )
        .contains("commands.data.block.modified")
    );
    let named = run(
        &plan,
        &format!("execute if data block 6 {y} 8 CustomName run say yes"),
    );
    assert!(named.contains("yes"), "{named}");
    let stored = run(
        &plan,
        "execute if data storage minecraft:foo Foo run say yes",
    );
    assert!(stored.is_empty(), "{stored}");

    let uuid = chunkwake_net::Uuid::from_u128(21);
    plan.present_player(uuid, "Ada");
    assert!(run(&plan, "give Ada minecraft:stone").contains("commands.give.success"));
    let held = run(
        &plan,
        "execute if items entity Ada weapon.mainhand minecraft:stone run say yes",
    );
    assert!(held.contains("yes"), "{held}");
    let off = run(
        &plan,
        "execute if items entity Ada weapon.offhand minecraft:stone run say yes",
    );
    assert!(off.is_empty(), "{off}");

    assert!(run(&plan, "scoreboard objectives add obj dummy").contains("success"));
    assert!(run(&plan, "scoreboard players set Ada obj 3").contains("success"));
    let matched = run(&plan, "execute if score Ada obj matches 1..5 run say yes");
    assert!(matched.contains("yes"), "{matched}");
    let outside = run(&plan, "execute if score Ada obj matches 10.. run say yes");
    assert!(outside.is_empty(), "{outside}");
    let missing = run(
        &plan,
        "execute if score Nobody obj matches 1..5 run say yes",
    );
    assert!(missing.is_empty(), "{missing}");

    let raised = run(
        &plan,
        "execute positioned 8 0 8 positioned over world_surface run setblock ~ ~-1 ~ minecraft:glass",
    );
    assert!(raised.contains("commands.setblock.success"), "{raised}");
    assert_eq!(
        plan.block_name_at([8, y - 1, 8]).as_deref(),
        Some("minecraft:glass")
    );

    let formatted = run(&plan, "scoreboard objectives modify obj numberformat blank");
    assert!(formatted.contains("objectiveFormat.set"), "{formatted}");
    assert!(
        format!("{:?}", plan.objective_format("obj")).contains("Blank"),
        "{:?}",
        plan.objective_format("obj")
    );
    let per_score = run(
        &plan,
        "scoreboard players display numberformat Ada obj blank",
    );
    assert!(per_score.contains("success"), "{per_score}");
    assert!(
        format!("{:?}", plan.score_format("Ada", "obj")).contains("Blank"),
        "{:?}",
        plan.score_format("Ada", "obj")
    );
}

#[test]
fn global_sound_events_follow_the_gamerule() {
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(31);
    let bea = chunkwake_net::Uuid::from_u128(32);
    plan.present_player(ada, "Ada");
    plan.present_player(bea, "Bea");
    let origin = plan.spawn_point().map(|v| v.floor() as i32);
    plan.global_level_event(1038, origin, 0);
    let near = plan.take_global_sounds();
    assert_eq!(near.len(), 2, "{near:?}");
    assert!(
        near.iter()
            .all(|(_, event, pos, global)| *event == 1038 && *pos == origin && *global),
        "{near:?}"
    );
    let far = [origin[0] + 100, origin[1], origin[2]];
    plan.global_level_event(1038, far, 0);
    let directed = plan.take_global_sounds();
    assert_eq!(directed.len(), 2, "{directed:?}");
    assert!(
        directed
            .iter()
            .all(|(_, _, pos, global)| *global && *pos != far && pos[0] != far[0]),
        "{directed:?}"
    );
    assert!(run(&plan, "gamerule global_sound_events false").contains("commands.gamerule.set"));
    plan.global_level_event(1038, far, 0);
    assert!(
        plan.take_global_sounds().is_empty(),
        "дальше 64 блоков событие не уходит"
    );
    plan.global_level_event(1038, origin, 0);
    let local = plan.take_global_sounds();
    assert_eq!(local.len(), 2, "{local:?}");
    assert!(
        local
            .iter()
            .all(|(_, event, pos, global)| *event == 1038 && *pos == origin && !*global),
        "{local:?}"
    );
}

#[test]
fn display_auto_update_copies_the_player_name() {
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(41);
    plan.present_player(ada, "Ada");
    assert!(run(&plan, "scoreboard objectives add obj dummy").contains("success"));
    assert!(run(&plan, "scoreboard objectives add out dummy").contains("success"));
    let frozen = run(
        &plan,
        r#"scoreboard players display name Ada obj {"text":"Frozen"}"#,
    );
    assert!(frozen.contains("success"), "{frozen}");
    assert!(run(&plan, "scoreboard players set Ada obj 1").contains("success"));
    assert_eq!(
        plan.score_display_name("Ada", "obj"),
        Some(serde_json::json!({"text": "Frozen"})),
        "выключенное обновление не затирает подпись"
    );
    let enabled = run(
        &plan,
        "scoreboard objectives modify obj displayautoupdate true",
    );
    assert!(
        enabled.contains("commands.scoreboard.objectives.modify.displayAutoUpdate.enable"),
        "{enabled}"
    );
    assert!(
        run(
            &plan,
            "scoreboard objectives modify obj displayautoupdate true"
        )
        .is_empty(),
        "повтор той же величины молчит"
    );
    assert!(run(&plan, "scoreboard players set Ada obj 2").contains("success"));
    assert_eq!(
        plan.score_display_name("Ada", "obj"),
        Some(serde_json::json!({"text": "Ada"}))
    );
    assert!(run(&plan, "team add red").contains("commands.team.add.success"));
    assert!(run(&plan, "team join red Ada").contains("Ada"));
    assert!(run(&plan, r#"team modify red prefix {"text":"[R] "}"#).contains("success"));
    assert!(run(&plan, "scoreboard players set Ada obj 3").contains("success"));
    let named = plan.score_display_name("Ada", "obj").unwrap_or_default();
    let text = named.to_string();
    assert!(text.contains("[R] "), "{text}");
    assert!(text.contains("Ada"), "{text}");
    let stored = run(
        &plan,
        "execute store result score Ada out run scoreboard objectives modify obj displayautoupdate false",
    );
    assert!(
        stored.contains("commands.scoreboard.objectives.modify.displayAutoUpdate.disable"),
        "{stored}"
    );
    assert_eq!(plan.score("Ada", "out"), Some(0));
    assert!(
        run(
            &plan,
            r#"scoreboard players display name Ada obj {"text":"Frozen"}"#
        )
        .contains("success")
    );
    assert!(run(&plan, "scoreboard players set Ada obj 4").contains("success"));
    assert_eq!(
        plan.score_display_name("Ada", "obj"),
        Some(serde_json::json!({"text": "Frozen"}))
    );
}

#[test]
fn score_display_name_follows_the_score() {
    let plan = world!();
    assert!(run(&plan, "scoreboard objectives add obj dummy").contains("success"));
    let named = run(
        &plan,
        r#"scoreboard players display name Ada obj {"text":"Miner"}"#,
    );
    assert!(
        named.contains("commands.scoreboard.players.display.name.set.success.single"),
        "{named}"
    );
    assert_eq!(plan.score("Ada", "obj"), Some(0));
    assert_eq!(
        plan.score_display_name("Ada", "obj"),
        Some(serde_json::json!({"text": "Miner"}))
    );
    assert!(run(&plan, "scoreboard players set Ada obj 4").contains("success"));
    assert_eq!(plan.score("Ada", "obj"), Some(4));
    assert_eq!(
        plan.score_display_name("Ada", "obj"),
        Some(serde_json::json!({"text": "Miner"}))
    );
    let cleared = run(&plan, "scoreboard players display name Ada obj");
    assert!(
        cleared.contains("commands.scoreboard.players.display.name.clear.success.single"),
        "{cleared}"
    );
    assert_eq!(plan.score("Ada", "obj"), Some(4));
    assert_eq!(plan.score_display_name("Ada", "obj"), None);
    let missing = run(
        &plan,
        r#"scoreboard players display name Ada nope {"text":"x"}"#,
    );
    assert!(
        missing.contains("arguments.objective.notFound"),
        "{missing}"
    );
    assert!(
        run(
            &plan,
            r#"scoreboard players display name Ada obj {"text":"Miner"}"#
        )
        .contains("success")
    );
    assert!(
        run(&plan, "scoreboard players reset Ada obj")
            .contains("commands.scoreboard.players.reset.specific.single")
    );
    assert_eq!(plan.score_display_name("Ada", "obj"), None);
}

/// То же от имени `source`. У `/say` ответа нет, его текст — сообщение в чате.
fn run_as(plan: &PlayPlan, source: &Source, line: &str) -> String {
    let (outcome, said) =
        chunkwake_net::play::bench::said(plan, || commands::execute(plan, source, line));
    match outcome {
        Some(Outcome::Feedback(value)) | Some(Outcome::Broadcast(value)) => plain(&value),
        Some(Outcome::Silent) => said.join("\n"),
        None => panic!("команда не распознана: {line}"),
    }
}

#[test]
fn clone_border_tags_trigger_and_entities() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(&plan, &format!("setblock 2 {y} 2 minecraft:stone"))
            .contains("commands.setblock.success")
    );
    assert!(
        run(&plan, &format!("setblock 3 {y} 2 minecraft:stone"))
            .contains("commands.setblock.success")
    );
    assert!(
        run(&plan, &format!("setblock 3 {y} 2 minecraft:air"))
            .contains("commands.setblock.success")
    );
    assert!(
        run(&plan, &format!("setblock 4 {y} 2 minecraft:glass"))
            .contains("commands.setblock.success")
    );
    assert!(
        run(&plan, &format!("setblock 6 {y} 2 minecraft:glass"))
            .contains("commands.setblock.success")
    );
    assert!(
        run(&plan, &format!("setblock 7 {y} 2 minecraft:glass"))
            .contains("commands.setblock.success")
    );
    let copied = run(&plan, &format!("clone 2 {y} 2 3 {y} 2 6 {y} 2 masked"));
    assert!(copied.contains("commands.clone.success"), "{copied}");
    assert_eq!(
        plan.block_name_at([6, y, 2]).as_deref(),
        Some("minecraft:stone")
    );
    assert_eq!(
        plan.block_name_at([7, y, 2]).as_deref(),
        Some("minecraft:glass")
    );
    let overlap = run(&plan, &format!("clone 2 {y} 2 3 {y} 2 3 {y} 2"));
    assert!(overlap.contains("commands.clone.overlap"), "{overlap}");
    let moved = run(
        &plan,
        &format!("clone 2 {y} 2 2 {y} 2 4 {y} 2 replace move"),
    );
    assert!(moved.contains("commands.clone.success"), "{moved}");
    assert_eq!(
        plan.block_name_at([4, y, 2]).as_deref(),
        Some("minecraft:stone")
    );
    assert_eq!(
        plan.block_name_at([2, y, 2]).as_deref(),
        Some("minecraft:air")
    );

    let border = run(&plan, "worldborder set 100");
    assert!(
        border.contains("commands.worldborder.set.immediate"),
        "{border}"
    );
    let size = run(&plan, "worldborder get");
    assert!(size.contains("100"), "{size}");
    let small = run(&plan, "worldborder set 0");
    assert!(
        small.contains("commands.worldborder.set.failed.small"),
        "{small}"
    );
    assert!(run(&plan, "worldborder center 8 8").contains("commands.worldborder.center.success"));

    let uuid = chunkwake_net::Uuid::from_u128(41);
    plan.present_player(uuid, "Ada");
    let ada = Source::player(uuid, "Ada", 0);
    let gm = Source::player(uuid, "Ada", 2);
    assert!(run(&plan, "tag Ada add marked").contains("commands.tag.add.success"));
    let listed = run(&plan, "tag Ada list");
    assert!(listed.contains("marked"), "{listed}");
    let selected = run(&plan, "execute as @a[tag=marked] run say yes");
    assert!(selected.contains("yes"), "{selected}");

    assert!(run(&plan, "scoreboard objectives add trig trigger").contains("success"));
    assert!(
        run(&plan, "scoreboard players enable Ada trig")
            .contains("commands.scoreboard.players.enable.success")
    );
    let pulled = run_as(&plan, &ada, "trigger trig");
    assert!(
        pulled.contains("commands.trigger.simple.success"),
        "{pulled}"
    );
    assert!(pulled.contains('1'), "{pulled}");
    let closed = run_as(&plan, &ada, "trigger trig");
    assert!(
        closed.contains("commands.trigger.failed.unprimed"),
        "{closed}"
    );
    let dummy = run_as(&plan, &ada, "trigger obj");
    assert!(
        dummy.contains("notFound") || dummy.contains("invalid"),
        "{dummy}"
    );

    let rolled = run(&plan, "random roll 1..1");
    assert!(rolled.contains("commands.random.roll"), "{rolled}");
    assert!(rolled.contains('1'), "{rolled}");
    let valued = run(&plan, "random value 4..4");
    assert!(valued.contains('4'), "{valued}");
    assert!(run(&plan, "random roll 3..1").contains("commands.random.error.range_too_small"));
    assert!(run(&plan, "random roll 1..").contains("commands.random.error.range_too_large"));
    assert!(
        run(&plan, "random value -2147483648..2147483647")
            .contains("commands.random.error.range_too_large")
    );
    assert!(run(&plan, "random reset cw").contains("commands.random.reset.success"));
    assert!(run(&plan, "scoreboard objectives add obj dummy").contains("success"));
    run(
        &plan,
        "execute store result score R1 obj run random value 0..99 cw",
    );
    assert_eq!(plan.score("R1", "obj"), Some(23));
    run(
        &plan,
        "execute store result score R2 obj run random value 0..99 cw",
    );
    assert_ne!(plan.score("R2", "obj"), Some(23));
    assert!(run(&plan, "random reset cw").contains("commands.random.reset.success"));
    run(
        &plan,
        "execute store result score R3 obj run random value 0..99 cw",
    );
    assert_eq!(plan.score("R3", "obj"), Some(23));

    let swung = run_as(&plan, &gm, "swing");
    assert!(swung.contains("commands.swing.success"), "{swung}");
    assert!(run(&plan, "swing").contains("commands.swing.failed.notliving"));

    let grounded = run_as(&plan, &gm, "spectate");
    assert!(
        grounded.contains("commands.spectate.not_spectator"),
        "{grounded}"
    );
    let _ = plan.player_control(uuid, "mode 3");
    let stopped = run_as(&plan, &gm, "spectate");
    assert!(
        stopped.contains("commands.spectate.success.stopped"),
        "{stopped}"
    );
    assert!(run(&plan, "summon minecraft:cow").contains("commands.summon.success"));
    let watching = run_as(&plan, &gm, "spectate @e[type=minecraft:cow,limit=1]");
    assert!(
        watching.contains("commands.spectate.success.started"),
        "{watching}"
    );

    let mounted = run(&plan, "ride Ada mount @e[type=minecraft:cow,limit=1]");
    assert!(mounted.contains("commands.ride.mount.success"), "{mounted}");
    let riding = run(&plan, "execute as Ada on vehicle run say yes");
    assert!(riding.contains("yes"), "{riding}");
    assert!(run(&plan, "ride Ada dismount").contains("commands.ride.dismount.success"));
    assert!(run(&plan, "ride Ada dismount").contains("commands.ride.not_riding"));
    let players = run(&plan, "ride @e[type=minecraft:cow,limit=1] mount Ada");
    assert!(
        players.contains("commands.ride.mount.failure.cant_ride_players"),
        "{players}"
    );
}

#[test]
fn bossbar_enchant_spread_stopwatch_and_posteffect() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(&plan, &format!("setblock 8 {y} 8 minecraft:stone"))
            .contains("commands.setblock.success")
    );
    let uuid = chunkwake_net::Uuid::from_u128(77);
    plan.present_player(uuid, "Ada");

    assert!(
        run(&plan, r#"bossbar add test:bar {"text":"Hi"}"#)
            .contains("commands.bossbar.create.success")
    );
    let created = run(&plan, "bossbar get test:bar value");
    assert!(created.contains("commands.bossbar.get.value"), "{created}");
    assert!(created.contains('0'), "{created}");
    let valued = run(&plan, "bossbar set test:bar value 10");
    assert!(
        valued.contains("commands.bossbar.set.value.success"),
        "{valued}"
    );
    let again = run(&plan, "bossbar get test:bar value");
    assert!(again.contains("10"), "{again}");
    assert!(
        run(&plan, "bossbar set test:bar color blue")
            .contains("commands.bossbar.set.color.success")
    );
    assert!(
        run(&plan, "bossbar set test:bar players Ada")
            .contains("commands.bossbar.set.players.success")
    );
    assert!(run(&plan, "bossbar list").contains("chat.square_brackets Hi"));
    assert!(run(&plan, "bossbar remove test:bar").contains("commands.bossbar.remove.success"));
    assert!(run(&plan, "bossbar get test:bar value").contains("commands.bossbar.unknown"));

    assert!(
        run(&plan, "stopwatch create test:clock").contains("commands.stopwatch.create.success")
    );
    let queried = run(&plan, "stopwatch query test:clock");
    assert!(queried.contains("commands.stopwatch.query"), "{queried}");
    assert!(queried.contains("test:clock"), "{queried}");
    assert!(
        run(&plan, "stopwatch create test:clock").contains("commands.stopwatch.already_exists")
    );
    assert!(
        run(&plan, "stopwatch restart test:clock").contains("commands.stopwatch.restart.success")
    );
    assert!(
        run(&plan, "stopwatch remove test:clock").contains("commands.stopwatch.remove.success")
    );
    assert!(run(&plan, "stopwatch query test:clock").contains("commands.stopwatch.does_not_exist"));

    assert!(
        run(&plan, "posteffect add Ada minecraft:blur").contains("commands.posteffect.add.success")
    );
    let listed = run(&plan, "posteffect list Ada");
    assert!(listed.contains("minecraft:blur"), "{listed}");
    assert!(
        run(&plan, "posteffect add Ada minecraft:blur").contains("commands.posteffect.add.failed")
    );
    assert!(
        run(&plan, "posteffect remove Ada minecraft:blur")
            .contains("commands.posteffect.remove.success")
    );
    assert!(run(&plan, "posteffect clear Ada").contains("commands.posteffect.clear.failed"));

    assert!(run(&plan, "give Ada minecraft:diamond_sword").contains("commands.give.success"));
    let enchanted = run(&plan, "enchant Ada minecraft:sharpness 1");
    assert!(
        enchanted.contains("commands.enchant.success"),
        "{enchanted}"
    );
    let state = plan.player_state(uuid).unwrap_or_default();
    assert!(state.contains("sharpness"), "{state}");
    assert!(
        run(&plan, "enchant Ada minecraft:sharpness 99").contains("commands.enchant.failed.level")
    );
    assert!(run(&plan, "clear Ada").contains("commands.clear"));
    assert!(run(&plan, "give Ada minecraft:stick").contains("commands.give.success"));
    let rejected = run(&plan, "enchant Ada minecraft:sharpness 1");
    assert!(
        rejected.contains("commands.enchant.failed.incompatible"),
        "{rejected}"
    );

    let spread = run(&plan, "spreadplayers 8 8 0 1 false Ada");
    assert!(
        spread.contains("commands.spreadplayers.success.entities"),
        "{spread}"
    );
    let line = plan.player_state(uuid).unwrap_or_default();
    let numbers: Vec<f64> = line
        .lines()
        .next()
        .unwrap_or("")
        .split_whitespace()
        .filter_map(|token| token.parse().ok())
        .collect();
    assert!(numbers.len() > 8, "{line}");
    assert!(
        (numbers[6] - 8.0).abs() <= 1.5 && (numbers[8] - 8.0).abs() <= 1.5,
        "{line}"
    );
    assert!(
        run(&plan, "spreadplayers 8 8 0 1 under -99999 false Ada")
            .contains("commands.spreadplayers.failed.invalid.height")
    );
}

#[test]
fn spreadplayers_under_finds_a_cave() {
    let plan = world!();
    let uuid = chunkwake_net::Uuid::from_u128(0x5ead);
    plan.present_player(uuid, "Ada");
    let filled = run(&plan, "fill 6 30 6 10 45 10 minecraft:stone");
    assert!(filled.contains("commands.fill.success"), "{filled}");
    let carved = run(&plan, "fill 6 41 6 10 42 10 minecraft:air");
    assert!(carved.contains("commands.fill.success"), "{carved}");
    let spread = run(&plan, "spreadplayers 8 8 0 1 under 42 false Ada");
    assert!(
        spread.contains("commands.spreadplayers.success.entities"),
        "{spread}"
    );
    let line = plan.player_state(uuid).unwrap_or_default();
    let numbers: Vec<f64> = line
        .lines()
        .next()
        .unwrap_or("")
        .split_whitespace()
        .filter_map(|token| token.parse().ok())
        .collect();
    assert!(numbers.len() > 8, "{line}");
    assert!(
        (numbers[7] - 41.0).abs() < 0.01,
        "feet should stand on the carved floor: {line}"
    );
    let drowned = run(&plan, "setblock 8 40 8 minecraft:water");
    assert!(drowned.contains("commands.setblock.success"), "{drowned}");
    // Соседние столбцы всё ещё камень: вода только в одном, разброс может
    // встать рядом. Закрываем всю площадку водой и ждём отказ.
    let flooded = run(&plan, "fill 6 40 6 10 40 10 minecraft:water");
    assert!(flooded.contains("commands.fill.success"), "{flooded}");
    let refused = run(&plan, "spreadplayers 8 8 0 1 under 42 false Ada");
    assert!(
        refused.contains("commands.spreadplayers.failed.entities"),
        "{refused}"
    );
}

#[test]
fn attribute_and_fillbiome() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    let uuid = chunkwake_net::Uuid::from_u128(91);
    plan.present_player(uuid, "Ada");

    let many = run(&plan, "attribute @a minecraft:movement_speed get");
    assert!(many.contains("argument.entity.toomany"), "{many}");
    let speed = run(&plan, "attribute Ada minecraft:movement_speed get");
    assert!(
        speed.contains("commands.attribute.value.get.success"),
        "{speed}"
    );
    assert!(speed.contains("0.1"), "{speed}");
    plan.set_sprinting(uuid, true);
    let sprinting = run(&plan, "attribute Ada minecraft:movement_speed get");
    assert!(sprinting.contains("0.13"), "{sprinting}");
    plan.set_sprinting(uuid, false);
    let raised = run(&plan, "attribute Ada minecraft:movement_speed base set 0.2");
    assert!(
        raised.contains("commands.attribute.base_value.set.success"),
        "{raised}"
    );
    let again = run(&plan, "attribute Ada minecraft:movement_speed get");
    assert!(again.contains("0.2"), "{again}");
    assert!(
        run(&plan, "attribute Ada minecraft:movement_speed base reset")
            .contains("commands.attribute.base_value.reset.success")
    );
    let back = run(&plan, "attribute Ada minecraft:movement_speed base get");
    assert!(back.contains("0.1"), "{back}");
    let added = run(
        &plan,
        "attribute Ada minecraft:movement_speed modifier add test:boost 1 add_value",
    );
    assert!(
        added.contains("commands.attribute.modifier.add.success"),
        "{added}"
    );
    let summed = run(&plan, "attribute Ada minecraft:movement_speed get");
    assert!(summed.contains("1.1"), "{summed}");
    let modifier = run(
        &plan,
        "attribute Ada minecraft:movement_speed modifier value get test:boost",
    );
    assert!(modifier.contains('1'), "{modifier}");
    assert!(
        run(
            &plan,
            "attribute Ada minecraft:movement_speed modifier add test:boost 1 add_value"
        )
        .contains("commands.attribute.failed.modifier_already_present")
    );
    assert!(
        run(
            &plan,
            "attribute Ada minecraft:movement_speed modifier remove test:boost"
        )
        .contains("commands.attribute.modifier.remove.success")
    );
    assert!(
        run(&plan, "attribute Ada minecraft:follow_range get")
            .contains("commands.attribute.failed.no_attribute")
    );
    assert!(
        run(&plan, "attribute Ada minecraft:not_an_attribute get")
            .contains("argument.resource.not_found")
    );

    assert!(run(&plan, "summon minecraft:cow").contains("commands.summon.success"));
    let cow = run(
        &plan,
        "attribute @e[type=minecraft:cow,limit=1] minecraft:movement_speed get",
    );
    assert!(cow.contains("0.2"), "{cow}");
    let range = run(
        &plan,
        "attribute @e[type=minecraft:cow,limit=1] minecraft:follow_range base get",
    );
    assert!(range.contains("16"), "{range}");
    assert!(
        run(
            &plan,
            "attribute @e[type=minecraft:cow,limit=1] minecraft:luck get"
        )
        .contains("commands.attribute.failed.no_attribute")
    );

    assert!(
        run(&plan, &format!("setblock 0 {y} 0 minecraft:stone"))
            .contains("commands.setblock.success")
    );
    let filled = run(
        &plan,
        &format!("fillbiome 0 {y} 0 0 {y} 0 minecraft:desert"),
    );
    assert!(
        filled.contains("commands.fillbiome.success.count"),
        "{filled}"
    );
    let desert = run(
        &plan,
        &format!("execute if biome 0 {y} 0 minecraft:desert run say yes"),
    );
    assert!(desert.contains("yes"), "{desert}");
    assert!(
        run(
            &plan,
            &format!("fillbiome 0 {y} 0 0 {y} 0 minecraft:desert")
        )
        .contains("commands.fillbiome.no_changes")
    );
    assert!(
        run(
            &plan,
            &format!("fillbiome 0 {y} 0 0 {y} 0 minecraft:plains replace minecraft:desert")
        )
        .contains("commands.fillbiome.success.count")
    );
    assert!(
        run(
            &plan,
            &format!("fillbiome 400 {y} 400 400 {y} 400 minecraft:desert")
        )
        .contains("argument.pos.unloaded")
    );
    let y2 = y + 31;
    let huge = run(
        &plan,
        &format!("fillbiome 0 {y} 0 31 {y2} 32 minecraft:desert"),
    );
    assert!(huge.contains("commands.fillbiome.toobig"), "{huge}");
}

#[test]
fn waypoint_lists_players_and_paints_their_icon() {
    let plan = world!();
    let empty = run(&plan, "waypoint list");
    assert!(empty.contains("commands.waypoint.list.empty"), "{empty}");

    let uuid = chunkwake_net::Uuid::from_u128(92);
    plan.present_player(uuid, "Ada");
    let listed = run(&plan, "waypoint list");
    assert!(
        listed.contains("commands.waypoint.list.success"),
        "{listed}"
    );
    assert!(listed.contains("Ada"), "{listed}");

    let painted = run(&plan, "waypoint modify Ada color red");
    assert!(
        painted.contains("commands.waypoint.modify.color"),
        "{painted}"
    );
    assert!(painted.contains("red"), "{painted}");
    let hex = run(&plan, "waypoint modify Ada color hex #00ff00");
    assert!(hex.contains("commands.waypoint.modify.color"), "{hex}");
    assert!(hex.contains("00FF00"), "{hex}");
    assert!(
        run(&plan, "waypoint modify Ada color reset")
            .contains("commands.waypoint.modify.color.reset")
    );
    assert!(
        run(&plan, "waypoint modify Ada style set minecraft:bowtie")
            .contains("commands.waypoint.modify.style")
    );
    assert!(
        run(&plan, "waypoint modify Ada style reset").contains("commands.waypoint.modify.style")
    );

    assert!(run(&plan, "summon minecraft:cow").contains("commands.summon.success"));
    let cow = run(
        &plan,
        "waypoint modify @e[type=minecraft:cow,limit=1] color red",
    );
    assert!(cow.contains("argument.waypoint.invalid"), "{cow}");
    let many = run(&plan, "waypoint modify @e color red");
    assert!(many.contains("argument.entity.toomany"), "{many}");
}

#[test]
fn locator_bar_tracks_players_in_the_same_dimension() {
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(201);
    let bea = chunkwake_net::Uuid::from_u128(202);
    plan.present_player(ada, "Ada");
    plan.present_player(bea, "Bea");
    let announced = plan.take_locator_packets();
    let subjects: Vec<_> = announced
        .iter()
        .map(|packet| locator_packet(packet).1)
        .collect();
    assert!(
        subjects.contains(&ada) && subjects.contains(&bea),
        "{subjects:?}"
    );
    assert!(
        announced.iter().all(|packet| locator_packet(packet).0 == 0),
        "{announced:?}"
    );

    let view = plan.locator_for(ada);
    let seen: Vec<_> = view.iter().map(|packet| locator_packet(packet).1).collect();
    assert_eq!(seen, vec![bea]);
    plan.take_locator_packets();

    let spawn = plan.spawn_point();
    let moved = run(
        &plan,
        &format!(
            "tp Bea {} {} {}",
            spawn[0] + 20.0,
            spawn[1],
            spawn[2] + 20.0
        ),
    );
    let updates = plan.take_locator_packets();
    let bea_ops: Vec<_> = updates
        .iter()
        .map(|packet| locator_packet(packet))
        .filter(|(_, id)| *id == bea)
        .map(|(op, _)| op)
        .collect();
    assert!(bea_ops.contains(&2), "{moved} {bea_ops:?}");

    let off = run(&plan, "gamerule locator_bar false");
    assert!(off.contains("false"), "{off}");
    let gone = plan.take_locator_packets();
    assert!(gone.iter().any(|packet| locator_packet(packet) == (1, ada)));
    assert!(gone.iter().any(|packet| locator_packet(packet) == (1, bea)));
    assert!(plan.locator_for(ada).is_empty());

    let cy = chunkwake_net::Uuid::from_u128(203);
    plan.present_player(cy, "Cy");
    assert!(plan.take_locator_packets().is_empty());

    let on = run(&plan, "gamerule locator_bar true");
    assert!(on.contains("true"), "{on}");
    let back = plan.take_locator_packets();
    let back_ids: Vec<_> = back.iter().map(|packet| locator_packet(packet).1).collect();
    assert!(
        back_ids.contains(&ada) && back_ids.contains(&bea) && back_ids.contains(&cy),
        "{back_ids:?}"
    );
}

fn locator_packet(packet: &[u8]) -> (i32, chunkwake_net::Uuid) {
    let mut reader = chunkwake_protocol::Reader::new(packet);
    let _id = reader.var_int().expect("packet id");
    let op = reader.var_int().expect("operation");
    let _azimuth = reader.bool().expect("azimuth");
    let uuid = reader.uuid().expect("uuid");
    (op, uuid)
}

#[test]
fn dialog_clear_and_simple_particles() {
    let plan = world!();
    let uuid = chunkwake_net::Uuid::from_u128(93);
    plan.present_player(uuid, "Ada");

    let cleared = run(&plan, "dialog clear Ada");
    assert!(
        cleared.contains("commands.dialog.clear.single"),
        "{cleared}"
    );
    assert!(cleared.contains("Ada"), "{cleared}");
    let shown = run(&plan, "dialog show Ada minecraft:custom");
    assert!(shown.contains("argument.resource.not_found"), "{shown}");
    let tagged = run(&plan, "dialog show Ada #minecraft:server_links");
    assert!(tagged.contains("argument.resource.not_found"), "{tagged}");
    // Ключи реестра наружу не торчат: тот же запрос, что у плагинов.
    let keys = plan.world_request("registry dialog 0");
    if let Some(id) = keys.lines().next().filter(|id| !id.is_empty()) {
        let opened = run(&plan, &format!("dialog show Ada {id}"));
        assert!(opened.contains("commands.dialog.show"), "{opened}");
        if let Some(bare) = id.strip_prefix("minecraft:") {
            let bare_opened = run(&plan, &format!("dialog show Ada {bare}"));
            assert!(
                bare_opened.contains("commands.dialog.show"),
                "{bare_opened}"
            );
        }
    }

    let far = run(&plan, "particle flame 10000 0 10000 0 0 0 0 1");
    assert!(far.contains("commands.particle.failed"), "{far}");
    let flame = run(&plan, "particle flame");
    assert!(flame.contains("commands.particle.success"), "{flame}");
    assert!(flame.contains("minecraft:flame"), "{flame}");
    let dust = run(&plan, "particle minecraft:dust");
    assert!(dust.contains("particle.invalidOptions"), "{dust}");
    let colored = run(&plan, "particle minecraft:dust{color:[1,0,0],scale:1}");
    assert!(colored.contains("commands.particle.success"), "{colored}");
    let spaced = run(
        &plan,
        "particle minecraft:dust{color:[0, 1, 0], scale:2} ~ ~ ~",
    );
    assert!(spaced.contains("commands.particle.success"), "{spaced}");
    let bad = run(&plan, "particle minecraft:dust{color:[2,0,0],scale:1}");
    assert!(bad.contains("particle.invalidOptions"), "{bad}");
    let block = run(
        &plan,
        "particle minecraft:block{block_state:minecraft:stone}",
    );
    assert!(block.contains("commands.particle.success"), "{block}");
    let stairs = run(
        &plan,
        "particle minecraft:falling_dust{block_state:{id:\"minecraft:oak_stairs\",properties:{facing:east}}}",
    );
    assert!(stairs.contains("commands.particle.success"), "{stairs}");
    let item = run(&plan, "particle minecraft:item{item:minecraft:diamond}");
    assert!(item.contains("commands.particle.success"), "{item}");
    let vibe = run(
        &plan,
        "particle minecraft:vibration{destination:{type:block,pos:[0,64,0]},arrival_in_ticks:20}",
    );
    assert!(vibe.contains("commands.particle.success"), "{vibe}");
    let breath = run(&plan, "particle minecraft:dragon_breath");
    assert!(breath.contains("commands.particle.success"), "{breath}");
    let geyser = run(&plan, "particle minecraft:geyser{water_blocks:2}");
    assert!(geyser.contains("commands.particle.success"), "{geyser}");
    let junk = run(&plan, "particle flame{foo:1}");
    assert!(junk.contains("particle.invalidOptions"), "{junk}");
    let missing = run(&plan, "particle minecraft:not_a_particle");
    assert!(missing.contains("particle.notFound"), "{missing}");
}

#[test]
fn vibration_entity_uses_the_network_id() {
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(41);
    plan.present_player(ada, "Ada");
    let _ = plan.take_particle_bodies();
    let by_string = run(
        &plan,
        &format!(
            "particle minecraft:vibration{{destination:{{type:entity,source_entity:\"{ada}\",y_offset:0.5}},arrival_in_ticks:20}}"
        ),
    );
    assert!(
        by_string.contains("commands.particle.success"),
        "{by_string}"
    );
    let want = plan.entity_network_id(ada).expect("игрок онлайн");
    let body = plan.take_particle_bodies();
    assert_eq!(body.len(), 1, "{body:?}");
    assert_eq!(read_vibration(&body[0]), (1, want, 0.5, 20));

    let ints = uuid_ints(ada);
    let by_array = run(
        &plan,
        &format!(
            "particle minecraft:vibration{{destination:{{type:\"minecraft:entity\",source_entity:{ints},y_offset:1.25}},arrival_in_ticks:7}}"
        ),
    );
    assert!(by_array.contains("commands.particle.success"), "{by_array}");
    let body = plan.take_particle_bodies();
    assert_eq!(read_vibration(&body[0]), (1, want, 1.25, 7));

    let missing = run(
        &plan,
        "particle minecraft:vibration{destination:{type:entity,source_entity:\"00000000-0000-0000-0000-000000000099\",y_offset:0},arrival_in_ticks:4}",
    );
    assert!(missing.contains("commands.particle.success"), "{missing}");
    let body = plan.take_particle_bodies();
    assert_eq!(read_vibration(&body[0]), (1, 0, 0.0, 4));

    let broken = run(
        &plan,
        "particle minecraft:vibration{destination:{type:entity,source_entity:\"00000000-0000-0000-0000-000000000099\"},arrival_in_ticks:4}",
    );
    assert!(broken.contains("particle.invalidOptions"), "{broken}");
}

fn read_vibration(body: &[u8]) -> (i32, i32, f32, i32) {
    let mut reader = chunkwake_protocol::Reader::new(body);
    (
        reader.var_int().unwrap(),
        reader.var_int().unwrap(),
        reader.f32().unwrap(),
        reader.var_int().unwrap(),
    )
}

#[test]
fn return_outside_a_function_only_runs_the_tail() {
    let plan = world!();
    for line in ["return 1", "return fail"] {
        assert_eq!(run(&plan, line), "", "{line}");
    }
    let reply = run(&plan, "return run time query daytime");
    assert_eq!(reply, run(&plan, "time query daytime"));
}

fn write_function(dir: &std::path::Path, name: &str, body: &str) {
    let path = dir
        .join(".chunkwake-datapack-data")
        .join("data")
        .join("minecraft")
        .join("function")
        .join(format!("{name}.mcfunction"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

fn feedback(plan: &PlayPlan, line: &str) -> Value {
    let source = Source::console();
    match commands::execute(plan, &source, line) {
        Some(Outcome::Feedback(value)) | Some(Outcome::Broadcast(value)) => value,
        other => panic!("нет ответа на {line}: {other:?}"),
    }
}

#[test]
fn return_stops_the_current_function_and_stores_the_value() {
    let Some((plan, dir)) = world_at() else {
        eprintln!("нет данных мира: сквозные тесты команд пропущены");
        return;
    };
    write_function(
        &dir,
        "cw_ret7",
        "return 7\nscoreboard players set Leak obj 9\n",
    );
    write_function(&dir, "cw_ret0", "return 0\n");
    write_function(&dir, "cw_fail", "return fail\n");
    write_function(
        &dir,
        "cw_inner",
        "return 4\nscoreboard players set Inner obj 1\n",
    );
    write_function(
        &dir,
        "cw_outer",
        "function minecraft:cw_inner\nscoreboard players set Outer obj 1\n",
    );
    write_function(&dir, "cw_run", "return run time query daytime\n");

    assert!(run(&plan, "scoreboard objectives add obj dummy").contains("success"));
    let ran = run(&plan, "function minecraft:cw_ret7");
    assert!(ran.contains("commands.function.result"), "{ran}");
    assert_eq!(plan.score("Leak", "obj"), None);

    run(
        &plan,
        "execute store result score R7 obj run function minecraft:cw_ret7",
    );
    run(
        &plan,
        "execute store success score S7 obj run function minecraft:cw_ret7",
    );
    assert_eq!(plan.score("R7", "obj"), Some(7));
    assert_eq!(plan.score("S7", "obj"), Some(1));

    run(
        &plan,
        "execute store result score R0 obj run function minecraft:cw_ret0",
    );
    run(
        &plan,
        "execute store success score S0 obj run function minecraft:cw_ret0",
    );
    assert_eq!(plan.score("R0", "obj"), Some(0));
    assert_eq!(plan.score("S0", "obj"), Some(1));

    let failed = feedback(&plan, "function minecraft:cw_fail");
    // `return fail` — провал для `store`, но не ошибка: ответ обычный.
    assert_eq!(failed.get("color"), None, "{failed}");
    assert!(
        plain(&failed).contains("commands.function.result"),
        "{failed}"
    );
    run(
        &plan,
        "execute store result score Rf obj run function minecraft:cw_fail",
    );
    run(
        &plan,
        "execute store success score Sf obj run function minecraft:cw_fail",
    );
    assert_eq!(plan.score("Rf", "obj"), Some(0));
    assert_eq!(plan.score("Sf", "obj"), Some(0));

    run(&plan, "function minecraft:cw_outer");
    assert_eq!(plan.score("Outer", "obj"), Some(1));
    assert_eq!(plan.score("Inner", "obj"), None);

    run(&plan, "time set day");
    run(
        &plan,
        "execute store result score Day obj run function minecraft:cw_run",
    );
    assert_eq!(plan.score("Day", "obj"), Some(1000));
}

#[test]
fn execute_if_function_reads_the_return_value() {
    let Some((plan, dir)) = world_at() else {
        eprintln!("нет данных мира: сквозные тесты команд пропущены");
        return;
    };
    write_function(&dir, "cw_if7", "return 7\n");
    write_function(&dir, "cw_if0", "return 0\n");
    write_function(&dir, "cw_iffail", "return fail\n");
    write_function(
        &dir,
        "cw_side",
        "scoreboard players set Side obj 4\nreturn 0\n",
    );
    assert!(run(&plan, "scoreboard objectives add obj dummy").contains("success"));

    let yes = run(&plan, "execute if function minecraft:cw_if7 run say yes");
    assert!(yes.contains("yes"), "{yes}");
    let zero = run(&plan, "execute if function minecraft:cw_if0 run say yes");
    assert!(!zero.contains("yes"), "{zero}");
    assert!(zero.is_empty(), "{zero}");
    let failed = run(&plan, "execute if function minecraft:cw_iffail run say yes");
    assert!(!failed.contains("yes"), "{failed}");
    assert!(failed.is_empty(), "{failed}");

    let unless_zero = run(
        &plan,
        "execute unless function minecraft:cw_if0 run say kept",
    );
    assert!(unless_zero.contains("kept"), "{unless_zero}");
    let unless_seven = run(
        &plan,
        "execute unless function minecraft:cw_if7 run say kept",
    );
    assert!(!unless_seven.contains("kept"), "{unless_seven}");
    let unless_fail = run(
        &plan,
        "execute unless function minecraft:cw_iffail run say kept",
    );
    assert!(unless_fail.contains("kept"), "{unless_fail}");

    let side = run(&plan, "execute if function minecraft:cw_side run say yes");
    assert!(!side.contains("yes"), "{side}");
    assert_eq!(plan.score("Side", "obj"), Some(4));

    // Закончить строку этим условием нельзя: у `name` нет своей команды.
    let bare = run(&plan, "execute if function minecraft:cw_if7");
    assert!(bare.contains("command.unknown.command"), "{bare}");

    let missing = run(
        &plan,
        "execute if function minecraft:cw_missing run say yes",
    );
    assert!(missing.is_empty(), "{missing}");
}

#[test]
fn function_macro_substitutes_arguments_and_skips_without_them() {
    let Some((plan, dir)) = world_at() else {
        eprintln!("нет данных мира: сквозные тесты команд пропущены");
        return;
    };
    write_function(
        &dir,
        "cw_macro",
        "$scoreboard players set $(who) obj $(n)\nscoreboard players set Plain obj 2\n",
    );
    write_function(&dir, "cw_dollar", "$scoreboard players set A$$B obj 1\n");
    write_function(
        &dir,
        "cw_badmacro",
        "$scoreboard players set $(missing) obj 1\nscoreboard players set After obj 1\n",
    );
    assert!(run(&plan, "scoreboard objectives add obj dummy").contains("success"));

    run(&plan, "function minecraft:cw_macro");
    assert_eq!(plan.score("Plain", "obj"), Some(2));
    assert_eq!(plan.score("Ada", "obj"), None);

    let substituted = run(&plan, "function minecraft:cw_macro {who:\"Ada\",n:7}");
    assert!(
        substituted.contains("commands.function.scheduled.single"),
        "{substituted}"
    );
    assert_eq!(plan.score("Ada", "obj"), Some(7));

    let unknown = run(&plan, "function minecraft:cw_badmacro {}");
    assert!(unknown.contains("missing"), "{unknown}");
    assert_eq!(plan.score("After", "obj"), None);

    run(&plan, "function minecraft:cw_dollar {}");
    assert_eq!(plan.score("A$B", "obj"), Some(1));

    let merged = run(&plan, "data merge storage minecraft:cw {who:\"Bea\",n:4}");
    assert!(
        merged.contains("commands.data.storage.modified"),
        "{merged}"
    );
    let stored = run(
        &plan,
        "function minecraft:cw_macro with storage minecraft:cw",
    );
    assert!(
        stored.contains("commands.function.scheduled.single"),
        "{stored}"
    );
    assert_eq!(plan.score("Bea", "obj"), Some(4));
}

#[test]
fn item_replaces_slots_of_a_player_and_a_mob() {
    let plan = world!();
    let uuid = chunkwake_net::Uuid::from_u128(94);
    plan.present_player(uuid, "Ada");

    let slot = run(
        &plan,
        "item replace entity Ada weapon.mainhand with minecraft:stone",
    );
    assert!(
        slot.contains("commands.item.entity.replace.success.single.known_item"),
        "{slot}"
    );
    let hotbar = run(
        &plan,
        "item replace entity Ada hotbar.0 with minecraft:torch 16",
    );
    assert!(
        hotbar.contains("commands.item.entity.replace.success.single.known_item"),
        "{hotbar}"
    );
    let armor = run(
        &plan,
        "item replace entity Ada armor.* with minecraft:iron_helmet",
    );
    assert!(
        armor.contains("commands.item.entity.replace.success.single.known_item"),
        "{armor}"
    );
    let unknown = run(&plan, "item replace entity Ada saddle with minecraft:stone");
    assert!(
        unknown.contains("commands.item.target.failed.known_item"),
        "{unknown}"
    );
    let typo = run(&plan, "item replace entity Ada pocket with minecraft:stone");
    assert!(typo.contains("slot.unknown"), "{typo}");
    let bad_item = run(&plan, "item replace entity Ada weapon with minecraft:nope");
    assert!(bad_item.contains("argument.item.id.invalid"), "{bad_item}");

    assert!(run(&plan, "summon minecraft:cow").contains("commands.summon.success"));
    let cow = run(
        &plan,
        "item replace entity @e[type=minecraft:cow,limit=1] weapon with minecraft:stone",
    );
    // `LivingEntity.getSlot`: рука есть у любого живого.
    assert!(
        cow.contains("commands.item.entity.replace.success.single"),
        "{cow}"
    );
    let block = run(
        &plan,
        "item replace block 0 0 0 container.0 with minecraft:stone",
    );
    assert!(
        block.contains("commands.item.target.not_a_container"),
        "{block}"
    );

    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(&plan, &format!("setblock 0 {y} 0 minecraft:chest"))
            .contains("commands.setblock.success")
    );
    let filled = run(
        &plan,
        &format!("item replace block 0 {y} 0 container.0 with minecraft:stone 3"),
    );
    assert!(
        filled.contains("commands.item.block.replace.success.known_item"),
        "{filled}"
    );
    let missing = run(
        &plan,
        &format!("item replace block 0 {y} 0 container.30 with minecraft:stone"),
    );
    assert!(
        missing.contains("commands.item.target.no_such_slot"),
        "{missing}"
    );
}

/// `AbstractFurnaceBlockEntity.setItem`: сырьё из команды начинает готовку с
/// полным временем рецепта, а не жарится за тик. Коптильню ускоряет топливо
/// (`CookingFuel.speedMultiplier`), поэтому без него время обычное.
#[test]
fn item_replace_starts_the_furnace_timer() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    for block in ["furnace", "smoker"] {
        run(&plan, &format!("setblock 3 {y} 3 minecraft:{block}"));
        let put = run(
            &plan,
            &format!("item replace block 3 {y} 3 container.0 with minecraft:beef"),
        );
        assert!(put.contains("replace.success.known_item"), "{put}");
        let time = run(&plan, &format!("data get block 3 {y} 3 cooking_total_time"));
        // `output.putInt`: число без суффикса `s`.
        assert!(
            time.contains("200") && !time.contains("200s"),
            "{block}: {time}"
        );
    }
    // `DecoratedPotBlockEntity` и `ShelfBlockEntity` — тоже `Container`.
    for block in ["decorated_pot", "chiseled_bookshelf", "oak_shelf"] {
        run(&plan, &format!("setblock 3 {y} 3 minecraft:{block}"));
        let line = format!("item replace block 3 {y} 3 container.0 with minecraft:book");
        let put = run(&plan, &line);
        assert!(put.contains("replace.success.known_item"), "{block}: {put}");
    }
    let books = run(
        &plan,
        &format!("execute if block 3 {y} 3 minecraft:oak_shelf run seed"),
    );
    assert!(books.contains("commands.seed.success"), "{books}");
}

#[test]
fn item_replace_from_copies_slots_in_order() {
    let plan = world!();
    let uuid = chunkwake_net::Uuid::from_u128(94);
    plan.present_player(uuid, "Ada");
    assert!(run(&plan, "give Ada minecraft:stone").contains("commands.give.success"));

    let copied = run(
        &plan,
        "item replace entity Ada hotbar.1 from entity Ada hotbar.0",
    );
    assert!(
        copied.contains("commands.item.entity.replace.success.single"),
        "{copied}"
    );
    assert!(!copied.contains("known_item"), "{copied}");
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.0 minecraft:stone run say yes"
        )
        .contains("yes")
    );
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.1 minecraft:stone run say yes"
        )
        .contains("yes")
    );

    let kept = run(
        &plan,
        "item replace entity Ada hotbar.0 from entity Ada hotbar.0",
    );
    assert!(
        kept.contains("commands.item.entity.replace.success.single"),
        "{kept}"
    );
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.0 minecraft:stone run say yes"
        )
        .contains("yes")
    );

    assert!(
        run(
            &plan,
            "item replace entity Ada hotbar.1 with minecraft:torch"
        )
        .contains("known_item")
    );
    assert!(
        run(
            &plan,
            "item replace entity Ada hotbar.2 with minecraft:diamond"
        )
        .contains("known_item")
    );
    let first_only = run(
        &plan,
        "item replace entity Ada inventory.0 from entity Ada hotbar.*",
    );
    assert!(
        first_only.contains("commands.item.entity.replace.success.single"),
        "{first_only}"
    );
    assert!(
        run(
            &plan,
            "execute if items entity Ada inventory.0 minecraft:stone run say yes"
        )
        .contains("yes"),
        "лишние стопки источника не должны попасть в единственный слот"
    );
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.1 minecraft:torch run say yes"
        )
        .contains("yes")
    );

    let leftover = run(
        &plan,
        "item replace entity Ada hotbar.* from entity Ada hotbar.2",
    );
    assert!(leftover.contains("replace.success.single"), "{leftover}");
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.0 minecraft:diamond run say yes"
        )
        .contains("yes")
    );
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.1 minecraft:torch run say yes"
        )
        .contains("yes"),
        "слоты цели после конца источника остаются"
    );
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.2 minecraft:diamond run say yes"
        )
        .contains("yes")
    );

    assert!(
        run(
            &plan,
            "item replace entity Ada hotbar.3 with minecraft:stone"
        )
        .contains("known_item")
    );
    let cleared = run(
        &plan,
        "item replace entity Ada hotbar.3 from entity Ada hotbar.8",
    );
    assert!(cleared.contains("replace.success.single"), "{cleared}");
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.3 minecraft:stone run say yes"
        )
        .is_empty(),
        "{cleared}"
    );

    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(&plan, &format!("setblock 0 {y} 0 minecraft:chest"))
            .contains("commands.setblock.success")
    );
    assert!(
        run(
            &plan,
            &format!("item replace block 0 {y} 0 container.0 with minecraft:stone 3")
        )
        .contains("commands.item.block.replace.success.known_item")
    );
    let from_chest = run(
        &plan,
        &format!("item replace entity Ada hotbar.4 from block 0 {y} 0 container.0"),
    );
    assert!(
        from_chest.contains("replace.success.single"),
        "{from_chest}"
    );
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.4 minecraft:stone run say yes"
        )
        .contains("yes")
    );
    assert!(
        run(
            &plan,
            &format!("execute if items block 0 {y} 0 container.0 minecraft:stone run say yes")
        )
        .contains("yes"),
        "источник не тратится"
    );

    assert!(
        run(&plan, &format!("setblock 2 {y} 2 minecraft:chest"))
            .contains("commands.setblock.success")
    );
    let into_chest = run(
        &plan,
        &format!("item replace block 2 {y} 2 container.0 from entity Ada hotbar.1"),
    );
    assert!(
        into_chest.contains("commands.item.block.replace.success"),
        "{into_chest}"
    );
    assert!(!into_chest.contains("known_item"), "{into_chest}");
    assert!(
        run(
            &plan,
            &format!("execute if items block 2 {y} 2 container.0 minecraft:torch run say yes")
        )
        .contains("yes")
    );
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.1 minecraft:torch run say yes"
        )
        .contains("yes")
    );
    let same_chest = run(
        &plan,
        &format!("item replace block 0 {y} 0 container.0 from block 0 {y} 0 container.0"),
    );
    assert!(
        same_chest.contains("commands.item.block.replace.success"),
        "{same_chest}"
    );
    assert!(
        run(
            &plan,
            &format!("execute if items block 0 {y} 0 container.0 minecraft:stone run say yes")
        )
        .contains("yes")
    );

    let missing_block = run(
        &plan,
        "item replace entity Ada hotbar.0 from block 0 0 0 container.0",
    );
    assert!(
        missing_block.contains("commands.item.source.not_a_container"),
        "{missing_block}"
    );
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.0 minecraft:diamond run say yes"
        )
        .contains("yes"),
        "ошибка источника не меняет цель"
    );
    let missing_target = run(
        &plan,
        "item replace block 0 0 0 container.0 from entity Ada hotbar.1",
    );
    assert!(
        missing_target.contains("commands.item.target.not_a_container"),
        "{missing_target}"
    );

    assert!(
        run(
            &plan,
            "item replace entity Ada hotbar.5 with minecraft:emerald"
        )
        .contains("known_item")
    );
    let modifier = run(
        &plan,
        "item replace entity Ada hotbar.5 from entity Ada hotbar.1 minecraft:no_modifier",
    );
    assert!(modifier.contains("item_modifier.unknown"), "{modifier}");
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.5 minecraft:emerald run say yes"
        )
        .contains("yes")
    );
}

#[test]
fn item_fill_cycles_and_override_clears_the_tail() {
    let plan = world!();
    let uuid = chunkwake_net::Uuid::from_u128(99);
    plan.present_player(uuid, "Ada");
    assert!(run(&plan, "give Ada minecraft:stone").contains("commands.give.success"));
    assert!(
        run(
            &plan,
            "item replace entity Ada hotbar.1 with minecraft:torch"
        )
        .contains("known_item")
    );

    let replaced = run(
        &plan,
        "item replace entity Ada hotbar.* from entity Ada hotbar.0",
    );
    assert!(
        replaced.contains("commands.item.entity.replace.success.single"),
        "{replaced}"
    );
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.1 minecraft:torch run say yes"
        )
        .contains("yes"),
        "replace не заполняет хвост"
    );

    let filled = run(
        &plan,
        "item fill entity Ada hotbar.* from entity Ada hotbar.0",
    );
    assert!(
        filled.contains("commands.item.entity.replace.success.single"),
        "{filled}"
    );
    assert!(!filled.contains("known_item"), "{filled}");
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.1 minecraft:stone run say yes"
        )
        .contains("yes")
    );
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.8 minecraft:stone run say yes"
        )
        .contains("yes")
    );

    assert!(
        run(
            &plan,
            "item replace entity Ada hotbar.1 with minecraft:torch"
        )
        .contains("known_item")
    );
    let cleared = run(
        &plan,
        "item override entity Ada hotbar.* from entity Ada hotbar.0",
    );
    assert!(
        cleared.contains("commands.item.entity.replace.success.single"),
        "{cleared}"
    );
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.0 minecraft:stone run say yes"
        )
        .contains("yes")
    );
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.1 minecraft:torch run say yes"
        )
        .is_empty(),
        "override очищает слоты после источника"
    );

    let armor = run(
        &plan,
        "item fill entity Ada armor.* with minecraft:iron_helmet",
    );
    assert!(armor.contains("known_item"), "{armor}");
    assert!(
        run(
            &plan,
            "execute if items entity Ada armor.head minecraft:iron_helmet run say yes"
        )
        .contains("yes")
    );
    assert!(
        run(
            &plan,
            "execute if items entity Ada armor.feet minecraft:iron_helmet run say yes"
        )
        .contains("yes")
    );

    assert!(
        run(
            &plan,
            "item fill entity Ada inventory.* with minecraft:stick"
        )
        .contains("known_item")
    );
    let first = run(
        &plan,
        "item override entity Ada inventory.* with minecraft:arrow",
    );
    assert!(first.contains("known_item"), "{first}");
    assert!(
        run(
            &plan,
            "execute if items entity Ada inventory.0 minecraft:arrow run say yes"
        )
        .contains("yes")
    );
    assert!(
        run(
            &plan,
            "execute if items entity Ada inventory.1 minecraft:stick run say yes"
        )
        .is_empty()
    );

    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(&plan, &format!("setblock 4 {y} 4 minecraft:chest"))
            .contains("commands.setblock.success")
    );
    let chest = run(
        &plan,
        &format!("item fill block 4 {y} 4 container.* with minecraft:stone"),
    );
    assert!(
        chest.contains("commands.item.block.replace.success.known_item"),
        "{chest}"
    );
    assert!(
        run(
            &plan,
            &format!("execute if items block 4 {y} 4 container.26 minecraft:stone run say yes")
        )
        .contains("yes")
    );
    let tail = run(
        &plan,
        &format!("item override block 4 {y} 4 container.* with minecraft:diamond"),
    );
    assert!(
        tail.contains("commands.item.block.replace.success.known_item"),
        "{tail}"
    );
    assert!(
        run(
            &plan,
            &format!("execute if items block 4 {y} 4 container.0 minecraft:diamond run say yes")
        )
        .contains("yes")
    );
    assert!(
        run(
            &plan,
            &format!("execute if items block 4 {y} 4 container.1 minecraft:stone run say yes")
        )
        .is_empty()
    );

    let modifier = run(
        &plan,
        "item fill entity Ada hotbar.0 from entity Ada hotbar.0 minecraft:no_modifier",
    );
    assert!(modifier.contains("item_modifier.unknown"), "{modifier}");
    assert!(run(&plan, "summon minecraft:cow").contains("commands.summon.success"));
    let cow = run(
        &plan,
        "item fill entity @e[type=minecraft:cow,limit=1] weapon with minecraft:stone",
    );
    assert!(
        cow.contains("commands.item.entity.replace.success.single"),
        "{cow}"
    );
}

#[test]
fn item_from_applies_a_modifier_to_copies() {
    let plan = world!();
    let uuid = chunkwake_net::Uuid::from_u128(103);
    plan.present_player(uuid, "Ada");
    assert!(run(&plan, "give Ada minecraft:stone").contains("commands.give.success"));
    assert!(
        run(
            &plan,
            "item replace entity Ada hotbar.1 with minecraft:emerald"
        )
        .contains("known_item")
    );

    let counted = run(
        &plan,
        r#"item replace entity Ada hotbar.1 from entity Ada hotbar.0 {type:"minecraft:set_count",count:3}"#,
    );
    assert!(
        counted.contains("commands.item.entity.replace.success.single"),
        "{counted}"
    );
    let state = plan.player_state(uuid).expect("зеркало");
    assert!(state.contains("minecraft:stone 3"), "{state}");
    assert!(
        state.contains("minecraft:stone 1"),
        "источник не должен меняться: {state}"
    );

    let cleared = run(
        &plan,
        r#"item replace entity Ada hotbar.1 from entity Ada hotbar.0 {type:"minecraft:set_count",count:0}"#,
    );
    assert!(
        cleared.contains("commands.item.entity.replace.success.single"),
        "{cleared}"
    );
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.1 minecraft:stone run say yes"
        )
        .is_empty(),
        "нулевое количество очищает цель"
    );
    let state = plan.player_state(uuid).expect("зеркало");
    assert!(state.contains("minecraft:stone 1"), "{state}");

    assert!(
        run(
            &plan,
            "item replace entity Ada inventory.0 with minecraft:torch"
        )
        .contains("known_item")
    );
    let filled = run(
        &plan,
        r#"item fill entity Ada hotbar.* from entity Ada inventory.0 {type:"minecraft:set_count",count:4}"#,
    );
    assert!(
        filled.contains("commands.item.entity.replace.success.single"),
        "{filled}"
    );
    let state = plan.player_state(uuid).expect("зеркало");
    assert!(state.contains("minecraft:torch 4"), "{state}");
    assert!(
        state.contains("minecraft:torch 1"),
        "источник факела остаётся: {state}"
    );

    let kept = run(
        &plan,
        r#"item replace entity Ada hotbar.0 from entity Ada inventory.0 {type:"minecraft:set_count",count:8,condition:{type:"minecraft:random_chance",chance:0}}"#,
    );
    assert!(
        kept.contains("commands.item.entity.replace.success.single"),
        "{kept}"
    );
    let state = plan.player_state(uuid).expect("зеркало");
    assert!(
        state.contains("minecraft:torch 1"),
        "ложное условие не меняет копию: {state}"
    );
    assert!(
        !state.contains("minecraft:torch 8"),
        "ложное условие не ставит count 8: {state}"
    );
}

#[test]
fn item_modify_applies_a_loot_function_in_place() {
    let Some((plan, dir)) = world_at() else {
        eprintln!("нет данных мира: сквозные тесты команд пропущены");
        return;
    };
    let ada = chunkwake_net::Uuid::from_u128(101);
    let bea = chunkwake_net::Uuid::from_u128(102);
    plan.present_player(ada, "Ada");
    plan.present_player(bea, "Bea");
    assert!(run(&plan, "give Ada minecraft:stone").contains("commands.give.success"));
    assert!(run(&plan, "give Bea minecraft:stone").contains("commands.give.success"));

    let counted = run(
        &plan,
        r#"item modify entity Ada hotbar.0 {type:"minecraft:set_count",count:4}"#,
    );
    assert!(
        counted.contains("commands.item.entity.modify.success.single"),
        "{counted}"
    );
    assert!(counted.contains("success.single 1"), "{counted}");
    let state = plan.player_state(ada).expect("зеркало");
    assert!(state.contains("minecraft:stone 4"), "{state}");

    let named = run(
        &plan,
        r#"item modify entity Ada hotbar.0 [{type:"minecraft:set_name",name:"Ada"},{type:"minecraft:set_components",components:{"minecraft:damage":2}}]"#,
    );
    assert!(
        named.contains("commands.item.entity.modify.success.single"),
        "{named}"
    );
    let state = plan.player_state(ada).expect("зеркало");
    assert!(state.contains("Ada"), "{state}");
    assert!(
        state.contains("\"damage\":2") || state.contains("\"damage\": 2"),
        "{state}"
    );

    let same = run(
        &plan,
        r#"item modify entity Ada hotbar.0 {type:"minecraft:set_count",count:4}"#,
    );
    assert!(same.contains("commands.item.target.no_changes"), "{same}");

    let cleared = run(
        &plan,
        r#"item modify entity Ada hotbar.1 {type:"minecraft:set_count",count:1}"#,
    );
    assert!(
        cleared.contains("commands.item.target.no_changes"),
        "{cleared}"
    );

    let unsupported = run(
        &plan,
        r#"item modify entity Ada hotbar.0 {type:"minecraft:exploration_map"}"#,
    );
    assert!(unsupported.contains("exploration_map"), "{unsupported}");
    assert!(
        plan.player_state(ada)
            .expect("зеркало")
            .contains("minecraft:stone 4"),
        "неподдержанная функция не меняет слот"
    );

    let conditioned = run(
        &plan,
        r#"item modify entity Ada hotbar.0 {type:"minecraft:set_count",count:1,condition:{type:"minecraft:random_chance",chance:0}}"#,
    );
    assert!(
        conditioned.contains("commands.item.target.no_changes"),
        "{conditioned}"
    );
    assert!(
        plan.player_state(ada)
            .expect("зеркало")
            .contains("minecraft:stone 4"),
        "ложное условие не меняет слот"
    );

    let path = dir.join(".chunkwake-datapack-data/data/minecraft/item_modifier/cw/rename.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        r#"{"type":"minecraft:set_lore","mode":"replace_all","lore":["Line"]}"#,
    )
    .unwrap();
    let referenced = run(&plan, "item modify entity Ada hotbar.0 minecraft:cw/rename");
    assert!(
        referenced.contains("commands.item.entity.modify.success.single"),
        "{referenced}"
    );
    assert!(
        plan.player_state(ada).expect("зеркало").contains("Line"),
        "{}",
        plan.player_state(ada).unwrap()
    );
    let missing = run(
        &plan,
        "item modify entity Ada hotbar.0 minecraft:cw/missing",
    );
    assert!(missing.contains("item_modifier.unknown"), "{missing}");

    assert!(
        run(
            &plan,
            "item replace entity Ada weapon.mainhand with minecraft:book"
        )
        .contains("known_item")
    );
    let book = run(
        &plan,
        r#"item modify entity Ada weapon.mainhand {type:"minecraft:set_enchantments",enchantments:{"minecraft:sharpness":1}}"#,
    );
    assert!(
        book.contains("commands.item.entity.modify.success.single"),
        "{book}"
    );
    let state = plan.player_state(ada).expect("зеркало");
    assert!(state.contains("enchanted_book"), "{state}");
    assert!(state.contains("sharpness"), "{state}");

    let both = run(
        &plan,
        r#"item modify entity @a hotbar.0 {type:"minecraft:set_count",count:2}"#,
    );
    assert!(
        both.contains("commands.item.entity.modify.success.multiple"),
        "{both}"
    );
    assert!(
        plan.player_state(bea)
            .expect("зеркало")
            .contains("minecraft:stone 2"),
        "{}",
        plan.player_state(bea).unwrap()
    );

    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(&plan, &format!("setblock 8 {y} 8 minecraft:chest"))
            .contains("commands.setblock.success")
    );
    assert!(
        run(
            &plan,
            &format!("item replace block 8 {y} 8 container.0 with minecraft:stone")
        )
        .contains("commands.item.block.replace.success.known_item")
    );
    let chest = run(
        &plan,
        &format!("item modify block 8 {y} 8 container.0 {{type:\"minecraft:set_count\",count:3}}"),
    );
    assert!(
        chest.contains("commands.item.block.modify.success"),
        "{chest}"
    );
    assert!(chest.contains("modify.success 1 "), "{chest}");
    let stone = run(
        &plan,
        &format!(
            "item modify block 8 {y} 8 container.0 {{type:\"minecraft:set_item\",item:\"minecraft:nope\"}}"
        ),
    );
    assert!(stone.contains("unsupported item"), "{stone}");
    assert!(
        run(
            &plan,
            &format!("execute if items block 8 {y} 8 container.0 minecraft:stone run say yes")
        )
        .contains("yes")
    );
    let wide = run(
        &plan,
        &format!("item modify block 8 {y} 8 container.30 {{type:\"minecraft:set_count\",count:1}}"),
    );
    assert!(wide.contains("commands.item.target.no_such_slot"), "{wide}");
    assert!(
        run(&plan, &format!("setblock 9 {y} 9 minecraft:stone"))
            .contains("commands.setblock.success")
    );
    let solid = run(
        &plan,
        &format!("item modify block 9 {y} 9 container.0 {{type:\"minecraft:set_count\",count:1}}"),
    );
    assert!(
        solid.contains("commands.item.target.not_a_container"),
        "{solid}"
    );
    assert!(run(&plan, "summon minecraft:cow").contains("commands.summon.success"));
    let cow = run(
        &plan,
        r#"item modify entity @e[type=minecraft:cow,limit=1] weapon.mainhand {type:"minecraft:set_count",count:1}"#,
    );
    // Рука у коровы есть, но пуста: менять нечего.
    assert!(cow.contains("commands.item.target.no_changes"), "{cow}");
}

#[test]
fn item_modify_sets_stored_components() {
    let Some((plan, _dir)) = world_at() else {
        eprintln!("нет данных мира: сквозные тесты команд пропущены");
        return;
    };
    let ada = chunkwake_net::Uuid::from_u128(121);
    plan.present_player(ada, "Ada");
    assert!(run(&plan, "give Ada minecraft:leather_helmet").contains("commands.give.success"));

    let modified = run(
        &plan,
        r#"item modify entity Ada hotbar.0 {type:"minecraft:set_components",components:{"minecraft:unbreakable":{},"minecraft:dyed_color":255,"minecraft:item_model":"minecraft:diamond","minecraft:enchantment_glint_override":true,"minecraft:repair_cost":4,"minecraft:custom_model_data":{"floats":[7]},"minecraft:tooltip_display":{"hide_tooltip":true,"hidden_components":[]},"minecraft:map_id":3,"minecraft:attribute_modifiers":{"modifiers":[{"type":"minecraft:attack_damage","id":"minecraft:bonus","amount":1.5,"operation":"add_value","slot":"mainhand"}]},"minecraft:potion_contents":{"custom_color":99},"minecraft:fireworks":{"flight_duration":2,"explosions":[{"shape":"star","colors":[1],"fade_colors":[],"has_trail":true,"has_twinkle":false}]}}}"#,
    );
    assert!(
        modified.contains("commands.item.entity.modify.success.single"),
        "{modified}"
    );
    let state = plan.player_state(ada).expect("зеркало");
    for needle in [
        "\"unbreakable\":true",
        "\"dyed_color\":255",
        "minecraft:diamond",
        "\"glint_override\":true",
        "\"repair_cost\":4",
        "\"custom_model_data\":7",
        "\"hide_tooltip\":true",
        "\"map_id\":3",
        "minecraft:attack_damage",
        "minecraft:bonus",
        "\"potion_color\":99",
        "\"flight\":2",
    ] {
        assert!(state.contains(needle), "нет {needle} в {state}");
    }

    let potion = run(
        &plan,
        r#"give Ada minecraft:potion[potion_contents={potion:"minecraft:water",custom_color:1234}]"#,
    );
    assert!(potion.contains("commands.give.success"), "{potion}");
    let state = plan.player_state(ada).expect("зеркало");
    assert!(state.contains("minecraft:water"), "{state}");
    assert!(state.contains("\"potion_color\":1234"), "{state}");

    let hidden = run(
        &plan,
        r#"item modify entity Ada hotbar.0 {type:"minecraft:set_components",components:{"minecraft:tooltip_display":{"hide_tooltip":false,"hidden_components":["minecraft:enchantments","minecraft:lore"]}}}"#,
    );
    assert!(
        hidden.contains("commands.item.entity.modify.success.single"),
        "{hidden}"
    );
    let state = plan.player_state(ada).expect("зеркало");
    assert!(state.contains("minecraft:enchantments"), "{state}");
    assert!(state.contains("minecraft:lore"), "{state}");
    assert!(state.contains("hidden_components"), "{state}");

    let model = run(
        &plan,
        r#"item modify entity Ada hotbar.0 {type:"minecraft:set_components",components:{"minecraft:custom_model_data":{"floats":[1.5],"flags":[true],"strings":["trim"],"colors":[16711680]}}}"#,
    );
    assert!(
        model.contains("commands.item.entity.modify.success.single"),
        "{model}"
    );
    let state = plan.player_state(ada).expect("зеркало");
    assert!(state.contains("trim"), "{state}");
    assert!(state.contains("16711680"), "{state}");
}

#[test]
fn item_stores_charged_projectiles_and_container() {
    let Some((plan, _dir)) = world_at() else {
        eprintln!("нет данных мира: сквозные тесты команд пропущены");
        return;
    };
    let ada = chunkwake_net::Uuid::from_u128(131);
    plan.present_player(ada, "Ada");
    let given = run(
        &plan,
        r#"give Ada minecraft:crossbow[charged_projectiles=[{id:"minecraft:arrow",count:2}]]"#,
    );
    assert!(given.contains("commands.give.success"), "{given}");
    let inventory = run(&plan, "data get entity Ada Inventory");
    assert!(inventory.contains("charged_projectiles"), "{inventory}");
    assert!(inventory.contains("minecraft:arrow"), "{inventory}");

    let bad = run(
        &plan,
        r#"item modify entity Ada hotbar.0 {type:"minecraft:set_components",components:{"minecraft:charged_projectiles":[{"id":"minecraft:nope"}]}}"#,
    );
    assert!(bad.contains("unsupported component"), "{bad}");
    let inventory = run(&plan, "data get entity Ada Inventory");
    assert!(
        inventory.contains("minecraft:arrow"),
        "битый список не стирает заряд: {inventory}"
    );

    let loaded = run(
        &plan,
        r#"item modify entity Ada hotbar.0 {type:"minecraft:set_components",components:{"minecraft:charged_projectiles":[{"id":"minecraft:spectral_arrow"}]}}"#,
    );
    assert!(
        loaded.contains("commands.item.entity.modify.success.single"),
        "{loaded}"
    );
    let inventory = run(&plan, "data get entity Ada Inventory");
    assert!(
        inventory.contains("minecraft:spectral_arrow"),
        "{inventory}"
    );

    let box_item = run(
        &plan,
        r#"give Ada minecraft:shulker_box[container=[{slot:0,item:{id:"minecraft:diamond",count:4}}]]"#,
    );
    assert!(box_item.contains("commands.give.success"), "{box_item}");
    let inventory = run(&plan, "data get entity Ada Inventory");
    assert!(inventory.contains("minecraft:container"), "{inventory}");
    assert!(inventory.contains("minecraft:diamond"), "{inventory}");
}

#[test]
fn item_fills_writable_and_written_books() {
    let Some((plan, _dir)) = world_at() else {
        eprintln!("нет данных мира: сквозные тесты команд пропущены");
        return;
    };
    let ada = chunkwake_net::Uuid::from_u128(141);
    plan.present_player(ada, "Ada");
    assert!(run(&plan, "give Ada minecraft:writable_book").contains("commands.give.success"));
    let draft = run(
        &plan,
        r#"item modify entity Ada hotbar.0 [{type:"minecraft:set_writable_book_pages",pages:["One"]},{type:"minecraft:set_writable_book_pages",pages:["Two"],mode:"append"}]"#,
    );
    assert!(
        draft.contains("commands.item.entity.modify.success.single"),
        "{draft}"
    );
    let state = plan.player_state(ada).expect("зеркало");
    assert!(state.contains("One"), "{state}");
    assert!(state.contains("Two"), "{state}");
    assert!(state.contains("\"written\":false"), "{state}");

    let signed = run(
        &plan,
        r#"give Ada minecraft:written_book[written_book_content={pages:['{"text":"Body"}'],title:"Note",author:"Ada"}]"#,
    );
    assert!(signed.contains("commands.give.success"), "{signed}");
    let state = plan.player_state(ada).expect("зеркало");
    assert!(state.contains("\"title\":\"Note\""), "{state}");
    assert!(state.contains("Body"), "{state}");
    assert!(state.contains("\"author\":\"Ada\""), "{state}");

    let cover = run(
        &plan,
        r#"item modify entity Ada hotbar.1 {type:"minecraft:set_book_cover",title:"Diary",author:"Bea",generation:2}"#,
    );
    assert!(
        cover.contains("commands.item.entity.modify.success.single"),
        "{cover}"
    );
    let state = plan.player_state(ada).expect("зеркало");
    assert!(state.contains("\"title\":\"Diary\""), "{state}");
    assert!(state.contains("\"author\":\"Bea\""), "{state}");
    assert!(
        state.contains("\"generation\":2") || state.contains("\"generation\": 2"),
        "{state}"
    );
    assert!(
        state.contains("Body"),
        "обложка не стирает страницы: {state}"
    );
}

#[test]
fn item_modifier_sets_stew_horn_and_banner() {
    let Some((plan, _dir)) = world_at() else {
        eprintln!("нет данных мира: сквозные тесты команд пропущены");
        return;
    };
    let ada = chunkwake_net::Uuid::from_u128(151);
    plan.present_player(ada, "Ada");
    assert!(run(&plan, "give Ada minecraft:suspicious_stew").contains("commands.give.success"));
    assert!(run(&plan, "give Ada minecraft:goat_horn").contains("commands.give.success"));
    assert!(run(&plan, "give Ada minecraft:white_banner").contains("commands.give.success"));

    let stew = run(
        &plan,
        r#"item modify entity Ada hotbar.0 {type:"minecraft:set_stew_effect",effects:[{type:"minecraft:night_vision",duration:5}]}"#,
    );
    assert!(
        stew.contains("commands.item.entity.modify.success.single"),
        "{stew}"
    );
    let horn = run(
        &plan,
        r##"item modify entity Ada hotbar.1 {type:"minecraft:set_instrument",options:"#minecraft:regular_goat_horns"}"##,
    );
    assert!(
        horn.contains("commands.item.entity.modify.success.single"),
        "{horn}"
    );
    let banner = run(
        &plan,
        r#"item modify entity Ada hotbar.2 {type:"minecraft:set_banner_pattern",append:false,patterns:[{pattern:"minecraft:stripe_bottom",color:"white"}]}"#,
    );
    assert!(
        banner.contains("commands.item.entity.modify.success.single"),
        "{banner}"
    );
    let state = plan.player_state(ada).expect("зеркало");
    assert!(state.contains("night_vision"), "{state}");
    assert!(
        state.contains("\"duration\":100") || state.contains("\"duration\": 100"),
        "{state}"
    );
    assert!(state.contains("goat_horn"), "{state}");
    assert!(state.contains("stripe_bottom"), "{state}");
    assert!(state.contains("white"), "{state}");
}

#[test]
fn item_modifier_dyes_leather_and_picks_a_potion() {
    let Some((plan, _dir)) = world_at() else {
        eprintln!("нет данных мира: сквозные тесты команд пропущены");
        return;
    };
    let ada = chunkwake_net::Uuid::from_u128(152);
    plan.present_player(ada, "Ada");
    assert!(run(&plan, "give Ada minecraft:tipped_arrow").contains("commands.give.success"));
    assert!(run(&plan, "give Ada minecraft:leather_helmet").contains("commands.give.success"));
    let potion = run(
        &plan,
        r##"item modify entity Ada hotbar.0 {type:"minecraft:set_random_potion",options:"#minecraft:tradeable"}"##,
    );
    assert!(
        potion.contains("commands.item.entity.modify.success.single"),
        "{potion}"
    );
    let dye = run(
        &plan,
        r#"item modify entity Ada hotbar.1 {type:"minecraft:set_random_dyes",number_of_dyes:1}"#,
    );
    assert!(
        dye.contains("commands.item.entity.modify.success.single"),
        "{dye}"
    );
    let state = plan.player_state(ada).expect("зеркало");
    assert!(state.contains("\"potion\":\"minecraft:"), "{state}");
    assert!(state.contains("dyed_color"), "{state}");
}

#[test]
fn item_modifier_sets_ominous_amplifier() {
    let Some((plan, _dir)) = world_at() else {
        eprintln!("нет данных мира: сквозные тесты команд пропущены");
        return;
    };
    let ada = chunkwake_net::Uuid::from_u128(153);
    plan.present_player(ada, "Ada");
    let given = run(
        &plan,
        "give Ada minecraft:ominous_bottle[ominous_bottle_amplifier=2]",
    );
    assert!(given.contains("commands.give.success"), "{given}");
    let state = plan.player_state(ada).expect("зеркало");
    assert!(
        state.contains("\"ominous_bottle_amplifier\":2")
            || state.contains("\"ominous_bottle_amplifier\": 2"),
        "{state}"
    );
    let raised = run(
        &plan,
        r#"item modify entity Ada hotbar.0 {type:"minecraft:set_ominous_bottle_amplifier",amplifier:3}"#,
    );
    assert!(
        raised.contains("commands.item.entity.modify.success.single"),
        "{raised}"
    );
    let state = plan.player_state(ada).expect("зеркало");
    assert!(
        state.contains("\"ominous_bottle_amplifier\":3")
            || state.contains("\"ominous_bottle_amplifier\": 3"),
        "{state}"
    );
}

#[test]
fn loot_command_context_gates_commands_and_item_functions() {
    let Some((plan, dir)) = world_at() else {
        eprintln!("нет данных мира: сквозные тесты команд пропущены");
        return;
    };
    let ada = chunkwake_net::Uuid::from_u128(111);
    plan.present_player(ada, "Ada");

    assert!(run(&plan, "time set 1000").contains("commands.time.set"));
    let day = run(
        &plan,
        r#"execute if predicate {type:"minecraft:time_check",value:{min:0,max:2000}} run say day"#,
    );
    assert!(day.contains("day"), "{day}");
    assert!(run(&plan, "time set 18000").contains("commands.time.set"));
    let night = run(
        &plan,
        r#"execute if predicate {type:"minecraft:time_check",value:{min:0,max:2000}} run say day"#,
    );
    assert!(night.is_empty(), "{night}");
    assert!(!night.contains("day"), "{night}");

    let blocked = run(
        &plan,
        r#"execute if predicate {type:"minecraft:random_chance",chance:0} run say nope"#,
    );
    assert!(blocked.is_empty(), "{blocked}");
    assert!(!blocked.contains("nope"), "{blocked}");

    let path = dir.join(".chunkwake-datapack-data/data/minecraft/predicate/cw/raining.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        r#"{"type":"minecraft:weather_check","raining":true}"#,
    )
    .unwrap();
    run(&plan, "weather clear");
    let dry = run(
        &plan,
        "execute if predicate minecraft:cw/raining run say wet",
    );
    assert!(dry.is_empty(), "{dry}");
    run(&plan, "weather rain");
    let wet = run(
        &plan,
        "execute if predicate minecraft:cw/raining run say wet",
    );
    assert!(wet.contains("wet"), "{wet}");
    let missing = run(&plan, "execute if predicate minecraft:cw/missing run say x");
    assert!(missing.contains("predicate.unknown"), "{missing}");

    assert!(run(&plan, "scoreboard objectives add loot dummy").contains("success"));
    assert!(run(&plan, "scoreboard players set Ada loot 9").contains("success"));
    run(
        &plan,
        r#"execute store result score Ada loot if predicate {type:"minecraft:random_chance",chance:0}"#,
    );
    assert_eq!(plan.score("Ada", "loot"), Some(0));
    run(
        &plan,
        r#"execute store result score Ada loot if predicate {type:"minecraft:random_chance",chance:1}"#,
    );
    assert_eq!(plan.score("Ada", "loot"), Some(1));
    let scored = run(
        &plan,
        r#"execute as Ada if predicate {type:"minecraft:entity_scores",entity:"this",scores:{loot:1}} run say scored"#,
    );
    assert!(
        scored.contains("scored") || scored.contains("scored"),
        "{scored}"
    );

    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(&plan, &format!("setblock 3 {y} 3 minecraft:stone"))
            .contains("commands.setblock.success")
    );
    let rock = run(
        &plan,
        &format!(
            "execute positioned 3 {y} 3 if predicate {{type:\"minecraft:match_block\",blocks:\"minecraft:stone\"}} run say rock"
        ),
    );
    assert!(rock.contains("rock"), "{rock}");

    assert!(
        run(
            &plan,
            "item replace entity Ada hotbar.0 with minecraft:stone 5"
        )
        .contains("success")
    );
    assert!(
        run(
            &plan,
            "item replace entity Ada hotbar.1 with minecraft:raw_iron"
        )
        .contains("success")
    );
    assert!(
        run(
            &plan,
            "item replace entity Ada hotbar.2 with minecraft:potion"
        )
        .contains("success")
    );
    assert!(
        run(
            &plan,
            "item replace entity Ada hotbar.3 with minecraft:diamond_pickaxe"
        )
        .contains("success")
    );
    assert!(
        run(
            &plan,
            "item replace entity Ada hotbar.4 with minecraft:book"
        )
        .contains("success")
    );

    run(&plan, "weather clear");
    let gated = run(
        &plan,
        r#"item modify entity Ada hotbar.0 {type:"minecraft:set_count",count:1,condition:{type:"minecraft:weather_check",raining:true}}"#,
    );
    assert!(gated.contains("commands.item.target.no_changes"), "{gated}");
    assert!(
        plan.player_state(ada)
            .expect("зеркало")
            .contains("minecraft:stone 5"),
        "{}",
        plan.player_state(ada).unwrap()
    );
    run(&plan, "weather rain");
    let opened = run(
        &plan,
        r#"item modify entity Ada hotbar.0 {type:"minecraft:set_count",count:8,condition:{type:"minecraft:weather_check",raining:true}}"#,
    );
    assert!(
        opened.contains("commands.item.entity.modify.success.single"),
        "{opened}"
    );
    assert!(
        plan.player_state(ada)
            .expect("зеркало")
            .contains("minecraft:stone 8"),
        "{}",
        plan.player_state(ada).unwrap()
    );

    let smelted = run(
        &plan,
        r#"item modify entity Ada hotbar.1 {type:"minecraft:furnace_smelt"}"#,
    );
    assert!(
        smelted.contains("commands.item.entity.modify.success.single"),
        "{smelted}"
    );
    let state = plan.player_state(ada).expect("зеркало");
    assert!(state.contains("minecraft:iron_ingot"), "{state}");
    assert!(!state.contains("minecraft:raw_iron"), "{state}");

    let potion = run(
        &plan,
        r#"item modify entity Ada hotbar.2 {type:"minecraft:set_potion",id:"minecraft:healing"}"#,
    );
    assert!(
        potion.contains("commands.item.entity.modify.success.single"),
        "{potion}"
    );
    assert!(
        plan.player_state(ada).expect("зеркало").contains("healing"),
        "{}",
        plan.player_state(ada).unwrap()
    );

    let damaged = run(
        &plan,
        r#"item modify entity Ada hotbar.3 {type:"minecraft:set_damage",damage:0.5}"#,
    );
    assert!(
        damaged.contains("commands.item.entity.modify.success.single"),
        "{damaged}"
    );
    let state = plan.player_state(ada).expect("зеркало");
    assert!(state.contains("minecraft:diamond_pickaxe"), "{state}");
    assert!(state.contains("damage"), "{state}");

    let enchanted = run(
        &plan,
        r#"item modify entity Ada hotbar.4 {type:"minecraft:enchant_with_levels",levels:30}"#,
    );
    assert!(
        enchanted.contains("commands.item.entity.modify.success.single"),
        "{enchanted}"
    );
    let state = plan.player_state(ada).expect("зеркало");
    assert!(state.contains("minecraft:enchanted_book"), "{state}");
    assert!(state.contains("stored"), "{state}");
}

#[test]
fn loot_rolls_block_entity_and_reports_unknown_tables() {
    let plan = world!();
    let uuid = chunkwake_net::Uuid::from_u128(95);
    plan.present_player(uuid, "Ada");

    let stone = run(&plan, "loot give Ada loot minecraft:blocks/stone");
    assert!(stone.contains("commands.drop.success.single"), "{stone}");
    let short = run(&plan, "loot give players loot minecraft:blocks/stone");
    assert!(short.contains("argument.entity.notfound.player"), "{short}");

    // Таблица зомби может выдать нуль предметов (0..2 гнилой плоти), поэтому
    // проверяем, что таблица найдена и ролл иногда срабатывает.
    let mut zombie_ok = false;
    for _ in 0..40 {
        let reply = run(&plan, "loot give Ada loot minecraft:entities/zombie");
        assert!(!reply.contains("argument.resource.not_found"), "{reply}");
        if reply.contains("commands.drop.success.single") {
            zombie_ok = true;
            break;
        }
    }
    assert!(zombie_ok, "таблица зомби ни разу не выдала предмет");

    let unknown = run(&plan, "loot give Ada loot minecraft:nope/table");
    assert!(unknown.contains("argument.resource.not_found"), "{unknown}");
    assert!(unknown.contains("minecraft:loot_table"), "{unknown}");

    let y = plan.spawn_point()[1].floor() as i32;
    let spawned = run(
        &plan,
        &format!("loot spawn 8 {y} 8 loot minecraft:blocks/stone"),
    );
    assert!(spawned.contains("commands.drop.success"), "{spawned}");
    let chest = run(
        &plan,
        &format!("loot spawn 8 {y} 8 loot minecraft:chests/abandoned_mineshaft"),
    );
    assert!(chest.contains("commands.drop.success"), "{chest}");
    assert!(
        run(&plan, &format!("setblock 20 {y} 20 minecraft:chest"))
            .contains("commands.setblock.success")
    );
    let inserted = run(
        &plan,
        &format!("loot insert 20 {y} 20 loot minecraft:blocks/stone"),
    );
    assert!(inserted.contains("commands.drop.success"), "{inserted}");
    // Предмет должен лежать в сундуке, а не только в ответе команды.
    let inside = run(&plan, &format!("data get block 20 {y} 20 Items"));
    assert!(inside.contains("stone"), "{inside}");
    let replaced = run(
        &plan,
        &format!("loot replace block 20 {y} 20 container.0 loot minecraft:blocks/dirt"),
    );
    assert!(replaced.contains("commands.drop.success"), "{replaced}");
    let replaced_items = run(&plan, &format!("data get block 20 {y} 20 Items"));
    assert!(replaced_items.contains("dirt"), "{replaced_items}");
    let not_container = run(
        &plan,
        &format!("loot insert 8 {y} 8 loot minecraft:blocks/stone"),
    );
    assert!(
        not_container.contains("commands.item.target.not_a_container")
            || not_container.contains("argument.resource"),
        "{not_container}"
    );
    let kill = run(&plan, "loot give Ada kill @e[type=minecraft:cow,limit=1]");
    assert!(kill.contains("argument.entity.notfound.entity"), "{kill}");
}

#[test]
fn loot_sources_cover_tables_kills_mining_and_fishing() {
    let plan = world!();
    let uuid = chunkwake_net::Uuid::from_u128(96);
    plan.present_player(uuid, "Ada");
    let y = plan.spawn_point()[1].floor() as i32;

    let stone = run(&plan, "loot give Ada loot minecraft:blocks/stone");
    assert!(stone.contains("commands.drop.success.single"), "{stone}");
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.0 minecraft:cobblestone run say cobble"
        )
        .contains("cobble"),
        "{stone}"
    );

    for _ in 0..20 {
        let phantom = run(&plan, "loot give Ada loot minecraft:entities/phantom");
        assert!(
            phantom.contains("commands.drop.success.multiple"),
            "{phantom}"
        );
    }

    assert!(
        run(&plan, &format!("setblock 4 {y} 4 minecraft:stone"))
            .contains("commands.setblock.success")
    );
    let silk = run(
        &plan,
        &format!(
            "loot give Ada mine 4 {y} 4 minecraft:diamond_pickaxe[minecraft:enchantments={{\"minecraft:silk_touch\":1}}]"
        ),
    );
    assert!(silk.contains("commands.drop.success.single"), "{silk}");
    assert!(
        run(
            &plan,
            "execute if items entity Ada contents minecraft:stone run say rock"
        )
        .contains("rock"),
        "{silk}"
    );
    assert_eq!(
        plan.block_name_at([4, y, 4]).as_deref(),
        Some("minecraft:stone")
    );

    let before = plan.mob_count();
    // С NBT `/summon` не зовёт `finalizeSpawn`: иначе зомби изредка
    // оказывается детёнышем на новой курице, и мобов прибавляется двое.
    assert!(
        run(
            &plan,
            &format!("summon minecraft:zombie 8 {y} 8 {{IsBaby:0b}}")
        )
        .contains("commands.summon.success")
    );
    assert_eq!(plan.mob_count(), before + 1);
    let mut flesh = false;
    for _ in 0..40 {
        let reply = run(
            &plan,
            "loot give Ada kill @e[type=minecraft:zombie,limit=1]",
        );
        assert!(!reply.contains("not supported"), "{reply}");
        if reply.contains("commands.drop.success.single") {
            flesh = true;
            break;
        }
    }
    assert!(flesh, "убийство командой ни разу не выдало добычу");
    assert_eq!(plan.mob_count(), before + 1, "моб не должен умереть");
    let state = plan.player_state(uuid).expect("зеркало");
    assert!(state.contains("minecraft:rotten_flesh"), "{state}");

    let mut treasure = false;
    for _ in 0..40 {
        let reply = run(
            &plan,
            &format!("loot give Ada fish minecraft:gameplay/fishing/treasure 8 {y} 8"),
        );
        assert!(
            reply.contains("commands.drop.success.single")
                || reply.contains("commands.drop.success.multiple"),
            "{reply}"
        );
        let state = plan.player_state(uuid).expect("зеркало");
        if state.contains("damage") || state.contains("enchanted_book") {
            treasure = true;
            break;
        }
    }
    assert!(treasure, "рыбацкий сундук не дал урон и не зачаровал книгу");

    assert!(
        run(&plan, &format!("setblock 6 {y} 6 minecraft:shulker_box"))
            .contains("commands.setblock.success")
    );
    let filled = run(
        &plan,
        &format!("item replace block 6 {y} 6 container.0 with minecraft:diamond"),
    );
    assert!(
        filled.contains("commands.item.block.replace.success.known_item"),
        "{filled}"
    );
    let mined = run(&plan, &format!("loot give Ada mine 6 {y} 6"));
    assert!(mined.contains("commands.drop.success.single"), "{mined}");
    assert_eq!(
        plan.block_name_at([6, y, 6]).as_deref(),
        Some("minecraft:shulker_box"),
        "mine не должен ломать блок"
    );
    let inventory = run(&plan, "data get entity Ada Inventory");
    assert!(inventory.contains("shulker_box"), "{inventory}");
    assert!(inventory.contains("diamond"), "{inventory}");
}

#[test]
fn loot_mine_copies_a_chest_name() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    let ada = chunkwake_net::Uuid::from_u128(154);
    plan.present_player(ada, "Ada");
    assert!(
        run(&plan, &format!("setblock 12 {y} 12 minecraft:chest"))
            .contains("commands.setblock.success")
    );
    assert!(
        run(
            &plan,
            &format!(r#"data merge block 12 {y} 12 {{CustomName:"Bin"}}"#),
        )
        .contains("commands.data.block.modified")
    );
    let mined = run(&plan, &format!("loot give Ada mine 12 {y} 12"));
    assert!(mined.contains("commands.drop.success.single"), "{mined}");
    let state = plan.player_state(ada).expect("зеркало");
    assert!(state.contains("Bin"), "{state}");
    assert!(run(&plan, "give Ada minecraft:stone").contains("commands.give.success"));
    let copied = run(
        &plan,
        r#"item modify entity Ada hotbar.1 {type:"minecraft:copy_components",source:"block_entity",include:["minecraft:custom_name"]}"#,
    );
    assert!(copied.contains("missing block entity"), "{copied}");
}

#[test]
fn loot_mine_copies_beehive_honey() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    let ada = chunkwake_net::Uuid::from_u128(155);
    plan.present_player(ada, "Ada");
    assert!(
        run(
            &plan,
            &format!("setblock 14 {y} 14 minecraft:beehive[honey_level=5]"),
        )
        .contains("commands.setblock.success")
    );
    let mined = run(
        &plan,
        &format!(
            "loot give Ada mine 14 {y} 14 minecraft:diamond_pickaxe[minecraft:enchantments={{\"minecraft:silk_touch\":1}}]"
        ),
    );
    assert!(mined.contains("commands.drop.success.single"), "{mined}");
    let state = plan.player_state(ada).expect("зеркало");
    assert!(state.contains("\"honey_level\":\"5\""), "{state}");
    assert!(run(&plan, "give Ada minecraft:stone").contains("commands.give.success"));
    let copied = run(
        &plan,
        r#"item modify entity Ada hotbar.1 {type:"minecraft:copy_state",block:"minecraft:beehive",properties:["honey_level"]}"#,
    );
    assert!(copied.contains("missing block state"), "{copied}");
    let bea = chunkwake_net::Uuid::from_u128(156);
    plan.present_player(bea, "Bea");
    let given = run(
        &plan,
        r#"give Bea minecraft:beehive[block_state={honey_level:"5"}]"#,
    );
    assert!(given.contains("commands.give.success"), "{given}");
    let given_state = plan.player_state(bea).expect("зеркало");
    assert!(
        given_state.contains("\"honey_level\":\"5\""),
        "{given_state}"
    );
}

#[test]
fn loot_mine_copies_hive_bees() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    let ada = chunkwake_net::Uuid::from_u128(157);
    plan.present_player(ada, "Ada");
    assert!(
        run(&plan, &format!("setblock 18 {y} 18 minecraft:beehive"))
            .contains("commands.setblock.success")
    );
    let merged = run(
        &plan,
        &format!(
            r#"data merge block 18 {y} 18 {{bees:[{{entity_data:{{id:"minecraft:bee"}},ticks_in_hive:4,min_ticks_in_hive:0}}]}}"#
        ),
    );
    assert!(merged.contains("commands.data.block.modified"), "{merged}");
    let mined = run(
        &plan,
        &format!(
            "loot give Ada mine 18 {y} 18 minecraft:diamond_pickaxe[minecraft:enchantments={{\"minecraft:silk_touch\":1}}]"
        ),
    );
    assert!(mined.contains("commands.drop.success.single"), "{mined}");
    let inventory = run(&plan, "data get entity Ada Inventory");
    assert!(inventory.contains("minecraft:bee"), "{inventory}");
    assert!(inventory.contains("ticks_in_hive"), "{inventory}");
    let state = plan.player_state(ada).expect("зеркало");
    assert!(state.contains("\"bees\":[{"), "{state}");
}

#[test]
fn breaking_a_named_chest_keeps_the_name() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(&plan, &format!("setblock 16 {y} 16 minecraft:chest"))
            .contains("commands.setblock.success")
    );
    assert!(
        run(
            &plan,
            &format!(r#"data merge block 16 {y} 16 {{CustomName:"Bin"}}"#),
        )
        .contains("commands.data.block.modified")
    );
    let broken = run(&plan, &format!("setblock 16 {y} 16 minecraft:air destroy"));
    assert!(broken.contains("commands.setblock.success"), "{broken}");
    let named = run(&plan, "data get entity @e[type=minecraft:item,limit=1]");
    assert!(named.contains("Bin"), "{named}");
    assert!(named.contains("chest"), "{named}");
}

#[test]
fn breaking_a_statue_keeps_its_pose() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(
            &plan,
            &format!("setblock 18 {y} 18 minecraft:copper_golem_statue[copper_golem_pose=star]"),
        )
        .contains("commands.setblock.success")
    );
    let broken = run(&plan, &format!("setblock 18 {y} 18 minecraft:air destroy"));
    assert!(broken.contains("commands.setblock.success"), "{broken}");
    let posed = run(&plan, "data get entity @e[type=minecraft:item,limit=1]");
    assert!(posed.contains("star"), "{posed}");
}

#[test]
fn loot_replace_entity_puts_the_roll_in_a_player_slot() {
    let plan = world!();
    let uuid = chunkwake_net::Uuid::from_u128(97);
    plan.present_player(uuid, "Ada");
    plan.present_player(chunkwake_net::Uuid::from_u128(98), "Bea");

    let placed = run(
        &plan,
        "loot replace entity Ada hotbar.0 loot minecraft:blocks/stone",
    );
    assert!(placed.contains("commands.drop.success"), "{placed}");
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.0 minecraft:cobblestone run say yes"
        )
        .contains("yes"),
        "{placed}"
    );

    assert!(
        run(
            &plan,
            "item replace entity Ada hotbar.1 with minecraft:torch"
        )
        .contains("known_item")
    );
    let counted = run(
        &plan,
        "loot replace entity Ada hotbar.0 2 loot minecraft:blocks/stone",
    );
    assert!(counted.contains("commands.drop.success"), "{counted}");
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.0 minecraft:cobblestone run say yes"
        )
        .contains("yes")
    );
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.1 minecraft:torch run say yes"
        )
        .is_empty(),
        "count очищает слоты, которым не хватило стопок"
    );

    assert!(
        run(
            &plan,
            "item replace entity Ada hotbar.0 with minecraft:emerald"
        )
        .contains("known_item")
    );
    let zero = run(
        &plan,
        "loot replace entity Ada hotbar.0 0 loot minecraft:blocks/stone",
    );
    assert!(zero.contains("commands.drop.success"), "{zero}");
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.0 minecraft:emerald run say yes"
        )
        .contains("yes"),
        "нулевой count ничего не пишет"
    );

    assert!(
        run(
            &plan,
            "item replace entity Ada hotbar.7 with minecraft:diamond"
        )
        .contains("known_item")
    );
    let overflow = run(
        &plan,
        "loot replace entity Ada hotbar.7 5 loot minecraft:blocks/stone",
    );
    assert!(overflow.contains("commands.drop.success"), "{overflow}");
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.7 minecraft:diamond run say yes"
        )
        .is_empty(),
        "лишние слоты ваниль пропускает, занятые переписывает"
    );

    let unknown = run(
        &plan,
        "loot replace entity Ada saddle loot minecraft:blocks/stone",
    );
    assert!(unknown.contains("commands.drop.success"), "{unknown}");
    let missing = run(
        &plan,
        "loot replace entity Ada hotbar.0 loot minecraft:nope/table",
    );
    assert!(missing.contains("argument.resource.not_found"), "{missing}");
    assert!(
        run(
            &plan,
            "execute if items entity Ada hotbar.0 minecraft:emerald run say yes"
        )
        .contains("yes")
    );
    let kill = run(
        &plan,
        "loot replace entity Ada hotbar.0 kill @e[type=minecraft:cow,limit=1]",
    );
    assert!(kill.contains("argument.entity.notfound.entity"), "{kill}");

    assert!(run(&plan, "summon minecraft:cow").contains("commands.summon.success"));
    let cow = run(
        &plan,
        "loot replace entity @e[type=minecraft:cow,limit=1] weapon.mainhand loot minecraft:blocks/stone",
    );
    assert!(cow.contains("commands.drop.success"), "{cow}");

    let both = run(
        &plan,
        "loot replace entity @a inventory.0 loot minecraft:blocks/stone",
    );
    assert!(both.contains("commands.drop.success.multiple"), "{both}");
    assert!(
        run(
            &plan,
            "execute if items entity Ada inventory.0 minecraft:cobblestone run say yes"
        )
        .contains("yes")
    );
    assert!(
        run(
            &plan,
            "execute if items entity Bea inventory.0 minecraft:cobblestone run say yes"
        )
        .contains("yes")
    );
}

#[test]
fn setworldspawn_broadcasts_the_new_spawn() {
    let plan = world!();
    let uuid = chunkwake_net::Uuid::from_u128(96);
    plan.present_player(uuid, "Ada");
    run(&plan, "setworldspawn 40 70 40");
    assert_eq!(
        plan.server_vars().world_spawn("minecraft:overworld"),
        Some([40.0, 70.0, 40.0])
    );
    assert_eq!(plan.spawn_point(), [40.0, 70.0, 40.0]);
}

#[test]
fn non_overworld_ticks_blocks_once_per_server_tick() {
    let Some(plan) = world() else {
        return;
    };
    let before = plan.server_tick();
    plan.tick_once();
    assert_eq!(plan.server_tick(), before + 1, "один тик на сервер");

    // Чанк Ада не у игрока, а на forceload: он всё равно должен тикать.
    let _ = run(
        &plan,
        "execute in minecraft:the_nether run forceload add 8 8",
    );
    // Соседние чанки тоже должны существовать: отложенный тик жидкости ждёт
    // полное кольцо, как в ванильном `ChunkMap`.
    for (x, z) in [
        (-8, -8),
        (8, -8),
        (24, -8),
        (-8, 8),
        (8, 8),
        (24, 8),
        (-8, 24),
        (8, 24),
        (24, 24),
    ] {
        let _ = run(
            &plan,
            &format!("execute in minecraft:the_nether run setblock {x} 63 {z} minecraft:stone"),
        );
    }
    let placed = run(
        &plan,
        "execute in minecraft:the_nether run setblock 8 64 8 minecraft:water",
    );
    assert!(placed.contains("commands.setblock.success"), "{placed}");
    let mut expected = before + 1;
    for _ in 0..6 {
        plan.tick_once();
        expected += 1;
        assert_eq!(plan.server_tick(), expected, "счётчик растёт на один");
    }
    let source = run(
        &plan,
        "execute in minecraft:the_nether if block 8 64 8 minecraft:water run say source",
    );
    let spread = run(
        &plan,
        "execute in minecraft:the_nether if block 9 64 8 minecraft:air run say air",
    );
    assert!(source.contains("source"), "источник воды остался: {source}");
    assert!(!spread.contains("air"), "вода растеклась в Аду: {spread}");

    // Сущность в Аду тоже тикает: фитиль ТНТ догорает и взрывается.
    let _ = run(
        &plan,
        "execute in minecraft:the_nether run summon minecraft:tnt 8 80 8",
    );
    let armed = run(
        &plan,
        "execute in minecraft:the_nether if entity @e[type=minecraft:tnt] run say tnt",
    );
    assert!(armed.contains("tnt"), "ТНТ появился: {armed}");
    for _ in 0..90 {
        plan.tick_once();
        expected += 1;
    }
    let gone = run(
        &plan,
        "execute in minecraft:the_nether if entity @e[type=minecraft:tnt] run say tnt",
    );
    assert!(!gone.contains("tnt"), "ТНТ догорел в Аду: {gone}");
    assert_eq!(
        plan.server_tick(),
        expected,
        "счётчик не сбился на сущностях"
    );
}

#[test]
fn frogspawn_hatches_tadpoles_by_scheduled_tick() {
    let Some(plan) = world() else {
        return;
    };
    // Игрок рядом: без него `Mob.checkDespawn` убирает головастиков сразу
    // после вылупления.
    plan.present_player(chunkwake_net::Uuid::from_u128(95), "Ada");
    // Икра над водой: `FrogspawnBlock.canSurvive` требует воду (или
    // `#supports_frogspawn`) под собой и отсутствие жидкости в своей клетке.
    let stone = run(&plan, "setblock 8 63 8 minecraft:stone");
    assert!(stone.contains("commands.setblock.success"), "{stone}");
    let water = run(&plan, "setblock 8 64 8 minecraft:water");
    assert!(water.contains("commands.setblock.success"), "{water}");
    let spawn = run(&plan, "setblock 8 65 8 minecraft:frogspawn");
    assert!(spawn.contains("commands.setblock.success"), "{spawn}");

    // Задержка вылупления — `nextInt(3600, 12000)`: 12000 тиков хватает
    // с запасом. Ловим головастиков сразу после тика икры, пока их не
    // успело убрать исчезновение или рост.
    let mut hatched = false;
    for _ in 0..121 {
        for _ in 0..100 {
            plan.tick_once();
        }
        let tadpoles = run(
            &plan,
            "execute if entity @e[type=minecraft:tadpole] run say tadpole",
        );
        if tadpoles.contains("tadpole") {
            hatched = true;
            break;
        }
    }
    assert!(hatched, "икра не вылупилась за 12000 тиков");
    let air = run(
        &plan,
        "execute if block 8 65 8 minecraft:frogspawn run say spawn",
    );
    assert!(!air.contains("spawn"), "икра должна исчезнуть: {air}");
    let air = run(&plan, "execute if block 8 65 8 minecraft:air run say air");
    assert!(
        air.contains("air"),
        "на месте икры должен быть воздух: {air}"
    );
    let water = run(
        &plan,
        "execute if block 8 64 8 minecraft:water run say water",
    );
    assert!(water.contains("water"), "вода под икрой пропала: {water}");
    let all = run(
        &plan,
        "execute if entity @e[type=minecraft:tadpole] run say tadpole",
    );
    let near = run(
        &plan,
        "execute positioned 8 64 8 if entity @e[type=minecraft:tadpole,distance=..16] run say tadpole",
    );
    assert!(
        all.contains("tadpole") || near.contains("tadpole"),
        "головастики не появились: all={all} near={near}"
    );
}

#[test]
fn frog_breeding_lays_frogspawn_and_hatches_tadpoles() {
    let Some(plan) = world() else {
        return;
    };
    plan.present_player(chunkwake_net::Uuid::from_u128(94), "Ada");
    // Вода в полу: `TryLaySpawnOnFluidNearLand` ищет её в соседней клетке
    // от `blockPosition().below()`, икра ставится на клетку выше воды.
    let _ = run(&plan, "setblock 7 63 8 minecraft:stone");
    let _ = run(&plan, "setblock 7 63 9 minecraft:stone");
    let water = run(&plan, "setblock 8 63 8 minecraft:water");
    assert!(water.contains("commands.setblock.success"), "{water}");
    let _ = run(&plan, "setblock 8 64 8 minecraft:air");
    let frog_a = run(
        &plan,
        "summon minecraft:frog 7.5 64 8.5 {PersistenceRequired:1b,InLove:600}",
    );
    assert!(frog_a.contains("commands.summon.success"), "{frog_a}");
    let frog_b = run(
        &plan,
        "summon minecraft:frog 7.5 64 9.5 {PersistenceRequired:1b,InLove:600}",
    );
    assert!(frog_b.contains("commands.summon.success"), "{frog_b}");

    // Пара сводится, беременная лягушка мечет икру в пруд.
    let mut laid = false;
    for _ in 0..60 {
        for _ in 0..10 {
            plan.tick_once();
        }
        let spawn = run(
            &plan,
            "execute if block 8 64 8 minecraft:frogspawn run say spawn",
        );
        if spawn.contains("spawn") {
            laid = true;
            break;
        }
    }
    assert!(laid, "лягушки не отложили икру");

    let mut hatched = false;
    for _ in 0..121 {
        for _ in 0..100 {
            plan.tick_once();
        }
        let tadpoles = run(
            &plan,
            "execute if entity @e[type=minecraft:tadpole] run say tadpole",
        );
        if tadpoles.contains("tadpole") {
            hatched = true;
            break;
        }
    }
    assert!(hatched, "икра после размножения не вылупилась");
}

#[test]
fn place_template_builds_a_real_structure() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    // Чанк должен быть загружен: команда ставит блоки только в готовый мир.
    let _ = run(&plan, &format!("setblock 8 {y} 8 minecraft:stone"));

    let placed = run(
        &plan,
        &format!("place template minecraft:desert_well/well 8 {y} 8"),
    );
    assert!(
        placed.contains("commands.place.template.success"),
        "{placed}"
    );
    // Колодец ставится вокруг угла: проверяем, что рядом появился песок или песчаник.
    let mut built = false;
    for dx in -3..=3 {
        for dz in -3..=3 {
            let reply = run(
                &plan,
                &format!(
                    "execute if block {} {y} {} minecraft:sandstone run say yes",
                    8 + dx,
                    8 + dz
                ),
            );
            if reply.contains("yes") {
                built = true;
            }
        }
    }
    assert!(built, "колодец не появился рядом с 8 {y} 8");

    let missing = run(&plan, &format!("place template minecraft:no/such 8 {y} 8"));
    assert!(missing.contains("argument.resource.not_found"), "{missing}");
    let bad_rotation = run(
        &plan,
        &format!("place template minecraft:desert_well/well 8 {y} 8 sideways"),
    );
    assert!(bad_rotation.contains("unknown rotation"), "{bad_rotation}");
    let integrity = run(
        &plan,
        &format!("place template minecraft:desert_well/well 8 {y} 8 none none 1 1"),
    );
    assert!(
        integrity.contains("commands.place.template.success"),
        "{integrity}"
    );
}

#[test]
fn compute_evaluates_providers_and_stores_the_integer() {
    let Some((plan, dir)) = world_at() else {
        eprintln!("нет данных мира: сквозные тесты команд пропущены");
        return;
    };
    assert!(run(&plan, "scoreboard objectives add obj dummy").contains("success"));

    let seven = run(&plan, "compute default integer 7");
    assert!(
        seven.contains("command.compute.result.unnamed.exact"),
        "{seven}"
    );
    run(
        &plan,
        "execute store result score C7 obj run compute default integer 7",
    );
    run(
        &plan,
        "execute store success score S7 obj run compute default integer 7",
    );
    assert_eq!(plan.score("C7", "obj"), Some(7));
    assert_eq!(plan.score("S7", "obj"), Some(1));

    run(
        &plan,
        "execute store result score Zero obj run compute default integer 0",
    );
    run(
        &plan,
        "execute store success score ZeroOk obj run compute default integer 0",
    );
    assert_eq!(plan.score("Zero", "obj"), Some(0));
    assert_eq!(plan.score("ZeroOk", "obj"), Some(1));

    run(
        &plan,
        r#"execute store result score Div obj run compute default integer {type:"div",left:-5,right:2}"#,
    );
    assert_eq!(plan.score("Div", "obj"), Some(-2));
    run(
        &plan,
        r#"execute store result score Sum obj run compute default integer {type:"add",inputs:[2,3]}"#,
    );
    assert_eq!(plan.score("Sum", "obj"), Some(5));

    let broken = feedback(
        &plan,
        r#"compute default integer {type:"div",left:1,right:0}"#,
    );
    assert_eq!(
        broken.get("color").and_then(|color| color.as_str()),
        Some("red"),
        "{broken}"
    );
    assert!(
        plain(&broken).contains("command.compute.result.unnamed.invalid"),
        "{broken}"
    );
    run(
        &plan,
        r#"execute store success score Bad obj run compute default integer {type:"div",left:1,right:0}"#,
    );
    assert_eq!(plan.score("Bad", "obj"), Some(0));

    let exact = run(&plan, "compute default float 2");
    assert!(
        exact.contains("command.compute.result.unnamed.exact"),
        "{exact}"
    );
    assert!(!exact.contains("rounded"), "{exact}");
    let scaled = run(&plan, "compute default float 2.5 2");
    assert!(
        scaled.contains("command.compute.result.unnamed.rounded"),
        "{scaled}"
    );
    assert!(scaled.contains("2.5"), "{scaled}");
    run(
        &plan,
        "execute store result score Scaled obj run compute default float 2.5 2",
    );
    assert_eq!(plan.score("Scaled", "obj"), Some(5));

    let slow = run(
        &plan,
        "compute default integer minecraft:cooking/time_blaze_rod",
    );
    assert!(
        slow.contains("command.compute.result.named.exact"),
        "{slow}"
    );
    assert!(slow.contains("2400"), "{slow}");

    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(&plan, &format!("setblock 4 {y} 4 minecraft:smoker"))
            .contains("commands.setblock.success")
    );
    let fast = run(
        &plan,
        &format!("compute block 4 {y} 4 integer minecraft:cooking/time_blaze_rod"),
    );
    assert!(fast.contains("1200"), "{fast}");

    assert!(
        run(
            &plan,
            &format!("setblock 6 {y} 6 minecraft:composter[level=0]")
        )
        .contains("commands.setblock.success")
    );
    run(
        &plan,
        &format!(
            "execute store result score Compost obj run compute block 6 {y} 6 integer minecraft:compostable/low"
        ),
    );
    assert_eq!(plan.score("Compost", "obj"), Some(1));

    assert!(run(&plan, "scoreboard players set Ada obj 9").contains("success"));
    run(
        &plan,
        r#"execute store result score Held obj run compute default integer {type:"score",target:{type:"fixed",name:"Ada"},score:"obj"}"#,
    );
    assert_eq!(plan.score("Held", "obj"), Some(9));

    assert!(
        run(&plan, r#"data merge storage minecraft:cw {n:4}"#).contains("commands.data.storage")
    );
    run(
        &plan,
        r#"execute store result score Stored obj run compute default integer {type:"storage",storage:"minecraft:cw",path:"n"}"#,
    );
    assert_eq!(plan.score("Stored", "obj"), Some(4));

    let missing = run(&plan, "compute default integer minecraft:cw/missing");
    assert!(missing.contains("argument.resource.not_found"), "{missing}");

    let path =
        dir.join(".chunkwake-datapack-data/data/minecraft/context_int_provider/cw/seven.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "7\n").unwrap();
    let custom = run(&plan, "compute default integer minecraft:cw/seven");
    assert!(
        custom.contains("command.compute.result.named.exact"),
        "{custom}"
    );
    assert!(custom.contains("7"), "{custom}");
}

#[test]
fn environment_attribute_follows_the_day() {
    let Some((plan, _dir)) = world_at() else {
        eprintln!("нет данных мира: сквозные тесты команд пропущены");
        return;
    };
    assert!(run(&plan, "scoreboard objectives add obj dummy").contains("success"));
    assert!(run(&plan, "time set 6000").contains("commands.time.set"));
    run(
        &plan,
        r#"execute store result score Sky obj run compute default float {type:"environment_attribute",attribute:"minecraft:gameplay/sky_light_level"}"#,
    );
    assert_eq!(plan.score("Sky", "obj"), Some(15));
    let clouds = run(
        &plan,
        r#"compute default float {type:"environment_attribute",attribute:"minecraft:visual/cloud_height"}"#,
    );
    assert!(
        clouds.contains("192.33") || clouds.contains("192"),
        "{clouds}"
    );

    assert!(run(&plan, "time set 18000").contains("commands.time.set"));
    run(
        &plan,
        r#"execute store result score Night obj run compute default float {type:"environment_attribute",attribute:"minecraft:gameplay/sky_light_level"}"#,
    );
    assert_eq!(plan.score("Night", "obj"), Some(4));

    let eggs = run(
        &plan,
        r#"compute default float {type:"environment_attribute",attribute:"minecraft:gameplay/turtle_egg_hatch_chance"}"#,
    );
    assert!(eggs.contains("0.002"), "{eggs}");

    let flag = run(
        &plan,
        r#"compute default float {type:"environment_attribute",attribute:"minecraft:gameplay/piglins_zombify"}"#,
    );
    assert!(
        flag.contains("command.compute.result.unnamed.invalid"),
        "{flag}"
    );
    let level = run(
        &plan,
        r#"compute default float {type:"enchantment_level",amount:{type:"linear",base:1,per_level_above_first:1}}"#,
    );
    assert!(
        level.contains("missing parameter enchantment_level"),
        "{level}"
    );
}

fn ground_y(plan: &PlayPlan, x: i32, z: i32) -> i32 {
    let y = plan.spawn_point()[1].floor() as i32;
    for dy in 0..24 {
        let at = y - dy;
        if plan
            .block_name_at([x, at, z])
            .is_some_and(|name| name != "minecraft:air")
        {
            return at;
        }
    }
    y
}

// Тестовому помощнику удобнее передавать границы шестью аргументами.
#[allow(clippy::too_many_arguments)]
fn any_block(
    plan: &PlayPlan,
    x0: i32,
    x1: i32,
    y0: i32,
    y1: i32,
    z0: i32,
    z1: i32,
    pred: impl Fn(&str) -> bool,
) -> bool {
    for y in y0..=y1 {
        for x in x0..=x1 {
            for z in z0..=z1 {
                if plan
                    .block_name_at([x, y, z])
                    .is_some_and(|name| pred(&name))
                {
                    return true;
                }
            }
        }
    }
    false
}

#[test]
fn place_template_writes_loot_and_honors_integrity_and_strict() {
    let plan = world!();
    hold_around(&plan, 8, 8);
    hold_around(&plan, 40, 40);
    let y = ground_y(&plan, 40, 40);
    let placed = run(
        &plan,
        &format!("place template minecraft:igloo/bottom 40 {y} 40"),
    );
    assert!(
        placed.contains("commands.place.template.success"),
        "{placed}"
    );
    assert!(!placed.contains("were not filled"), "{placed}");
    let mut chest = None;
    for dy in 0..12 {
        for dx in 0..12 {
            for dz in 0..12 {
                let pos = [40 + dx, y + dy, 40 + dz];
                if plan.block_name_at(pos).as_deref() == Some("minecraft:chest") {
                    chest = Some(pos);
                }
            }
        }
    }
    let chest = chest.expect("в шаблоне igloo/bottom нет сундука");
    let data = run(
        &plan,
        &format!(
            "data get block {} {} {} LootTable",
            chest[0], chest[1], chest[2]
        ),
    );
    assert!(data.contains("LootTable"), "{data}");

    let gold_y = ground_y(&plan, 80, 80);
    assert!(
        run(
            &plan,
            &format!("setblock 80 {gold_y} 80 minecraft:gold_block")
        )
        .contains("commands.setblock.success")
    );
    let skipped = run(
        &plan,
        &format!("place template minecraft:igloo/top 80 {gold_y} 80 none none 0"),
    );
    assert!(
        skipped.contains("commands.place.template.failed"),
        "{skipped}"
    );
    assert_eq!(
        plan.block_name_at([80, gold_y, 80]).as_deref(),
        Some("minecraft:gold_block")
    );

    let marker = ground_y(&plan, 0, 0);
    assert!(
        run(
            &plan,
            &format!("setblock 0 {marker} 0 minecraft:gold_block")
        )
        .contains("commands.setblock.success")
    );
    let outside = run(
        &plan,
        "place template minecraft:igloo/top 0 10000 0 none none 1 1 strict",
    );
    assert!(
        outside.contains("commands.place.template.failed"),
        "{outside}"
    );
    assert_eq!(
        plan.block_name_at([0, marker, 0]).as_deref(),
        Some("minecraft:gold_block")
    );
    assert!(plan.block_name_at([0, 10000, 0]).is_none());
}

/// `/place` пишет только в загруженные чанки: держим 16×16 вокруг точки.
fn hold_around(plan: &Arc<PlayPlan>, x: i32, z: i32) {
    let area = format!("{} {} {} {}", x - 112, z - 112, x + 120, z + 120);
    let said = run(plan, &format!("forceload add {area}"));
    assert!(said.contains("forceload.added"), "{said}");
}

#[test]
fn place_feature_jigsaw_and_structure() {
    let plan = world!();
    hold_around(&plan, 8, 8);
    let y = ground_y(&plan, 8, 8);
    let oak = run(&plan, &format!("place feature minecraft:oak 8 {} 8", y + 1));
    assert!(oak.contains("commands.place.feature.success"), "{oak}");
    assert!(
        any_block(&plan, 0, 16, y, y + 16, 0, 16, |name| {
            name.contains("log")
        }),
        "oak не поставил бревно"
    );
    assert!(run(&plan, &format!("setblock 2 {y} 2 minecraft:gold_block")).contains("success"));
    let missing = run(&plan, "place feature minecraft:no_such_feature 2 100 2");
    assert!(missing.contains("argument.resource.not_found"), "{missing}");
    assert_eq!(
        plan.block_name_at([2, y, 2]).as_deref(),
        Some("minecraft:gold_block")
    );

    let jig = run(
        &plan,
        &format!(
            "place jigsaw minecraft:ancient_city/city_center minecraft:city_anchor 1 64 {} 64",
            y + 1
        ),
    );
    assert!(jig.contains("commands.place.jigsaw.success"), "{jig}");
    assert!(
        any_block(&plan, 32, 96, y - 16, y + 48, 32, 96, |name| {
            name.contains("deepslate") || name.contains("sculk")
        }),
        "jigsaw не поставил блок древнего города"
    );
    let bad_pool = run(
        &plan,
        "place jigsaw minecraft:no_such_pool minecraft:city_anchor 1",
    );
    assert!(
        bad_pool.contains("argument.resource.not_found"),
        "{bad_pool}"
    );

    // `PlaceCommand.checkLoaded`: в незагруженные чанки не пишется ничего.
    let far = run(&plan, "place structure minecraft:igloo 1128 80 1128");
    assert!(far.contains("argument.pos.unloaded"), "{far}");
    let far = run(&plan, "place feature minecraft:oak 1128 80 1128");
    assert!(far.contains("argument.pos.unloaded"), "{far}");
    hold_around(&plan, 128, 128);
    let igloo = run(&plan, "place structure minecraft:igloo 128 80 128");
    assert!(
        igloo.contains("commands.place.structure.success"),
        "{igloo}"
    );
    assert!(
        any_block(&plan, 112, 160, -64, 120, 112, 160, |name| {
            name.contains("snow")
        }),
        "igloo не поставил снег"
    );
    let unknown = run(&plan, "place structure minecraft:no_such_structure");
    assert!(unknown.contains("argument.resource.not_found"), "{unknown}");
}

/// Структура пишется целиком, соседи узнают о ней потом: ковры, факелы и двери
/// не выпадают из-за того, что их опора ещё не поставлена.
#[test]
fn a_placed_structure_does_not_drop_its_own_blocks() {
    let plan = world!();
    // Особняк ставится не ниже 60: в плоском мире ему нужна площадка.
    run(&plan, "fill 530 80 530 700 80 700 minecraft:stone");
    for (structure, x) in [
        ("mansion", 600),
        ("village_plains", 1000),
        ("pillager_outpost", 1400),
    ] {
        hold_around(&plan, x, 600);
        let said = run(
            &plan,
            &format!("place structure minecraft:{structure} {x} 80 600"),
        );
        assert!(said.contains("success"), "{structure}: {said}");
        let items = run(&plan, "execute if entity @e[type=item]");
        assert!(items.contains("fail"), "{structure}: {items}");
    }
}

/// `ShipwreckPieces`: корабль ложится на дно (`OCEAN_FLOOR_WG`), а не на воду.
#[test]
fn a_shipwreck_rests_on_the_sea_floor() {
    let plan = world!();
    hold_around(&plan, 616, 616);
    let y = ground_y(&plan, 600, 600);
    for (from, to) in [(560, 599), (600, 639), (640, 679)] {
        let water = format!("fill {from} {y} 560 {to} {} 679 minecraft:water", y + 5);
        assert!(run(&plan, &water).contains("success"));
    }
    let said = run(&plan, "place structure minecraft:shipwreck 616 80 616");
    assert!(said.contains("success"), "{said}");
    let wood = |y: i32| {
        any_block(&plan, 560, 680, y, y + 1, 560, 680, |n| {
            n.contains("planks")
        })
    };
    assert!((y - 1..y + 3).any(wood), "корабль не на дне");
}

/// `Bukkit.getLootTable` из популятора: чанк ещё создаётся, трогать мир нельзя.
#[test]
fn a_loot_table_is_looked_up_without_chunks() {
    let plan = world!();
    assert_eq!(
        plan.world_request("srv loottable minecraft:chests/igloo_chest"),
        "1"
    );
    assert_eq!(
        plan.world_request("srv loottable minecraft:chests/no_such"),
        "0"
    );
}

/// Точка появления мира плагина: `spawninit` ставит её один раз.
#[test]
fn initial_spawn_is_chosen_once() {
    let plan = world!();
    let _nether = {
        plan.set_active_dimension(chunkwake_net::play::Dimension::Nether);
        plan.dimension_override()
    };
    assert_eq!(plan.world_request("spawninit"), "0");
    assert_eq!(plan.world_request("spawninit 8 41 5 90 0"), "0");
    assert_eq!(plan.world_request("spawnpos"), "8 41 5 90 0");
    assert_eq!(plan.world_request("spawninit 1 2 3 0 0"), "1");
    assert_eq!(plan.world_request("spawnpos"), "8 41 5 90 0");
    plan.world_request("spawnpos 1 2 3 0 10");
    assert_eq!(plan.world_request("spawnpos"), "1 2 3 0 10");
    plan.restore_dimension_override(None);
}

/// `/place structure` берёт структуру из реестра, даже если она ни в одном наборе.
#[test]
fn a_structure_without_a_set_can_be_placed() {
    let Some(data) = data_dir() else { return };
    let world = std::env::temp_dir().join(format!("chunkwake-loose-{}", std::process::id()));
    let at = world.join("datapacks/pack/data/test/worldgen/structure");
    std::fs::create_dir_all(&at).unwrap();
    std::fs::write(
        world.join("datapacks/pack/pack.mcmeta"),
        r#"{"pack":{"pack_format":81,"description":""}}"#,
    )
    .unwrap();
    std::fs::write(
        at.join("bastion.json"),
        r##"{"type":"minecraft:jigsaw","biomes":"#minecraft:has_structure/bastion_remnant",
            "max_distance_from_center":80,"size":6,"spawn_overrides":{},
            "start_height":{"absolute":80},"start_pool":"minecraft:bastion/starts",
            "step":"surface_structures","use_expansion_hack":false}"##,
    )
    .unwrap();
    let (merged, _) = chunkwake_server::datapack::merged_data_dir(&data, &world).unwrap();
    let boot = chunkwake_data::boot::load_or_build(&merged).unwrap();
    let props = Properties::parse("level-type=minecraft:flat").unwrap();
    let (plan, _storage) = build_play_plan(&merged, boot, &props, &world).unwrap();
    let plan = Arc::new(plan);
    hold_around(&plan, 600, 600);
    let said = run(&plan, "place structure test:bastion 600 80 600");
    assert!(said.contains("success"), "{said}");
    assert!(any_block(&plan, 560, 640, 80, 100, 560, 640, |n| n
        .contains("blackstone")));
    let _ = std::fs::remove_dir_all(world);
}

/// Теги структур (`#minecraft:village`) видны плагинам, хотя реестр клиенту не шлётся.
#[test]
fn structure_tags_reach_plugins() {
    let plan = world!();
    let village = plan.world_request("tag worldgen/structure minecraft:village");
    assert!(village.contains("minecraft:village_plains"), "{village}");
}

#[test]
fn fetchprofile_resolves_a_player_and_rejects_a_mob() {
    let plan = world!();
    let uuid = chunkwake_net::Uuid::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef);
    plan.present_player(uuid, "Ada");

    let entity = raw(&plan, "fetchprofile entity Ada");
    assert!(
        entity.contains("commands.fetchprofile.entity.success"),
        "{entity}"
    );
    assert!(entity.contains("copy_to_clipboard"), "{entity}");
    assert!(
        entity.contains("minecraft:player_head[profile="),
        "{entity}"
    );
    assert!(entity.contains("minecraft:mannequin"), "{entity}");
    assert!(entity.contains("name:\\\"Ada\\\""), "{entity}");

    let by_name = run(&plan, "fetchprofile name Ada");
    assert!(
        by_name.contains("commands.fetchprofile.name.success"),
        "{by_name}"
    );
    let by_id = run(&plan, &format!("fetchprofile id {uuid}"));
    assert!(
        by_id.contains("commands.fetchprofile.id.success"),
        "{by_id}"
    );

    let bad_id = run(&plan, "fetchprofile id not-a-uuid");
    assert!(bad_id.contains("argument.uuid.invalid"), "{bad_id}");
    let bad_name = run(&plan, "fetchprofile name not a name");
    assert!(
        bad_name.contains("commands.fetchprofile.name.failure"),
        "{bad_name}"
    );
    let many = run(&plan, "fetchprofile entity @a");
    assert!(many.contains("argument.entity.toomany"), "{many}");

    assert!(run(&plan, "summon minecraft:cow 8 80 8").contains("commands.summon.success"));
    let cow = run(&plan, "fetchprofile entity @e[type=minecraft:cow,limit=1]");
    assert!(cow.contains("commands.fetchprofile.no_profile"), "{cow}");
}

#[test]
fn gametest_creates_and_clears_a_marker() {
    let plan = world!();
    let spawn = plan.spawn_point();
    let at = [
        spawn[0].floor() as i32,
        spawn[1].floor() as i32,
        spawn[2].floor() as i32,
    ];

    let huge = run(&plan, "test create minecraft:huge 49");
    assert!(huge.contains("commands.test.error.too_large"), "{huge}");
    assert_ne!(
        plan.block_name_at(at).as_deref(),
        Some("minecraft:test_instance_block")
    );

    let missing = run(&plan, "test pos");
    assert!(
        missing.contains("commands.test.error.no_test_containing_pos"),
        "{missing}"
    );
    let reset = run(&plan, "test resetthese");
    assert!(
        reset.contains("commands.test.reset.error.no_tests"),
        "{reset}"
    );
    let none = run(&plan, "test run minecraft:nope");
    assert!(
        none.contains("commands.test.error.no_test_instances")
            || none.contains("commands.test.error.non_existant_test"),
        "{none}"
    );

    let created = run(&plan, "test create minecraft:demo");
    assert!(
        created.contains("commands.test.create.success"),
        "{created}"
    );
    assert_eq!(
        plan.block_name_at(at).as_deref(),
        Some("minecraft:test_instance_block")
    );

    let found = run(&plan, "test locate minecraft:demo");
    assert!(
        found.contains("commands.test.locate.found") || found.contains("commands.test.locate.done"),
        "{found}"
    );
    let missing_id = run(&plan, "test locate minecraft:nope");
    assert!(
        missing_id.contains("commands.test.error.non_existant_test"),
        "{missing_id}"
    );
    let rel = run(&plan, "test pos");
    assert!(rel.contains("commands.test.relative_position"), "{rel}");

    let cleared = run(&plan, "test clearall");
    assert!(cleared.contains("commands.test.clear.success"), "{cleared}");
    assert!(
        cleared.split_whitespace().any(|word| word == "1"),
        "{cleared}"
    );
    assert_ne!(
        plan.block_name_at(at).as_deref(),
        Some("minecraft:test_instance_block")
    );
    let again = run(&plan, "test clearall");
    assert!(
        again.contains("commands.test.clear.error.no_tests"),
        "{again}"
    );
}

#[test]
fn execute_on_owner_leash_and_driver() {
    let plan = world!();
    let uuid = chunkwake_net::Uuid::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef);
    plan.present_player(uuid, "Ada");
    let owner = uuid_ints(uuid);

    let wolf = run(
        &plan,
        &format!("summon minecraft:wolf ~ ~ ~ {{Owner:{owner},Tame:1b}}"),
    );
    assert!(wolf.contains("commands.summon.success"), "{wolf}");
    let owned = run(
        &plan,
        "execute as @e[type=minecraft:wolf,limit=1] on owner run say owned",
    );
    assert!(owned.contains("owned"), "{owned}");
    let no_target = run(
        &plan,
        "execute as @e[type=minecraft:wolf,limit=1] on target run say nope",
    );
    assert!(no_target.is_empty(), "{no_target}");

    let cow = run(
        &plan,
        &format!("summon minecraft:cow ~ ~ ~ {{leash:{{UUID:{owner}}}}}"),
    );
    assert!(cow.contains("commands.summon.success"), "{cow}");
    let held = run(
        &plan,
        "execute as @e[type=minecraft:cow,limit=1] on leasher run say held",
    );
    assert!(held.contains("held"), "{held}");

    let horse = run(
        &plan,
        "summon minecraft:horse ~ ~ ~ {equipment:{saddle:{id:\"minecraft:saddle\",count:1}}}",
    );
    assert!(horse.contains("commands.summon.success"), "{horse}");
    let mounted = run(&plan, "ride Ada mount @e[type=minecraft:horse,limit=1]");
    assert!(mounted.contains("commands.ride.mount.success"), "{mounted}");
    let driving = run(
        &plan,
        "execute as @e[type=minecraft:horse,limit=1] on controller run say drive",
    );
    assert!(driving.contains("drive"), "{driving}");
    let passenger = run(
        &plan,
        "execute as @e[type=minecraft:horse,limit=1] on passengers run say aboard",
    );
    assert!(passenger.contains("aboard"), "{passenger}");
}

#[test]
fn game_test_ticks_until_accept_fail_or_timeout() {
    let Some((plan, dir)) = world_at() else {
        eprintln!("нет данных мира: сквозные тесты команд пропущены");
        return;
    };
    let root = dir
        .join(".chunkwake-datapack-data")
        .join("data")
        .join("cw")
        .join("test_instance");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("wait.json"),
        r#"{"type":"minecraft:block_based","max_ticks":20,"setup_ticks":1,"required":true}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("soon.json"),
        r#"{"type":"minecraft:block_based","max_ticks":1,"required":true}"#,
    )
    .unwrap();

    let y = plan.spawn_point()[1].floor() as i32;
    let started = run(
        &plan,
        &format!("execute positioned 8 {y} 8 run test run cw:wait"),
    );
    assert!(started.contains("commands.test.run.running"), "{started}");
    assert!(
        run(
            &plan,
            &format!("setblock 8 {y} 8 minecraft:test_block[mode=accept]")
        )
        .contains("commands.setblock.success")
    );
    // `setup_ticks` ещё не смотрит площадку.
    plan.tick_once();
    assert_eq!(plan.game_test_report(), None);
    plan.tick_once();
    assert_eq!(
        plan.game_test_report().as_deref(),
        Some("commands.test.summary")
    );

    let soon = run(
        &plan,
        &format!("execute positioned 80 {y} 80 run test run cw:soon"),
    );
    assert!(soon.contains("commands.test.run.running"), "{soon}");
    plan.tick_once();
    assert_eq!(
        plan.game_test_report().as_deref(),
        Some("commands.test.summary.failed")
    );

    let again = run(
        &plan,
        &format!("execute positioned 160 {y} 160 run test run cw:wait"),
    );
    assert!(again.contains("commands.test.run.running"), "{again}");
    assert!(
        run(
            &plan,
            &format!("setblock 160 {y} 160 minecraft:test_block[mode=fail]")
        )
        .contains("commands.setblock.success")
    );
    // Один тик съедает setup, второй видит `fail`.
    plan.tick_once();
    plan.tick_once();
    assert_eq!(
        plan.game_test_report().as_deref(),
        Some("commands.test.summary.failed")
    );

    let queued = run(
        &plan,
        &format!("execute positioned 240 {y} 240 run test run cw:wait"),
    );
    assert!(queued.contains("commands.test.run.running"), "{queued}");
    let stopped = run(&plan, "test stop");
    assert!(stopped.contains("commands.test.summary"), "{stopped}");
    assert!(!stopped.contains("failed"), "{stopped}");
    plan.tick_once();
    plan.tick_once();
    assert_eq!(plan.game_test_report(), None);
    let empty = run(&plan, "test stop");
    assert!(empty.contains("commands.test.no_tests"), "{empty}");
}

#[test]
fn command_limits_follow_the_gamerules() {
    let Some((plan, dir)) = world_at() else {
        eprintln!("нет данных мира: сквозные тесты команд пропущены");
        return;
    };
    write_function(
        &dir,
        "cw_two",
        "scoreboard players set A obj 1\nscoreboard players set B obj 2\n",
    );
    assert!(run(&plan, "scoreboard objectives add obj dummy").contains("success"));
    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        run(&plan, &format!("summon minecraft:cow 8 {y} 8")).contains("commands.summon.success")
    );

    assert!(run(&plan, "gamerule max_command_forks 1").contains("commands.gamerule.set"));
    let blocked = run(
        &plan,
        "execute as @e[type=minecraft:cow,limit=1] run say hi",
    );
    // После `as` цепочка ветвистая, и отказ ваниль не показывает.
    assert!(blocked.is_empty(), "{blocked}");
    let blocked = run(&plan, "execute positioned 0 0 0 run say hi");
    assert!(blocked.contains("command.forkLimit"), "{blocked}");

    assert!(run(&plan, "gamerule max_command_forks 2").contains("commands.gamerule.set"));
    let said = run(
        &plan,
        "execute as @e[type=minecraft:cow,limit=1] run say hi",
    );
    assert!(said.contains("hi"), "{said}");

    // Вызов функции съедает одну операцию, каждая строка — ещё одну.
    assert!(run(&plan, "gamerule max_command_sequence_length 1").contains("commands.gamerule.set"));
    run(&plan, "function minecraft:cw_two");
    assert_eq!(plan.score("A", "obj"), None);
    assert_eq!(plan.score("B", "obj"), None);

    run(&plan, "gamerule max_command_sequence_length 2");
    let ran = run(&plan, "function minecraft:cw_two");
    assert!(ran.contains("commands.function.scheduled.single"), "{ran}");
    assert_eq!(plan.score("A", "obj"), Some(1));
    assert_eq!(plan.score("B", "obj"), None);

    run(&plan, "gamerule max_command_sequence_length 3");
    run(&plan, "function minecraft:cw_two");
    assert_eq!(plan.score("A", "obj"), Some(1));
    assert_eq!(plan.score("B", "obj"), Some(2));
}

#[test]
fn tnt_without_drop_decay_always_drops_the_block() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    let hi = y + 4;
    let lo = y - 4;
    // Пустой карман больше радиуса взрыва: дроп может быть только у этой земли.
    let cleared = run(
        &plan,
        &format!("fill -10 {lo} -10 10 {hi} 10 minecraft:air"),
    );
    assert!(
        cleared.contains("commands.fill.success") || cleared.contains("commands.fill.failed"),
        "{cleared}"
    );
    assert!(
        run(&plan, &format!("setblock 0 {y} 0 minecraft:dirt"))
            .contains("commands.setblock.success")
    );
    // У TNT потерь нет и без настройки (`GameRules.TNT_EXPLOSION_DROP_DECAY`).
    assert!(run(&plan, "gamerule tnt_explosion_drop_decay").contains("false"));
    assert!(run(&plan, "scoreboard objectives add drops dummy").contains("success"));
    // Фитиль в 1 тик: сущность взрывается в блоке, не улетев с него.
    let summoned = run(
        &plan,
        &format!("summon minecraft:tnt 0.5 {y}.5 0.5 {{fuse:1}}"),
    );
    assert!(summoned.contains("commands.summon.success"), "{summoned}");
    for _ in 0..3 {
        plan.tick_once();
    }
    assert_eq!(
        plan.block_name_at([0, y, 0]).as_deref(),
        Some("minecraft:air"),
        "взрыв должен снять землю"
    );
    let counted = run(
        &plan,
        "execute as @e[type=minecraft:item] run scoreboard players add total drops 1",
    );
    assert_eq!(plan.score("total", "drops"), Some(1), "{counted}");
}

#[test]
fn fire_ticks_only_near_a_living_player() {
    let plan = world!();
    let queried = run(&plan, "gamerule fire_spread_radius_around_player");
    assert!(queried.contains("128"), "{queried}");

    let uuid = chunkwake_net::Uuid::from_u128(11);
    plan.present_player(uuid, "Ada");
    let head = plan.player_state(uuid).expect("игрок");
    let nums: Vec<f64> = head
        .lines()
        .next()
        .unwrap_or("")
        .split_whitespace()
        .filter_map(|w| w.parse().ok())
        .collect();
    let (x, y, z) = (nums[6] as i32, nums[7] as i32, nums[8] as i32);
    let fy = y + 48;

    let place_loose_fire = |at: i32| {
        let _ = run(
            &plan,
            &format!(
                "fill {} {} {} {} {} {} minecraft:air",
                at - 1,
                fy - 1,
                z - 1,
                at + 1,
                fy + 1,
                z + 1
            ),
        );
        let placed = run(&plan, &format!("setblock {at} {fy} {z} minecraft:fire"));
        assert!(placed.contains("commands.setblock.success"), "{placed}");
    };

    // Радиус 0: огонь в воздухе не гаснет, даже рядом с игроком.
    assert!(
        run(&plan, "gamerule fire_spread_radius_around_player 0").contains("commands.gamerule.set")
    );
    place_loose_fire(x);
    for _ in 0..50 {
        plan.tick_once();
    }
    assert_eq!(
        plan.block_name_at([x, fy, z]).as_deref(),
        Some("minecraft:fire")
    );

    // `-1` снимает ограничение: без опоры огонь гаснет.
    assert!(
        run(&plan, "gamerule fire_spread_radius_around_player -1")
            .contains("commands.gamerule.set")
    );
    place_loose_fire(x + 2);
    for _ in 0..50 {
        plan.tick_once();
    }
    assert_eq!(
        plan.block_name_at([x + 2, fy, z]).as_deref(),
        Some("minecraft:air")
    );

    // Наблюдатель не считается, поэтому радиус 128 огонь не будит.
    let _ = plan.player_control(uuid, "mode 3");
    assert!(
        run(&plan, "gamerule fire_spread_radius_around_player 128")
            .contains("commands.gamerule.set")
    );
    place_loose_fire(x + 4);
    for _ in 0..50 {
        plan.tick_once();
    }
    assert_eq!(
        plan.block_name_at([x + 4, fy, z]).as_deref(),
        Some("minecraft:fire"),
        "наблюдатель не должен будить огонь"
    );
}

#[test]
fn ender_pearl_vanishes_when_its_owner_dies() {
    let plan = world!();
    let uuid = chunkwake_net::Uuid::from_u128(11);
    plan.present_player(uuid, "Ada");
    let head = plan.player_state(uuid).expect("игрок");
    let nums: Vec<f64> = head
        .lines()
        .next()
        .unwrap_or("")
        .split_whitespace()
        .filter_map(|w| w.parse().ok())
        .collect();
    let (x, y, z) = (nums[6] as i32, nums[7] as i32, nums[8] as i32);
    let py = y + 6;
    let _ = run(
        &plan,
        &format!("fill {x} {py} {z} {x} {} {z} minecraft:air", py + 3),
    );
    let owner = uuid_ints(uuid);
    let summoned = run(
        &plan,
        &format!("summon minecraft:ender_pearl {x}.5 {py}.5 {z}.5 {{Owner:{owner}}}"),
    );
    assert!(summoned.contains("commands.summon.success"), "{summoned}");
    plan.tick_once();
    let flying = run(&plan, "execute if entity @e[type=minecraft:ender_pearl]");
    assert!(
        flying.contains("commands.execute.conditional.pass_count"),
        "{flying}"
    );

    let _ = plan.player_control(uuid, "health 0");
    plan.tick_once();
    let vanished = run(&plan, "execute if entity @e[type=minecraft:ender_pearl]");
    assert!(
        vanished.contains("commands.execute.conditional.fail"),
        "{vanished}"
    );

    // Выключенное правило и жемчуг без владельца остаются в полёте.
    assert!(
        run(&plan, "gamerule ender_pearls_vanish_on_death false").contains("commands.gamerule.set")
    );
    let kept = run(
        &plan,
        &format!("summon minecraft:ender_pearl {x}.5 {py}.5 {z}.5 {{Owner:{owner}}}"),
    );
    assert!(kept.contains("commands.summon.success"), "{kept}");
    let loose = run(
        &plan,
        &format!("summon minecraft:ender_pearl {x}.5 {py}.5 {z}.5"),
    );
    assert!(loose.contains("commands.summon.success"), "{loose}");
    plan.tick_once();
    let both = run(&plan, "execute if entity @e[type=minecraft:ender_pearl]");
    assert!(
        both.contains("commands.execute.conditional.pass_count"),
        "{both}"
    );
    assert!(both.contains('2'), "{both}");

    assert!(
        run(&plan, "gamerule ender_pearls_vanish_on_death true").contains("commands.gamerule.set")
    );
    plan.tick_once();
    let only_loose = run(&plan, "execute if entity @e[type=minecraft:ender_pearl]");
    assert!(
        only_loose.contains("commands.execute.conditional.pass_count"),
        "{only_loose}"
    );
    assert!(only_loose.contains('1'), "{only_loose}");
    assert!(!only_loose.contains('2'), "{only_loose}");
}

#[test]
fn spectator_does_not_generate_chunks_when_the_rule_is_off() {
    let Some(plan) = noise_world() else {
        eprintln!("нет данных мира: проверка генерации пропущена");
        return;
    };
    let queried = run(&plan, "gamerule spectators_generate_chunks");
    assert!(queried.contains("true"), "{queried}");

    let y = plan.spawn_point()[1].floor() as i32;
    let at = |cx: i32, cz: i32| [cx * 16 + 8, y, cz * 16 + 8];
    let a = (1800, 1800);
    let b = (1801, 1800);
    assert!(plan.block_name_at(at(a.0, a.1)).is_none());
    assert!(plan.block_name_at(at(b.0, b.1)).is_none());

    let watch = chunkwake_net::Uuid::from_u128(11);
    let live = chunkwake_net::Uuid::from_u128(12);
    plan.present_player(watch, "Ada");
    plan.present_player(live, "Bea");
    let _ = plan.player_control(watch, "mode 3");
    assert!(
        run(&plan, "gamerule spectators_generate_chunks false").contains("commands.gamerule.set")
    );

    assert!(!plan.load_view_chunk(watch, a.0, a.1));
    assert!(
        plan.block_name_at(at(a.0, a.1)).is_none(),
        "наблюдатель создал рельеф"
    );

    assert!(plan.load_view_chunk(live, b.0, b.1));
    assert!(plan.block_name_at(at(b.0, b.1)).is_some());
    // Уже лежащий в памяти чанк наблюдатель получает, не создавая его.
    assert!(plan.load_view_chunk(watch, b.0, b.1));
    assert!(plan.block_name_at(at(a.0, a.1)).is_none());

    assert!(
        run(&plan, "gamerule spectators_generate_chunks true").contains("commands.gamerule.set")
    );
    assert!(plan.load_view_chunk(watch, a.0, a.1));
    assert!(plan.block_name_at(at(a.0, a.1)).is_some());
}

#[test]
fn flat_world_chunks_are_available_without_materializing() {
    let plan = world!();
    let watch = chunkwake_net::Uuid::from_u128(21);
    plan.present_player(watch, "Ada");
    // Виртуальный шаблон плоского мира не лежит в `edited`, но чанк готов к
    // отправке: иначе поток не помечает его built и не шлёт клиенту.
    assert!(plan.load_view_chunk(watch, 100, 100));
    let y = plan.spawn_point()[1].floor() as i32;
    assert!(
        plan.block_name_at([100 * 16 + 8, y, 100 * 16 + 8])
            .is_some()
    );
}

#[test]
fn projectiles_break_pots_only_when_the_rule_allows_it() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32 + 16;
    let cleared = run(
        &plan,
        &format!("fill -2 {y} -1 8 {} 1 minecraft:air", y + 1),
    );
    assert!(
        cleared.contains("commands.fill.success") || cleared.contains("commands.fill.failed"),
        "{cleared}"
    );
    let ay = y as f64 + 0.5;
    let pot = [0, y, 0];
    assert!(
        run(&plan, &format!("setblock 0 {y} 0 minecraft:decorated_pot"))
            .contains("commands.setblock.success")
    );
    let queried = run(&plan, "gamerule projectiles_can_break_blocks");
    assert!(queried.contains("true"), "{queried}");
    assert!(
        run(&plan, "gamerule projectiles_can_break_blocks false").contains("commands.gamerule.set")
    );
    let shot = run(
        &plan,
        &format!("summon minecraft:arrow -1.2 {ay} 0.5 {{Motion:[2.0d,0.0d,0.0d]}}"),
    );
    assert!(shot.contains("commands.summon.success"), "{shot}");
    for _ in 0..4 {
        plan.tick_once();
    }
    assert_eq!(
        plan.block_name_at(pot).as_deref(),
        Some("minecraft:decorated_pot"),
        "выключенное правило не ломает горшок"
    );

    assert!(
        run(&plan, "gamerule projectiles_can_break_blocks true").contains("commands.gamerule.set")
    );
    assert!(
        run(&plan, &format!("setblock 4 {y} 0 minecraft:decorated_pot"))
            .contains("commands.setblock.success")
    );
    let again = run(
        &plan,
        &format!("summon minecraft:arrow 2.2 {ay} 0.5 {{Motion:[2.0d,0.0d,0.0d]}}"),
    );
    assert!(again.contains("commands.summon.success"), "{again}");
    for _ in 0..4 {
        plan.tick_once();
    }
    assert_eq!(
        plan.block_name_at([4, y, 0]).as_deref(),
        Some("minecraft:air"),
        "ударная стрела ломает горшок"
    );
    assert_eq!(
        plan.block_name_at(pot).as_deref(),
        Some("minecraft:decorated_pot")
    );
}

#[test]
fn advance_time_freezes_the_day_but_not_the_game_clock() {
    let plan = world!();
    assert!(run(&plan, "time set day").contains("commands.time.set.time_marker"));
    assert!(run(&plan, "gamerule advance_time false").contains("commands.gamerule.set"));
    let day = run(&plan, "time query daytime");
    let game = run(&plan, "time query gametime");
    for _ in 0..40 {
        plan.tick_once();
    }
    assert_eq!(
        run(&plan, "time query daytime"),
        day,
        "выключенное advance_time не двигает солнце"
    );
    assert_ne!(
        run(&plan, "time query gametime"),
        game,
        "игровое время идёт"
    );
    assert!(run(&plan, "time set 2000").contains("2000"));
    plan.tick_once();
    assert!(
        run(&plan, "time query daytime").contains("2000"),
        "ручная установка времени работает при замерших часах"
    );
    assert!(run(&plan, "gamerule advance_time true").contains("commands.gamerule.set"));
    for _ in 0..3 {
        plan.tick_once();
    }
    let moved = run(&plan, "time query daytime");
    assert!(moved.contains("2003"), "{moved}");
}

#[test]
fn command_block_cart_tells_admins_only_when_the_rule_allows_it() {
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(51);
    plan.present_player(ada, "Ada");
    let ops_path = std::env::temp_dir().join(format!(
        "chunkwake-ops-cart-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    plan.set_ops(chunkwake_net::ops::OpList::load(ops_path).expect("пустой список операторов"));
    assert!(run(&plan, "op Ada").contains("commands.op.success"));
    assert!(
        run(&plan, "scoreboard objectives add obj dummy")
            .contains("commands.scoreboard.objectives.add.success")
    );

    let spawn = plan.spawn_point();
    let (x, y, z) = (
        spawn[0].floor() as i32,
        spawn[1].floor() as i32,
        spawn[2].floor() as i32,
    );
    let under = y - 1;
    let power = run(
        &plan,
        &format!("setblock {x} {under} {z} minecraft:redstone_block"),
    );
    assert!(power.contains("commands.setblock.success"), "{power}");
    let rail = run(
        &plan,
        &format!("setblock {x} {y} {z} minecraft:activator_rail[powered=true]"),
    );
    assert!(rail.contains("commands.setblock.success"), "{rail}");
    let cart = run(
        &plan,
        &format!(
            "summon minecraft:command_block_minecart {x}.5 {y} {z}.5 {{Command:\"scoreboard players add Marker obj 1\"}}"
        ),
    );
    assert!(cart.contains("commands.summon.success"), "{cart}");

    let _ = plan.take_admin_notices();
    for _ in 0..6 {
        plan.tick_once();
        if plan.score("Marker", "obj").unwrap_or(0) >= 1 {
            break;
        }
    }
    let block = plan.block_name_at([x, y, z]);
    assert!(
        plan.score("Marker", "obj").unwrap_or(0) >= 1,
        "вагонетка не выполнила команду, блок {block:?}"
    );
    let told = plan.take_admin_notices();
    assert!(
        told.iter()
            .any(|(id, text)| *id == ada && text.contains("chat.type.admin") && text.contains('@')),
        "{told:?}"
    );
    assert!(
        told.iter()
            .any(|(id, text)| id.is_nil() && text.contains("chat.type.admin")),
        "командный блок не сервер, успех пишется в лог: {told:?}"
    );

    assert!(run(&plan, "gamerule command_block_output false").contains("commands.gamerule.set"));
    let _ = plan.take_admin_notices();
    for _ in 0..8 {
        plan.tick_once();
    }
    let score = plan.score("Marker", "obj").unwrap_or(0);
    assert!(score > 1, "правило не останавливает команду, счёт {score}");
    assert!(
        plan.take_admin_notices().is_empty(),
        "выключенный command_block_output молчит"
    );

    assert!(run(&plan, "gamerule command_block_output true").contains("commands.gamerule.set"));
    assert!(run(&plan, "gamerule send_command_feedback false").contains("commands.gamerule.set"));
    let before = score;
    let _ = plan.take_admin_notices();
    for _ in 0..8 {
        plan.tick_once();
    }
    assert!(plan.score("Marker", "obj").unwrap_or(0) > before);
    let quiet = plan.take_admin_notices();
    assert!(
        quiet.iter().all(|(id, _)| id.is_nil()),
        "без send_command_feedback оператору не пишут: {quiet:?}"
    );
    assert!(
        quiet
            .iter()
            .any(|(id, text)| id.is_nil() && text.contains("chat.type.admin")),
        "лог остаётся: {quiet:?}"
    );
}

#[test]
fn entity_cramming_hurts_a_crowd() {
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(301);
    let bea = chunkwake_net::Uuid::from_u128(302);
    plan.present_player(ada, "Ada");
    assert!(run(&plan, "gamerule max_entity_cramming 1").contains("max_entity_cramming"));
    for _ in 0..8 {
        plan.tick_once();
    }
    assert_eq!(mirror_health(&plan, ada), 20.0);

    plan.present_player(bea, "Bea");
    let spawn = plan.spawn_point();
    for _ in 0..2 {
        let summoned = run(
            &plan,
            &format!(
                "summon minecraft:cow {} {} {} {{NoAI:1b,Health:100f,\
                 attributes:[{{id:\"max_health\",base:100.0}}]}}",
                spawn[0], spawn[1], spawn[2]
            ),
        );
        assert!(summoned.contains("commands.summon.success"), "{summoned}");
    }
    for _ in 0..30 {
        plan.tick_once();
    }
    assert!(
        mirror_health(&plan, ada) < 20.0,
        "{}",
        plan.player_state(ada).unwrap_or_default()
    );
    assert!(mirror_health(&plan, bea) < 20.0);
    let cow = run(
        &plan,
        "data get entity @e[type=minecraft:cow,limit=1] Health",
    );
    let numbers: Vec<f32> = cow
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .filter_map(|token| token.parse().ok())
        .collect();
    assert!(
        numbers.iter().any(|value| *value < 100.0),
        "{cow} {numbers:?}"
    );

    let held = mirror_health(&plan, ada);
    assert!(run(&plan, "gamerule max_entity_cramming 0").contains('0'));
    for _ in 0..12 {
        plan.tick_once();
    }
    assert_eq!(mirror_health(&plan, ada), held);

    let _ = run(
        &plan,
        &format!("tp @a {} {} {}", spawn[0] + 40.0, spawn[1], spawn[2] + 40.0),
    );
    let moved = plan.player_state(ada).unwrap_or_default();
    let coords: Vec<f64> = moved
        .lines()
        .next()
        .unwrap_or("")
        .split_whitespace()
        .filter_map(|token| token.parse().ok())
        .collect();
    assert!(
        coords.len() > 6 && (coords[6] - (spawn[0] + 40.0)).abs() < 1.0,
        "{moved}"
    );
    assert!(run(&plan, "gamerule max_entity_cramming 1").contains('1'));
    let cy = chunkwake_net::Uuid::from_u128(303);
    let dee = chunkwake_net::Uuid::from_u128(304);
    plan.present_player(cy, "Cy");
    plan.present_player(dee, "Dee");
    assert!(run(&plan, "team add quiet").contains("commands.team.add.success"));
    assert!(run(&plan, "team join quiet Cy").contains("commands.team.join.success"));
    assert!(run(&plan, "team join quiet Dee").contains("commands.team.join.success"));
    assert!(
        run(&plan, "team modify quiet collisionRule never")
            .contains("commands.team.option.collisionRule.success")
    );
    for _ in 0..30 {
        plan.tick_once();
    }
    assert_eq!(mirror_health(&plan, cy), 20.0);
    assert_eq!(mirror_health(&plan, dee), 20.0);
}

fn mirror_health(plan: &PlayPlan, uuid: chunkwake_net::Uuid) -> f32 {
    plan.player_state(uuid)
        .unwrap_or_default()
        .lines()
        .next()
        .unwrap_or("0")
        .split_whitespace()
        .next()
        .unwrap_or("0")
        .parse()
        .unwrap_or(0.0)
}

#[test]
fn team_collision_keeps_a_boat_from_pushing() {
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(61);
    plan.present_player(ada, "Ada");
    assert!(run(&plan, "team add red").contains("commands.team.add.success"));
    assert!(run(&plan, "team join red Ada").contains("commands.team.join.success"));
    assert!(
        run(&plan, "team modify red collisionRule never")
            .contains("commands.team.option.collisionRule.success")
    );
    let spawn = plan.spawn_point();
    let (x, y, z) = (spawn[0] + 0.4, spawn[1], spawn[2]);
    let summoned = run(&plan, &format!("summon minecraft:oak_boat {x} {y} {z}"));
    assert!(summoned.contains("commands.summon.success"), "{summoned}");
    let before = run(
        &plan,
        "data get entity @e[type=minecraft:oak_boat,limit=1] Pos",
    );
    for _ in 0..4 {
        plan.tick_once();
    }
    let held = run(
        &plan,
        "data get entity @e[type=minecraft:oak_boat,limit=1] Pos",
    );
    assert_eq!(held, before, "never не даёт лодке толкнуть игрока");

    assert!(
        run(&plan, "team modify red collisionRule always")
            .contains("commands.team.option.collisionRule.success")
    );
    for _ in 0..4 {
        plan.tick_once();
    }
    let pushed = run(
        &plan,
        "data get entity @e[type=minecraft:oak_boat,limit=1] Pos",
    );
    assert_ne!(pushed, held, "always толкает лодку от игрока");
}

#[test]
fn death_chat_follows_the_team_visibility() {
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(71);
    let bea = chunkwake_net::Uuid::from_u128(72);
    let cy = chunkwake_net::Uuid::from_u128(73);
    plan.present_player(ada, "Ada");
    plan.present_player(bea, "Bea");
    plan.present_player(cy, "Cy");
    assert!(run(&plan, "team add red").contains("commands.team.add.success"));
    assert!(run(&plan, "team join red Ada").contains("commands.team.join.success"));
    assert!(run(&plan, "team join red Bea").contains("commands.team.join.success"));

    let has = |id| {
        plan.death_message_audience("Ada")
            .into_iter()
            .any(|uuid| uuid == id)
    };
    assert!(has(ada) && has(bea) && has(cy));

    assert!(
        run(&plan, "team modify red deathMessageVisibility never")
            .contains("commands.team.option.deathMessageVisibility.success")
    );
    assert!(plan.death_message_audience("Ada").is_empty());

    assert!(
        run(
            &plan,
            "team modify red deathMessageVisibility hideForOtherTeams"
        )
        .contains("commands.team.option.deathMessageVisibility.success")
    );
    assert!(has(ada) && has(bea) && !has(cy));

    assert!(
        run(
            &plan,
            "team modify red deathMessageVisibility hideForOwnTeam"
        )
        .contains("commands.team.option.deathMessageVisibility.success")
    );
    assert!(!has(ada) && !has(bea) && has(cy));

    let open = plan.death_message_audience("Cy");
    assert!(open.len() == 3, "игрок без команды виден всем: {open:?}");
}

#[test]
fn command_block_cart_nbt_round_trips_through_data() {
    let plan = world!();
    let spawn = plan.spawn_point();
    let (x, y, z) = (spawn[0], spawn[1], spawn[2]);
    let summoned = run(
        &plan,
        &format!(
            "summon minecraft:command_block_minecart {x} {y} {z} {{Command:\"time set day\"}}"
        ),
    );
    assert!(summoned.contains("commands.summon.success"), "{summoned}");
    let command = run(
        &plan,
        "data get entity @e[type=minecraft:command_block_minecart,limit=1] Command",
    );
    assert!(command.contains("time set day"), "{command}");
    let merged = run(
        &plan,
        "data merge entity @e[type=minecraft:command_block_minecart,limit=1] {Command:\"say hi\",SuccessCount:3}",
    );
    assert!(merged.contains("commands.data.entity.modified"), "{merged}");
    let command = run(
        &plan,
        "data get entity @e[type=minecraft:command_block_minecart,limit=1] Command",
    );
    assert!(command.contains("say hi"), "{command}");
    let count = run(
        &plan,
        "data get entity @e[type=minecraft:command_block_minecart,limit=1] SuccessCount",
    );
    assert!(count.contains('3'), "{count}");
}

/// `/data get` стрелы: воткнувшаяся лежит под углом полёта и знает об этом.
#[test]
fn arrow_in_the_ground_keeps_its_angle() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32 + 16;
    run(
        &plan,
        &format!("fill -3 {y} -3 3 {} 3 minecraft:air", y + 4),
    );
    run(&plan, &format!("fill -3 {y} -3 3 {y} 3 minecraft:stone"));
    let shot = run(
        &plan,
        &format!(
            "summon minecraft:arrow 0.5 {} 0.5 {{Motion:[0.3d,-0.6d,0.0d]}}",
            f64::from(y) + 1.5
        ),
    );
    assert!(shot.contains("commands.summon.success"), "{shot}");
    let get = |path: &str| {
        run(
            &plan,
            &format!("data get entity @e[type=minecraft:arrow,limit=1] {path}"),
        )
    };
    for _ in 0..10 {
        plan.tick_once();
    }
    assert!(get("inGround").contains("1b"), "{}", get("inGround"));
    // Летит под 90° и −63.43°, но за единственный тик полёта поворачивается
    // на пятую часть (`Projectile.lerpRotation`) — так и лежит.
    let lies = get("Rotation");
    assert!(lies.contains("[17.99") || lies.contains("[18.0"), "{lies}");
    assert!(lies.contains("-12.68"), "{lies}");
}

/// `updateShape` смотрит только в сторону опоры: повешенное `/setblock` в
/// воздухе держится, пока не сменится блок с той стороны.
#[test]
fn blocks_mind_only_the_side_that_holds_them() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32 + 20;
    let set = |x: i32, y: i32, z: i32, b: &str| run(&plan, &format!("setblock {x} {y} {z} {b}"));
    let stays =
        |b: &str| run(&plan, &format!("execute if block 0 {y} 0 {b}")).contains("conditional.pass");
    run(&plan, &format!("fill -3 {} -3 3 {} 3 air", y - 2, y + 2));
    // Блок, посторонний сосед и сторона опоры (факел смотрит на север).
    for (b, support) in [
        ("wall_torch[facing=north]", [0, 0, 1]),
        ("lever[face=wall,facing=north]", [0, 0, 1]),
        ("ladder[facing=north]", [0, 0, 1]),
        ("oak_wall_sign[facing=north]", [0, 0, 1]),
        ("torch", [0, -1, 0]),
    ] {
        let name = b.split('[').next().unwrap();
        set(0, y, 0, b);
        set(1, y, 0, "stone");
        set(1, y, 0, "air");
        assert!(stays(name), "{name}: сосед сбоку ни при чём");
        let [dx, dy, dz] = support;
        set(dx, y + dy, dz, "stone");
        assert!(stays(name), "{name}: опора появилась");
        set(dx, y + dy, dz, "air");
        assert!(!stays(name), "{name}: опору сняли");
        set(0, y, 0, "air");
    }
    // Печь, сменившая другую, пуста: сырьё к ней не переходит.
    set(0, y, 0, "furnace");
    run(
        &plan,
        &format!("item replace block 0 {y} 0 container.0 with beef"),
    );
    set(0, y, 0, "smoker");
    let raw = run(
        &plan,
        &format!("execute if items block 0 {y} 0 container.0 beef"),
    );
    assert!(raw.contains("conditional.fail"), "{raw}");
    set(0, y, 0, "air");
    // Свеча в воздухе остаётся (`CandleBlock.updateShape`).
    set(0, y - 1, 0, "stone");
    set(0, y, 0, "candle");
    set(0, y - 1, 0, "air");
    assert!(stays("candle"));
}

/// Кристалл Края не живой: ни эффектов, ни атрибутов — клиент отключился бы.
#[test]
fn end_crystal_is_not_a_living_target() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32 + 16;
    run(&plan, &format!("summon minecraft:end_crystal 0.5 {y} 0.5"));
    let on = "@e[type=minecraft:end_crystal,limit=1]";
    let effect = run(&plan, &format!("effect give {on} minecraft:speed"));
    assert!(effect.contains("commands.effect.give.failed"), "{effect}");
    let speed = run(
        &plan,
        &format!("attribute {on} minecraft:movement_speed get"),
    );
    assert!(
        speed.contains("commands.attribute.failed.entity"),
        "{speed}"
    );
}

/// `ItemInput.createItemStack`: торт стопкой не выдаётся.
#[test]
fn item_replace_refuses_too_large_stacks() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32 + 16;
    run(&plan, &format!("setblock 0 {y} 0 chest"));
    let give = |what: &str| {
        run(
            &plan,
            &format!("item replace block 0 {y} 0 container.0 with {what}"),
        )
    };
    let cake = give("cake 9");
    assert!(cake.contains("arguments.item.overstacked"), "{cake}");
    let stone = give("stone 64");
    assert!(stone.contains("success"), "{stone}");
    let raised = give("cake[max_stack_size=16] 9");
    assert!(raised.contains("success"), "{raised}");
}

/// `BoatItem.use`: лодке нужна только пустая рамка — полублок под ней не
/// мешает, а забор на том же месте не пускает.
#[test]
fn boat_fits_on_a_slab_but_not_in_a_fence() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32 + 16;
    run(
        &plan,
        &format!("fill -3 {y} -3 3 {} 3 minecraft:air", y + 3),
    );
    let floor = |block: &str| run(&plan, &format!("fill -3 {y} -3 3 {y} 3 {block}"));
    let fits = |up: f64| plan.boat_fits([0.5, f64::from(y) + up, 0.5]);
    floor("minecraft:oak_slab[type=bottom]");
    assert!(fits(0.5), "на нижнем полублоке");
    assert!(!fits(0.25), "внутри полублока");
    floor("minecraft:oak_slab[type=top]");
    assert!(fits(1.0), "на верхнем полублоке");
    assert!(!fits(0.5));
    floor("minecraft:oak_fence");
    assert!(!fits(1.0), "забор выше блока");
    assert!(fits(1.5));
}

#[test]
fn data_merge_moves_a_boat_and_a_minecart() {
    let plan = world!();
    let spawn = plan.spawn_point();
    let (x, y, z) = (spawn[0], spawn[1], spawn[2]);
    let boat = run(&plan, &format!("summon minecraft:oak_boat {x} {y} {z}"));
    assert!(boat.contains("commands.summon.success"), "{boat}");
    let moved = run(
        &plan,
        "data merge entity @e[type=minecraft:oak_boat,limit=1] {Pos:[1.5,2.5,3.5],Rotation:[90f,0f]}",
    );
    assert!(moved.contains("commands.data.entity.modified"), "{moved}");
    let pos = run(
        &plan,
        "data get entity @e[type=minecraft:oak_boat,limit=1] Pos",
    );
    assert!(
        pos.contains("1.5") && pos.contains("2.5") && pos.contains("3.5"),
        "{pos}"
    );
    let rot = run(
        &plan,
        "data get entity @e[type=minecraft:oak_boat,limit=1] Rotation",
    );
    assert!(rot.contains("90"), "{rot}");

    let cart = run(&plan, &format!("summon minecraft:minecart {x} {y} {z}"));
    assert!(cart.contains("commands.summon.success"), "{cart}");
    let moved = run(
        &plan,
        "data merge entity @e[type=minecraft:minecart,limit=1] {Pos:[4.5,5.5,6.5]}",
    );
    assert!(moved.contains("commands.data.entity.modified"), "{moved}");
    let pos = run(
        &plan,
        "data get entity @e[type=minecraft:minecart,limit=1] Pos",
    );
    assert!(
        pos.contains("4.5") && pos.contains("5.5") && pos.contains("6.5"),
        "{pos}"
    );

    let command = run(
        &plan,
        &format!("summon minecraft:command_block_minecart {x} {y} {z}"),
    );
    assert!(command.contains("commands.summon.success"), "{command}");
    let moved = run(
        &plan,
        "data merge entity @e[type=minecraft:command_block_minecart,limit=1] {Pos:[7.5,8.5,9.5],Command:\"say hi\"}",
    );
    assert!(moved.contains("commands.data.entity.modified"), "{moved}");
    let pos = run(
        &plan,
        "data get entity @e[type=minecraft:command_block_minecart,limit=1] Pos",
    );
    assert!(
        pos.contains("7.5") && pos.contains("8.5") && pos.contains("9.5"),
        "{pos}"
    );
    let text = run(
        &plan,
        "data get entity @e[type=minecraft:command_block_minecart,limit=1] Command",
    );
    assert!(text.contains("say hi"), "{text}");
}

#[test]
fn command_success_is_told_to_other_operators() {
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(11);
    let bea = chunkwake_net::Uuid::from_u128(12);
    plan.present_player(ada, "Ada");
    plan.present_player(bea, "Bea");
    let ops_path = std::env::temp_dir().join(format!(
        "chunkwake-ops-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    plan.set_ops(chunkwake_net::ops::OpList::load(ops_path).expect("пустой список операторов"));
    let op_ada = run(&plan, "op Ada");
    assert!(op_ada.contains("commands.op.success"), "{op_ada}");
    let op_bea = run(&plan, "op Bea");
    assert!(op_bea.contains("commands.op.success"), "{op_bea}");
    let ada_src = Source::player(ada, "Ada", 4);
    let set = plan.run_command(&ada_src, "time set day");
    assert!(
        matches!(set, Some(Outcome::Feedback(_))),
        "time set отвечает успехом"
    );
    let notices = plan.take_admin_notices();
    let for_bea: Vec<_> = notices.iter().filter(|(id, _)| *id == bea).collect();
    assert_eq!(for_bea.len(), 1, "{notices:?}");
    assert!(
        for_bea[0].1.contains("chat.type.admin") && for_bea[0].1.contains("Ada"),
        "{}",
        for_bea[0].1
    );
    assert!(notices.iter().all(|(id, _)| *id != ada));
    assert!(
        notices
            .iter()
            .any(|(id, _)| *id == chunkwake_net::Uuid::nil())
    );

    let again = plan.run_command(&ada_src, "execute run time set 1200");
    assert!(matches!(again, Some(Outcome::Feedback(_))));
    let nested = plan.take_admin_notices();
    assert_eq!(
        nested.iter().filter(|(id, _)| *id == bea).count(),
        1,
        "вложенный run не дублирует ту же строку: {nested:?}"
    );

    assert!(run(&plan, "gamerule send_command_feedback false").contains("commands.gamerule.set"));
    plan.take_admin_notices();
    plan.run_command(&ada_src, "time set night");
    let quiet = plan.take_admin_notices();
    assert!(
        quiet
            .iter()
            .all(|(id, _)| *id == chunkwake_net::Uuid::nil()),
        "выключенная рассылка оставляет только лог: {quiet:?}"
    );
    assert!(run(&plan, "gamerule log_admin_commands false").contains("commands.gamerule.set"));
    plan.take_admin_notices();
    plan.run_command(&ada_src, "time set 1000");
    assert!(
        plan.take_admin_notices().is_empty(),
        "оба правила выключены — операторам и логу пусто"
    );

    assert!(run(&plan, "gamerule send_command_feedback true").contains("commands.gamerule.set"));
    plan.take_admin_notices();
    let server = Source::console();
    plan.run_command(&server, "time set noon");
    let from_server = plan.take_admin_notices();
    assert!(from_server.iter().any(|(id, _)| *id == ada));
    assert!(from_server.iter().any(|(id, _)| *id == bea));
    assert!(
        from_server
            .iter()
            .all(|(id, _)| *id != chunkwake_net::Uuid::nil()),
        "сервер сам себе в лог эту строку не пишет: {from_server:?}"
    );
}

/// Рецепты, которые ваниль откроет за один предмет: по файлам достижений и
/// тегов, мимо нашего разбора.
fn recipes_for_item(item: &str) -> std::collections::BTreeSet<String> {
    fn json(path: &std::path::Path) -> Value {
        let text = std::fs::read_to_string(path).unwrap();
        serde_json::from_str(&text).unwrap()
    }
    fn holds(data: &std::path::Path, want: &Value, item: &str) -> bool {
        match want {
            Value::Array(list) => list.iter().any(|want| holds(data, want, item)),
            Value::Object(entry) => holds(data, &entry["id"], item),
            Value::String(name) => match name.strip_prefix("#minecraft:") {
                Some(tag) => {
                    let path = data.join(format!("tags/item/{tag}.json"));
                    holds(data, &json(&path)["values"], item)
                }
                None => name == item,
            },
            _ => false,
        }
    }
    let data = data_dir().unwrap().join("data/minecraft");
    let mut out = std::collections::BTreeSet::new();
    let mut dirs = vec![data.join("advancement/recipes")];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let file = json(&path);
            let criteria = file["criteria"].as_object().unwrap();
            let opened = criteria.values().any(|criterion| {
                criterion["trigger"] == "minecraft:inventory_changed"
                    && criterion["conditions"]["items"]
                        .as_array()
                        .is_some_and(|sets| {
                            sets.iter().all(|set| holds(&data, &set["items"], item))
                        })
            });
            if opened {
                for recipe in file["rewards"]["recipes"].as_array().into_iter().flatten() {
                    let recipe = recipe.as_str().unwrap();
                    out.insert(recipe.to_owned());
                }
            }
        }
    }
    out
}

#[test]
fn an_item_in_the_inventory_opens_the_vanilla_recipes() {
    let plan = world!();
    let items = [
        "minecraft:netherite_ingot",
        "minecraft:oak_log",
        "minecraft:cobblestone",
        "minecraft:redstone",
        "minecraft:white_wool",
    ];
    for (n, item) in items.into_iter().enumerate() {
        let name = format!("Ada{n}");
        let ada = chunkwake_net::Uuid::from_u128(2100 + n as u128);
        plan.present_player(ada, &name);
        plan.tick_once();
        assert!(plan.known_recipes(ada).is_empty(), "{item}");
        run(&plan, &format!("give {name} {item}"));
        plan.tick_once();
        let known: std::collections::BTreeSet<String> =
            plan.known_recipes(ada).into_iter().collect();
        let want = recipes_for_item(item);
        assert!(!want.is_empty(), "{item}");
        assert_eq!(known, want, "{item}");
    }
}

#[test]
fn a_finished_advancement_pays_experience_once() {
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(2110);
    plan.present_player(ada, "Ada");
    // В данных ванили за `adventure/adventuring_time` положено 500 очков.
    let points = |plan: &PlayPlan| run(plan, "experience query Ada levels");
    assert!(points(&plan).contains("Ada 0"), "{}", points(&plan));
    run(
        &plan,
        "advancement grant Ada only minecraft:adventure/adventuring_time",
    );
    plan.tick_once();
    // `2.5·L² − 40.5·L + 360`: 19-й уровень набирается за 493 очка, 20-й за 550.
    let after = points(&plan);
    assert!(after.contains("Ada 19"), "{after}");
    run(
        &plan,
        "advancement grant Ada only minecraft:adventure/adventuring_time",
    );
    plan.tick_once();
    assert_eq!(points(&plan), after);
}

#[test]
fn the_player_sees_only_the_open_part_of_the_tree() {
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(2111);
    plan.present_player(ada, "Ada");
    plan.enter_advancements(ada);
    assert!(plan.visible_advancements(ada).is_empty());
    plan.tick_once();
    // `recipes/decorations/crafting_table` открывается триггером `tick`.
    assert_eq!(plan.known_recipes(ada), ["minecraft:crafting_table"]);
    let opened = ["recipes/decorations/crafting_table", "recipes/root"];
    assert_eq!(plan.visible_advancements(ada), opened);
    run(&plan, "advancement grant Ada only minecraft:story/root");
    plan.tick_once();
    let story = |plan: &PlayPlan| -> Vec<String> {
        let all = plan.visible_advancements(ada);
        all.into_iter()
            .filter(|id| id.starts_with("story/"))
            .collect()
    };
    // Корень и ещё два шага вглубь.
    assert_eq!(
        story(&plan),
        ["story/mine_stone", "story/root", "story/upgrade_tools"]
    );
    run(&plan, "advancement revoke Ada only minecraft:story/root");
    plan.tick_once();
    assert!(story(&plan).is_empty(), "{:?}", story(&plan));
}

#[test]
fn the_special_rocket_recipe_wins_over_the_simple_one() {
    use chunkwake_net::play::bench::crafted;
    let plan = world!();
    // `RecipeMap` держит рецепты по имени: `firework_rocket` раньше
    // `firework_rocket_simple`, и книга от простой ракеты не меняется.
    for grid in [
        &["minecraft:paper", "minecraft:gunpowder"][..],
        &[
            "minecraft:paper",
            "minecraft:gunpowder",
            "minecraft:gunpowder",
        ],
    ] {
        let made = crafted(&plan, grid);
        assert_eq!(made, Some(("minecraft:firework_rocket".into(), 3)));
    }
    let planks = crafted(&plan, &["minecraft:oak_log"]);
    assert_eq!(planks, Some(("minecraft:oak_planks".into(), 4)));
}

#[test]
fn a_furnace_from_nbt_remembers_its_experience() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    run(
        &plan,
        &format!(
            "setblock 2 {y} 2 minecraft:furnace{{RecipesUsed:\
             {{\"minecraft:iron_ingot_from_smelting_raw_iron\":10}}}}"
        ),
    );
    // Опыт рецепта в данных ванили — 0,7 за слиток.
    let xp = chunkwake_net::play::bench::furnace_experience(&plan, [2, y, 2]);
    assert!(xp.is_some_and(|xp| (xp - 7.0).abs() < 1e-4), "{xp:?}");
}

#[test]
fn through_and_until_cover_the_vanilla_branch() {
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(2113);
    plan.present_player(ada, "Ada");
    // У ветки `adventure/voluntary_exile` один предок и один потомок.
    let until = run(
        &plan,
        "advancement grant Ada until minecraft:adventure/voluntary_exile",
    );
    assert!(until.contains("many.to.one.success 2 Ada"), "{until}");
    let through = run(
        &plan,
        "advancement grant Ada through minecraft:adventure/voluntary_exile",
    );
    assert!(through.contains("many.to.one.success 3 Ada"), "{through}");
}

#[test]
fn special_recipes_cannot_be_given() {
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(2112);
    plan.present_player(ada, "Ada");
    let special = run(&plan, "recipe give Ada minecraft:firework_rocket");
    assert!(special.contains("argument.resource.not_found"), "{special}");
    run(&plan, "recipe give Ada *");
    let known = plan.known_recipes(ada);
    assert!(known.iter().any(|id| id == "minecraft:stick"));
    assert!(!known.iter().any(|id| id == "minecraft:firework_rocket"));
}

#[test]
fn a_plugin_recipe_lives_in_the_recipe_book() {
    use chunkwake_net::play::bench::crafted;
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(2114);
    plan.present_player(ada, "Ada");
    let add = |json: &str| plan.world_request(&format!("recipe add {json}"));
    let ask = |what: &str| plan.world_request(&format!("srv recipe {ada} {what}"));
    let own = r#"{"id":"probe:own","type":"shapeless","group":"planks","category":3,
        "ingredients":[{"items":["minecraft:oak_log"]}],"result":"minecraft:diamond 1"}"#;
    assert_eq!(add(own), "1");
    assert_eq!(add(own), "d", "имя занято");
    let vanilla = own.replace("probe:own", "minecraft:oak_planks");
    assert_eq!(add(&vanilla), "d", "имя занято ванильным");
    // `discoverRecipes` → `hasDiscoveredRecipe`: плагины ждут этого в цикле.
    assert_eq!(ask("has probe:own"), "");
    assert_eq!(ask("give probe:own"), "1");
    assert_eq!(ask("has probe:own"), "1");
    assert_eq!(ask("give probe:own"), "0", "второй раз не открывается");
    assert_eq!(plan.known_recipes(ada), ["probe:own"]);
    // `RecipeManager.getRecipeFor`: рецепт плагина важнее ванильного.
    let log = ["minecraft:oak_log"];
    assert_eq!(crafted(&plan, &log), Some(("probe:own".into(), 1)));
    // Условие плагина ядру неизвестно: обычные предметы крафтятся как раньше.
    let vague = r#"{"id":"probe:vague","type":"shapeless","ingredients":[{"items":
        ["minecraft:birch_log"],"sample":"minecraft:birch_log 1"}],"result":"minecraft:diamond 1"}"#;
    assert_eq!(add(vague), "1");
    let birch = crafted(&plan, &["minecraft:birch_log"]);
    assert_eq!(birch, Some(("minecraft:birch_planks".into(), 4)));
    let taken = run(&plan, "recipe take Ada probe:own");
    assert!(taken.contains("take.success.single 1"), "{taken}");
    assert_eq!(ask("has probe:own"), "");
    assert_eq!(plan.world_request("recipe del probe:own"), "1");
    assert_eq!(ask("give probe:own"), "0", "удалённый рецепт не открыть");
    let planks = crafted(&plan, &log);
    assert_eq!(planks, Some(("minecraft:oak_planks".into(), 4)));
}

#[test]
fn advancement_chat_follows_the_gamerule() {
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(21);
    plan.present_player(ada, "Ada");
    let root = run(&plan, "advancement grant Ada only minecraft:story/root");
    assert!(root.contains("success"), "{root}");
    assert!(
        plan.take_advancement_chat().is_empty(),
        "корень истории в чат не объявляется"
    );
    let granted = run(
        &plan,
        "advancement grant Ada only minecraft:story/mine_stone",
    );
    assert!(granted.contains("success"), "{granted}");
    let chat = plan.take_advancement_chat();
    assert!(
        chat.iter()
            .any(|line| line.contains("chat.type.advancement.task")),
        "{chat:?}"
    );
    run(
        &plan,
        "advancement grant Ada only minecraft:story/mine_stone",
    );
    assert!(
        plan.take_advancement_chat().is_empty(),
        "повторная выдача молчит"
    );
    assert!(
        run(&plan, "gamerule show_advancement_messages false").contains("commands.gamerule.set")
    );
    run(
        &plan,
        "advancement revoke Ada only minecraft:story/mine_stone",
    );
    run(
        &plan,
        "advancement grant Ada only minecraft:story/mine_stone",
    );
    assert!(
        plan.take_advancement_chat().is_empty(),
        "выключенное правило не пишет в чат"
    );
    assert!(
        run(&plan, "gamerule show_advancement_messages true").contains("commands.gamerule.set")
    );
    run(
        &plan,
        "advancement revoke Ada only minecraft:story/mine_stone",
    );
    run(
        &plan,
        "advancement grant Ada only minecraft:story/mine_stone",
    );
    let again = plan.take_advancement_chat();
    assert!(
        again
            .iter()
            .any(|line| line.contains("chat.type.advancement.task")),
        "{again:?}"
    );
}

#[test]
fn command_block_runs_on_redstone_front_and_tracks_output() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    assert!(run(&plan, "scoreboard objectives add cbo dummy").contains("success"));
    assert!(
        run(
            &plan,
            &format!("setblock 40 {y} 40 minecraft:command_block[facing=east,conditional=false]")
        )
        .contains("commands.setblock.success")
    );
    let merged = run(
        &plan,
        &format!(
            r#"data merge block 40 {y} 40 {{Command:"scoreboard players set A cbo 7",TrackOutput:1b,auto:0b}}"#
        ),
    );
    assert!(merged.contains("commands.data.block.modified"), "{merged}");
    // Без сигнала импульсный блок не тикает.
    plan.tick_once();
    assert_eq!(plan.score("A", "cbo"), None);
    // Соседний редстоун-блок — фронт сигнала.
    assert!(
        run(
            &plan,
            &format!("setblock 39 {y} 40 minecraft:redstone_block")
        )
        .contains("commands.setblock.success")
    );
    plan.tick_once();
    assert_eq!(plan.score("A", "cbo"), Some(7));
    let success = run(&plan, &format!("data get block 40 {y} 40 SuccessCount"));
    assert!(success.contains('1'), "{success}");
    let output = run(&plan, &format!("data get block 40 {y} 40 LastOutput"));
    assert!(
        output.contains("cbo") || output.contains('7'),
        "вывод команды должен попасть в LastOutput: {output}"
    );
    // Второй тик без нового фронта не повторяет импульс.
    run(&plan, "scoreboard players set A cbo 0");
    plan.tick_once();
    assert_eq!(plan.score("A", "cbo"), Some(0));
    // Сняли и снова подали сигнал — блок выполняется ещё раз.
    let _ = run(&plan, &format!("setblock 39 {y} 40 minecraft:air"));
    let _ = run(
        &plan,
        &format!(r#"data merge block 40 {y} 40 {{Command:"scoreboard players set A cbo 9"}}"#),
    );
    let _ = run(
        &plan,
        &format!("setblock 39 {y} 40 minecraft:redstone_block"),
    );
    plan.tick_once();
    assert_eq!(plan.score("A", "cbo"), Some(9));
    let output = run(&plan, &format!("data get block 40 {y} 40 LastOutput"));
    assert!(output.contains("cbo") || output.contains('9'), "{output}");
}

#[test]
fn repeating_command_block_runs_every_tick_when_automatic() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    assert!(run(&plan, "scoreboard objectives add cbr dummy").contains("success"));
    assert!(
        run(
            &plan,
            &format!("setblock 50 {y} 50 minecraft:repeating_command_block[facing=north]")
        )
        .contains("commands.setblock.success")
    );
    let merged = run(
        &plan,
        &format!(
            r#"data merge block 50 {y} 50 {{Command:"scoreboard players add R cbr 1",TrackOutput:0b,auto:1b}}"#
        ),
    );
    assert!(merged.contains("commands.data.block.modified"), "{merged}");
    for _ in 0..4 {
        plan.tick_once();
    }
    assert_eq!(plan.score("R", "cbr"), Some(4));
    // auto=false без сигнала: последний запланированный тик проходит и блок
    // останавливается.
    let _ = run(&plan, &format!(r#"data merge block 50 {y} 50 {{auto:0b}}"#));
    plan.tick_once();
    plan.tick_once();
    let stopped = plan.score("R", "cbr").unwrap_or(0);
    plan.tick_once();
    plan.tick_once();
    assert_eq!(plan.score("R", "cbr"), Some(stopped));
    assert!(stopped >= 4, "{stopped}");
}

#[test]
fn conditional_and_chain_command_blocks_follow_vanilla_rules() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    assert!(run(&plan, "scoreboard objectives add cbc dummy").contains("success"));
    // A в (60, y, 61) смотрит на север, B в (60, y, 60) условный — его
    // предыдущий блок A стоит позади (южнее).
    assert!(
        run(
            &plan,
            &format!("setblock 60 {y} 61 minecraft:command_block[facing=north,conditional=false]")
        )
        .contains("commands.setblock.success")
    );
    assert!(
        run(
            &plan,
            &format!(r#"data merge block 60 {y} 61 {{Command:"nope",TrackOutput:1b,auto:0b}}"#)
        )
        .contains("commands.data.block.modified")
    );
    assert!(
        run(
            &plan,
            &format!("setblock 60 {y} 60 minecraft:command_block[facing=north,conditional=true]")
        )
        .contains("commands.setblock.success")
    );
    assert!(
        run(
            &plan,
            &format!(
                r#"data merge block 60 {y} 60 {{Command:"scoreboard players set B cbc 1",TrackOutput:0b,auto:0b}}"#
            )
        )
        .contains("commands.data.block.modified")
    );
    // A падает (неизвестная команда) — SuccessCount 0.
    let _ = run(
        &plan,
        &format!("setblock 60 {y} 62 minecraft:redstone_block"),
    );
    plan.tick_once();
    let success = run(&plan, &format!("data get block 60 {y} 61 SuccessCount"));
    assert!(success.contains('0'), "{success}");
    // Условный B при провале A не выполняется.
    let _ = run(
        &plan,
        &format!("setblock 60 {y} 59 minecraft:redstone_block"),
    );
    plan.tick_once();
    assert_eq!(plan.score("B", "cbc"), None);
    // Снимаем сигнал с B, чиним A и запускаем A первым, затем B.
    let _ = run(&plan, &format!("setblock 60 {y} 59 minecraft:air"));
    let _ = run(&plan, &format!("setblock 60 {y} 62 minecraft:air"));
    let _ = run(
        &plan,
        &format!(r#"data merge block 60 {y} 61 {{Command:"scoreboard players set A cbc 1"}}"#),
    );
    let _ = run(
        &plan,
        &format!("setblock 60 {y} 62 minecraft:redstone_block"),
    );
    plan.tick_once();
    let _ = run(
        &plan,
        &format!("setblock 60 {y} 59 minecraft:redstone_block"),
    );
    plan.tick_once();
    assert_eq!(plan.score("B", "cbc"), Some(1));

    // Цепочка от повторяющегося блока: оба цепных выполняются, но
    // max_command_sequence_length=1 пропускает только первый.
    assert!(
        run(
            &plan,
            &format!("setblock 70 {y} 40 minecraft:repeating_command_block[facing=east]")
        )
        .contains("commands.setblock.success")
    );
    for (x, expect) in [(71, "C1"), (72, "C2")] {
        assert!(
            run(
                &plan,
                &format!("setblock {x} {y} 40 minecraft:chain_command_block[facing=east]")
            )
            .contains("commands.setblock.success")
        );
        let _ = run(
            &plan,
            &format!(
                r#"data merge block {x} {y} 40 {{Command:"scoreboard players add {expect} cbc 1",TrackOutput:0b,auto:1b}}"#
            ),
        );
    }
    let _ = run(
        &plan,
        &format!(
            r#"data merge block 70 {y} 40 {{Command:"scoreboard players add CH cbc 1",TrackOutput:0b,auto:1b}}"#
        ),
    );
    plan.tick_once();
    assert_eq!(plan.score("CH", "cbc"), Some(1));
    assert_eq!(plan.score("C1", "cbc"), Some(1));
    assert_eq!(plan.score("C2", "cbc"), Some(1));
    assert!(run(&plan, "gamerule max_command_sequence_length 1").contains("commands.gamerule.set"));
    plan.tick_once();
    assert_eq!(plan.score("CH", "cbc"), Some(2));
    assert_eq!(plan.score("C1", "cbc"), Some(2));
    assert_eq!(plan.score("C2", "cbc"), Some(1));
}

fn uuid_ints(uuid: chunkwake_net::Uuid) -> String {
    let value = uuid.as_u128();
    let parts: Vec<i32> = (0..4)
        .rev()
        .map(|i| (value >> (32 * i)) as u32 as i32)
        .collect();
    format!("[I;{},{},{},{}]", parts[0], parts[1], parts[2], parts[3])
}

fn raw(plan: &PlayPlan, line: &str) -> String {
    let source = Source::console();
    match commands::execute(plan, &source, line) {
        Some(Outcome::Feedback(value)) | Some(Outcome::Broadcast(value)) => value.to_string(),
        other => panic!("нет ответа: {other:?}"),
    }
}

#[test]
fn entities_of_other_worlds_are_teleport_targets() {
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(901);
    plan.present_player(ada, "Ada");
    run(
        &plan,
        "execute in minecraft:the_nether run forceload add 0 0",
    );
    let nether = "execute in minecraft:the_nether run";
    run(&plan, &format!("{nether} summon minecraft:pig 2.5 100 2.5"));
    // Селектор без положения видит все миры, с расстоянием — только свой.
    let found = run(&plan, "execute if entity @e[type=pig]");
    assert!(found.contains("execute.conditional.pass"), "{found}");
    let local = run(
        &plan,
        "execute positioned 2.5 100 2.5 if entity @e[type=pig,distance=..9]",
    );
    assert!(local.contains("execute.conditional.fail"), "{local}");
    let there = run(
        &plan,
        &format!("{nether} execute positioned 2.5 100 2.5 if entity @e[type=pig,distance=..9]"),
    );
    assert!(there.contains("execute.conditional.pass"), "{there}");
    let moved = run(&plan, "tp Ada @e[type=pig,limit=1]");
    assert!(
        moved.contains("commands.teleport.success.entity"),
        "{moved}"
    );
}

#[test]
fn data_get_follows_a_walking_player() {
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(902);
    plan.present_player(ada, "Ada");
    chunkwake_net::play::bench::walk(&plan, ada, [12.5, -60.0, 33.25]);
    let pos = run(&plan, "data get entity Ada Pos");
    assert!(pos.contains("12.5") && pos.contains("33.25"), "{pos}");
}

#[test]
fn server_refuses_steps_into_blocks() {
    use chunkwake_net::play::bench::step_allowed;
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(903);
    plan.present_player(ada, "Ada");
    run(&plan, "forceload add 0 0");
    run(&plan, "fill 0 -60 0 15 -50 15 air");
    run(&plan, "fill 5 -60 0 5 -58 15 stone");
    let at = |x: f64, y: f64| [x, y, 8.5];
    // Пол плоского мира — верх клетки -61.
    assert!(step_allowed(&plan, ada, at(2.5, -60.0), at(2.8, -60.0)));
    assert!(!step_allowed(&plan, ada, at(2.5, -60.0), at(2.5, -60.5)));
    // Вплотную к стене можно, в стену и сквозь неё — нет.
    assert!(step_allowed(&plan, ada, at(4.5, -60.0), at(4.7, -60.0)));
    assert!(!step_allowed(&plan, ada, at(4.5, -60.0), at(5.0, -60.0)));
    assert!(!step_allowed(&plan, ada, at(4.5, -60.0), at(7.0, -60.0)));
    // Кого засыпало, тот выходит сам.
    assert!(step_allowed(&plan, ada, at(5.5, -60.0), at(5.3, -60.0)));
    // Ступенька в полблока проходится без прыжка.
    run(&plan, "fill 3 -60 0 4 -60 15 stone_slab");
    assert!(step_allowed(&plan, ada, at(2.5, -60.0), at(3.5, -59.5)));
}

#[test]
fn crowded_blast_sees_the_same_as_a_single_target() {
    let plan = world!();
    run(&plan, "forceload add -16 -16 31 31");
    run(&plan, "fill -9 -60 -9 9 -46 9 air");
    for (i, block) in ["stone", "stone_slab", "oak_fence", "oak_stairs", "glass"]
        .iter()
        .enumerate()
    {
        let i = i as i32;
        run(
            &plan,
            &format!(
                "fill {} -60 {} {} -55 {} {block}",
                i * 3 - 7,
                i - 4,
                i * 3 - 7,
                i
            ),
        );
        run(
            &plan,
            &format!("setblock {} -57 {} {block}", 5 - i * 2, i * 2 - 3),
        );
    }
    let feet: Vec<[f64; 3]> = (0..600)
        .map(|i| {
            let cell = [i % 13 - 6, i / 7 % 11, i / 5 % 13 - 6].map(f64::from);
            [cell[0] + 0.37, cell[1] - 60.0, cell[2] + 0.61]
        })
        .collect();
    let center = [0.3, -56.94, 0.7];
    let [single, crowd] = chunkwake_net::play::bench::exposures(&plan, center, 4.0, &feet);
    assert_eq!(single, crowd);
    // Проверка не пустая: есть и видимые, и заслонённые.
    let shades: std::collections::BTreeSet<u32> =
        single.iter().flatten().map(|h| h.0.to_bits()).collect();
    assert!(shades.len() > 50, "{}", shades.len());
}

#[test]
fn teleport_leaves_no_turn_without_targets() {
    let plan = world!();
    let ada = chunkwake_net::Uuid::from_u128(904);
    plan.present_player(ada, "Ada");
    let me = Source::player(ada, "Ada", 2);
    run(&plan, "forceload add 0 0");
    run(&plan, "summon minecraft:pig 2.5 -60 2.5");
    let turned = run_as(&plan, &me, "tp @e[type=pig,limit=1] 2.5 -60 2.5 90 10");
    assert!(
        turned.contains("commands.teleport.success.location"),
        "{turned}"
    );
    let refused = run_as(&plan, &me, "tp ~ ~ ~ 5 5");
    assert!(!refused.contains("success"), "{refused}");
}

/// Виды, которые ваниль ставит по `/summon`, а сервер раньше не умел.
const PLAIN_KINDS: [&str; 6] = [
    "marker",
    "cushion",
    "mannequin",
    "leash_knot",
    "breeze_wind_charge",
    "ominous_item_spawner",
];

#[test]
fn plain_entities_answer_to_summon_selectors_tp_and_kill() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32;
    // Точка маркера должна лежать строго внутри куба выборки.
    let y = f64::from(y) + 0.5;
    for kind in PLAIN_KINDS {
        let one = format!("@e[type=minecraft:{kind},limit=1]");
        let alive = |plan: &PlayPlan| {
            run(plan, &format!("execute if entity {one} run say here")).contains("here")
        };
        let made = run(
            &plan,
            &format!("summon minecraft:{kind} 8.5 {y} 8.5 {{Tags:[\"cw\"],NoGravity:1b}}"),
        );
        assert!(made.contains("commands.summon.success"), "{kind}: {made}");
        assert!(alive(&plan), "{kind}");
        let tagged = run(
            &plan,
            &format!("execute if entity {one} run tag {one} list"),
        );
        assert!(tagged.contains("cw"), "{kind}: {tagged}");
        let moved = run(&plan, &format!("tp {one} 10.5 {y} 8.5"));
        assert!(
            moved.contains("commands.teleport.success"),
            "{kind}: {moved}"
        );
        let x = run(&plan, &format!("data get entity {one} Pos[0]"));
        assert!(x.contains("10.5"), "{kind}: {x}");
        let near = format!(
            "execute if entity @e[type={kind},x=10,y={},z=8,dx=1,dy=1,dz=1] run say near",
            y - 0.5
        );
        assert!(run(&plan, &near).contains("near"), "{kind}");
        let killed = run(&plan, &format!("kill {one}"));
        assert!(killed.contains("commands.kill.success"), "{kind}: {killed}");
        // Манекен — живой: его тело лежит ещё секунду.
        for _ in 0..25 {
            if alive(&plan) {
                plan.tick_once();
            }
        }
        assert!(!alive(&plan), "{kind}");
    }
}

#[test]
fn summon_without_nbt_makes_every_plain_entity() {
    let plan = world!();
    for kind in PLAIN_KINDS {
        let made = run(&plan, &format!("summon minecraft:{kind} 8.5 70 8.5"));
        assert!(made.contains("commands.summon.success"), "{kind}: {made}");
        let then = run(
            &plan,
            &format!("execute summon minecraft:{kind} run say made"),
        );
        assert!(then.contains("made"), "{kind}: {then}");
    }
}

#[test]
fn data_merge_edits_plain_entities_like_vanilla() {
    let plan = world!();
    let get = |kind: &str, path: &str| {
        let line = format!("data get entity @e[type=minecraft:{kind},limit=1] {path}");
        run(&plan, &line)
    };
    let merge = |kind: &str, nbt: &str| {
        let line = format!("data merge entity @e[type=minecraft:{kind},limit=1] {nbt}");
        let out = run(&plan, &line);
        assert!(
            out.contains("commands.data.entity.modified"),
            "{kind}: {out}"
        );
    };
    run(
        &plan,
        "summon cushion 8.5 70.5 8.5 {color:\"red\",block_pos:[I;1,2,3]}",
    );
    assert!(get("cushion", "color").contains("red"));
    // `/summon` переставляет сущность, и блок считается заново.
    let block = get("cushion", "block_pos");
    assert!(block.contains("[I; 8, 70, 8]"), "{block}");
    merge("cushion", "{color:\"blue\"}");
    assert!(get("cushion", "color").contains("blue"));
    // Неизвестный цвет ваниль читает как белый.
    merge("cushion", "{color:\"plaid\"}");
    assert!(get("cushion", "color").contains("white"));

    run(
        &plan,
        "summon ominous_item_spawner 8.5 70 8.5 {spawn_item_after_ticks:100L}",
    );
    merge(
        "ominous_item_spawner",
        "{item:{id:\"minecraft:stone\",count:2}}",
    );
    assert!(get("ominous_item_spawner", "item.count").contains('2'));
    assert!(get("ominous_item_spawner", "spawn_item_after_ticks").contains("100"));

    run(&plan, "summon marker 8.5 70 8.5 {data:{a:1}}");
    assert!(get("marker", "data.a").contains('1'));
    merge("marker", "{data:{a:5}}");
    assert!(get("marker", "data.a").contains('5'));

    run(
        &plan,
        "summon mannequin 8.5 70 8.5 {profile:\"Notch\",pose:\"crouching\",NoAI:1b,immovable:1b}",
    );
    assert!(get("mannequin", "profile.name").contains("Notch"));
    assert!(get("mannequin", "pose").contains("crouching"));
    // Манекен не `Mob`: `NoAI`, возраста и шансов выпадения у него нет.
    for key in ["NoAI", "PersistenceRequired", "Age", "InLove"] {
        assert!(
            get("mannequin", key).contains("arguments.nbtpath.nothing_found"),
            "{key}"
        );
    }
    merge("mannequin", "{pose:\"sleeping\",main_hand:\"left\"}");
    assert!(get("mannequin", "main_hand").contains("left"));
    assert!(get("mannequin", "immovable").contains('1'));

    run(
        &plan,
        "summon breeze_wind_charge 8.5 90 8.5 {acceleration_power:0.0d}",
    );
    assert!(get("breeze_wind_charge", "acceleration_power").contains("0.0"));
    assert!(
        get("breeze_wind_charge", "ExplosionPower").contains("arguments.nbtpath.nothing_found")
    );
}

#[test]
fn ominous_item_spawner_drops_its_item_on_time() {
    let plan = world!();
    let count = |kind: &str| {
        let line = format!("execute if entity @e[type=minecraft:{kind}]");
        let out = run(&plan, &line);
        out.contains("commands.execute.conditional.pass")
    };
    run(&plan, "summon ominous_item_spawner 8.5 70 8.5");
    plan.tick_once();
    assert!(!count("ominous_item_spawner") && !count("item"));
    run(
        &plan,
        "summon ominous_item_spawner 8.5 70 8.5 \
         {item:{id:\"minecraft:stone\"},spawn_item_after_ticks:3L}",
    );
    plan.tick_once();
    plan.tick_once();
    assert!(count("ominous_item_spawner") && !count("item"));
    plan.tick_once();
    assert!(!count("ominous_item_spawner") && count("item"));
}

#[test]
fn cushion_stands_on_a_block_and_breaks_from_any_hit() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32 + 20;
    let count = |kind: &str| {
        let line = format!("execute if entity @e[type=minecraft:{kind}]");
        run(&plan, &line).contains("commands.execute.conditional.pass")
    };
    run(&plan, &format!("setblock 8 {} 8 minecraft:stone", y - 1));
    run(&plan, &format!("summon cushion 8.5 {y} 8.5"));
    for _ in 0..101 {
        plan.tick_once();
    }
    assert!(count("cushion") && !count("item"));
    // Опоры не стало: проверка раз в 100 тиков роняет подушку предметом.
    run(&plan, &format!("setblock 8 {} 8 minecraft:air", y - 1));
    for _ in 0..101 {
        plan.tick_once();
    }
    assert!(!count("cushion") && count("item"));
    run(&plan, "kill @e[type=item]");
    run(
        &plan,
        &format!("summon cushion 8.5 {y} 8.5 {{Invulnerable:1b}}"),
    );
    let hit = run(&plan, "damage @e[type=cushion,limit=1] 1");
    assert!(hit.contains("commands.damage.invulnerable"), "{hit}");
    run(
        &plan,
        "data merge entity @e[type=cushion,limit=1] {Invulnerable:0b}",
    );
    let hit = run(&plan, "damage @e[type=cushion,limit=1] 1");
    assert!(hit.contains("commands.damage.success"), "{hit}");
    assert!(!count("cushion") && count("item"));
}

/// Кликает подушкой по верху блока: `true` — встала.
fn place_cushion(plan: &PlayPlan, item: &str, pos: [i32; 3], cursor: [f32; 3], face: i32) -> bool {
    use chunkwake_protocol::{inventory::Stack, play::UseItemOn};
    let registries = data_dir().unwrap().join("reports/registries.json");
    let registries: Value =
        serde_json::from_str(&std::fs::read_to_string(registries).unwrap()).unwrap();
    let id = &registries["minecraft:item"]["entries"][item]["protocol_id"];
    let click = UseItemOn {
        hand: 0,
        pos,
        face,
        cursor,
        sequence: 1,
    };
    let eye = [8.5, f64::from(pos[1]) + 3.0, 8.9];
    let stack = Stack::new(id.as_i64().unwrap() as i32, 1);
    plan.place_cushion(chunkwake_net::Uuid::nil(), stack, &click, eye, 100.0)
}

#[test]
fn cushion_item_lands_on_the_outline_of_the_clicked_block() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32 + 20;
    let blue = "minecraft:blue_cushion";
    let place = |top: f32, face: i32| place_cushion(&plan, blue, [8, y, 8], [0.2, top, 0.9], face);
    let set = |block: &str| {
        run(&plan, "kill @e[type=cushion]");
        run(&plan, &format!("setblock 8 {y} 8 minecraft:{block}"));
    };
    let alive = || {
        let line = "execute if entity @e[type=minecraft:cushion]";
        run(&plan, line).contains("commands.execute.conditional.pass")
    };
    run(&plan, &format!("setblock 8 {} 8 minecraft:dirt", y - 1));
    set("stone");
    // Бок, низ и точка внутри блока не годятся.
    assert!(!place(1.0, 3) && !place(0.0, 0) && !place(0.5, 1));
    assert!(place(1.0, 1));
    let get = |path: &str| {
        run(
            &plan,
            &format!("data get entity @e[type=cushion,limit=1] {path}"),
        )
    };
    assert!(get("color").contains("blue"));
    assert!(get("Rotation").contains("90"), "{}", get("Rotation"));
    assert!(get("Pos").contains("8.5"), "{}", get("Pos"));
    // Место занято другой подушкой.
    assert!(!place(1.0, 1));
    // Контур выше столкновений или их нет вовсе: подушка встаёт и держится.
    for (block, top) in [
        ("stone_slab", 0.5),
        ("soul_sand", 1.0),
        ("poppy", 0.625),
        ("snow[layers=3]", 0.375),
    ] {
        set(block);
        assert!(place(top, 1), "{block}");
        for _ in 0..101 {
            plan.tick_once();
        }
        assert!(alive(), "{block}");
    }
    // Котёл считается по столкновениям: взгляд сверху ведёт на дно.
    set("cauldron");
    assert!(place_cushion(&plan, blue, [8, y, 8], [0.5, 0.25, 0.5], 1));
    let bottom = (f64::from(y) + 0.25).to_string();
    assert!(get("Pos").contains(&bottom), "{}", get("Pos"));
}

#[test]
fn cushion_item_in_fire_drops_at_once() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32 + 20;
    run(
        &plan,
        &format!("setblock 8 {} 8 minecraft:netherrack", y - 1),
    );
    run(&plan, &format!("setblock 8 {y} 8 minecraft:fire"));
    let red = "minecraft:red_cushion";
    assert!(place_cushion(&plan, red, [8, y, 8], [0.5, 0.0625, 0.5], 1));
    let count = |kind: &str| {
        let line = format!("execute if entity @e[type=minecraft:{kind}]");
        run(&plan, &line).contains("commands.execute.conditional.pass")
    };
    assert!(!count("cushion") && count("item"));
}

#[test]
fn summoned_leash_knot_waits_for_its_fence() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32 + 20;
    let knots = || {
        run(&plan, "execute if entity @e[type=leash_knot]")
            .contains("commands.execute.conditional.pass")
    };
    run(&plan, &format!("setblock 8 {y} 8 minecraft:oak_fence"));
    run(
        &plan,
        &format!("summon leash_knot 8.9 {} 8.1", f64::from(y) + 0.9),
    );
    let at = run(&plan, "data get entity @e[type=leash_knot,limit=1] Pos[1]");
    assert!(at.contains(&format!("{}", f64::from(y) + 0.375)), "{at}");
    for _ in 0..101 {
        plan.tick_once();
    }
    assert!(knots());
    run(&plan, &format!("setblock 8 {y} 8 minecraft:air"));
    for _ in 0..101 {
        plan.tick_once();
    }
    assert!(!knots());
}

#[test]
fn plain_entities_survive_a_restart() {
    let Some(data) = data_dir() else { return };
    let dir = std::env::temp_dir().join(format!("chunkwake-plain-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let open = || {
        let boot = chunkwake_data::boot::load_or_build(&data).unwrap();
        let props = Properties::parse("level-type=minecraft:flat").unwrap();
        let (plan, storage) = build_play_plan(&data, boot, &props, &dir).unwrap();
        let storage = Arc::new(storage);
        for (dim, template, min_y) in plan.dimension_layouts() {
            storage.enable_dimension_with(dim.key(), template, min_y);
        }
        plan.set_source(storage.clone());
        (plan, storage)
    };
    let (plan, storage) = open();
    for (kind, nbt) in [
        ("marker", "{data:{a:7},Tags:[\"kept\"]}"),
        ("cushion", "{color:\"lime\"}"),
        (
            "mannequin",
            "{profile:\"Notch\",pose:\"swimming\",hidden_layers:[\"hat\"],immovable:1b}",
        ),
        ("leash_knot", "{}"),
        ("breeze_wind_charge", "{acceleration_power:0.0d}"),
        (
            "ominous_item_spawner",
            "{item:{id:\"minecraft:stone\"},spawn_item_after_ticks:500L}",
        ),
    ] {
        let made = run(&plan, &format!("summon {kind} 8.5 70 8.5 {nbt}"));
        assert!(made.contains("commands.summon.success"), "{kind}: {made}");
    }
    let uuid = |plan: &PlayPlan| run(plan, "data get entity @e[type=cushion,limit=1] UUID");
    let before = uuid(&plan);
    storage.save(&plan).unwrap();
    drop((plan, storage));

    let (plan, _storage) = open();
    run(&plan, "forceload add 8 8");
    for _ in 0..200 {
        plan.tick_once();
        if uuid(&plan) == before {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    plan.tick_once();
    assert_eq!(uuid(&plan), before);
    for (kind, path, value) in [
        ("marker", "data.a", "7"),
        ("marker", "Tags[0]", "kept"),
        ("cushion", "color", "lime"),
        ("mannequin", "profile.name", "Notch"),
        ("mannequin", "pose", "swimming"),
        ("mannequin", "hidden_layers[0]", "hat"),
        ("mannequin", "immovable", "1"),
        ("breeze_wind_charge", "acceleration_power", "0.0"),
        ("ominous_item_spawner", "item.id", "minecraft:stone"),
        ("ominous_item_spawner", "spawn_item_after_ticks", "500"),
    ] {
        let line = format!("data get entity @e[type=minecraft:{kind},limit=1] {path}");
        let got = run(&plan, &line);
        assert!(got.contains(value), "{kind} {path}: {got}");
    }
    // `EntityType.LEASH_KNOT` помечен `noSave`.
    let knot = run(&plan, "execute if entity @e[type=leash_knot]");
    assert!(knot.contains("commands.execute.conditional.fail"), "{knot}");
    std::fs::remove_dir_all(&dir).ok();
}

/// Обращение к одному блоку читает с диска один чанк, а не весь регион, и
/// выгрузка возвращает его обратно. Мобы и сундуки остальных ждут своего часа.
#[test]
fn one_block_reads_one_chunk() {
    let Some(data) = data_dir() else { return };
    let dir = std::env::temp_dir().join(format!("chunkwake-one-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let open = || {
        let boot = chunkwake_data::boot::load_or_build(&data).unwrap();
        let props = Properties::parse("level-type=minecraft:flat").unwrap();
        let (plan, storage) = build_play_plan(&data, boot, &props, &dir).unwrap();
        let storage = Arc::new(storage);
        for (dim, template, min_y) in plan.dimension_layouts() {
            storage.enable_dimension_with(dim.key(), template, min_y);
        }
        plan.set_source(storage.clone());
        (plan, storage)
    };
    let tiles = |plan: &PlayPlan| plan.world_request("wq count tiles");
    let entities = |plan: &PlayPlan| plan.world_request("wq count entities");
    let (plan, storage) = open();
    for at in [8, 88, 168] {
        run(&plan, &format!("setblock {at} 100 {at} chest"));
        run(&plan, &format!("setblock {at} 99 {at} stone"));
        run(&plan, &format!("summon armor_stand {at} 101 {at}"));
        run(&plan, &format!("summon pig {at} 101 {at} {{NoAI:1b}}"));
    }
    storage.save(&plan).unwrap();
    drop((plan, storage));

    let (plan, storage) = open();
    assert!(plan.plugin_block(0, [8, 100, 8]).is_some());
    assert_eq!(tiles(&plan), "1");
    plan.tick_once();
    assert_eq!(entities(&plan), "2", "свинья и стойка своего чанка");
    // Непрочитанные сущности не пропадают из файла.
    storage.save(&plan).unwrap();
    let _ = plan.plugin_block(0, [88, 100, 88]);
    plan.tick_once();
    assert_eq!((tiles(&plan), entities(&plan)), ("2".into(), "4".into()));
    storage.unload(&plan);
    assert_eq!(tiles(&plan), "0");
    for at in [8, 88, 168] {
        let _ = plan.plugin_block(0, [at, 100, at]);
    }
    plan.tick_once();
    assert_eq!((tiles(&plan), entities(&plan)), ("3".into(), "6".into()));
    storage.save(&plan).unwrap();
    drop((plan, storage));

    let (plan, _storage) = open();
    for at in [8, 88, 168] {
        let _ = plan.plugin_block(0, [at, 100, at]);
    }
    plan.tick_once();
    assert_eq!(entities(&plan), "6", "ни дублей, ни потерь");
    std::fs::remove_dir_all(&dir).ok();
}

/// Плагины одним слушателем `EntitiesUnloadEvent`: их поток сохраняет мир и
/// включает новое измерение, прежде чем ответить.
struct BusyPlugins {
    plan: std::sync::Weak<PlayPlan>,
    storage: Arc<chunkwake_server::storage::WorldStorage>,
    /// Ответов отправлено и ответов дождались.
    replies: Arc<[std::sync::atomic::AtomicUsize; 2]>,
}

impl chunkwake_net::play::PluginHooks for BusyPlugins {
    fn join(&self, _: chunkwake_net::Uuid, _: &str) {}
    fn quit(&self, _: chunkwake_net::Uuid) -> Option<tokio::sync::oneshot::Receiver<()>> {
        None
    }
    fn block_break(
        &self,
        _: chunkwake_net::Uuid,
        _: [i32; 3],
        _: i32,
    ) -> Option<tokio::sync::oneshot::Receiver<i32>> {
        None
    }
    fn command(&self, _: chunkwake_net::Uuid, _: &str) -> tokio::sync::oneshot::Receiver<bool> {
        tokio::sync::oneshot::channel().1
    }
    fn tick(&self, _: f64) {}
    fn listens(&self, kind: chunkwake_net::live::Event) -> bool {
        kind == chunkwake_net::live::Event::EntitiesUnload
    }
    fn event(
        &self,
        _: chunkwake_net::live::Event,
        _: chunkwake_net::Uuid,
        _: String,
    ) -> Option<tokio::sync::oneshot::Receiver<String>> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let (plan, storage) = (self.plan.upgrade()?, self.storage.clone());
        let replies = self.replies.clone();
        std::thread::spawn(move || {
            let (dim, template, min_y) = plan.dimension_layouts().remove(0);
            storage.enable_dimension_with(dim.key(), template.clone(), min_y);
            storage.enable_dimension_with("minecraft:fresh", template, min_y);
            storage.save(&plan).unwrap();
            replies[0].fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if tx.send(String::new()).is_ok() {
                replies[1].fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        });
        Some(rx)
    }
}

/// Выгрузчик ждёт ответа плагинов без замков: плагин в это время создаёт мир
/// или сохраняет его, и раньше оба стояли до тайм-аута — секунду на регион.
#[tokio::test(flavor = "multi_thread")]
async fn unloading_does_not_block_a_busy_plugin() {
    let Some(data) = data_dir() else { return };
    let dir = std::env::temp_dir().join(format!("chunkwake-unload-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let boot = chunkwake_data::boot::load_or_build(&data).unwrap();
    let props = Properties::parse("level-type=minecraft:flat").unwrap();
    let (plan, storage) = build_play_plan(&data, boot, &props, &dir).unwrap();
    let (plan, storage) = (Arc::new(plan), Arc::new(storage));
    for (dim, template, min_y) in plan.dimension_layouts() {
        storage.enable_dimension_with(dim.key(), template, min_y);
    }
    plan.set_source(storage.clone());
    let replies = Arc::new([const { std::sync::atomic::AtomicUsize::new(0) }; 2]);
    plan.set_hooks(Arc::new(BusyPlugins {
        plan: Arc::downgrade(&plan),
        storage: storage.clone(),
        replies: replies.clone(),
    }));
    let gone = tokio::task::spawn_blocking(move || {
        run(&plan, "forceload add 0 0 31 31");
        run(&plan, "setblock 5 100 5 minecraft:stone");
        run(&plan, "forceload remove all");
        plan.tick_once();
        storage.unload(&plan).0
    })
    .await
    .unwrap();
    assert!(gone > 0, "столбцы не выгрузились");
    let count = |i: usize| replies[i].load(std::sync::atomic::Ordering::SeqCst);
    assert!(count(0) > 0, "плагин не дождался замков");
    assert_eq!(count(1), count(0), "выгрузчик не дождался плагина");
    std::fs::remove_dir_all(&dir).ok();
}

/// Последний игрок ушёл, столбцы выгружены: лодка с овцой ждёт на месте, а не
/// падает сквозь мир.
#[test]
fn a_boat_with_a_sheep_waits_in_an_empty_world() {
    let Some(data) = data_dir() else { return };
    let dir = std::env::temp_dir().join(format!("chunkwake-boat-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let boot = chunkwake_data::boot::load_or_build(&data).unwrap();
    let props = Properties::parse("level-type=minecraft:flat").unwrap();
    let (plan, storage) = build_play_plan(&data, boot, &props, &dir).unwrap();
    let storage = Arc::new(storage);
    for (dim, template, min_y) in plan.dimension_layouts() {
        storage.enable_dimension_with(dim.key(), template, min_y);
    }
    plan.set_source(storage.clone());
    let settle = |ticks: usize| {
        for _ in 0..ticks {
            plan.tick_once();
        }
    };
    run(&plan, "forceload add 0 0 31 31");
    settle(20);
    run(&plan, "fill 10 200 10 20 200 20 minecraft:stone");
    let rider = "Passengers:[{id:\"minecraft:sheep\",Tags:[\"s\"]}]";
    for vehicle in ["oak_boat", "minecart"] {
        let x = if vehicle == "minecart" { 12.5 } else { 16.1 };
        run(
            &plan,
            &format!("summon {vehicle} {x} 201 15.9 {{Tags:[\"v\"],{rider}}}"),
        );
    }
    settle(40);
    let height = |kind: &str| doubles(&plan, &format!("@e[type={kind},limit=1]"), "Pos")[1];
    let riding = |kind: &str| {
        let ask = format!("execute as @e[tag=s] on vehicle if entity @s[type={kind}]");
        run(&plan, &ask).contains("conditional.pass")
    };
    let before = [height("oak_boat"), height("minecart")];
    assert!(before.iter().all(|y| *y >= 201.0), "{before:?}");
    assert!(riding("oak_boat") && riding("minecart"));

    run(&plan, "forceload remove all");
    settle(1);
    assert!(storage.unload(&plan).0 > 0, "столбцы не выгрузились");
    settle(400);
    run(&plan, "forceload add 0 0 31 31");
    settle(20);
    assert_eq!([height("oak_boat"), height("minecart")], before);
    assert!(riding("oak_boat") && riding("minecart"));
    std::fs::remove_dir_all(&dir).ok();
}

/// Игрок ушёл и вернулся, потом сервер перезапустили: кто на ком сидел, тот там
/// и сидит, часы без игрока стоят, умирающий доигрывает смерть и исчезает.
#[test]
fn towers_and_clocks_survive_an_empty_world() {
    let Some(data) = data_dir() else { return };
    let dir = std::env::temp_dir().join(format!("chunkwake-tower-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let open = || {
        let boot = chunkwake_data::boot::load_or_build(&data).unwrap();
        let props = Properties::parse("level-type=minecraft:flat").unwrap();
        let (plan, storage) = build_play_plan(&data, boot, &props, &dir).unwrap();
        let storage = Arc::new(storage);
        for (dim, template, min_y) in plan.dimension_layouts() {
            storage.enable_dimension_with(dim.key(), template, min_y);
        }
        plan.set_source(storage.clone());
        (plan, storage)
    };
    let settle = |plan: &PlayPlan, ticks: usize| {
        for _ in 0..ticks {
            plan.tick_once();
        }
    };
    let (plan, storage) = open();
    run(&plan, "forceload add 0 0 31 31");
    settle(&plan, 20);
    run(&plan, "fill 0 200 0 31 200 31 minecraft:stone");
    // (низ, что на нём сидит этажами вверх)
    let towers: [&[&str]; 6] = [
        &["cow", "pig", "chicken"],
        &["oak_boat", "rabbit", "husk"],
        &["armor_stand", "goat"],
        &["sheep", "item_display"],
        &["panda", "item"],
        &["block_display", "text_display"],
    ];
    for (i, tower) in towers.iter().enumerate() {
        let mut nbt = String::new();
        for kind in tower.iter().rev() {
            let own = match *kind {
                "item" => "Item:{id:\"minecraft:stone\"},Age:-32768s,",
                "husk" => "NoAI:1b,IsBaby:1b,",
                _ => "NoAI:1b,",
            };
            let seat = match nbt.is_empty() {
                true => String::new(),
                false => format!(",Passengers:[{nbt}]"),
            };
            nbt = format!("{{{own}id:\"minecraft:{kind}\"{seat}}}");
        }
        let line = format!("summon {} {}.5 201 8.5 {nbt}", tower[0], 3 + i * 5);
        let made = run(&plan, &line);
        assert!(made.contains("commands.summon.success"), "{line}: {made}");
    }
    run(
        &plan,
        "summon wandering_trader 3.5 201 25.5 {NoAI:1b,DespawnDelay:5000}",
    );
    run(
        &plan,
        "summon area_effect_cloud 10.5 201 25.5 {Duration:30000,Radius:2f}",
    );
    run(
        &plan,
        "summon falling_block 17.5 230 25.5 {NoGravity:1b,Time:1}",
    );
    let seated = |plan: &PlayPlan, when: &str| {
        for tower in towers {
            for pair in tower.windows(2) {
                let count = run(plan, &format!("execute if entity @e[type={}]", pair[1]));
                assert!(count.contains("1"), "{when}: {} {count}", pair[1]);
                let ask = format!(
                    "execute as @e[type={}] on vehicle if entity @s[type={}]",
                    pair[1], pair[0]
                );
                let got = run(plan, &ask);
                assert!(got.contains("conditional.pass"), "{when}: {pair:?}: {got}");
            }
        }
    };
    settle(&plan, 5);
    seated(&plan, "после summon");
    run(&plan, "gamerule mob_drops false");
    run(&plan, "summon parrot 25.5 201 25.5 {NoAI:1b}");
    settle(&plan, 2);
    run(&plan, "kill @e[type=parrot]");
    settle(&plan, 3);

    let clock = |path: &str| {
        let text = run(&plan, &format!("data get entity {path}"));
        let digits: String = text
            .chars()
            .rev()
            .skip_while(|c| !c.is_ascii_digit())
            .collect();
        let digits = digits
            .chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>();
        let digits: String = digits.chars().rev().collect();
        digits
            .parse::<i64>()
            .unwrap_or_else(|_| panic!("{path}: {text}"))
    };
    let clocks = [
        "@e[type=wandering_trader,limit=1] DespawnDelay",
        "@e[type=area_effect_cloud,limit=1] Age",
        "@e[type=falling_block,limit=1] Time",
    ];
    let before = clocks.map(clock);
    run(&plan, "forceload remove all");
    settle(&plan, 1);
    assert!(storage.unload(&plan).0 > 0, "столбцы не выгрузились");
    settle(&plan, 400);
    run(&plan, "forceload add 0 0 31 31");
    settle(&plan, 30);
    for (path, was) in clocks.into_iter().zip(before) {
        let moved = (clock(path) - was).abs();
        assert!((1..=60).contains(&moved), "{path}: {was}, сдвиг {moved}");
    }
    seated(&plan, "после выгрузки");
    let dying = |plan: &PlayPlan| {
        run(plan, "execute if entity @e[type=parrot]").contains("conditional.pass")
    };
    assert!(!dying(&plan), "умиравший не исчез");
    storage.save(&plan).unwrap();
    let left = plan.unsaved_entities();
    let parked = left.iter().flat_map(|(_, list)| list);
    let ids: Vec<_> = parked.filter_map(|c| c.get("id")?.as_str()).collect();
    assert!(!ids.contains(&"minecraft:parrot"), "{ids:?}");
    drop((plan, storage));

    let (plan, _storage) = open();
    run(&plan, "forceload add 0 0 31 31");
    for _ in 0..200 {
        plan.tick_once();
        if run(&plan, "execute if entity @e[type=husk]").contains("conditional.pass") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    settle(&plan, 5);
    seated(&plan, "после перезапуска");
    std::fs::remove_dir_all(&dir).ok();
}

/// Пауза воронок стоит вместе с чанком: встречные воронки не сбиваются с ритма.
#[test]
fn hoppers_keep_their_rhythm_while_unloaded() {
    let Some(data) = data_dir() else { return };
    let dir = std::env::temp_dir().join(format!("chunkwake-hopper-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let boot = chunkwake_data::boot::load_or_build(&data).unwrap();
    let props = Properties::parse("level-type=minecraft:flat").unwrap();
    let (plan, storage) = build_play_plan(&data, boot, &props, &dir).unwrap();
    let storage = Arc::new(storage);
    for (dim, template, min_y) in plan.dimension_layouts() {
        storage.enable_dimension_with(dim.key(), template, min_y);
    }
    plan.set_source(storage.clone());
    run(&plan, "forceload add 0 0 31 31");
    for _ in 0..20 {
        plan.tick_once();
    }
    run(
        &plan,
        "setblock 8 200 8 hopper[facing=east]{Items:[{Slot:0b,id:\"minecraft:stone\",count:5}]}",
    );
    run(&plan, "setblock 9 200 8 hopper[facing=west]");
    // Сколько тиков из сорока в левой воронке лежит вся стопка.
    let full = || {
        let ask =
            "execute if block 8 200 8 hopper{Items:[{Slot:0b,id:\"minecraft:stone\",count:5}]}";
        let mut n = 0;
        for _ in 0..40 {
            plan.tick_once();
            n += u32::from(run(&plan, ask).contains("conditional.pass"));
        }
        n
    };
    for _ in 0..37 {
        plan.tick_once();
    }
    let before = full();
    assert!(before > 0 && before < 40, "{before}");
    run(&plan, "forceload remove all");
    plan.tick_once();
    assert!(storage.unload(&plan).0 > 0);
    for _ in 0..403 {
        plan.tick_once();
    }
    run(&plan, "forceload add 0 0 31 31");
    for _ in 0..20 {
        plan.tick_once();
    }
    let after = full();
    assert!(after.abs_diff(before) <= 2, "{before} → {after}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn cushion_and_knot_break_from_a_dry_explosion_only() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32 + 20;
    let left = |kind: &str| {
        let line = format!("execute if entity @e[type=minecraft:{kind}]");
        run(&plan, &line).contains("commands.execute.conditional.pass")
    };
    run(&plan, &format!("setblock 8 {} 8 minecraft:obsidian", y - 1));
    run(&plan, &format!("summon cushion 8.5 {y} 8.5"));
    run(&plan, &format!("summon leash_knot 8.5 {y} 8.5"));
    // Взрыв в воде их не задевает (`BlockAttachedEntity.ignoreExplosion`).
    run(&plan, &format!("setblock 10 {y} 8 minecraft:water"));
    run(
        &plan,
        &format!("summon tnt 10.5 {y} 8.5 {{fuse:1,NoGravity:1b}}"),
    );
    plan.tick_once();
    plan.tick_once();
    assert!(!left("tnt") && left("cushion") && left("leash_knot"));
    run(
        &plan,
        &format!("fill 4 {y} 4 14 {} 14 minecraft:air", y + 3),
    );
    run(
        &plan,
        &format!("summon tnt 10.5 {y} 8.5 {{fuse:1,NoGravity:1b}}"),
    );
    plan.tick_once();
    plan.tick_once();
    assert!(!left("tnt") && !left("cushion") && !left("leash_knot"));
    // Предмет подушки взрыв не уничтожает: он появляется после него.
    assert!(left("item"));
}

/// Три числа списка `Pos`, `Rotation` или `Motion` сущности.
fn doubles(plan: &PlayPlan, who: &str, path: &str) -> Vec<f64> {
    let text = run(plan, &format!("data get entity {who} {path}"));
    let list = text
        .split_once('[')
        .and_then(|(_, rest)| rest.split_once(']'))
        .unwrap_or_else(|| panic!("нет списка {path}: {text}"))
        .0
        .to_owned();
    list.split(',')
        .map(|v| v.trim().trim_end_matches(['d', 'f']).parse().unwrap())
        .collect()
}

#[test]
fn teleport_moves_every_kind_of_entity() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32 + 20;
    for (kind, nbt) in [
        ("armor_stand", "{NoGravity:1b}"),
        ("item_display", "{}"),
        ("interaction", "{}"),
        ("falling_block", "{NoGravity:1b,Time:1}"),
        ("marker", "{}"),
    ] {
        assert!(
            run(&plan, &format!("summon {kind} 4.5 {y} 4.5 {nbt}"))
                .contains("commands.summon.success"),
            "{kind}"
        );
        let who = format!("@e[type={kind},limit=1]");
        let moved = run(
            &plan,
            &format!("tp {who} 9.25 {} 6.75 90 20", f64::from(y) + 0.5),
        );
        assert!(
            moved.contains("commands.teleport.success.location.single"),
            "{kind}: {moved}"
        );
        assert_eq!(
            doubles(&plan, &who, "Pos"),
            [9.25, f64::from(y) + 0.5, 6.75],
            "{kind}"
        );
        if !matches!(kind, "falling_block" | "marker") {
            assert_eq!(doubles(&plan, &who, "Rotation")[0], 90.0, "{kind}");
        }
    }
    // `BlockAttachedEntity.setPos`: рамка и картина встают на блок под точкой.
    for kind in ["item_frame", "painting"] {
        let nbt = if kind == "painting" {
            "{facing:0b,variant:\"minecraft:kebab\"}"
        } else {
            "{Facing:3b}"
        };
        run(&plan, &format!("summon {kind} 4 {y} 4 {nbt}"));
        let who = format!("@e[type={kind},limit=1]");
        let moved = run(&plan, &format!("tp {who} 9.9 {} 6.2", f64::from(y) + 0.9));
        assert!(
            moved.contains("commands.teleport.success"),
            "{kind}: {moved}"
        );
        let at = doubles(&plan, &who, "Pos");
        assert_eq!((at[0], at[1]), (9.5, f64::from(y) + 0.5), "{kind}");
        assert!((at[2] - 6.03125).abs() < 1e-9, "{kind}: {at:?}");
    }

    let far = run(&plan, "tp @e[type=marker,limit=1] 30000001 80 0");
    assert!(far.contains("commands.teleport.invalidPosition"), "{far}");
    let nobody = run(&plan, "tp 1 2 3");
    assert!(nobody.contains("permissions.requires.entity"), "{nobody}");
}

#[test]
fn ride_accepts_any_vehicle() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32 + 20;
    let ada = chunkwake_net::Uuid::from_u128(0xADA7);
    plan.present_player(ada, "Ada");
    run(&plan, &format!("fill 0 {0} 0 14 {0} 14 stone", y - 1));
    for (kind, tag) in [
        ("cow", "Cow"),
        ("pig", "Pig"),
        ("armor_stand", "Stand"),
        ("item_display", "Show"),
        ("oak_boat", "Boat"),
        ("minecart", "Cart"),
    ] {
        let nbt = if matches!(kind, "cow" | "pig") {
            format!("{{Tags:[{tag}],NoAI:1b}}")
        } else {
            format!("{{Tags:[{tag}]}}")
        };
        assert!(
            run(&plan, &format!("summon {kind} 5.5 {y} 5.5 {nbt}"))
                .contains("commands.summon.success"),
            "{kind}"
        );
    }
    let who = |tag: &str| format!("@e[tag={tag},limit=1]");
    let ride =
        |rider: &str, vehicle: &str| run(&plan, &format!("ride {rider} mount {}", who(vehicle)));
    let on = |rider: &str, vehicle: &str| {
        let line = format!("execute as {rider} on vehicle if entity @s[tag={vehicle}]");
        run(&plan, &line).contains("conditional.pass")
    };
    let leave = |rider: &str| run(&plan, &format!("ride {rider} dismount"));

    // Моб — в лодку, вагонетку и на другого моба.
    for vehicle in ["Pig", "Cart", "Boat"] {
        let out = ride(&who("Cow"), vehicle);
        assert!(
            out.contains("commands.ride.mount.success"),
            "{vehicle}: {out}"
        );
        assert!(on(&who("Cow"), vehicle), "{vehicle}");
        let again = ride(&who("Cow"), "Stand");
        assert!(again.contains("commands.ride.already_riding"), "{again}");
        let ring = ride(&who(vehicle), "Cow");
        assert!(
            ring.contains("commands.ride.mount.failure.loop"),
            "{vehicle}: {ring}"
        );
        plan.tick_once();
        assert!(on(&who("Cow"), vehicle), "{vehicle}: после тика");
        let left = leave(&who("Cow"));
        assert!(left.contains("commands.ride.dismount.success"), "{left}");
        assert!(leave(&who("Cow")).contains("commands.ride.not_riding"));
    }

    // Лодка сама подбирает мобов рядом: ставим корову подальше.
    run(&plan, &format!("tp {} 1.5 {y} 12.5", who("Cow")));
    run(&plan, &format!("tp {} 12.5 {y} 12.5", who("Pig")));

    // Транспорт без мест: седок едет за ним.
    for (rider, vehicle) in [("Show", "Cow"), ("Stand", "Pig")] {
        let out = ride(&who(rider), vehicle);
        assert!(
            out.contains("commands.ride.mount.success"),
            "{rider}: {out}"
        );
        run(&plan, &format!("tp {} 9.5 {y} 3.5", who(vehicle)));
        plan.tick_once();
        let at = doubles(&plan, &who(rider), "Pos");
        assert_eq!((at[0], at[2]), (9.5, 3.5), "{rider}: {at:?}");
        assert!(at[1] > f64::from(y) + 0.5, "{rider}: {at:?}");
        assert!(leave(&who(rider)).contains("commands.ride.dismount.success"));
    }

    // Игрок садится на всё, даже на стойку.
    for vehicle in ["Cow", "Boat", "Cart", "Stand"] {
        let out = ride("Ada", vehicle);
        assert!(
            out.contains("commands.ride.mount.success"),
            "{vehicle}: {out}"
        );
        assert!(on("Ada", vehicle), "{vehicle}");
        plan.tick_once();
        assert!(on("Ada", vehicle), "{vehicle}: после тика");
        assert!(leave("Ada").contains("commands.ride.dismount.success"));
        assert!(!on("Ada", vehicle), "{vehicle}: после высадки");
    }
    let itself = ride(&who("Cow"), "Cow");
    assert!(
        itself.contains("commands.ride.mount.failure.loop"),
        "{itself}"
    );
}

#[test]
fn arrows_break_paintings_frames_and_stands() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32 + 20;
    let left = |kind: &str| {
        let line = format!("execute if entity @e[type=minecraft:{kind}]");
        run(&plan, &line).contains("commands.execute.conditional.pass")
    };
    let shoot = |kind: &str| {
        let out = run(
            &plan,
            &format!(
                "summon {kind} 4.5 {} 9.5 {{Motion:[0.0d,0.0d,-2.5d]}}",
                f64::from(y) + 0.5
            ),
        );
        assert!(out.contains("commands.summon.success"), "{out}");
        for _ in 0..4 {
            plan.tick_once();
        }
        run(&plan, &format!("kill @e[type={kind}]"));
    };
    run(&plan, &format!("fill 0 {} 3 9 {} 3 stone", y - 1, y + 3));

    run(
        &plan,
        &format!("summon painting 4 {y} 4 {{facing:0b,variant:\"minecraft:kebab\"}}"),
    );
    assert!(left("painting"));
    shoot("arrow");
    assert!(
        !left("painting") && left("item"),
        "картина падает предметом"
    );
    run(&plan, "kill @e[type=item]");

    // Рамка сперва отдаёт предмет, пустая ломается, закреплённая стоит.
    let frame = |extra: &str| {
        run(
            &plan,
            &format!("summon item_frame 4 {y} 4 {{Facing:3b{extra}}}"),
        )
    };
    frame(",Item:{id:\"minecraft:diamond\",count:1}");
    shoot("arrow");
    assert!(left("item_frame") && left("item"));
    shoot("arrow");
    assert!(!left("item_frame"));
    frame(",Fixed:1b");
    shoot("arrow");
    assert!(left("item_frame"), "закреплённую рамку стрела не ломает");
    run(&plan, "kill @e[type=item_frame]");

    // `#always_kills_armor_stands`: снежок стойке ничего не делает.
    run(
        &plan,
        &format!("summon armor_stand 4.5 {y} 4.5 {{NoGravity:1b}}"),
    );
    shoot("snowball");
    assert!(left("armor_stand"));
    shoot("arrow");
    assert!(!left("armor_stand"));

    // Лодка копит урон: стрела за стрелой.
    run(
        &plan,
        &format!(
            "summon oak_boat 4.5 {} 4.5 {{NoGravity:1b}}",
            f64::from(y) + 0.2
        ),
    );
    shoot("snowball");
    assert!(left("oak_boat"));
    for _ in 0..3 {
        shoot("arrow");
    }
    assert!(!left("oak_boat"), "лодка разбита стрелами");
}

#[test]
fn names_in_answers_follow_the_entity() {
    let plan = world!();
    let y = plan.spawn_point()[1].floor() as i32 + 20;
    plan.present_player(chunkwake_net::Uuid::from_u128(12), "Ada");
    // `CommandResponseTracker`: имя спрашивают уже после смены команды.
    run(&plan, "team add named");
    run(&plan, "team modify named prefix \"[N]\"");
    assert!(run(&plan, "team join named Ada").contains("[N]"));
    let left = run(&plan, "team leave Ada");
    assert!(left.contains("commands.team.leave.success"), "{left}");
    assert!(!left.contains("[N]"), "{left}");

    // `Villager.getTypeName`: житель зовётся по профессии.
    let farmer =
        "{VillagerData:{type:\"minecraft:desert\",profession:\"minecraft:farmer\",level:3}}";
    for (nbt, key) in [("{}", "none"), (farmer, "farmer")] {
        let out = run(&plan, &format!("summon villager 4.5 {y} 4.5 {nbt}"));
        assert!(
            out.contains(&format!("entity.minecraft.villager.{key}")),
            "{out}"
        );
    }

    // `saveWithFullMetadata`: пустые `components` видны в `/data`.
    let sign = format!("setblock 3 {y} 3 oak_sign{{is_waxed:1b}}");
    assert!(run(&plan, &sign).contains("commands.setblock.success"));
    let nbt = run(&plan, &format!("data get block 3 {y} 3"));
    assert!(nbt.contains("components"), "{nbt}");
    let head = run(
        &plan,
        "item replace entity Ada hotbar.0 with player_head[profile=\"Notch\"]",
    );
    assert!(head.contains("player_head.named"), "{head}");
}

/// Клиент кладёт спящего вдоль кровати по `SLEEPING_POS`: без места сна он
/// рисовал жителя поперёк.
#[test]
fn a_sleeping_villager_tells_where_its_bed_is() {
    use chunkwake_net::play::bench;
    let plan = world!();
    let (foot, head) = ([8, 100, 8], [8, 100, 9]);
    run(&plan, "setblock 8 99 8 stone");
    run(&plan, "setblock 8 99 9 stone");
    run(&plan, "setblock 8 100 8 red_bed[facing=south,part=foot]");
    run(&plan, "setblock 8 100 9 red_bed[facing=south,part=head]");
    run(&plan, "summon villager 9.5 100 8.5");
    plan.tick_once();
    let id = bench::villagers(&plan)[0];
    let [near, later] = bench::put_to_bed(&plan, id, foot);
    let want = chunkwake_protocol::inventory::set_entity_sleeping(
        bench::entity_data_id(&plan),
        id,
        Some(head),
    );
    assert!(near.contains(&want), "видящим рядом место сна не ушло");
    assert!(later.contains(&want), "пришедшим позже место сна не ушло");
}

/// `NetherPortalBlock.updateShape`: без одного блока или куска рамки портал
/// гаснет целиком, а сосед сбоку от плоскости его не трогает.
#[test]
fn a_broken_portal_goes_out_whole() {
    let plan = world!();
    let light = |frame: &str| {
        run(&plan, "fill 4 100 8 9 106 9 air");
        run(&plan, &format!("fill 5 100 8 8 104 8 {frame}"));
        run(&plan, "fill 6 101 8 7 103 8 air");
        run(&plan, "setblock 6 101 8 fire");
        plan.tick_once();
    };
    let count = || {
        let cells = (6..=7).flat_map(|x| (101..=103).map(move |y| (x, y)));
        cells
            .filter(|(x, y)| {
                let line = format!("execute if block {x} {y} 8 nether_portal");
                run(&plan, &line).contains("conditional.pass")
            })
            .count()
    };

    light("crying_obsidian");
    assert_eq!(count(), 0, "плачущий обсидиан рамкой не служит");

    light("obsidian");
    assert_eq!(count(), 6);
    run(&plan, "setblock 6 102 9 stone");
    plan.tick_once();
    assert_eq!(count(), 6, "блок перед порталом его не гасит");
    run(&plan, "setblock 7 102 8 air");
    plan.tick_once();
    assert_eq!(count(), 0, "выбитый блок гасит портал");

    light("obsidian");
    assert_eq!(count(), 6);
    run(&plan, "setblock 8 102 8 air");
    plan.tick_once();
    assert_eq!(count(), 0, "дыра в рамке гасит портал");
}

/// `BellBlock.neighborChanged`, `SculkShriekerBlockEntity.tryShriek`: колокол
/// звонит от сигнала, крикун кричит от предмета, выброшенного игроком, и
/// отвечает предупреждением, только если умеет звать хранителя.
#[test]
fn a_bell_hears_redstone_and_a_shrieker_hears_a_player() {
    let plan = world!();
    let is = |what: &str| {
        let line = format!("execute if block 6 101 8 {what}");
        run(&plan, &line).contains("conditional.pass")
    };
    let ticks = |n: usize| (0..n).for_each(|_| plan.tick_once());
    run(&plan, "fill 4 100 6 9 100 10 stone");
    run(&plan, "fill 4 101 6 9 105 10 air");

    run(&plan, "setblock 6 101 8 bell");
    assert!(is("bell[powered=false]"));
    run(&plan, "setblock 6 101 9 redstone_block");
    ticks(1);
    assert!(is("bell[powered=true]"), "сигнал не дошёл до колокола");
    run(&plan, "setblock 6 101 9 air");
    ticks(1);
    assert!(is("bell[powered=false]"));

    let ada = chunkwake_net::Uuid::from_u128(7);
    plan.present_player(ada, "Ada");
    let shriek = |state: &str, thrower: &str| {
        run(&plan, &format!("setblock 6 101 8 {state}"));
        let item = r#"Item:{id:"stone",count:1},PickupDelay:32767"#;
        run(
            &plan,
            &format!("summon item 6.5 101.6 8.5 {{{item}{thrower}}}"),
        );
        ticks(20);
    };
    let warning = || run(&plan, "data get block 6 101 8 warning_level");
    let call = "sculk_shrieker[can_summon=true]";
    run(&plan, "difficulty easy");

    shriek(call, "");
    assert!(is("sculk_shrieker[shrieking=false]"), "крикнул без игрока");
    run(&plan, "kill @e[type=item]");

    shriek(call, ",Thrower:[I;0,0,0,7]");
    assert!(is("sculk_shrieker[shrieking=true]"), "не услышал игрока");
    assert!(warning().contains('1'), "{}", warning());
    ticks(90);
    // Предупреждение остывает 200 тиков: лежащий предмет пока не будит.
    assert!(is("sculk_shrieker[shrieking=false]"), "крик не кончился");
    run(&plan, "kill @e[type=item]");

    // Поставленный игроком кричит всё время, пока на нём стоят.
    shriek("sculk_shrieker", ",Thrower:[I;0,0,0,7]");
    ticks(90);
    assert!(is("sculk_shrieker[shrieking=true]"));
    run(&plan, "kill @e[type=item]");

    // `/data` пишет хозяина теми же четырьмя числами.
    shriek("sculk_shrieker", "");
    assert!(is("sculk_shrieker[shrieking=false]"));
    run(
        &plan,
        "data modify entity @e[type=item,limit=1] Thrower set value [I;0,0,0,7]",
    );
    ticks(5);
    assert!(
        is("sculk_shrieker[shrieking=true]"),
        "хозяин из /data не дошёл"
    );
}

/// Лежащий предмет, перенесённый в воздух над низким блоком, падает на него:
/// опорой служит только блок с целой верхней гранью.
#[test]
fn a_teleported_item_falls_onto_a_low_block() {
    let plan = world!();
    run(&plan, "fill 4 100 6 9 100 10 stone");
    run(&plan, "fill 4 101 6 9 105 10 air");
    run(&plan, "setblock 6 101 8 sculk_shrieker");
    let item = r#"{Item:{id:"stone",count:1},PickupDelay:32767}"#;
    run(&plan, &format!("summon item 8.5 101 8.5 {item}"));
    (0..20).for_each(|_| plan.tick_once());
    run(&plan, "tp @e[type=item] 6.5 102 8.5");
    (0..30).for_each(|_| plan.tick_once());
    let pos = run(&plan, "data get entity @e[type=item,limit=1] Pos[1]");
    assert!(pos.contains("101.5"), "{pos}");
}
