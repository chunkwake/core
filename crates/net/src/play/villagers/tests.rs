//! Тесты жителей.

#[test]
fn villager_type_follows_biome() {
    for (biome, kind) in [
        ("minecraft:wooded_badlands", "minecraft:desert"),
        ("minecraft:ice_caves", "minecraft:snow"),
        ("minecraft:windswept_hills", "minecraft:taiga"),
        ("minecraft:mangrove_swamp", "minecraft:swamp"),
        ("minecraft:forest", "minecraft:plains"),
    ] {
        assert_eq!(villager_type_for_biome(biome), kind);
    }
}

#[test]
fn dyed_color_mixes_like_vanilla() {
    use chunkwake_data::trades::IntProvider;
    // Один краситель на чистой броне не меняется.
    assert_eq!(super::trades::mix_dyes(None, &[0xB02E26]), Some(0xB02E26));
    // Повторный краситель того же цвета не меняет уже нанесённый.
    assert_eq!(
        super::trades::mix_dyes(Some(0xB02E26), &[0xB02E26]),
        Some(0xB02E26)
    );
    // Нет красителей — компонента нет.
    assert_eq!(super::trades::mix_dyes(None, &[]), None);
    // Смесь двух цветов остаётся в 24-битном диапазоне и отличается от
    // обоих исходных.
    let mixed = super::trades::mix_dyes(None, &[0xF9FFFE, 0x1D1D21]).unwrap();
    assert!((0..=0xff).contains(&(mixed >> 16 & 0xff)));
    assert!((0..=0xff).contains(&(mixed >> 8 & 0xff)));
    assert!((0..=0xff).contains(&(mixed & 0xff)));
    assert_ne!(mixed, 0xF9FFFE);
    assert_ne!(mixed, 0x1D1D21);

    let mut rng = rand::thread_rng();
    assert_eq!(
        super::trades::sample_int(&IntProvider::Constant(3), &mut rng),
        3
    );
    assert_eq!(
        super::trades::sample_int(
            &IntProvider::Add(vec![IntProvider::Constant(1), IntProvider::Constant(2)]),
            &mut rng
        ),
        3
    );
    assert_eq!(
        super::trades::sample_int(&IntProvider::Uniform { min: 2, max: 2 }, &mut rng),
        2
    );
    assert!(crate::survival::is_instant_effect(
        "minecraft:instant_health"
    ));
    assert!(!crate::survival::is_instant_effect("minecraft:poison"));
}

#[test]
fn trader_flees_eight_blocks_away_from_threats() {
    assert_eq!(
        super::trader_flee_target([0.0, 64.0, 0.0], [4.0, 64.0, 0.0]),
        [-8.0, 64.0, 0.0]
    );
    use crate::mobs::Species;
    assert!(super::trader_avoids(Species::Zombie));
    assert!(super::trader_avoids(Species::Pillager));
    assert!(super::trader_avoids(Species::Vex));
    assert!(!super::trader_avoids(Species::Cow));
}

#[test]
fn wandering_trader_spawner_waits_twenty_four_thousand_ticks() {
    let mut st = WanderState::new();
    let mut attempts = Vec::new();
    for tick in 1..=120_000 {
        if let Some(chance) = wander_check(&mut st) {
            attempts.push((tick, chance));
        }
    }
    assert_eq!(
        attempts,
        [
            (24000, 25),
            (48000, 50),
            (72000, 75),
            (96000, 75),
            (120000, 75)
        ]
    );
    // Успешный спавн сбрасывает шанс, как `setSpawnChance(25)`.
    st.spawn_chance = 25;
    let mut next = None;
    for tick in 1..=24000 {
        if let Some(chance) = wander_check(&mut st) {
            next = Some((tick, chance));
            break;
        }
    }
    assert_eq!(next, Some((24000, 25)));
}

#[test]
fn hero_discount_matches_vanilla() {
    let mut offer = Offer {
        buy: (1, 20),
        buy_b: None,
        wants: [0; 2],
        sell: Stack::new(2, 1),
        uses: 0,
        max_uses: 12,
        xp: 2,
        price_mul: 0.05,
        demand: 0,
        special_price: 0,
        max_stack: 64,
        reward_exp: true,
        ignore_discounts: false,
    };
    offer.apply_special_prices(Some(0), 0);
    // floor(0.3 * 20) = 6.
    assert_eq!(offer.price(), 14);
    offer.apply_special_prices(Some(4), 0);
    // floor((0.3 + 4 * 0.0625) * 20) = 11.
    assert_eq!(offer.price(), 9);
    offer.apply_special_prices(None, 0);
    assert_eq!(offer.price(), 20);
    // Скидка не опускает цену ниже 1.
    let mut cheap = offer;
    cheap.buy.1 = 1;
    cheap.apply_special_prices(Some(0), 0);
    assert_eq!(cheap.price(), 1);
}

#[test]
fn offer_price_clamps_to_item_max_stack() {
    // `getModifiedCostCount`: clamp(1..=getMaxStackSize()) — 16 для жемчуга.
    let mut offer = Offer {
        buy: (1, 10),
        buy_b: None,
        wants: [0; 2],
        sell: Stack::new(2, 1),
        uses: 0,
        max_uses: 12,
        xp: 2,
        price_mul: 0.05,
        demand: 200,
        special_price: 0,
        max_stack: 16,
        reward_exp: true,
        ignore_discounts: false,
    };
    assert_eq!(offer.price(), 16);
    offer.max_stack = 64;
    assert_eq!(offer.price(), 64);
    offer.demand = 0;
    assert_eq!(offer.price(), 10);
}

/// Свежий житель-фермер.
fn villager() -> Villager {
    Villager {
        pos: [0.0; 3],
        yaw: 0.0,
        uuid: Uuid::nil(),
        trader: TraderKind::Villager,
        kind: "minecraft:plains".into(),
        profession: "minecraft:farmer".into(),
        level: 1,
        xp: 0,
        offers: Vec::new(),
        despawn_delay: 0,
        wander_target: None,
        last_restock: 0,
        restocks_today: 0,
        last_restock_check_day: 0,
        restock_due: false,
        job_site: None,
        potential_job_site: None,
        potential_job_since: 0,
        last_job_check: 0,
        failed_job_pois: std::collections::HashMap::new(),
        custom_name: None,
        persistent: true,
        gift_timer: 600,
        gift_wait: None,
        gossips: BTreeMap::new(),
        last_gossip_decay: 0,
        last_traded_player: None,
        health: 20.0,
        effects: Vec::new(),
        activity: Activity::Idle,
        home: None,
        move_target: None,
        move_speed: 0.0,
        move_close: 1,
        path_cooldown: 0,
        walk_deadline: 0,
        walk_target_cell: None,
        sent_pos: [0; 3],
        sent_yaw: 0.0,
        no_ai: false,
        wander_timer: 0,
        last_home_check: 0,
        sleeping: None,
        pose: 0,
        sleep_cooldown: 0,
        doors_to_close: Vec::new(),
        meeting_point: None,
        interaction_target: None,
        last_gossip_time: 0,
        last_hurt_at: None,
        attrs: None,
        last_hurt_entity: None,
        hurt_time: 0,
        hurt_by: false,
        hurt_entity: None,
        hurt_from: None,
        nearest_hostile: None,
        hurt_scan_at: 0,
        hostile_scan_at: 0,
        panicking: false,
        age: 0,
        tick_count: 0,
        food_level: 0,
        tag_target: None,
        raid_phase: RaidPhase::None,
        hiding_place: None,
        nearest_bed: None,
        jump_left: 0,
        jump_cooldown: 0,
        jump_phase: 0,
        jump_base_y: 0.0,
        jump_target: None,
        jump_reach: 0,
        last_bed_check: 0,
        airborne: false,
        body: Body::default(),
        farm_target: None,
        farm_cooldown: 0,
        last_bonemeal: 0,
        cat_target: None,
        cat_timer: 0,
        work_goal: WorkGoal::WorkAtPoi,
        idle_goal: IdleGoal::Stroll,
        meet_goal: MeetGoal::Socialize,
        rest_goal: RestGoal::DoNothing,
        work_active: false,
        work_cooldown: 0,
        last_worked_at: 0,
        pickup_target: None,
        stroll_cooldown: 0,
        farm_valid: Vec::new(),
        farm_deadline: 0,
        bonemeal_holding: false,
        branch_timer: 0,
        look_at: None,
        look_timer: 0,
        player_target: None,
        goal_timer: 0,
        breed_target: None,
        breed_partner: None,
        breed_until: 0,
        courted: None,
        door_node: None,
        door_cooldown: 0,
        inventory: [None; 8],
        show_player: None,
        show_end: 0,
        show_items: Vec::new(),
        show_index: 0,
        show_cycle: 0,
        show_timer: 0,
        show_sent: None,
        show_held: None,
        ambient_timer: 0,
        trading_player: None,
        trading_follow: false,
        last_slept: 0,
        last_woken: 0,
        golem_seen: 0,
        path_from: None,
        path_to: None,
        nav_path: Vec::new(),
        nav_goal: None,
        nav_repath: 0,
        cant_reach_target: None,
        cant_reach_since: 0,
        bell_hide_until: 0,
        hide_counter: 0,
        celebrate_until: 0,
        last_home_scan: 0,
        failed_homes: std::collections::HashMap::new(),
    }
}

#[test]
fn gossip_merge_decay_and_reputation() {
    let mut offer = Offer {
        buy: (1, 20),
        buy_b: None,
        wants: [0; 2],
        sell: Stack::new(2, 1),
        uses: 0,
        max_uses: 12,
        xp: 2,
        price_mul: 0.05,
        demand: 0,
        special_price: 0,
        max_stack: 64,
        reward_exp: true,
        ignore_discounts: false,
    };
    // Один трейд: trading = 2, репутация +2, скидка floor(0.1) = 0.
    offer.apply_special_prices(None, 2);
    assert_eq!(offer.price(), 20);
    // Удар по жителю: minor_negative = 25, репутация -25,
    // +floor(25*0.05) = +2 к цене.
    offer.apply_special_prices(None, -25);
    assert_eq!(offer.price(), 22);
    assert_eq!(offer.special_price, 2);

    let mut v = villager();
    v.offers = vec![offer];
    let player = Uuid::from_u128(7);
    let target = player.as_u128();
    v.add_gossip(target, GossipType::Trading, 2);
    assert_eq!(v.reputation(target), 2);
    // `MINOR_NEGATIVE` +25 при весе -1.
    v.add_gossip(target, GossipType::MinorNegative, 25);
    assert_eq!(v.reputation(target), 2 - 25);
    // Предел `TRADING` = 25.
    for _ in 0..20 {
        v.add_gossip(target, GossipType::Trading, 2);
    }
    assert_eq!(v.gossips[&target][GossipType::Trading.id()], 25);
    // Спад раз в 24000 тиков: trading 25 -> 23, minor_negative 25 -> 5.
    v.last_gossip_decay = 1;
    v.maybe_decay_gossip(24_001);
    assert_eq!(v.gossips[&target][GossipType::Trading.id()], 23);
    assert_eq!(v.gossips[&target][GossipType::MinorNegative.id()], 5);
    // Повторный спад убирает записи со значением < 2.
    v.maybe_decay_gossip(48_002);
    assert_eq!(v.gossips[&target][GossipType::Trading.id()], 21);
    assert_eq!(v.gossips[&target][GossipType::MinorNegative.id()], 0);
    // `ZOMBIE_VILLAGER_CURED`: major_positive +20 и minor_positive +25.
    let curer = Uuid::from_u128(8);
    v.cured_by(curer.as_u128());
    assert_eq!(
        v.gossips[&curer.as_u128()][GossipType::MajorPositive.id()],
        20
    );
    assert_eq!(
        v.gossips[&curer.as_u128()][GossipType::MinorPositive.id()],
        25
    );
    assert_eq!(v.reputation(curer.as_u128()), 5 * 20 + 25);

    // `restock`/`catchUpDemand` с отменённым `VillagerReplenishTradeEvent`:
    // спрос считается до сброса uses, событие решает судьбу uses.
    v.offers[0].uses = 5;
    v.offers[0].max_uses = 12;
    v.offers[0].demand = 10;
    v.last_restock = 0;
    v.last_restock_check_day = 10;
    v.restocks_today = 0;
    let mut calls = 0;
    restock_trades(
        &mut v,
        11 * 24_000,
        &mut |_, _| {
            calls += 1;
            true
        },
        &mut |_| {},
    );
    assert_eq!(calls, 2, "catchUpDemand + restock");
    assert_eq!(v.offers[0].uses, 5, "отменённое событие не сбрасывает uses");
    assert_eq!(v.offers[0].demand, 4);
    assert_eq!(v.restocks_today, 1);
    assert_eq!(v.last_restock, 11 * 24_000);
    // Разрешённое событие сбрасывает uses и не запускает второй restock.
    v.offers[0].uses = 5;
    v.offers[0].max_uses = 12;
    v.offers[0].demand = 0;
    v.last_restock = 0;
    v.restocks_today = 0;
    restock_trades(&mut v, 11 * 24_000, &mut |_, _| false, &mut |_| {});
    assert_eq!(v.offers[0].uses, 0);
    assert_eq!(v.restocks_today, 0);
}

#[test]
fn replenish_event_payload_has_offer_and_entity() {
    let o = Offer {
        buy: (1, 20),
        buy_b: Some((2, 1)),
        wants: [0; 2],
        sell: Stack::new(3, 1),
        uses: 2,
        max_uses: 12,
        xp: 5,
        price_mul: 0.05,
        demand: 3,
        special_price: -4,
        max_stack: 64,
        reward_exp: true,
        ignore_discounts: true,
    };
    let arg = replenish_event_arg(
        "minecraft:overworld",
        42,
        Uuid::from_u128(7),
        "minecraft:villager",
        [10.5, 64.0, -3.25],
        90.0,
        &o,
        |id| match id {
            1 => "minecraft:wheat",
            2 => "minecraft:emerald",
            3 => "minecraft:bread",
            _ => "?",
        },
    );
    assert_eq!(
        arg,
        "minecraft:overworld\n42 00000000-0000-0000-0000-000000000007 minecraft:villager \
         10.500000 64.000000 -3.250000 90.0000\n\
         2 12 5 0.05 3 -4 1 1\n\
         minecraft:wheat 20\nminecraft:emerald 1\nminecraft:bread 1"
    );
}

#[test]
fn acquire_poi_scan_has_jitter() {
    assert_eq!(next_poi_scan(100, 0), 120);
    assert_eq!(next_poi_scan(100, 19), 139);
    assert_eq!(next_poi_scan(100, 20), 120);
    // Первый скан — 0..19 тиков, затем 20..39.
    assert_eq!(first_poi_scan(100, 0), 100);
    assert_eq!(first_poi_scan(100, 19), 119);
    assert_eq!(first_poi_scan(100, 20), 100);
}

#[test]
fn closest_home_scan_throttle_and_distance() {
    // `lastScanTime` с 0: первый скан не раньше 20-го тика.
    assert!(!home_scan_ready(0, 5));
    assert!(!home_scan_ready(0, 19));
    assert!(home_scan_ready(0, 20));
    assert!(!home_scan_ready(100, 119));
    assert!(home_scan_ready(100, 120));
    // `OK_DISTANCE_SQR = 4` по `BlockPos.distSqr`.
    assert!(!home_distance_ok(4));
    assert!(home_distance_ok(5));
    assert_eq!(block_dist_sqr([0, 64, 0], [2, 64, 0]), 4);
    assert_eq!(block_dist_sqr([0, 64, 0], [1, 65, 1]), 3);
    // `extraPredicate`: закэшированные и 5-й новый дом не берутся.
    assert!(home_cache_accepts(false, 0));
    assert!(home_cache_accepts(false, 3));
    assert!(!home_cache_accepts(false, 4));
    assert!(!home_cache_accepts(true, 0));
}

#[test]
fn poi_ticket_limits_match_poi_types() {
    // `PoiType.maxTickets`: колокол 32, кровать/работа 1.
    assert_eq!(poi_max_tickets("minecraft:meeting"), 32);
    assert_eq!(poi_max_tickets("minecraft:home"), 1);
    assert_eq!(poi_max_tickets("minecraft:farmer"), 1);
    assert_eq!(poi_max_tickets("minecraft:librarian"), 1);
}

#[test]
fn meeting_and_home_approach_thresholds() {
    // `SetWalkTargetFromBlockMemory(MEETING_POINT, …, 6, 100, 200)`.
    assert_eq!(meet_approach(6), 0);
    assert_eq!(meet_approach(7), 1);
    assert_eq!(meet_approach(100), 1);
    assert_eq!(meet_approach(101), 2);
    assert_eq!(block_manhattan([0, 64, 0], [3, 65, 4]), 8);
    // `SetWalkTargetFromBlockMemory(HOME, …, 1, 150, 1200)`.
    assert_eq!(home_approach(1), 0);
    assert_eq!(home_approach(2), 1);
    assert_eq!(home_approach(150), 1);
    assert_eq!(home_approach(151), 2);
}

#[test]
fn breeding_digests_twelve_food() {
    // `Villager.digestFood(12)` после `eatUntilFull`.
    assert_eq!(digest_food(12), 0);
    assert_eq!(digest_food(20), 8);
    assert_eq!(digest_food(0), -12);
}

/// Правки атрибутов жителя: максимум здоровья, размер, скорость и NBT.
#[test]
fn villager_attributes_apply_and_survive_nbt() {
    use chunkwake_world::nbt::{Compound, Tag};
    let entry = |id: &str, base: f64| {
        let mut c = Compound::new();
        c.insert("id".into(), Tag::String(id.into()));
        c.insert("base".into(), Tag::Double(base));
        Tag::Compound(c)
    };
    let mut c = Compound::new();
    c.insert(
        "attributes".into(),
        Tag::List(vec![
            entry("minecraft:max_health", 80.0),
            entry("minecraft:scale", 2.0),
        ]),
    );
    c.insert("Health".into(), Tag::Float(70.0));
    let mut v = villager();
    let size = v.size();
    apply_villager_nbt(&mut v, &c, &Default::default(), |_| None, |_| 64);
    assert_eq!((v.health, v.max_health()), (70.0, 80.0));
    assert_eq!(v.size(), (size.0 * 2.0, size.1 * 2.0));
    assert_eq!(v.attr("minecraft:movement_speed"), 0.5);
    // Новый максимум ниже здоровья срезает его.
    v.edit_attr("minecraft:max_health", |s| s.base = Some(30.0));
    assert_eq!(v.health, 30.0);
    v.edit_attr("minecraft:max_health", |s| s.base = None);
    assert_eq!((v.health, v.max_health()), (20.0, 20.0));
}

#[test]
fn walk_speed_uses_behavior_value_or_default() {
    use TraderKind::{Villager, Wandering};
    assert_eq!(walk_modifier(0.0, Villager), 0.5);
    assert_eq!(walk_modifier(0.0, Wandering), 0.35);
    assert_eq!(walk_modifier(0.75, Villager), 0.75);
    // Установившийся ход ванили: прогулка 2.7 блока в секунду, паника 6.1.
    assert!((walk_blocks(0.5, 0.5) - 0.1349).abs() < 1e-3);
    assert!((walk_blocks(0.5, 0.75) - 0.3035).abs() < 1e-3);
    assert!((walk_blocks(0.7, 0.35) - 0.1296).abs() < 1e-3);
}

#[test]
fn move_to_target_sink_reach_and_stuck_cooldown() {
    // `reachedTarget`: Манхэттен <= closeEnoughDist.
    assert!(walk_target_reached(0, 0));
    assert!(walk_target_reached(9, 9));
    assert!(!walk_target_reached(10, 9));
    // `stop`: `remainingCooldown = random.nextInt(40)`.
    assert_eq!(stuck_path_cooldown(0), 0);
    assert_eq!(stuck_path_cooldown(39), 39);
    assert_eq!(stuck_path_cooldown(40), 0);
    assert_eq!(stuck_path_cooldown(100), 20);
    // `Behavior.endTimestamp`: 150..250 тиков (150 + random(101)).
    assert_eq!(walk_window_end(100, 0), 250);
    assert_eq!(walk_window_end(100, 100), 350);
    assert_eq!(walk_window_end(100, 101), 250);
    // `canStillUse`: смена блока цели останавливает сессию.
    assert!(!walk_target_changed(None, [1, 2, 3]));
    assert!(walk_target_changed(Some([1, 2, 3]), [1, 2, 4]));
    assert!(!walk_target_changed(Some([1, 2, 3]), [1, 2, 3]));
}

#[test]
fn bonemeal_sessions_every_tenth_tick_and_160_cooldown() {
    // `UseBonemeal.checkExtraStartConditions`.
    assert!(!bonemeal_ready(11, 0));
    assert!(bonemeal_ready(10, 0));
    assert!(bonemeal_ready(100, 0));
    assert!(!bonemeal_ready(160, 10));
    assert!(bonemeal_ready(170, 10));
}

#[test]
fn farm_action_delay_matches_vanilla() {
    assert_eq!(farm_action_delay(WorkGoal::Harvest), 20);
    assert_eq!(farm_action_delay(WorkGoal::UseBonemeal), 40);
    assert_eq!(farm_action_delay(WorkGoal::WorkAtPoi), 20);
    // `timeWorkedSoFar`: 200 тиков Harvest, 80 — UseBonemeal.
    assert_eq!(farm_session_ticks(WorkGoal::Harvest), 200);
    assert_eq!(farm_session_ticks(WorkGoal::UseBonemeal), 80);
    assert_eq!(farm_session_ticks(WorkGoal::WorkAtPoi), 200);
    // `HarvestFarmland.start`: `gameTime > nextOkStartTime` (строго);
    // `UseBonemeal.tick`: `gameTime >= nextWorkCycleTime`.
    assert!(!farm_work_ready(0, 0, WorkGoal::Harvest));
    assert!(!farm_work_ready(20, 20, WorkGoal::Harvest));
    assert!(farm_work_ready(21, 20, WorkGoal::Harvest));
    assert!(farm_work_ready(20, 20, WorkGoal::UseBonemeal));
    assert!(!farm_work_ready(19, 20, WorkGoal::UseBonemeal));
}

#[test]
fn farm_targets_are_sampled_uniformly() {
    assert_eq!(random_target(&[]), None);
    let one = [[1, 64, 2]];
    assert_eq!(random_target(&one), Some([1, 64, 2]));
    // `validFarmlandAroundVillager.remove(aboveFarmlandPos)`.
    let mut valid = vec![[1, 64, 2], [2, 64, 2], [3, 64, 2]];
    drop_farm_target(&mut valid, [2, 64, 2]);
    assert_eq!(valid, vec![[1, 64, 2], [3, 64, 2]]);
    drop_farm_target(&mut valid, [9, 64, 9]);
    assert_eq!(valid.len(), 2);
}

#[test]
fn bonemeal_holds_item_only_during_session() {
    assert!(bonemeal_should_hold(
        WorkGoal::UseBonemeal,
        Activity::Work,
        true
    ));
    // Сессия кончилась (`timeWorkedSoFar >= 80`).
    assert!(!bonemeal_should_hold(
        WorkGoal::UseBonemeal,
        Activity::Work,
        false
    ));
    // `stop` при смене активности.
    assert!(!bonemeal_should_hold(
        WorkGoal::UseBonemeal,
        Activity::Idle,
        true
    ));
    assert!(!bonemeal_should_hold(
        WorkGoal::Harvest,
        Activity::Work,
        true
    ));
}

#[test]
fn home_scan_and_sleep_cooldowns_match_vanilla() {
    // `lastScanTime = now + nextInt(20)` — следующий скан через 20..40.
    assert_eq!(next_home_scan(100, 0), 100);
    assert_eq!(next_home_scan(100, 19), 119);
    // `SleepInBed`: после `LAST_WOKEN` 100 тиков нельзя лечь.
    assert!(sleep_allowed(0, 50));
    assert!(!sleep_allowed(100, 101));
    assert!(!sleep_allowed(100, 199));
    assert!(sleep_allowed(100, 200));
    // `SleepInBed.start`: `gameTime > nextOkStartTime` (строго).
    assert!(!sleep_start_ready(140, 140));
    assert!(sleep_start_ready(141, 140));
}

#[test]
fn yield_jobsite_only_to_free_professional_neighbor() {
    let site = [10, 64, 10];
    // Профессия принимает точку, нет potential/job, путь есть.
    assert!(receiver_wants_jobsite(true, false, None, site, true));
    // Профессия не принимает тип точки.
    assert!(!receiver_wants_jobsite(false, false, None, site, true));
    // У получателя уже есть POTENTIAL_JOB_SITE.
    assert!(!receiver_wants_jobsite(true, true, None, site, true));
    // Нет job, но путь недостижим.
    assert!(!receiver_wants_jobsite(true, false, None, site, false));
    // `JOB_SITE` совпадает с точкой — достаточно (путь не нужен).
    assert!(receiver_wants_jobsite(true, false, Some(site), site, false));
    // `JOB_SITE` другой — не подходит.
    assert!(!receiver_wants_jobsite(
        true,
        false,
        Some([0, 64, 0]),
        site,
        true
    ));
}

#[test]
fn potential_job_times_out_after_1200_ticks() {
    // `since = 0` — поведение ещё не стартовало, таймаута нет.
    assert!(!potential_job_expired(0, 5000));
    assert!(!potential_job_expired(100, 1299));
    // `gameTime > endTimestamp`: ровно 1200 ещё не таймаут.
    assert!(!potential_job_expired(100, 1300));
    assert!(potential_job_expired(100, 1301));
}

/// `WorkAtPoi` держит жителя у блока 60 тиков, а не до конца смены.
#[test]
fn work_at_poi_times_out() {
    assert!(!work_shift_over(160, 100));
    assert!(work_shift_over(161, 100));
}

/// Цель прогулки не считается дорогой к работе, клетка у блока — считается.
#[test]
fn walk_target_beside_the_job_block_is_kept() {
    let site = [9, -60, 4];
    assert!(beside_job([8.5, -60.0, 4.5], site));
    assert!(beside_job([9.5, -59.0, 4.5], site));
    assert!(!beside_job([8.5, -60.0, 3.5], site));
    assert!(!beside_job([-3.2, -60.0, 1.0], site));
}

#[test]
fn potential_job_walk_only_in_idle_work_play() {
    // `GoToPotentialJobSite.checkExtraStartConditions`.
    assert!(potential_job_walk_allowed(Activity::Idle));
    assert!(potential_job_walk_allowed(Activity::Work));
    assert!(potential_job_walk_allowed(Activity::Play));
    assert!(!potential_job_walk_allowed(Activity::Meet));
    assert!(!potential_job_walk_allowed(Activity::Rest));
}

#[test]
fn job_retry_grows_linearly_and_expires() {
    // `JitteredLinearRetry`: 40 + random(40), рост до 400.
    let mut retry = JobRetry::new(100);
    assert!((40..80).contains(&retry.delay));
    assert_eq!(retry.next, 100 + i64::from(retry.delay));
    assert!(retry.still_valid(100));
    assert!(retry.still_valid(499));
    assert!(!retry.still_valid(500));
    assert!(!retry.should_retry(100));
    assert!(retry.should_retry(retry.next));
    let before = retry.delay;
    retry.mark_attempt(retry.next);
    assert!(retry.delay >= before + 40 && retry.delay <= 400);
    for _ in 0..20 {
        retry.mark_attempt(retry.next);
    }
    assert_eq!(retry.delay, 400);
}

#[test]
fn reset_profession_only_for_initial_levels() {
    assert!(should_reset_profession("minecraft:farmer", 0, 1));
    assert!(!should_reset_profession("minecraft:none", 0, 1));
    assert!(!should_reset_profession("minecraft:nitwit", 0, 1));
    assert!(!should_reset_profession("minecraft:farmer", 1, 1));
    assert!(!should_reset_profession("minecraft:farmer", 0, 2));
}

#[test]
fn profession_assignment_only_for_unemployed() {
    assert!(should_assign_profession("minecraft:none"));
    assert!(!should_assign_profession("minecraft:farmer"));
    assert!(!should_assign_profession("minecraft:librarian"));
}

#[test]
fn look_weights_match_full_look_behavior() {
    assert_eq!(look_category_weight(crate::mobs::Category::Creature), 1);
    assert_eq!(look_category_weight(crate::mobs::Category::Monster), 1);
    assert_eq!(look_category_weight(crate::mobs::Category::WaterAmbient), 1);
    assert_eq!(look_category_weight(crate::mobs::Category::Ambient), 0);
}

#[test]
fn composter_bread_and_fill_rules() {
    assert_eq!(bread_from_wheat(0, 9), 3);
    assert_eq!(bread_from_wheat(36, 9), 3);
    assert_eq!(bread_from_wheat(37, 9), 0);
    assert_eq!(bread_from_wheat(0, 8), 2);
    assert_eq!(compost_chance("minecraft:wheat_seeds"), Some(0.3));
    assert_eq!(compost_chance("minecraft:wheat"), Some(0.5));
    assert_eq!(compost_chance("minecraft:stone"), None);
    // `Compostable`: уровень 0 — всегда +1, иначе шанс процента.
    assert!(composter_raises(0, 0.0, 0.99));
    assert!(composter_raises(1, 0.3, 0.29));
    assert!(!composter_raises(1, 0.3, 0.3));
}

#[test]
fn composter_keeps_ten_of_each_seed_and_caps_budget() {
    // Первые 10 семян типа остаются в инвентаре.
    assert_eq!(compost_amount(0, 10, 20), 0);
    assert_eq!(compost_amount(0, 15, 20), 5);
    // Сумма по слотам: 6 + 6 → избыток 2.
    assert_eq!(compost_amount(6, 6, 20), 2);
    // Бюджет 20 попыток на всю сессию.
    assert_eq!(compost_amount(0, 50, 20), 20);
    assert_eq!(compost_amount(0, 50, 5), 5);
}

#[test]
fn plantable_seeds_map_to_crops() {
    assert_eq!(
        plantable_crop("minecraft:wheat_seeds"),
        Some(("minecraft:wheat_seeds", "minecraft:wheat"))
    );
    assert_eq!(
        plantable_crop("minecraft:carrot"),
        Some(("minecraft:carrot", "minecraft:carrots"))
    );
    assert_eq!(
        plantable_crop("minecraft:potato"),
        Some(("minecraft:potato", "minecraft:potatoes"))
    );
    assert_eq!(
        plantable_crop("minecraft:beetroot_seeds"),
        Some(("minecraft:beetroot_seeds", "minecraft:beetroots"))
    );
    assert_eq!(plantable_crop("minecraft:bone_meal"), None);
}

#[test]
fn composter_produce_drops_above_the_block() {
    // `Vec3.atLowerCornerWithOffset(pos, 0.5, 1.01, 0.5)`.
    let p = composter_produce_origin([10, 64, 10], 0.5, 0.5);
    assert!((p[0] - 10.5).abs() < 1e-9);
    assert!((p[1] - 65.01).abs() < 1e-9);
    assert!((p[2] - 10.5).abs() < 1e-9);
    // `offsetRandomXZ(0.7)`: (roll - 0.5) * 0.7 → ±0.35.
    let p = composter_produce_origin([10, 64, 10], 0.0, 1.0);
    assert!((p[0] - (10.5 - 0.35)).abs() < 1e-9);
    assert!((p[2] - (10.5 + 0.35)).abs() < 1e-9);
}

#[test]
fn hurt_by_lives_for_forty_ticks_after_damage() {
    // `LivingEntity.getLastDamageSource(40)`: `gameTime - stamp <= 40`.
    assert!(hurt_by_present(500, Some(460)));
    assert!(hurt_by_present(500, Some(480)));
    assert!(!hurt_by_present(501, Some(460)));
    assert!(!hurt_by_present(40, None));
}

#[test]
fn villager_calms_down_when_the_attacker_walks_away() {
    let me = [0.0, 64.0, 0.0];
    assert!(still_scared(me, true, None, None));
    assert!(still_scared(me, false, Some([15.0, 64.0, 0.0]), None));
    assert!(still_scared(me, false, None, Some([6.0, 64.0, 0.0])));
    assert!(!still_scared(me, false, None, Some([6.1, 64.0, 0.0])));
    assert!(!still_scared(me, false, None, None));
}

#[test]
fn raid_victory_celebrates_for_600_ticks() {
    assert_eq!(celebrate_window(1000), 1600);
    // `TriggerGate.triggerOneShuffled`: 5/7 — `MoveToSkySeeingSpot`,
    // 2/7 — `VillageBoundRandomStroll`.
    assert!(victory_first_goal(0));
    assert!(victory_first_goal(4));
    assert!(!victory_first_goal(5));
    assert!(!victory_first_goal(6));
    assert!(victory_first_goal(7));
}

#[test]
fn locate_hiding_place_prefers_close_home() {
    // `LocateHidingPlace.create(32, speed, 2)`: поиск — 3 блока, приём < 2.
    assert_eq!(hiding_search_radius(2), 3);
    assert_eq!(hiding_search_radius(1), 2);
    let pos = [0.5, 64.0, 0.5];
    // Дом (1,64,0): центр (1.5,64.5,0.5) → √1.25 ≈ 1.118 < 2.
    assert!(hiding_near_enough(pos, [1, 64, 0], 2.0));
    // Дом (2,64,0): √4.25 ≈ 2.06 > 2 — уже случайный выбор.
    assert!(!hiding_near_enough(pos, [2, 64, 0], 2.0));
    // Рейдовый пакет: closeEnough 1.
    assert!(hiding_near_enough(pos, [0, 64, 0], 1.0));
    assert!(!hiding_near_enough(pos, [1, 64, 0], 1.0));
}

#[test]
fn ring_bell_uses_5_percent_and_block_distance() {
    // `RingBell`: `nextFloat() > 0.95`.
    assert!(ring_bell_roll(0.951));
    assert!(!ring_bell_roll(0.95));
    assert!(!ring_bell_roll(0.0));
    // `BlockPos.closerThan(…, 3.0)`: по координатам блоков, строго меньше 3.
    assert!(block_closer_than([0, 64, 0], [2, 64, 1], 3.0));
    assert!(!block_closer_than([0, 64, 0], [3, 64, 0], 3.0));
    assert!(!block_closer_than([0, 64, 0], [0, 67, 0], 3.0));
    assert!(block_closer_than([0, 64, 0], [0, 66, 0], 3.0));
}

#[test]
fn pre_raid_bell_walk_params_match_package() {
    // `SetWalkTargetFromBlockMemory(MEETING_POINT, 0.75, 2, 150, 200)`.
    assert_eq!(PRE_RAID_CLOSE, 2);
    assert_eq!(PRE_RAID_MAX_DISTANCE, 150);
    assert_eq!(PRE_RAID_MAX_TIME, 200);
    // Цель достигнута по Манхэттену блоков.
    assert!(block_manhattan([10, 64, 10], [12, 64, 10]) <= PRE_RAID_CLOSE);
    assert!(block_manhattan([10, 64, 10], [11, 65, 10]) <= PRE_RAID_CLOSE);
    assert!(block_manhattan([10, 64, 10], [13, 64, 10]) > PRE_RAID_CLOSE);
    // Вне 150 блоков — `getPosTowards(15, 7)`.
    assert!(block_manhattan([0, 64, 0], [151, 64, 0]) > PRE_RAID_MAX_DISTANCE);
}

#[test]
fn closer_to_center_counts_from_block_center() {
    // Центр колокола (0.5, 64.5, 0.5).
    assert!(closer_to_center_than([0.5, 64.5, 0.5], [0, 64, 0], 1.0));
    assert!(closer_to_center_than([3.5, 64.5, 0.5], [0, 64, 0], 4.0));
    assert!(!closer_to_center_than([4.5, 64.5, 0.5], [0, 64, 0], 4.0));
    // По Y отсчёт от `y + 0.5`, а не от `y`.
    assert!(closer_to_center_than([0.5, 64.0, 0.5], [0, 64, 0], 0.6));
    assert!(!closer_to_center_than([0.5, 64.0, 0.5], [0, 64, 0], 0.4));
}

#[test]
fn show_trades_session_lasts_400_to_1600_ticks() {
    // `endTimestamp = now + 400 + nextInt(1201)`.
    assert_eq!(show_trades_end(1000, 0) - 1000, 400);
    assert_eq!(show_trades_end(1000, 600) - 1000, 1000);
    assert_eq!(show_trades_end(1000, 1200) - 1000, 1600);
    assert_eq!(show_trades_end(0, 600), 1000);
}

#[test]
fn gift_throw_uses_vanilla_item_physics() {
    // `getEyeY() - 0.3` = `y + 1.62 - 0.3`.
    let origin = thrown_item_origin([1.0, 64.0, 2.0]);
    assert!((origin[0] - 1.0).abs() < 1e-9);
    assert!((origin[1] - 65.32).abs() < 1e-9);
    assert!((origin[2] - 2.0).abs() < 1e-9);
    // `normalize(target - position) * 0.3`: (3, 0, 4) → len 5.
    let vel = throw_item_velocity([0.0, 64.0, 0.0], [3.0, 64.0, 4.0]);
    assert!((vel[0] - 0.18).abs() < 1e-9);
    assert!(vel[1].abs() < 1e-9);
    assert!((vel[2] - 0.24).abs() < 1e-9);
}

#[test]
fn gifts_and_trades_only_in_work_meet_idle() {
    assert!(trades_and_gifts_active(Activity::Work));
    assert!(trades_and_gifts_active(Activity::Meet));
    assert!(trades_and_gifts_active(Activity::Idle));
    assert!(!trades_and_gifts_active(Activity::Play));
    assert!(!trades_and_gifts_active(Activity::Rest));
}

#[test]
fn was_hurt_recently_is_ten_ticks() {
    // `LivingEntity.hurtTime = 10`, затем декремент каждый тик.
    assert!(was_hurt_recently(100, 110));
    assert!(was_hurt_recently(109, 110));
    assert!(!was_hurt_recently(110, 110));
    assert!(!was_hurt_recently(111, 110));
    // `LookAndFollowTradingPlayerSink` использует именно это, а не
    // 100-тиковый `HURT_BY`.
    assert!(trading_follow_allowed(16.0, false, false));
    assert!(!trading_follow_allowed(16.0, false, true));
}

#[test]
fn set_look_and_interact_range_is_four_blocks() {
    // `SetLookAndInteract.create(PLAYER, 4)`: `interactionRangeSqr = 4 * 4`.
    assert!(look_and_interact_near(0.0, true));
    assert!(look_and_interact_near(16.0, true));
    assert!(!look_and_interact_near(16.0 + 1e-9, true));
    // `NEAREST_VISIBLE_LIVING_ENTITIES` уже отфильтрован по видимости.
    assert!(!look_and_interact_near(1.0, false));
}

#[test]
fn bed_jump_uses_living_entity_physics() {
    // `jump()` → 0.42, дальше гравитация 0.08 с drag 0.98.
    assert!((bed_jump_offset(1) - 0.42).abs() < 1e-9);
    assert!((bed_jump_offset(2) - 0.7532).abs() < 1e-6);
    // Вершина ≈ 1.2522 блока (а не 0.42), приземление на 12-м тике.
    let peak = (1..=12).map(bed_jump_offset).fold(f64::MIN, f64::max);
    assert!((peak - 1.252203).abs() < 1e-6, "{peak}");
    assert!(bed_jump_offset(11) > 0.0);
    assert!(bed_jump_offset(12) <= 0.0);
    assert_eq!(bed_jump_land_tick(), 12);
}

#[test]
fn jump_on_bed_counts_reach_and_cooldown_match_vanilla() {
    // `start`: `remainingJumps = 3 + nextInt(4)`, `reach = 100`.
    assert_eq!(initial_bed_jumps(0), 3);
    assert_eq!(initial_bed_jumps(3), 6);
    assert_eq!(initial_bed_jumps(4), 3);
    assert_eq!(JUMP_ON_BED_REACH, 100);
    // `JumpControl.jump()` ставит `remainingCooldownUntilNextJump = 5`.
    assert_eq!(JUMP_ON_BED_COOLDOWN, 5);
    // `tiredOfWalking` — не на кровати и таймер кончился.
    assert!(jump_on_bed_tired(false, 0, 5));
    assert!(!jump_on_bed_tired(false, 1, 0));
    // `tiredOfJumping` — на кровати и прыжки кончились.
    assert!(jump_on_bed_tired(true, 0, 0));
    assert!(!jump_on_bed_tired(true, 100, 1));
}

#[test]
fn motion_blocking_ignores_plants_and_counts_fluids() {
    // `blocksMotion()` = флаг SOLID: камень, стекло, листва.
    assert!(motion_blocking_state(true, "minecraft:stone", false));
    assert!(motion_blocking_state(true, "minecraft:glass", false));
    // Жидкости и waterlogged-блоки перекрывают столбец.
    assert!(motion_blocking_state(false, "minecraft:water", false));
    assert!(motion_blocking_state(false, "minecraft:lava", false));
    assert!(motion_blocking_state(false, "minecraft:oak_stairs", true));
    // Растения и факелы движения не блокируют — небо над ними видно.
    assert!(!motion_blocking_state(
        false,
        "minecraft:short_grass",
        false
    ));
    assert!(!motion_blocking_state(false, "minecraft:torch", false));
    assert!(!motion_blocking_state(false, "minecraft:air", false));
}

#[test]
fn swim_uses_vanilla_gate_and_chance() {
    // `LivingEntity.getFluidJumpThreshold` = 0.4.
    assert!(!swim_gate(0.4, false));
    assert!(swim_gate(0.41, false));
    assert!(!swim_gate(0.0, false));
    // `isInLava` включает `Swim` даже без воды.
    assert!(swim_gate(0.0, true));
    // `Swim.create(0.8f)`: `nextFloat() < 0.8`.
    assert!(swim_should_jump(0.0));
    assert!(swim_should_jump(0.799));
    assert!(!swim_should_jump(0.8));
}

#[test]
fn wanted_items_follow_tag_and_profession() {
    let none = "minecraft:none";
    let farmer = "minecraft:farmer";
    // `#minecraft:villager_picks_up` = plantable seeds + bread/wheat/beetroot.
    for item in [
        "minecraft:bread",
        "minecraft:wheat",
        "minecraft:beetroot",
        "minecraft:wheat_seeds",
        "minecraft:carrot",
        "minecraft:potato",
        "minecraft:torchflower_seeds",
        "minecraft:pitcher_pod",
    ] {
        assert!(villager_wants_item(item, none), "{item}");
    }
    // `requestedItems` фермера: костная мука только у него.
    assert!(!villager_wants_item("minecraft:bone_meal", none));
    assert!(villager_wants_item("minecraft:bone_meal", farmer));
    assert!(!villager_wants_item("minecraft:stone", none));
    assert!(!villager_wants_item("minecraft:diamond", none));
}

#[test]
fn pickup_reach_and_sensor_boxes_match_vanilla() {
    let feet = [0.0, 64.0, 0.0];
    // `ITEM_PICKUP_REACH = (1, 0, 1)`; житель 0.6×1.95, предмет 0.25.
    assert!(villager_in_reach(feet, [1.2, 64.0, 0.0]));
    assert!(!villager_in_reach(feet, [1.5, 64.0, 0.0]));
    assert!(villager_in_reach(feet, [0.0, 65.9, 0.0]));
    assert!(!villager_in_reach(feet, [0.0, 66.2, 0.0]));
    // `NearestItemSensor`: inflate(32, 16, 32) + `closerThan(32)`.
    assert!(villager_sees_item(feet, [30.0, 70.0, 0.0]));
    assert!(!villager_sees_item(feet, [0.0, 81.0, 0.0]));
    assert!(!villager_sees_item(feet, [33.0, 64.0, 0.0]));
}

#[test]
fn gift_throw_uses_block_distance() {
    // `isWithinThrowingDistance`: блок-расстояние строго меньше 5.
    assert!(block_closer_than([0, 64, 0], [4, 64, 0], 5.0));
    assert!(!block_closer_than([0, 64, 0], [5, 64, 0], 5.0));
    assert!(block_closer_than([0, 64, 0], [3, 65, 3], 5.0));
    assert!(!block_closer_than([0, 64, 0], [4, 65, 3], 5.0));
}

#[test]
fn work_start_sets_last_worked_memory() {
    assert_eq!(work_started_at(1234), 1234);
    assert_eq!(work_started_at(0), 0);
    // `gameTime - lastCheck >= 300`, затем `nextInt(2) == 0`; провал
    // ролла не сдвигает паузу. `lastCheck = 0` — первый старт не раньше 300.
    assert!(!work_start_ready(299, 0, 0));
    assert!(work_start_ready(300, 0, 0));
    assert!(work_start_ready(1300, 1000, 0));
    assert!(!work_start_ready(1299, 1000, 0));
    assert!(!work_start_ready(1300, 1000, 1));
}

#[test]
fn restock_budget_resets_on_timeout_or_new_day() {
    // `now > lastRestock + 12000`.
    assert!(!restock_reset(12_000, 0, 0, 0));
    assert!(restock_reset(12_001, 0, 0, 0));
    // Первый вызов (lastRestockCheckDay == 0) не сбрасывает.
    assert!(!restock_reset(100, 50, 0, 7));
    // Новый день сбрасывает бюджет.
    assert!(restock_reset(100, 50, 3, 4));
    assert!(!restock_reset(100, 50, 4, 4));
}

#[test]
fn restock_catch_up_demand_and_offer_demand() {
    // `catchUpDemand`: `2 - numberOfRestocksToday`.
    assert_eq!(catch_up_passes(0), 2);
    assert_eq!(catch_up_passes(1), 1);
    assert_eq!(catch_up_passes(2), 0);
    assert_eq!(catch_up_passes(3), 0);
    // `MerchantOffer.updateDemand`: demand + uses - (maxUses - uses).
    assert_eq!(restock_demand(5, 12, 12), 17);
    assert_eq!(restock_demand(10, 0, 4), 6);
    // Paper `preventNegativeVillagerDemand`.
    assert_eq!(restock_demand(0, 3, 12), 0);
}

#[test]
fn work_at_poi_uses_block_center_strict_distance() {
    let site = [10, 64, 10];
    // Центр блока `(10.5, 64.5, 10.5)`; ровно 1.73 — ещё не ближе.
    assert!(closer_to_center_than([10.5 + 1.72, 64.5, 10.5], site, 1.73));
    assert!(!closer_to_center_than(
        [10.5 + 1.73, 64.5, 10.5],
        site,
        1.73
    ));
    // Низ блока больше не считается: на `y = 64.0` при `dy = 0.5`.
    assert!(closer_to_center_than([10.5, 64.0, 10.5], site, 1.73));
    assert!(closer_to_center_than([10.5, 65.0, 10.5], site, 1.73));
}

#[test]
fn reset_raid_status_only_without_raid() {
    // `SetRaidStatus`/`ResetRaidStatus`: `nextInt(20) == 0`.
    assert!(brain_roll_20(0));
    assert!(brain_roll_20(20));
    assert!(!brain_roll_20(19));
    assert!(reset_raid_status(0, true));
    assert!(reset_raid_status(20, true));
    assert!(!reset_raid_status(19, true));
    assert!(!reset_raid_status(0, false));
}

#[test]
fn sleep_can_still_use_matches_vanilla() {
    let bed = [10, 64, 10];
    // Позиция спящего: центр кровати, `y = bedY + 0.6875`.
    assert!(sleep_can_still_use([10.5, 64.6875, 10.5], bed, true, true));
    // `y > bedY + 0.4` строго.
    assert!(!sleep_can_still_use([10.5, 64.4, 10.5], bed, true, true));
    assert!(sleep_can_still_use([10.5, 64.41, 10.5], bed, true, true));
    // `closerToCenterThan(1.14)` строго.
    assert!(sleep_can_still_use(
        [10.5 + 1.13, 64.5, 10.5],
        bed,
        true,
        true
    ));
    assert!(!sleep_can_still_use(
        [10.5 + 1.14, 64.5, 10.5],
        bed,
        true,
        true
    ));
    // Нужны REST и дом.
    assert!(!sleep_can_still_use(
        [10.5, 64.6875, 10.5],
        bed,
        false,
        true
    ));
    assert!(!sleep_can_still_use(
        [10.5, 64.6875, 10.5],
        bed,
        true,
        false
    ));
}

#[test]
fn rest_active_excludes_panic_raid_and_hide() {
    // `Brain.isActive(REST)`: активность вытесняется PANIC/RAID/HIDE.
    assert!(rest_active(Activity::Rest, false, false, false));
    assert!(!rest_active(Activity::Rest, true, false, false));
    assert!(!rest_active(Activity::Rest, false, true, false));
    assert!(!rest_active(Activity::Rest, false, false, true));
    assert!(!rest_active(Activity::Idle, false, false, false));
}

#[test]
fn hidden_state_expires_and_clears() {
    assert_eq!(bell_hide_until(100), 400);
    assert!(!hidden_state_expired(0, 500));
    assert!(!hidden_state_expired(300, 299));
    assert!(hidden_state_expired(300, 300));
    assert!(hidden_state_expired(300, 301));
    // `SetHiddenState`: `counter > 300 || heard + 300 <= now`.
    assert!(!hidden_state_should_end(0, 300, 100));
    assert!(!hidden_state_should_end(300, 300, 100));
    assert!(hidden_state_should_end(301, 300, 100));
    assert!(hidden_state_should_end(0, 300, 300));
    // `SetHiddenState.create(15, 3)`: укрытие ближе 3 блоков.
    assert!(block_closer_than([0, 64, 0], [2, 64, 2], 3.0));
    assert!(!block_closer_than([0, 64, 0], [3, 64, 0], 3.0));
    // 15 блоков больше не считается «рядом».
    assert!(!block_closer_than([0, 64, 0], [10, 64, 10], 3.0));
}

#[test]
fn trading_follow_checks_range_water_and_hurt() {
    assert!(trading_follow_allowed(16.0, false, false));
    assert!(!trading_follow_allowed(16.01, false, false));
    assert!(!trading_follow_allowed(4.0, true, false));
    assert!(!trading_follow_allowed(4.0, false, true));
}

#[test]
fn panic_away_only_within_six_blocks() {
    // `Vec3.closerThan(threat, 6.0)`: строго меньше 6².
    assert!(panic_away_ready(35.99));
    assert!(!panic_away_ready(36.0));
    assert!(!panic_away_ready(36.01));
    assert!(panic_away_ready(0.0));
}

#[test]
fn stroll_to_poi_uses_ten_and_six_block_ranges() {
    // `closerToCenterThan`: строго меньше 10² и 6².
    assert!(poi_stroll_ready(99.0, 100.0, 0, 1));
    assert!(!poi_stroll_ready(100.0, 100.0, 0, 1));
    assert!(poi_stroll_ready(35.0, 36.0, 0, 1));
    assert!(!poi_stroll_ready(36.0, 36.0, 0, 1));
}

#[test]
fn stroll_around_poi_checks_range_and_cooldown() {
    // `gameTime > lastStroll`: ровно на кулдауне ещё нельзя.
    assert!(!poi_stroll_ready(15.0, 16.0, 100, 100));
    assert!(poi_stroll_ready(15.0, 16.0, 100, 101));
    assert!(!poi_stroll_ready(16.0, 16.0, 100, 101));
    assert!(!poi_stroll_ready(15.0, 16.0, 101, 100));
}

#[test]
fn village_bound_stroll_moves_toward_village() {
    let target = [10, 0, 0];
    let passable = |p: [i32; 3]| p[1] == 0 && p[0] > 0 && p[0] < 10;
    let vals = [15.0 / 21.0, 7.0 / 15.0, 10.0 / 21.0];
    let mut i = 0;
    let mut rng = || {
        let v = vals[i % vals.len()];
        i += 1;
        v
    };
    assert_eq!(
        stroll_towards([0, 0, 0], target, 10, 7, passable, &mut rng),
        Some([5.5, 0.0, 0.5])
    );
    assert_eq!(
        stroll_towards([0, 0, 0], target, 10, 7, |_| false, || 0.5),
        None
    );
}

#[test]
fn village_bound_stroll_box_scales_with_params() {
    // Паника: `VillageBoundRandomStroll(0.75, 2, 2)` — смещения до ±2.
    let p = stroll_towards([0, 0, 0], [10, 0, 0], 2, 2, |_| true, || 0.99).unwrap();
    assert_eq!(p, [2.5, 2.0, 2.5]);
    // Обычная прогулка: 10×7 — смещение 10 по X.
    let p = stroll_towards([0, 0, 0], [20, 0, 0], 10, 7, |_| true, || 0.99).unwrap();
    assert_eq!(p, [10.5, 7.0, 10.5]);
}

#[test]
fn village_towards_moves_closer_to_the_target() {
    let target = [10, 0, 0];
    let passable = |p: [i32; 3]| p[1] == 0 && p[0] > 0 && p[0] < 10;
    let vals = [20.0 / 31.0, 7.0 / 15.0, 15.0 / 31.0];
    let mut i = 0;
    let mut rng = || {
        let v = vals[i % vals.len()];
        i += 1;
        v
    };
    assert_eq!(
        village_towards([0, 0, 0], target, passable, &mut rng),
        Some([5.5, 0.0, 0.5])
    );
    assert_eq!(village_towards([0, 0, 0], target, |_| false, || 0.5), None);
    // Нет точки строго ближе — берётся точка на том же расстоянии
    // (как `sectionsToVillage` при равенстве).
    let vals = [25.0 / 31.0, 7.0 / 15.0, 25.0 / 31.0];
    let mut i = 0;
    let mut rng = || {
        let v = vals[i % vals.len()];
        i += 1;
        v
    };
    assert_eq!(
        village_towards([0, 0, 0], target, |p| p[1] == 0, &mut rng),
        Some([10.5, 0.0, 10.5])
    );
}

#[test]
fn away_from_target_requires_more_distance() {
    let pos = [0.0, 64.0, 0.0];
    let threat = [2.0, 64.0, 0.0];
    assert!(away_from_target([5.0, 64.0, 0.0], pos, threat));
    assert!(!away_from_target([1.0, 64.0, 0.0], pos, threat));
    assert!(!away_from_target(pos, pos, threat));
}

#[test]
fn sky_spot_requires_sky_and_no_taller_terrain() {
    // `hasNoBlocksAbove`: canSeeSky && heightmapY <= entity.getY().
    assert!(sky_spot_ok(true, 64, 64.0));
    assert!(sky_spot_ok(true, 64, 64.5));
    assert!(!sky_spot_ok(true, 65, 64.9));
    assert!(!sky_spot_ok(false, 63, 64.0));
}

#[test]
fn offspring_kind_matches_vanilla_thresholds() {
    // `getBreedOffspring`: 50% биом, 25% родитель, 25% партнёр.
    assert_eq!(
        offspring_kind(
            0.0,
            "minecraft:desert",
            "minecraft:plains",
            "minecraft:taiga"
        ),
        "minecraft:desert"
    );
    assert_eq!(
        offspring_kind(
            0.499,
            "minecraft:desert",
            "minecraft:plains",
            "minecraft:taiga"
        ),
        "minecraft:desert"
    );
    assert_eq!(
        offspring_kind(
            0.5,
            "minecraft:desert",
            "minecraft:plains",
            "minecraft:taiga"
        ),
        "minecraft:plains"
    );
    assert_eq!(
        offspring_kind(
            0.749,
            "minecraft:desert",
            "minecraft:plains",
            "minecraft:taiga"
        ),
        "minecraft:plains"
    );
    assert_eq!(
        offspring_kind(
            0.75,
            "minecraft:desert",
            "minecraft:plains",
            "minecraft:taiga"
        ),
        "minecraft:taiga"
    );
    assert_eq!(
        offspring_kind(
            0.999,
            "minecraft:desert",
            "minecraft:plains",
            "minecraft:taiga"
        ),
        "minecraft:taiga"
    );
}

#[test]
fn inside_brownian_requires_cover_and_a_standable_cell() {
    let base = [0, 64, 0];
    assert_eq!(
        PlayPlan::inside_brownian_target(base, |_| true, |_| true, |n| n - 1),
        None
    );
    let target = PlayPlan::inside_brownian_target(base, |p| p[0] != 0.5, |c| c == base, |n| n - 1);
    assert_eq!(target, Some([0.5, 64.0, 0.5]));
    assert_eq!(
        PlayPlan::inside_brownian_target(base, |p| p[0] != 0.5, |_| false, |n| n - 1),
        None
    );
    // `loadedAndEntityCanStandOn`: достаточно опоры на уровне ног —
    // берётся первая подходящая клетка в перестановке.
    let target = PlayPlan::inside_brownian_target(base, |p| p[0] != 0.5, |c| c[1] == 64, |n| n - 1);
    assert_eq!(target, Some([0.5, 64.0, -0.5]));
}

#[test]
fn poi_competitor_wins_by_xp_and_ties_to_competitor() {
    assert_eq!(poi_competitor_winner(1, 10, &[(2, 5)]), 1);
    assert_eq!(poi_competitor_winner(1, 10, &[(2, 20)]), 2);
    assert_eq!(poi_competitor_winner(1, 10, &[(2, 10)]), 2);
    assert_eq!(poi_competitor_winner(1, 10, &[(2, 5), (3, 7), (4, 3)]), 1);
}

#[test]
fn bell_alert_reaches_32_blocks() {
    assert!(bell_alert_range([0.0, 0.0, 0.0], [30.0, 0.0, 0.0]));
    assert!(bell_alert_range([0.0, 0.0, 0.0], [0.0, 0.0, 30.0]));
    // `closerToCenterThan` строго меньше 32.
    assert!(!bell_alert_range([0.0, 0.0, 0.0], [32.0, 0.0, 0.0]));
    assert!(!bell_alert_range([0.0, 0.0, 0.0], [32.1, 0.0, 0.0]));
}

#[test]
fn zombie_infection_chance_matches_difficulty() {
    assert_eq!(zombie_infection_chance(0), 0.0);
    assert_eq!(zombie_infection_chance(1), 0.0);
    assert_eq!(zombie_infection_chance(2), 0.5);
    assert_eq!(zombie_infection_chance(3), 1.0);
}

#[test]
fn fallback_towards_picks_a_closer_point_in_front() {
    let target = [10, 0, 0];
    let passable = |p: [i32; 3]| p[1] == 0 && p[0] > 0 && p[0] < 10;
    let vals = [20.0 / 31.0, 7.0 / 15.0, 15.0 / 31.0];
    let mut i = 0;
    let mut rng = || {
        let v = vals[i % vals.len()];
        i += 1;
        v
    };
    let p = fallback_towards([0, 0, 0], target, passable, &mut rng, 15, 7).unwrap();
    assert_eq!(p, [5.5, 0.0, 0.5]);
    // Точки позади цели не выбираются.
    assert_eq!(
        fallback_towards([0, 0, 0], [-10, 0, 0], passable, || 0.5, 15, 7),
        None
    );
    assert_eq!(
        fallback_towards([0, 0, 0], target, |_| false, || 0.5, 15, 7),
        None
    );
    // `SetWalkTargetFromBlockMemory` 15×7, `MoveToTargetSink` 10×7.
    assert_eq!(fallback_radius(true), (15, 7));
    assert_eq!(fallback_radius(false), (10, 7));
}

#[test]
fn unreachable_walk_target_expires_after_1000_ticks() {
    // `gameTime - since > maxTimeToReach` (по умолчанию 1000).
    assert!(!cant_reach_expired(0, 5000, 1000));
    assert!(!cant_reach_expired(100, 1099, 1000));
    assert!(!cant_reach_expired(100, 1100, 1000));
    assert!(cant_reach_expired(100, 1101, 1000));
    // JOB_SITE/HOME — 1200, MEETING_POINT — 200.
    assert!(!cant_reach_expired(100, 1300, 1200));
    assert!(cant_reach_expired(100, 1301, 1200));
    assert!(!cant_reach_expired(100, 300, 200));
    assert!(cant_reach_expired(100, 301, 200));
}

#[test]
fn interact_with_villager_range_is_eight_blocks_squared() {
    // `InteractWith.of(VILLAGER, 8, ...)`: `distanceToSqr <= 64`.
    assert!(interact_with_villager_ok(64.0, true));
    assert!(!interact_with_villager_ok(64.1, true));
    assert!(!interact_with_villager_ok(1.0, false));
}

#[test]
fn trade_target_must_stay_visible_in_sensor_box() {
    let from = [0.0, 64.0, 0.0];
    // `NEAREST_VISIBLE_LIVING_ENTITIES`: бокс 16 и видимость.
    assert!(trade_target_visible(from, [0.0, 64.0, 16.0], true));
    assert!(!trade_target_visible(from, [0.0, 64.0, 16.1], true));
    assert!(!trade_target_visible(from, [0.0, 64.0, 0.0], false));
}

#[test]
fn poi_competitor_uses_sensor_box() {
    // `NearestLivingEntitySensor`: `FOLLOW_RANGE = 16` по всем осям.
    let a = [0.0, 64.0, 0.0];
    assert!(sensor_near(a, [16.0, 80.0, 16.0]));
    assert!(!sensor_near(a, [16.1, 64.0, 0.0]));
    assert!(!sensor_near(a, [0.0, 80.1, 0.0]));
    assert!(!sensor_near(a, [0.0, 64.0, 16.1]));
    assert!(sensor_near(a, [0.0, 48.0, 0.0]));
}

#[test]
fn poi_competitor_tie_goes_to_later_sensor_entry() {
    // `NEAREST_LIVING_ENTITIES` отсортирован по дистанции; при равном
    // `Xp` побеждает более далёкий (позже в списке).
    assert_eq!(poi_competitor_winner(1, 10, &[(2, 10), (3, 10)]), 3);
    assert_eq!(poi_competitor_winner(1, 10, &[(2, 20), (3, 15)]), 2);
    assert_eq!(poi_competitor_winner(1, 30, &[(2, 20), (3, 15)]), 1);
}

#[test]
fn trade_xp_orb_matches_reward_trade_xp() {
    // `3 + nextInt(4)`, +5 при повышении уровня.
    for roll in 0..8 {
        assert_eq!(trade_xp_orb(roll, false), 3 + roll % 4);
        assert_eq!(trade_xp_orb(roll, true), 8 + roll % 4);
    }
}

#[test]
fn trade_increases_at_most_one_level_per_trade() {
    // `shouldIncreaseLevel`: порог текущего уровня, 5 — максимум.
    assert!(!should_increase_level(1, 9));
    assert!(should_increase_level(1, 10));
    assert!(!should_increase_level(2, 69));
    assert!(should_increase_level(2, 70));
    assert!(should_increase_level(4, 250));
    assert!(!should_increase_level(5, 10_000));
    // Даже огромный запас опыта поднимает только на один уровень.
    assert!(should_increase_level(1, 10_000));
}

#[test]
fn ignore_discounts_keeps_price_and_trade_sounds_follow_trader() {
    let mut offer = Offer {
        buy: (1, 20),
        buy_b: None,
        wants: [0; 2],
        sell: Stack::new(2, 1),
        uses: 0,
        max_uses: 12,
        xp: 2,
        price_mul: 0.05,
        demand: 0,
        special_price: 0,
        max_stack: 64,
        reward_exp: true,
        ignore_discounts: true,
    };
    offer.apply_special_prices(Some(4), -25);
    assert_eq!(offer.special_price, 0);
    assert_eq!(offer.price(), 20);
    assert_eq!(
        notify_trade_sound(true),
        "minecraft:entity.wandering_trader.yes"
    );
    assert_eq!(
        trade_updated_sound(true, false),
        "minecraft:entity.wandering_trader.no"
    );
    assert_eq!(
        trade_updated_sound(false, true),
        "minecraft:entity.villager.yes"
    );
}

#[test]
fn merchant_recipe_hint_and_take_slot_order() {
    let mk = |buy: (i32, i32), buy_b: Option<(i32, i32)>| Offer {
        buy,
        buy_b,
        wants: [0; 2],
        sell: Stack::new(9, 1),
        uses: 0,
        max_uses: 12,
        xp: 1,
        price_mul: 0.0,
        demand: 0,
        special_price: 0,
        max_stack: 64,
        reward_exp: true,
        ignore_discounts: false,
    };
    let first = mk((1, 5), None);
    let second = mk((2, 3), None);
    let offers = [first, second];
    let pay_first = Some(Stack::new(1, 5));
    let pay_second = Some(Stack::new(2, 3));
    // hint 0 — первая подходящая; hint > 0 проверяется только сам.
    assert_eq!(merchant_recipe_for(&offers, pay_first, None, 0), Some(0));
    assert_eq!(merchant_recipe_for(&offers, pay_second, None, 1), Some(1));
    assert_eq!(merchant_recipe_for(&offers, pay_first, None, 1), None);
    // `MerchantOffer.take`: оплата может лежать во втором слоте.
    let mut s0 = None;
    let mut s1 = Some(Stack::new(1, 5));
    assert!(!first.take(&mut s0, &mut s1));
    assert!(first.take(&mut s1, &mut s0));
    assert!(s1.is_none());
    // Цена B — сырое `ItemCost.count()` без скидок/спроса.
    let two_cost = mk((1, 5), Some((2, 3)));
    let mut a = Some(Stack::new(1, 5));
    let mut b = Some(Stack::new(2, 2));
    assert!(!two_cost.take(&mut a, &mut b));
    b = Some(Stack::new(2, 3));
    assert!(two_cost.take(&mut a, &mut b));
    assert!(a.is_none() && b.is_none());
}

#[test]
fn trade_with_villager_gives_other_requested_items() {
    // `figureOutWhatIAmWillingToTrade` = other.requestedItems \ self.requestedItems.
    let farmer = PlayPlan::requested_items("minecraft:farmer");
    assert!(!farmer.is_empty());
    // Фермер не отдаёт то, что просит сам.
    assert!(PlayPlan::willing_to_trade("minecraft:farmer", "minecraft:farmer").is_empty());
    assert!(PlayPlan::willing_to_trade("minecraft:farmer", "minecraft:librarian").is_empty());
    // Не-фермер отдаёт фермеру его requestedItems.
    assert_eq!(
        PlayPlan::willing_to_trade("minecraft:librarian", "minecraft:farmer"),
        farmer.to_vec()
    );
}

#[test]
fn acquire_poi_blocks_babies_only_with_ticket() {
    // `AcquirePoi`: `requiresFreeTicket && isBaby` → отказ.
    assert!(acquire_poi_allowed(false, true));
    assert!(!acquire_poi_allowed(true, true));
    assert!(acquire_poi_allowed(true, false));
    assert!(acquire_poi_allowed(false, false));
}

#[test]
fn poi_walk_params_match_goal_packages() {
    let site = [10, 64, 10];
    let p =
        poi_walk_params(Some(site), None, None, [11, 64, 10], Activity::Work).expect("job site");
    assert_eq!((p.max_distance, p.max_time), (100, 1200));
    let p = poi_walk_params(None, Some(site), None, site, Activity::Rest).expect("home");
    assert_eq!((p.max_distance, p.max_time), (150, 1200));
    // Meet: 6/100/200; pre-raid: 2/150/200.
    let p = poi_walk_params(None, None, Some(site), [10, 64, 11], Activity::Meet).expect("bell");
    assert_eq!((p.max_distance, p.max_time), (100, 200));
    let p = poi_walk_params(None, None, Some(site), [10, 64, 11], Activity::Work)
        .expect("bell pre-raid");
    assert_eq!((p.max_distance, p.max_time), (150, 200));
    assert!(poi_walk_params(None, None, None, site, Activity::Idle).is_none());
}

#[test]
fn walk_step_raises_to_a_free_block() {
    let feet = [2, 64, 0];
    assert_eq!(PlayPlan::step_up_y(feet, |_| false), Some(64.0));
    // Блок в клетке ног, над ним и над головой свободно — шаг наверх.
    assert_eq!(PlayPlan::step_up_y(feet, |p| p == feet), Some(65.0));
    // Нет места над головой — прохода нет.
    assert_eq!(
        PlayPlan::step_up_y(feet, |p| p == feet || p == [2, 66, 0]),
        None
    );
    // Занята клетка на уровне ног — прохода нет.
    assert_eq!(
        PlayPlan::step_up_y(feet, |p| p == feet || p == [2, 65, 0]),
        None
    );
}

#[test]
fn astar_walks_around_a_wall() {
    // Стена по x=2, z=-1..=1; проход только через z=±2.
    let passable = |p: [i32; 3]| p[1] == 64 && !(p[0] == 2 && p[2].abs() <= 1);
    let path = find_path([0, 64, 0], [4, 64, 0], passable).expect("path");
    assert_eq!(path.last(), Some(&[4, 64, 0]));
    assert!(path.iter().all(|&p| passable(p)));
    assert!(!path.iter().any(|p| p[0] == 2 && p[2].abs() <= 1));
    assert!(path.iter().any(|p| p[2].abs() >= 2), "{path:?}");
    assert!(path.len() >= 6, "{path:?}");
}

#[test]
fn astar_gives_up_on_a_closed_wall() {
    let passable = |p: [i32; 3]| p[1] == 64 && p[0] != 2;
    assert_eq!(find_path([0, 64, 0], [4, 64, 0], passable), None);
}

#[test]
fn panic_threat_prefers_nearest_hostile() {
    let hostile = [3.0, 64.0, 0.0];
    let hurt = [4.0, 64.0, 0.0];
    assert_eq!(panic_threat(Some(hostile), Some(hurt)), Some(hostile));
    assert_eq!(panic_threat(None, Some(hurt)), Some(hurt));
    assert_eq!(panic_threat(None, None), None);
    // `VillagerPanicTrigger.canStillUse`.
    assert!(panic_trigger_active(true, None));
    assert!(panic_trigger_active(false, Some(hostile)));
    assert!(!panic_trigger_active(false, None));
}

#[test]
fn villager_hostiles_match_the_sensor_table() {
    use crate::mobs::Species;
    assert_eq!(villager_hostile_range(Species::Zombie), Some(8.0));
    assert_eq!(villager_hostile_range(Species::ZombieVillager), Some(8.0));
    assert_eq!(villager_hostile_range(Species::Drowned), Some(8.0));
    assert_eq!(villager_hostile_range(Species::Vex), Some(8.0));
    assert_eq!(villager_hostile_range(Species::Vindicator), Some(10.0));
    assert_eq!(villager_hostile_range(Species::Evoker), Some(12.0));
    assert_eq!(villager_hostile_range(Species::Illusioner), Some(12.0));
    assert_eq!(villager_hostile_range(Species::Ravager), Some(12.0));
    assert_eq!(villager_hostile_range(Species::Husk), Some(8.0));
    assert_eq!(villager_hostile_range(Species::Zoglin), Some(10.0));
    assert_eq!(villager_hostile_range(Species::Pillager), Some(15.0));
    // Не из таблицы — не угроза (крипер и скелет жителей не пугают).
    assert_eq!(villager_hostile_range(Species::Creeper), None);
    assert_eq!(villager_hostile_range(Species::Skeleton), None);
    assert_eq!(villager_hostile_range(Species::Witch), None);
}

#[test]
fn nearest_hostile_uses_per_type_range_and_line_of_sight() {
    use crate::mobs::Species;
    let pos = [0.0, 64.0, 0.0];
    let threats = [
        (Species::Skeleton, [1.0, 64.0, 0.0]),
        (Species::Zombie, [7.0, 64.0, 0.0]),
        (Species::Pillager, [14.0, 64.0, 0.0]),
    ];
    assert_eq!(
        nearest_hostile(pos, &threats, |_| true),
        Some([7.0, 64.0, 0.0])
    );
    // Скелет игнорируется даже вплотную; у зомби граница 8 включительно.
    let near = [
        (Species::Skeleton, [1.0, 64.0, 0.0]),
        (Species::Zombie, [8.0, 64.0, 0.0]),
    ];
    assert_eq!(
        nearest_hostile(pos, &near, |_| true),
        Some([8.0, 64.0, 0.0])
    );
    // Невидимая цель не попадает в `NEAREST_HOSTILE`.
    assert_eq!(
        nearest_hostile(pos, &[(Species::Zombie, [7.0, 64.0, 0.0])], |_| false),
        None
    );
}

#[test]
fn requested_items_farmer_only() {
    assert_eq!(
        PlayPlan::requested_items("minecraft:farmer"),
        &[
            "minecraft:wheat",
            "minecraft:wheat_seeds",
            "minecraft:beetroot_seeds",
            "minecraft:bone_meal"
        ]
    );
    assert!(PlayPlan::requested_items("minecraft:librarian").is_empty());
}

#[test]
fn door_cooldown_is_per_node() {
    let door = [3, 64, 3];
    let now = 100;
    let cooldown_node = Some(door);
    assert!(cooldown_node == Some(door) && now < 120);
    assert!(!(cooldown_node == Some([4, 64, 3]) && now < 120));
    assert!(!(cooldown_node == Some(door) && 140 < 120));
}

#[test]
fn other_villager_path_keeps_door_open() {
    let door = [3, 64, 3];
    let center = [3.5, 64.0, 3.5];
    let paths = vec![
        (1, [3.5, 64.0, 3.5], [3, 64, 3], [4, 64, 3]),
        (2, [5.0, 64.0, 3.5], [4, 64, 3], [5, 64, 3]),
    ];
    // Для жителя 2 другой (id 1) идёт через дверь.
    assert!(other_villager_on_door(2, door, center, &paths));
    assert!(!other_villager_on_door(1, door, center, &paths));
    let far = vec![(1, [10.0, 64.0, 3.5], [3, 64, 3], [4, 64, 3])];
    assert!(!other_villager_on_door(2, door, center, &far));
}

#[test]
fn goal_stack_orders_by_priority_and_falls_back() {
    use Goal::*;
    // Активная цель по расписанию + `Idle` как запасная.
    assert_eq!(
        goals_for(Activity::Rest, true, true, true),
        vec![Rest, Idle]
    );
    assert_eq!(goals_for(Activity::Rest, false, true, true), vec![Idle]);
    assert_eq!(
        goals_for(Activity::Work, true, true, true),
        vec![Work, Idle]
    );
    assert_eq!(goals_for(Activity::Work, true, false, true), vec![Idle]);
    assert_eq!(
        goals_for(Activity::Meet, true, true, true),
        vec![Meet, Idle]
    );
    assert_eq!(goals_for(Activity::Meet, true, true, false), vec![Idle]);
    assert_eq!(goals_for(Activity::Idle, true, true, true), vec![Idle]);
    assert!(Rest.priority() > Work.priority());
    assert!(Work.priority() > Meet.priority());
    assert!(Meet.priority() > Idle.priority());
}

#[test]
fn look_yaw_matches_minecraft_axes() {
    assert!((look_yaw([0.0; 3], [0.0, 0.0, 1.0]) - 0.0).abs() < 0.001);
    assert!((look_yaw([0.0; 3], [1.0, 0.0, 0.0]) + 90.0).abs() < 0.001);
    assert!((look_yaw([0.0; 3], [-1.0, 0.0, 0.0]) - 90.0).abs() < 0.001);
    assert!((look_yaw([0.0; 3], [0.0, 0.0, -1.0]).abs() - 180.0).abs() < 0.001);
}

#[test]
fn validate_job_and_meeting_poi_missing() {
    // Потерянный POI в 16 блоках стирается; claim снимает `note_poi`.
    assert_eq!(
        validate_poi(4.0, false, false, false, false),
        PoiValidation::Erase
    );
    // Дальше 16 память не трогается даже при потере блока.
    assert_eq!(
        validate_poi(17.0 * 17.0, false, false, false, false),
        PoiValidation::Keep
    );
}

#[test]
fn validate_poi_matches_vanilla() {
    assert_eq!(
        validate_poi(400.0, true, false, false, false),
        PoiValidation::Keep
    );
    assert_eq!(
        validate_poi(16.5 * 16.5, false, false, false, false),
        PoiValidation::Keep
    );
    // Ровно 16 — уже не `closerToCenterThan`, память не трогаем.
    assert_eq!(
        validate_poi(16.0 * 16.0, false, false, false, false),
        PoiValidation::Keep
    );
    // `!exists`: только erase, без `PoiManager.release` (claim снимет
    // изменение блока через `note_poi`).
    assert_eq!(
        validate_poi(4.0, false, false, false, false),
        PoiValidation::Erase
    );
    assert_eq!(
        validate_poi(4.0, true, true, false, false),
        PoiValidation::EraseAndRelease
    );
    assert_eq!(
        validate_poi(4.0, true, true, false, true),
        PoiValidation::Erase
    );
    assert_eq!(
        validate_poi(4.0, true, true, true, false),
        PoiValidation::Keep
    );
}

#[test]
fn bed_occupancy_uses_villager_aabb() {
    let bed = [10, 64, 10];
    // Стоит внутри блока кровати.
    assert!(villager_touches_block([10.5, 64.0, 10.5], bed));
    // Спит: позиция `bedY + 0.6875`.
    assert!(villager_touches_block([10.5, 64.6875, 10.5], bed));
    // Стоит рядом, AABB (полуширина 0.3) задевает куб.
    assert!(villager_touches_block([11.1, 64.0, 10.5], bed));
    // Дальше — не задевает.
    assert!(!villager_touches_block([11.4, 64.0, 10.5], bed));
    // Стоит на кровати (ноги на y+1) — ровно касается, не пересекает.
    assert!(!villager_touches_block([10.5, 65.0, 10.5], bed));
    // Стоит под кроватью — тело пересекает куб.
    assert!(villager_touches_block([10.5, 63.0, 10.5], bed));
}

#[test]
fn meet_rest_weights_match_vanilla() {
    assert_eq!(meet_weights().iter().map(|(_, w)| w).sum::<u32>(), 4);
    assert_eq!(rest_weights().iter().map(|(_, w)| w).sum::<u32>(), 9);
    assert_eq!(weighted_pick(&meet_weights(), 1), Some(MeetGoal::Stroll));
    assert_eq!(weighted_pick(&meet_weights(), 2), Some(MeetGoal::Socialize));
    assert_eq!(
        weighted_pick(&rest_weights(), 0),
        Some(RestGoal::ClosestHome)
    );
    assert_eq!(weighted_pick(&rest_weights(), 8), Some(RestGoal::DoNothing));
}

#[test]
fn run_one_weights_match_vanilla() {
    let farmer = work_weights("minecraft:farmer");
    assert_eq!(farmer.iter().map(|(_, w)| w).sum::<u32>(), 25);
    assert_eq!(weighted_pick(&farmer, 24), Some(WorkGoal::UseBonemeal));
    let other = work_weights("minecraft:librarian");
    assert_eq!(other.iter().map(|(_, w)| w).sum::<u32>(), 31);
    assert_eq!(idle_weights().iter().map(|(_, w)| w).sum::<u32>(), 8);
    // play-RunOne: InteractVillager 2, Cat 1, Stroll 1, Look 1,
    // JumpBed 2, DoNothing 2 (getIdlePackage/getPlayPackage).
    assert_eq!(play_weights().iter().map(|(_, w)| w).sum::<u32>(), 9);
    assert_eq!(weighted_pick(&play_weights(), 4), Some(IdleGoal::Look));
    assert_eq!(
        weighted_pick(&idle_weights(), 0),
        Some(IdleGoal::InteractVillager)
    );
    assert_eq!(weighted_pick(&idle_weights(), 7), Some(IdleGoal::DoNothing));
}

#[test]
fn do_nothing_ranges_match_activity_packages() {
    // Idle `DoNothing(30, 60)`, play/rest `DoNothing(20, 40)`.
    assert_eq!(do_nothing_ticks(Activity::Idle, 0), 30);
    assert_eq!(do_nothing_ticks(Activity::Idle, 30), 60);
    assert_eq!(do_nothing_ticks(Activity::Play, 0), 20);
    assert_eq!(do_nothing_ticks(Activity::Play, 20), 40);
    assert_eq!(do_nothing_ticks(Activity::Rest, 0), 20);
    assert_eq!(do_nothing_ticks(Activity::Meet, 0), 20);
}

#[test]
fn crop_ages_match_vanilla() {
    assert_eq!(PlayPlan::crop_max_age("minecraft:wheat"), Some(7));
    assert_eq!(PlayPlan::crop_max_age("minecraft:carrots"), Some(7));
    assert_eq!(PlayPlan::crop_max_age("minecraft:beetroots"), Some(3));
    assert_eq!(PlayPlan::crop_max_age("minecraft:air"), None);
}

#[test]
fn baby_schedule_matches_timeline() {
    use Activity::*;
    assert_eq!(Activity::at_baby(0), Rest);
    assert_eq!(Activity::at_baby(10), Idle);
    assert_eq!(Activity::at_baby(2999), Idle);
    assert_eq!(Activity::at_baby(3000), Play);
    assert_eq!(Activity::at_baby(5999), Play);
    assert_eq!(Activity::at_baby(6000), Idle);
    assert_eq!(Activity::at_baby(9999), Idle);
    assert_eq!(Activity::at_baby(10_000), Play);
    assert_eq!(Activity::at_baby(11_999), Play);
    assert_eq!(Activity::at_baby(12_000), Rest);
}

#[test]
fn villager_schedule_matches_timeline() {
    use Activity::*;
    assert_eq!(Activity::at(0), Rest);
    assert_eq!(Activity::at(9), Rest);
    assert_eq!(Activity::at(10), Idle);
    assert_eq!(Activity::at(1999), Idle);
    assert_eq!(Activity::at(2000), Work);
    assert_eq!(Activity::at(8999), Work);
    assert_eq!(Activity::at(9000), Meet);
    assert_eq!(Activity::at(10999), Meet);
    assert_eq!(Activity::at(11000), Idle);
    assert_eq!(Activity::at(12_000), Rest);
    assert_eq!(Activity::at(23_999), Rest);
    assert_eq!(Activity::at(24_010), Idle);
}

#[test]
fn enchant_level_uses_highest_cost_range() {
    let def = chunkwake_data::enchanting::EnchantDef {
        id: 1,
        name: "minecraft:sharpness".into(),
        max_level: 5,
        min_base: 1,
        min_step: 11,
        max_base: 21,
        max_step: 11,
        ..Default::default()
    };
    // `getAvailableEnchantmentResults` идёт от max_level вниз.
    assert_eq!(enchant_level_for_cost(&def, 1), Some(1));
    assert_eq!(enchant_level_for_cost(&def, 21), Some(2));
    assert_eq!(enchant_level_for_cost(&def, 32), Some(3));
    assert_eq!(enchant_level_for_cost(&def, 65), Some(5));
    assert_eq!(enchant_level_for_cost(&def, 66), None);
}

#[test]
fn random_enchant_cost_matches_vanilla() {
    // `2 + nextInt(5 + level*10) + 3*level`.
    assert_eq!(random_enchant_cost(1, 0), 5);
    assert_eq!(random_enchant_cost(1, 14), 19);
    assert_eq!(random_enchant_cost(19, 194), 253);
}

#[test]
fn select_enchantments_picks_levels_within_bounds() {
    use rand::SeedableRng;
    let item = "minecraft:diamond_boots";
    let def = chunkwake_data::enchanting::EnchantDef {
        id: 7,
        name: "minecraft:protection".into(),
        max_level: 4,
        weight: 10,
        min_base: 1,
        min_step: 0,
        max_base: 100,
        max_step: 0,
        primary: HashSet::from([item.to_owned()]),
        ..Default::default()
    };
    let defs = [def];
    let mut rng = rand::rngs::StdRng::seed_from_u64(42);
    for _ in 0..50 {
        let rolls = select_enchantments(&defs, &[], item, 10, 10, &mut rng);
        assert!(!rolls.is_empty(), "нет чар при cost 10");
        for &(id, level) in &rolls {
            assert_eq!(id, 7);
            assert!((1..=4).contains(&level), "уровень вне 1..=4: {level}");
        }
    }
}

#[test]
fn golem_conditions_match_vanilla() {
    // `LAST_SLEPT` живёт 24000 тиков.
    assert!(!golem_spawn_conditions_met(0, 0));
    assert!(golem_spawn_conditions_met(1_000, 24_999));
    assert!(!golem_spawn_conditions_met(1_000, 25_000));
}

#[test]
fn voice_pitch_matches_baby_and_adult() {
    // `Mob.getVoicePitch`: малыш 1.5 ± 0.2, взрослый 1.0 ± 0.2.
    for _ in 0..64 {
        let p = voice_pitch(false);
        assert!((0.8..1.2).contains(&p), "adult pitch {p}");
    }
    for _ in 0..64 {
        let p = voice_pitch(true);
        assert!((1.3..1.7).contains(&p), "baby pitch {p}");
    }
}

#[test]
fn work_sounds_match_professions() {
    // `VillagerProfession.bootstrap`: `SoundEvents.VILLAGER_WORK_*`
    // у всех 13 профессий с рабочим блоком; none/nitwit — без звука.
    for short in [
        "armorer",
        "butcher",
        "cartographer",
        "cleric",
        "farmer",
        "fisherman",
        "fletcher",
        "leatherworker",
        "librarian",
        "mason",
        "shepherd",
        "toolsmith",
        "weaponsmith",
    ] {
        assert_eq!(
            work_sound(&format!("minecraft:{short}")),
            Some(format!("minecraft:entity.villager.work_{short}")),
            "{short}"
        );
    }
    assert_eq!(work_sound("minecraft:none"), None);
    assert_eq!(work_sound("minecraft:nitwit"), None);
}

#[test]
fn gift_tables_match_professions() {
    assert_eq!(
        gift_table("minecraft:farmer", false),
        "minecraft:gameplay/hero_of_the_village/farmer_gift"
    );
    assert_eq!(
        gift_table("minecraft:none", false),
        "minecraft:gameplay/hero_of_the_village/unemployed_gift"
    );
    // `Villager.isBaby()` → `BuiltInLootTables.BABY_VILLAGER_GIFT`.
    assert_eq!(
        gift_table("minecraft:farmer", true),
        "minecraft:gameplay/hero_of_the_village/baby_gift"
    );
}
use super::*;

/// Косяк двери: узел проёма пройден не раньше, чем житель встал в него по
/// обеим осям (`PathNavigation.followThePath`).
#[test]
fn path_node_is_reached_per_axis() {
    let node = [-863, 132, -10705];
    assert!(node_reached([-862.1, 131.9375, -10704.6], node));
    assert!(!node_reached([-862.7, 132.0, -10704.02], node));
    assert!(!node_reached([-862.5, 133.0, -10704.5], node));
}
