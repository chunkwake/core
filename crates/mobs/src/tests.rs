//! Тесты мобов.

#[test]
fn vex_starves_after_its_time() {
    let mut m = Mob::new(Species::Vex, [0.0, 64.0, 0.0], 1);
    m.limited_life = 2;
    assert!(!vex_starves(&mut m));
    assert!(vex_starves(&mut m));
    assert_eq!((1..=20).filter(|_| vex_starves(&mut m)).count(), 1);
    m.limited_life = 0;
    assert!(!vex_starves(&mut m));
}

#[test]
fn creaking_heart_state_matches_vanilla() {
    assert_eq!(creaking_heart_state(false, false, true), "uprooted");
    assert_eq!(creaking_heart_state(false, false, false), "uprooted");
    assert_eq!(creaking_heart_state(false, true, true), "awake");
    assert_eq!(creaking_heart_state(false, true, false), "dormant");
    assert_eq!(creaking_heart_state(true, false, true), "awake");
    assert_eq!(creaking_heart_state(true, false, false), "dormant");
}

#[test]
fn new_passive_species_food_matches_vanilla() {
    assert!(Species::Mooshroom.is_food("minecraft:wheat"));
    assert!(Species::Rabbit.is_food("minecraft:carrot"));
    assert!(Species::Rabbit.is_food("minecraft:golden_carrot"));
    assert!(Species::Rabbit.is_food("minecraft:dandelion"));
    assert!(!Species::Rabbit.is_food("minecraft:wheat"));
    // `PolarBear.isFood` — всегда нет: белых медведей не разводят.
    assert!(!Species::PolarBear.is_food("minecraft:cod"));
    assert!(!Species::PolarBear.is_food("minecraft:salmon"));
    assert!(!Species::PolarBear.is_food("minecraft:beef"));
    // `#minecraft:ocelot_food`: только треска и лосось.
    assert!(Species::Ocelot.is_food("minecraft:cod"));
    assert!(Species::Ocelot.is_food("minecraft:salmon"));
    assert!(!Species::Ocelot.is_food("minecraft:tropical_fish"));
    assert!(Species::Fox.is_food("minecraft:sweet_berries"));
    assert!(Species::Fox.is_food("minecraft:glow_berries"));
    assert!(!Species::Fox.is_food("minecraft:cod"));
    assert!(Species::Goat.is_food("minecraft:wheat"));
    assert!(!Species::Goat.is_food("minecraft:sweet_berries"));
    assert!(Species::Panda.is_food("minecraft:bamboo"));
    assert!(!Species::Panda.is_food("minecraft:wheat"));
    assert!(Species::Frog.is_food("minecraft:slime_ball"));
    assert!(!Species::Frog.is_food("minecraft:bamboo"));
    assert!(Species::Sniffer.is_food("minecraft:torchflower_seeds"));
    assert!(!Species::Sniffer.is_food("minecraft:slime_ball"));
    assert!(Species::Strider.is_food("minecraft:warped_fungus"));
    assert!(!Species::Strider.is_food("minecraft:wheat"));
    assert!(Species::Turtle.is_food("minecraft:seagrass"));
    assert!(!Species::Turtle.is_food("minecraft:warped_fungus"));
    assert!(Species::Tadpole.is_food("minecraft:slime_ball"));
    assert!(!Species::Tadpole.is_food("minecraft:seagrass"));
    assert!(Species::Camel.is_food("minecraft:cactus"));
    assert!(!Species::Camel.is_food("minecraft:wheat"));
    assert!(Species::Mule.is_food("minecraft:hay_block"));
    assert!(Species::Donkey.is_food("minecraft:golden_apple"));
    assert!(!Species::Mule.is_food("minecraft:cactus"));
    assert!(Species::Mule.is_tempted("minecraft:golden_carrot"));
    assert!(!Species::Mule.is_tempted("minecraft:wheat"));
    assert!(Species::SkeletonHorse.is_food("minecraft:golden_apple"));
    assert!(Species::Llama.is_food("minecraft:hay_block"));
    assert!(Species::TraderLlama.is_food("minecraft:wheat"));
    assert!(!Species::Llama.is_food("minecraft:golden_apple"));
    assert!(Species::Llama.is_tempted("minecraft:hay_block"));
    assert!(!Species::Llama.is_tempted("minecraft:wheat"));
}

#[test]
fn horse_variant_is_inherited_like_vanilla() {
    let (m, f) = ((3, 2), (6, 4));
    assert_eq!(horse_inherit(m, f, [0, 0, 0, 0]), (3, 2));
    assert_eq!(horse_inherit(m, f, [3, 1, 0, 0]), (3, 2));
    assert_eq!(horse_inherit(m, f, [4, 2, 0, 0]), (6, 4));
    assert_eq!(horse_inherit(m, f, [7, 3, 0, 0]), (6, 4));
    assert_eq!(horse_inherit(m, f, [8, 4, 6, 4]), (6, 4));
    assert_eq!(horse_inherit(m, f, [8, 4, 50, 50]), (1, 0));
    // Некорректные значения родителей не выходят за диапазон.
    assert_eq!(horse_inherit((99, 99), (99, 99), [0, 0, 0, 0]), (1, 4));
}

#[test]
fn horse_riding_and_taming_rules() {
    assert!(horse_can_be_ridden(Species::Horse, true, true, false));
    assert!(!horse_can_be_ridden(Species::Horse, false, true, false));
    assert!(horse_can_be_ridden(Species::Horse, true, false, false));
    assert!(!horse_can_be_ridden(Species::Horse, true, true, true));
    assert!(horse_can_be_ridden(Species::Camel, false, true, false));
    assert!(horse_can_be_ridden(Species::Strider, false, true, false));
    assert!(!horse_can_be_ridden(Species::Strider, false, false, false));
    assert!(!horse_can_be_ridden(Species::Strider, false, true, true));
    assert!(horse_can_be_ridden(
        Species::ZombieHorse,
        false,
        true,
        false
    ));
    assert!(!horse_can_be_ridden(
        Species::SkeletonHorse,
        false,
        true,
        false
    ));
    assert!(horse_can_be_ridden(Species::Pig, false, true, false));
    assert!(!horse_can_be_ridden(Species::Pig, false, false, false));
    assert!(horse_can_mount(Species::Horse, false, false, false));
    assert!(horse_can_mount(Species::Camel, false, true, false));
    assert!(horse_can_mount(Species::ZombieHorse, false, true, false));
    assert!(horse_can_mount(Species::Camel, false, false, false));
    assert!(!horse_can_mount(Species::SkeletonHorse, false, true, false));
    assert!(!horse_can_mount(Species::Horse, false, false, true));
    assert!(!horse_can_mount(Species::Pig, false, true, true));
    assert!(camel_dash_ready(false, 0));
    assert!(!camel_dash_ready(true, 0));
    assert!(!camel_dash_ready(false, 1));
    assert_eq!(horse_max_temper(Species::Horse), 100);
    assert_eq!(horse_max_temper(Species::Llama), 30);
    assert_eq!(horse_tame_threshold(0, 100), 0);
    assert_eq!(horse_tame_threshold(99, 100), 99);
    assert_eq!(horse_tame_threshold(100, 100), 0);
    assert_eq!(horse_tame_threshold(35, 30), 5);
    assert!(!horse_tamed_by(0, 0));
    assert!(horse_tamed_by(5, 0));
    assert!(horse_tamed_by(10, 9));
    assert!(!horse_tamed_by(9, 10));
    assert_eq!(horse_buck_temper(0, 100), 5);
    assert_eq!(horse_buck_temper(98, 100), 100);
    assert_eq!(horse_buck_temper(28, 30), 30);
    assert!(horse_tameable(Species::Horse));
    assert!(horse_tameable(Species::Llama));
    assert!(!horse_tameable(Species::SkeletonHorse));
}

#[test]
fn frogspawn_hatch_delay_tadpoles_and_offset_match_vanilla() {
    // `nextInt(3600, 12000)`.
    assert_eq!(frogspawn_hatch_delay(0), 3600);
    assert_eq!(frogspawn_hatch_delay(8399), 11999);
    assert_eq!(frogspawn_hatch_delay(8400), 3600);
    // `nextInt(2, 6)`.
    assert_eq!(frogspawn_tadpole_count(0), 2);
    assert_eq!(frogspawn_tadpole_count(3), 5);
    assert_eq!(frogspawn_tadpole_count(4), 2);
    // `clamp(nextDouble, 0.2, 0.8)`.
    assert_eq!(frogspawn_offset(0.0), 0.2);
    assert_eq!(frogspawn_offset(0.5), 0.5);
    assert_eq!(frogspawn_offset(1.0), 0.8);
}

#[test]
fn iron_golem_damage_is_half_plus_random() {
    assert_eq!(iron_golem_attack_damage(15.0, 0), 7.5);
    assert_eq!(iron_golem_attack_damage(15.0, 14), 21.5);
    assert_eq!(iron_golem_attack_damage(15.0, 15), 7.5);
    assert_eq!(iron_golem_attack_damage(0.0, 5), 0.0);
}

#[test]
fn snow_golem_starts_with_pumpkin() {
    let m = Mob::new(Species::SnowGolem, [0.5, 64.0, 0.5], 1);
    assert!(m.has_pumpkin);
}

#[test]
fn snow_golem_trail_positions_use_quarter_offsets() {
    let p = snow_golem_trail_positions([10.5, 64.0, 3.5]);
    assert_eq!(p, [[10, 64, 3], [10, 64, 3], [10, 64, 3], [10, 64, 3]]);
    // Дробная часть меняет floor при сдвиге на ±0.25.
    let p = snow_golem_trail_positions([10.2, 64.9, 3.8]);
    assert_eq!(p, [[9, 64, 3], [10, 64, 3], [9, 64, 4], [10, 64, 4]]);
}

#[test]
fn snow_golem_melts_in_hot_or_wet_biomes() {
    assert!(snow_golem_melts(1.01, false));
    assert!(snow_golem_melts(0.0, true));
    assert!(snow_golem_melts(2.0, true));
    assert!(!snow_golem_melts(1.0, false));
    assert!(!snow_golem_melts(0.0, false));
}

#[test]
fn wolf_food_and_owner_protection() {
    assert!(Species::Wolf.is_food("minecraft:beef"));
    assert!(Species::Wolf.is_food("minecraft:cooked_cod"));
    assert!(Species::Wolf.is_food("minecraft:rotten_flesh"));
    assert!(!Species::Wolf.is_food("minecraft:bone"));
    assert!(!Species::Wolf.is_food("minecraft:wheat"));
    let mut wolf = Mob::new(Species::Wolf, [0.5, 64.0, 0.5], 1);
    assert!(!wolf.protects_trusted(42));
    wolf.tamed = true;
    wolf.owner = Some(42);
    assert!(wolf.protects_trusted(42));
    assert!(!wolf.protects_trusted(7));
}

#[test]
fn farm_animal_variants_and_sounds_match_vanilla() {
    use crate::{
        CHICKEN_SOUND_CLASSIC, CHICKEN_SOUND_PICKY, CHICKEN_VARIANT_COLD,
        CHICKEN_VARIANT_TEMPERATE, COW_SOUND_CLASSIC, COW_SOUND_MOODY, COW_VARIANT_COLD,
        COW_VARIANT_TEMPERATE, COW_VARIANT_WARM, PIG_SOUND_BIG, PIG_SOUND_CLASSIC, PIG_SOUND_MINI,
        PIG_VARIANT_COLD, PIG_VARIANT_TEMPERATE, PIG_VARIANT_WARM,
    };
    assert_eq!(farm_variant_for_biome(true, true), COW_VARIANT_COLD);
    assert_eq!(farm_variant_for_biome(false, true), COW_VARIANT_WARM);
    assert_eq!(farm_variant_for_biome(false, false), COW_VARIANT_TEMPERATE);
    assert_eq!(cow_variant_name(COW_VARIANT_COLD), "cold");
    assert_eq!(cow_variant_name(COW_VARIANT_WARM), "warm");
    assert_eq!(
        cow_variant_from_name("minecraft:temperate"),
        Some(COW_VARIANT_TEMPERATE)
    );
    assert_eq!(pig_variant_name(PIG_VARIANT_WARM), "warm");
    assert_eq!(pig_variant_from_name("cold"), Some(PIG_VARIANT_COLD));
    assert_eq!(chicken_variant_name(CHICKEN_VARIANT_COLD), "cold");
    assert_eq!(
        chicken_variant_from_name("minecraft:temperate"),
        Some(CHICKEN_VARIANT_TEMPERATE)
    );
    assert_eq!(cow_sound_variant_from_name("moody"), Some(COW_SOUND_MOODY));
    assert_eq!(pig_sound_variant_from_name("mini"), Some(PIG_SOUND_MINI));
    assert_eq!(
        chicken_sound_variant_from_name("picky"),
        Some(CHICKEN_SOUND_PICKY)
    );
    assert_eq!(cow_random_sound_variant(1), COW_SOUND_MOODY);
    assert_eq!(pig_random_sound_variant(5), PIG_SOUND_MINI);
    assert_eq!(chicken_random_sound_variant(3), CHICKEN_SOUND_PICKY);

    let mut cow = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
    assert_eq!(cow.cow_variant, COW_VARIANT_TEMPERATE);
    assert_eq!(cow.cow_sound_variant, COW_SOUND_CLASSIC);
    assert_eq!(cow.sound("ambient"), "minecraft:entity.cow.ambient");
    assert_eq!(cow.sound("step"), "minecraft:entity.cow.step");
    cow.cow_sound_variant = COW_SOUND_MOODY;
    assert_eq!(cow.sound("hurt"), "minecraft:entity.cow_moody.hurt");
    cow.age = BABY_AGE;
    assert_eq!(cow.sound("death"), "minecraft:entity.cow_moody.death");

    let mut pig = Mob::new(Species::Pig, [0.5, 64.0, 0.5], 1);
    assert_eq!(pig.pig_variant, PIG_VARIANT_TEMPERATE);
    assert_eq!(pig.pig_sound_variant, PIG_SOUND_CLASSIC);
    assert_eq!(pig.sound("ambient"), "minecraft:entity.pig.ambient");
    pig.pig_sound_variant = PIG_SOUND_BIG;
    assert_eq!(pig.sound("eat"), "minecraft:entity.pig_big.eat");
    assert_eq!(pig.sound("step"), "minecraft:entity.pig.step");
    pig.pig_sound_variant = PIG_SOUND_MINI;
    assert_eq!(pig.sound("hurt"), "minecraft:entity.pig_mini.hurt");
    pig.age = BABY_AGE;
    assert_eq!(pig.sound("ambient"), "minecraft:entity.baby_pig.ambient");
    assert_eq!(pig.sound("eat"), "minecraft:entity.baby_pig.eat");

    let mut chicken = Mob::new(Species::Chicken, [0.5, 64.0, 0.5], 1);
    assert_eq!(chicken.chicken_variant, CHICKEN_VARIANT_TEMPERATE);
    assert_eq!(chicken.chicken_sound_variant, CHICKEN_SOUND_CLASSIC);
    assert_eq!(chicken.sound("ambient"), "minecraft:entity.chicken.ambient");
    chicken.chicken_sound_variant = CHICKEN_SOUND_PICKY;
    assert_eq!(
        chicken.sound("death"),
        "minecraft:entity.chicken_picky.death"
    );
    assert_eq!(chicken.sound("step"), "minecraft:entity.chicken.step");
    chicken.age = BABY_AGE;
    assert_eq!(chicken.sound("hurt"), "minecraft:entity.baby_chicken.hurt");
}

#[test]
fn piglin_picks_up_by_kind_of_item() {
    use crate::goals::Find;
    let mut m = Mob::new(Species::Piglin, [0.5, 64.0, 0.5], 1);
    let gold = Find {
        currency: true,
        loved: true,
        ..Find::default()
    };
    let (sword, fits) = (
        Find {
            loved: true,
            ..Find::default()
        },
        true,
    );
    // `isNotHoldingLovedItemInOffHand`.
    assert!(m.piglin_wants(gold, false, false, false));
    assert!(!m.piglin_wants(gold, true, true, false));
    // Прочее золото — ещё и при месте в инвентаре.
    assert!(m.piglin_wants(sword, false, fits, false));
    assert!(!m.piglin_wants(sword, false, false, true));
    // Самородки и еда.
    let nugget = Find {
        nugget: true,
        ..Find::default()
    };
    assert!(m.piglin_wants(nugget, true, fits, false));
    let pork = Find {
        food: true,
        ..Find::default()
    };
    assert!(m.piglin_wants(pork, false, fits, false));
    m.mood.fed = 200;
    assert!(!m.piglin_wants(pork, false, fits, false));
    // Обычная вещь — только если лучше надетой.
    let bow = Find::default();
    assert!(!m.piglin_wants(bow, false, fits, false));
    assert!(m.piglin_wants(bow, false, fits, true));
    let torch = Find {
        repels: true,
        ..Find::default()
    };
    assert!(!m.piglin_wants(torch, false, fits, true));
    let leather = Find {
        for_adults: true,
        ..Find::default()
    };
    assert!(m.piglin_wants(leather, false, fits, true));
    m.age = BABY_AGE;
    assert!(!m.piglin_wants(leather, false, fits, true));
    assert!(m.piglin_wants(gold, false, fits, false));
    // После удара игрока и с целью не до золота.
    m.piglin_admiring_disabled = PIGLIN_ADMIRE_DISABLED_TICKS;
    assert!(m.piglin_wants(gold, false, fits, false));
    m.target = Some(7);
    assert!(!m.piglin_wants(gold, false, fits, false));
}

#[test]
fn evoker_fangs_line_and_rings() {
    use goals::evoker_fangs;
    let line = evoker_fangs([0.0, 64.0, 0.0], [10.0, 64.0, 0.0]);
    assert_eq!(line.len(), 16);
    for (i, fang) in line.iter().enumerate() {
        assert!((fang.x - 1.25 * (i as f64 + 1.0)).abs() < 1e-3);
        assert!(fang.z.abs() < 1e-3);
        assert_eq!(fang.warmup, i as u16);
    }
    let ring = evoker_fangs([0.0, 64.0, 0.0], [1.0, 64.0, 0.0]);
    assert_eq!(ring.len(), 13);
    for (i, fang) in ring.iter().enumerate() {
        let (r, warmup) = if i < 5 { (1.5, 0) } else { (2.5, 3) };
        assert!((fang.x.hypot(fang.z) - r).abs() < 1e-3);
        assert_eq!(fang.warmup, warmup);
    }
}

#[test]
fn ravager_roar_and_timers_match_vanilla() {
    let kb = ravager_strong_knockback([0.0, 64.0, 0.0], [1.0, 64.0, 0.0]);
    assert!((kb[0] - 4.0).abs() < 1e-9);
    assert!((kb[1] - 0.2).abs() < 1e-9);
    assert!(kb[2].abs() < 1e-9);
    let kb = ravager_strong_knockback([0.0, 64.0, 0.0], [2.0, 64.0, 0.0]);
    assert!((kb[0] - 2.0).abs() < 1e-9);
    let zero = ravager_strong_knockback([0.0, 64.0, 0.0], [0.0, 64.0, 0.0]);
    assert_eq!(zero, [0.0, 0.2, 0.0]);
    // Рамка раввагера 1.95×2.2, раздутая на 4: до 4.975 по XZ.
    assert!(ravager_roar_hits(
        [0.0, 64.0, 0.0],
        (1.95, 2.2),
        [4.9, 64.0, 0.0],
        (0.6, 1.8)
    ));
    assert!(!ravager_roar_hits(
        [0.0, 64.0, 0.0],
        (1.95, 2.2),
        [5.5, 64.0, 0.0],
        (0.6, 1.8)
    ));
    assert!(ravager_is_illager(Species::Vindicator));
    assert!(ravager_is_illager(Species::Pillager));
    assert!(ravager_is_illager(Species::Evoker));
    assert!(!ravager_is_illager(Species::Witch));
    assert!(!ravager_is_illager(Species::Ravager));

    let mut m = Mob::new(Species::Ravager, [0.5, 64.0, 0.5], 1);
    m.ravager_stun_tick = 1;
    m.out.clear();
    ravager_tick(&mut m);
    assert_eq!(m.ravager_stun_tick, 0);
    assert_eq!(m.ravager_roar_tick, 20);
    assert!(m.out.contains(&goals::Out::RavagerRoarStart));
    let mut roared = false;
    for _ in 0..10 {
        m.out.clear();
        ravager_tick(&mut m);
        roared |= m.out.contains(&goals::Out::RavagerRoar);
    }
    assert!(roared, "рёв должен сработать на 10-м тике RoarTick");
    assert_eq!(m.ravager_roar_tick, 10);
}

#[test]
fn pet_variants_sounds_and_spawn_match_vanilla() {
    for name in [
        "all_black",
        "black",
        "british_shorthair",
        "calico",
        "jellie",
        "persian",
        "ragdoll",
        "red",
        "siamese",
        "tabby",
        "white",
    ] {
        let id = cat_variant_from_name(name).unwrap();
        assert_eq!(cat_variant_name(id), name);
        assert_eq!(
            cat_variant_from_name(&format!("minecraft:{name}")),
            Some(id)
        );
    }
    assert_eq!(cat_variant_from_name("nope"), None);
    assert_eq!(cat_variant_for_spawn(0, false, true), CAT_VARIANT_ALL_BLACK);
    assert_eq!(cat_variant_for_spawn(0, false, false), CAT_VARIANT_BLACK);
    assert_eq!(cat_variant_for_spawn(9, false, false), CAT_VARIANT_WHITE);
    assert_eq!(cat_variant_for_spawn(10, false, false), CAT_VARIANT_BLACK);
    assert_eq!(cat_variant_for_spawn(10, true, false), CAT_VARIANT_WHITE);
    assert!(cat_moon_bright(0));
    assert!(!cat_moon_bright(24000));
    assert!(cat_moon_bright(24000 * 8));
    assert_eq!(cat_sound_variant_from_name("royal"), Some(CAT_SOUND_ROYAL));
    assert_eq!(
        cat_sound_variant_from_name("classic"),
        Some(CAT_SOUND_CLASSIC)
    );
    assert_eq!(cat_sound_variant_from_name("other"), None);
    assert_eq!(
        cat_sound_name(CAT_SOUND_CLASSIC, false, "hurt"),
        "minecraft:entity.cat.hurt"
    );
    assert_eq!(
        cat_sound_name(CAT_SOUND_ROYAL, false, "hurt"),
        "minecraft:entity.cat_royal.hurt"
    );
    assert_eq!(
        cat_sound_name(CAT_SOUND_ROYAL, true, "hurt"),
        "minecraft:entity.baby_cat.hurt"
    );
    assert_eq!(cat_ambient_kind(false, false, 0), "stray_ambient");
    assert_eq!(cat_ambient_kind(true, true, 1), "purr");
    assert_eq!(cat_ambient_kind(true, false, 0), "purreow");
    assert_eq!(cat_ambient_kind(true, false, 1), "ambient");

    for name in [
        "ashen", "black", "chestnut", "pale", "rusty", "snowy", "spotted", "striped", "woods",
    ] {
        let id = wolf_variant_from_name(name).unwrap();
        assert_eq!(wolf_variant_name(id), name);
        assert_eq!(
            wolf_variant_from_name(&format!("minecraft:{name}")),
            Some(id)
        );
    }
    assert_eq!(wolf_variant_from_name("nope"), None);
    assert_eq!(
        wolf_variant_for_spawn(Some("minecraft:snowy_taiga"), false, false, false),
        WOLF_VARIANT_ASHEN
    );
    assert_eq!(
        wolf_variant_for_spawn(Some("old_growth_pine_taiga"), false, false, false),
        WOLF_VARIANT_BLACK
    );
    assert_eq!(
        wolf_variant_for_spawn(Some("old_growth_spruce_taiga"), false, false, false),
        WOLF_VARIANT_CHESTNUT
    );
    assert_eq!(
        wolf_variant_for_spawn(Some("grove"), false, false, false),
        WOLF_VARIANT_SNOWY
    );
    assert_eq!(
        wolf_variant_for_spawn(Some("forest"), false, false, false),
        WOLF_VARIANT_WOODS
    );
    assert_eq!(
        wolf_variant_for_spawn(Some("plains"), true, false, false),
        WOLF_VARIANT_RUSTY
    );
    assert_eq!(
        wolf_variant_for_spawn(None, false, true, false),
        WOLF_VARIANT_SPOTTED
    );
    assert_eq!(
        wolf_variant_for_spawn(None, false, false, true),
        WOLF_VARIANT_STRIPED
    );
    assert_eq!(
        wolf_variant_for_spawn(Some("minecraft:plains"), false, false, false),
        WOLF_VARIANT_PALE
    );
    for name in ["angry", "big", "classic", "cute", "grumpy", "puglin", "sad"] {
        let id = wolf_sound_variant_from_name(name).unwrap();
        assert_eq!(wolf_sound_variant_name(id), name);
        assert_eq!(
            wolf_sound_variant_from_name(&format!("minecraft:{name}")),
            Some(id)
        );
    }
    assert_eq!(wolf_sound_variant_from_name("nope"), None);
    assert_eq!(wolf_random_sound_variant(9), 2);
    assert_eq!(
        wolf_sound_name(WOLF_SOUND_CLASSIC, false, "ambient"),
        "minecraft:entity.wolf.ambient"
    );
    assert_eq!(
        wolf_sound_name(WOLF_SOUND_PUGLIN, false, "ambient"),
        "minecraft:entity.wolf_puglin.ambient"
    );
    assert_eq!(
        wolf_sound_name(WOLF_SOUND_PUGLIN, false, "step"),
        "minecraft:entity.wolf.step"
    );
    assert_eq!(
        wolf_sound_name(WOLF_SOUND_PUGLIN, true, "step"),
        "minecraft:entity.baby_wolf.step"
    );
    assert_eq!(
        wolf_sound_name(99, false, "hurt"),
        "minecraft:entity.wolf.hurt"
    );

    assert_eq!(
        parrot_variant_from_name("minecraft:yellow_blue"),
        Some(PARROT_VARIANT_YELLOW_BLUE)
    );
    for (id, name) in [
        (0, "red_blue"),
        (1, "blue"),
        (2, "green"),
        (3, "yellow_blue"),
        (4, "gray"),
    ] {
        assert_eq!(parrot_variant_name(id), name);
    }
    assert_eq!(parrot_variant_from_name("nope"), None);
    assert_eq!(parrot_variant_by_id(-1), PARROT_VARIANT_RED_BLUE);
    assert_eq!(parrot_variant_by_id(9), PARROT_VARIANT_GRAY);
    assert_eq!(parrot_random_variant(6), 1);

    assert_eq!(breed_collar_color(14, 11, 0), 10); // red + blue -> purple
    assert_eq!(breed_collar_color(0, 15, 0), 7); // white + black -> gray
    assert_eq!(breed_collar_color(0, 13, 0), 5); // white + green -> lime
    assert_eq!(breed_collar_color(4, 14, 0), 1); // yellow + red -> orange
    assert_eq!(breed_collar_color(3, 5, 0), 3); // нет рецепта -> 50/50
    assert_eq!(breed_collar_color(3, 5, 1), 5);
}

#[test]
fn witch_attack_potion_follows_vanilla_order() {
    // Slowness (dist >= 8) проверяется раньше Poison и остальных.
    assert_eq!(
        witch_attack_potion(8.0, 20.0, false, false, false, 0.0),
        "minecraft:slowness"
    );
    assert_eq!(
        witch_attack_potion(12.0, 20.0, false, true, false, 0.0),
        "minecraft:poison"
    );
    // Ниже 8 блоков и здоровье >= 8 без яда — Poison.
    assert_eq!(
        witch_attack_potion(4.0, 8.0, false, false, false, 0.9),
        "minecraft:poison"
    );
    // Здоровье < 8: слабость в 3 блоках с шансом 25%, иначе Harming.
    assert_eq!(
        witch_attack_potion(2.0, 7.0, false, false, false, 0.2),
        "minecraft:weakness"
    );
    assert_eq!(
        witch_attack_potion(2.0, 7.0, false, false, false, 0.3),
        "minecraft:harming"
    );
    assert_eq!(
        witch_attack_potion(2.0, 7.0, false, false, true, 0.1),
        "minecraft:harming"
    );
    assert_eq!(
        witch_attack_potion(5.0, 7.0, false, false, false, 0.0),
        "minecraft:harming"
    );
}

#[test]
fn parrot_tame_roll_is_one_in_ten() {
    assert!(parrot_tame_roll(0));
    assert!(!parrot_tame_roll(1));
    assert!(parrot_tame_roll(10));
    assert!(!parrot_tame_roll(19));
    assert!(parrot_tame_roll(20));
}

#[test]
fn parrot_imitation_and_cat_begging_match_vanilla() {
    assert_eq!(PARROT_IMITATIONS.len(), 42);
    assert_eq!(
        parrot_imitation_sound(Species::Creeper),
        Some("minecraft:entity.parrot.imitate.creeper")
    );
    assert_eq!(
        parrot_imitation_sound(Species::CaveSpider),
        Some("minecraft:entity.parrot.imitate.spider")
    );
    assert_eq!(
        parrot_imitation_sound(Species::ZombieVillager),
        Some("minecraft:entity.parrot.imitate.zombie_villager")
    );
    assert_eq!(
        parrot_imitation_sound(Species::Zoglin),
        Some("minecraft:entity.parrot.imitate.zoglin")
    );
    assert_eq!(parrot_imitation_sound(Species::Enderman), None);
    assert_eq!(parrot_imitation_sound(Species::Parrot), None);

    // `MOB_SOUND_MAP.values()`: в 26.4 счастливого гаста в карте нет.
    assert_eq!(
        parrot_ambient_imitation(0),
        Some("minecraft:entity.parrot.imitate.blaze")
    );
    assert_eq!(
        parrot_ambient_imitation(42),
        Some("minecraft:entity.parrot.imitate.blaze")
    );
    assert_eq!(
        parrot_ambient_imitation(13),
        Some("minecraft:entity.parrot.imitate.ghast")
    );
    assert_eq!(
        parrot_ambient_sound(false, 0, 0),
        Some("minecraft:entity.parrot.imitate.blaze")
    );
    assert_eq!(
        parrot_ambient_sound(false, 1, 0),
        Some("minecraft:entity.parrot.ambient")
    );
    assert_eq!(
        parrot_ambient_sound(true, 0, 0),
        Some("minecraft:entity.parrot.ambient")
    );
    assert!(parrot_imitation_roll(400, 2));
    assert!(!parrot_imitation_roll(400, 1));
    assert!(!parrot_imitation_roll(399, 2));
    assert_eq!(parrot_imitation_pitch(1.0, 0.0), 1.2);
    assert!((parrot_imitation_pitch(0.0, 1.0) - 0.8).abs() < 1e-6);

    // `AABB.inflate(20)`: 0.5 + 0.5 + 20 по X/Z, высоты рамок по Y.
    let parrot_pos = [0.5, 64.0, 0.5];
    let parrot_size = (0.5, 0.9);
    let target_size = (0.6, 1.9);
    assert!(parrot_target_in_range(
        parrot_pos,
        parrot_size,
        [20.8, 64.0, 0.5],
        target_size
    ));
    assert!(!parrot_target_in_range(
        parrot_pos,
        parrot_size,
        [21.5, 64.0, 0.5],
        target_size
    ));
    assert!(!parrot_target_in_range(
        parrot_pos,
        parrot_size,
        [0.5, 85.0, 0.5],
        target_size
    ));

    // `CatTemptGoal`: еда — только `#minecraft:cat_food`, цель — только
    // неприрученная кошка; `Cat.mobTick` выпрашивает каждые 100 тиков.
    assert!(Species::Cat.is_tempted("minecraft:cod"));
    assert!(Species::Cat.is_tempted("minecraft:salmon"));
    assert!(!Species::Cat.is_tempted("minecraft:wheat"));
    assert_eq!(
        cat_sound_name(CAT_SOUND_CLASSIC, false, "beg_for_food"),
        "minecraft:entity.cat.beg_for_food"
    );
    assert_eq!(
        cat_sound_name(CAT_SOUND_ROYAL, false, "beg_for_food"),
        "minecraft:entity.cat_royal.beg_for_food"
    );
    assert_eq!(
        cat_sound_name(CAT_SOUND_ROYAL, true, "beg_for_food"),
        "minecraft:entity.baby_cat.beg_for_food"
    );
    assert!(cat_begs_for_food(Species::Cat, false, 100, true));
    assert!(cat_begs_for_food(Species::Cat, false, 200, true));
    assert!(!cat_begs_for_food(Species::Cat, false, 99, true));
    assert!(!cat_begs_for_food(Species::Cat, true, 100, true));
    assert!(!cat_begs_for_food(Species::Cat, false, 100, false));
    assert!(!cat_begs_for_food(Species::Ocelot, false, 100, true));
}

#[test]
fn cat_morning_gift_chance_matches_day_timeline() {
    assert_eq!(cat_waking_up_gift_chance(0), 0.7);
    assert_eq!(cat_waking_up_gift_chance(361), 0.7);
    assert_eq!(cat_waking_up_gift_chance(362), 0.0);
    assert_eq!(cat_waking_up_gift_chance(1000), 0.0);
    assert_eq!(cat_waking_up_gift_chance(23_666), 0.0);
    assert_eq!(cat_waking_up_gift_chance(23_667), 0.7);
    assert_eq!(cat_waking_up_gift_chance(23_999), 0.7);
    assert_eq!(cat_waking_up_gift_chance(24_000 + 361), 0.7);
    assert_eq!(cat_waking_up_gift_chance(24_000 + 362), 0.0);
}

#[test]
fn creaking_heart_interval_is_twenty_to_twenty_four_ticks() {
    assert_eq!(creaking_heart_interval(0), 20);
    assert_eq!(creaking_heart_interval(4), 24);
    assert_eq!(creaking_heart_interval(5), 20);
}

#[test]
fn mount_equipment_slots_follow_entity_tags() {
    // `#minecraft:can_equip_saddle`.
    assert!(mount_can_equip_saddle(Species::Horse));
    assert!(mount_can_equip_saddle(Species::ZombieHorse));
    assert!(mount_can_equip_saddle(Species::Camel));
    assert!(mount_can_equip_saddle(Species::Strider));
    assert!(!mount_can_equip_saddle(Species::Llama));
    assert!(!mount_can_equip_saddle(Species::Cow));
    // `#minecraft:can_wear_horse_armor` + ковёр ламы.
    assert!(mount_supports_body_armor(Species::Horse));
    assert!(mount_supports_body_armor(Species::ZombieHorse));
    assert!(mount_supports_body_armor(Species::Llama));
    assert!(!mount_supports_body_armor(Species::Camel));
    assert!(!mount_supports_body_armor(Species::SkeletonHorse));
    assert!(mount_armor_acceptable(
        Species::Horse,
        "minecraft:iron_horse_armor"
    ));
    assert!(!mount_armor_acceptable(
        Species::Horse,
        "minecraft:red_carpet"
    ));
    assert!(!mount_armor_acceptable(
        Species::Camel,
        "minecraft:iron_horse_armor"
    ));
    assert!(mount_armor_acceptable(
        Species::Llama,
        "minecraft:red_carpet"
    ));
    assert!(!mount_armor_acceptable(Species::Llama, "minecraft:saddle"));
}

#[test]
fn golden_dandelion_age_lock_rules() {
    assert!(Species::Cow.can_age_lock());
    assert!(Species::Tadpole.can_age_lock());
    assert!(Species::Sniffer.can_age_lock());
    assert!(!Species::SkeletonHorse.can_age_lock());
    assert!(!Species::ZombieHorse.can_age_lock());
    assert_eq!(Species::Cow.baby_start_age(), BABY_AGE);
    assert_eq!(Species::Tadpole.baby_start_age(), BABY_AGE);
    assert_eq!(Species::Sniffer.baby_start_age(), -48000);
}

#[test]
fn armadillo_state_reduces_damage_and_eats_spider_eye() {
    assert!(Species::Armadillo.is_food("minecraft:spider_eye"));
    assert!(!Species::Armadillo.is_food("minecraft:wheat"));
    let mut m = Mob::new(Species::Armadillo, [0.5, 64.0, 0.5], 1);
    m.health = 12.0;
    m.armadillo_state = ARMADILLO_SCARED;
    hurt(&mut m, 10.0, Source::default(), 0.0);
    // `(10 − 1) / 2 = 4.5`.
    assert!((m.health - 7.5).abs() < 1e-6, "{}", m.health);
}

#[test]
fn goat_horn_drop_removes_one_horn() {
    let mut m = Mob::new(Species::Goat, [0.5, 64.0, 0.5], 1);
    m.goat_left_horn = true;
    m.goat_right_horn = false;
    assert!(goat_remove_horn(&mut m));
    assert!(!m.goat_left_horn);
    assert!(!m.goat_right_horn);
    assert!(!goat_remove_horn(&mut m));
    assert_eq!(REGULAR_GOAT_HORNS[0], "minecraft:ponder_goat_horn");
    assert_eq!(SCREAMING_GOAT_HORNS[0], "minecraft:admire_goat_horn");
}

#[test]
fn goat_screaming_sound_and_inheritance() {
    let mut m = Mob::new(Species::Goat, [0.5, 64.0, 0.5], 1);
    m.goat_screaming = true;
    assert_eq!(
        m.sound("ambient"),
        "minecraft:entity.goat.screaming.ambient"
    );
    assert_eq!(m.sound("hurt"), "minecraft:entity.goat.screaming.hurt");
    m.goat_screaming = false;
    assert_eq!(m.sound("death"), "minecraft:entity.goat.death");
    // `getBreedOffspring`: крик от случайного родителя или 2 %.
    assert!(goat_inherit_screaming(true, false, || true, || 0.5));
    assert!(!goat_inherit_screaming(false, false, || true, || 0.5));
    assert!(goat_inherit_screaming(false, false, || true, || 0.01));
}

/// `Llama.getBreedOffspring`: `nextInt(max(сил)) + 1`, +1 с шансом 3 %,
/// вариант от случайного родителя (не выше 3).
#[test]
fn llama_breed_offspring_inherits_strength_and_variant() {
    let mut child = Mob::new(Species::Llama, [0.5, 64.0, 0.5], 1);
    llama_inherit_with(&mut child, (2, 1), (4, 2), |_| 0, || 0.5, || true);
    assert_eq!((child.llama_strength, child.llama_variant), (1, 1));

    llama_inherit_with(&mut child, (2, 1), (4, 2), |_| 3, || 0.01, || false);
    assert_eq!((child.llama_strength, child.llama_variant), (5, 2));

    // `setStrength` зажимает силу в 1..=5.
    llama_inherit_with(&mut child, (5, 0), (5, 4), |_| 4, || 0.0, || false);
    assert_eq!(child.llama_strength, 5);
    assert_eq!(child.llama_variant, 3);
}

#[test]
fn panda_gene_attributes_and_sounds() {
    let mut m = Mob::new(Species::Panda, [0.5, 64.0, 0.5], 1);
    assert_eq!(m.max_health(), 20.0);
    assert!((m.speed() - 0.15).abs() < 1e-9);
    // Слабый ген рецессивен: один он ничего не меняет.
    m.panda_main_gene = PANDA_WEAK;
    assert_eq!(m.max_health(), 20.0);
    m.panda_hidden_gene = PANDA_WEAK;
    assert_eq!(m.max_health(), 10.0);
    m.panda_main_gene = PANDA_LAZY;
    assert!((m.speed() - 0.07).abs() < 1e-9);
    m.panda_main_gene = PANDA_AGGRESSIVE;
    assert_eq!(
        m.sound("ambient"),
        "minecraft:entity.panda.aggressive_ambient"
    );
    m.panda_main_gene = PANDA_WORRIED;
    assert_eq!(m.sound("ambient"), "minecraft:entity.panda.worried_ambient");
    m.panda_main_gene = PANDA_NORMAL;
    assert_eq!(m.sound("ambient"), "minecraft:entity.panda.ambient");
}

#[test]
fn panda_genes_come_from_parents() {
    let mut child = Mob::new(Species::Panda, [0.5, 64.0, 0.5], 1);
    let mut bools = [true, false, true].into_iter();
    let mut ints = [31u32, 15].into_iter();
    panda_inherit_genes_with(
        &mut child,
        (PANDA_BROWN, PANDA_LAZY),
        (PANDA_AGGRESSIVE, PANDA_WEAK),
        || bools.next().unwrap(),
        |n| ints.next().unwrap() % n,
    );
    // Главный — от матери (lazy), скрытый — от отца (aggressive),
    // обе замены 1/32 не сработали.
    assert_eq!(child.panda_main_gene, PANDA_LAZY);
    assert_eq!(child.panda_hidden_gene, PANDA_AGGRESSIVE);
}

#[test]
fn panda_sneeze_counter_emits_pre_and_after() {
    let mut m = Mob::new(Species::Panda, [0.5, 64.0, 0.5], 1);
    m.set_panda_flag(PANDA_SNEEZING, true);
    panda_sneeze_tick(&mut m);
    assert!(
        m.out
            .iter()
            .any(|o| matches!(o, goals::Out::PandaPreSneeze)),
        "нет pre_sneeze: {:?}",
        m.out
    );
    m.panda_sneeze = 20;
    m.out.clear();
    panda_sneeze_tick(&mut m);
    assert!(!m.panda_flag(PANDA_SNEEZING));
    assert!(
        m.out.iter().any(|o| matches!(o, goals::Out::PandaSneeze)),
        "нет afterSneeze: {:?}",
        m.out
    );
}

#[test]
fn armadillo_fears_undead_and_peeks() {
    let mut rnd = || 0.5;
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let kin = [Kin {
        hunted_recently: false,
        school_leader: None,
        school_size: 1,
        armadillo_scared: false,
        id: 2,
        species: Species::Zombie,
        pos: [3.5, 64.0, 0.5],
        age: 0,
        in_love: false,
        panicking: false,
        tamed: false,
        leashed: false,
        caravan_head: None,
        caravan_tail: false,
    }];
    let senses = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &kin,
        sight: &sight,
        difficulty: 1,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    let mut m = Mob::new(Species::Armadillo, [0.5, 64.0, 0.5], 1);
    m.on_ground = true;
    // `Armadillo.isScaredBy`: зомби в рамке 7/2/7 пугает без спринта.
    assert!(armadillo_ai_step(&mut m, &senses));
    assert_eq!(m.armadillo_state, ARMADILLO_ROLLING);
    assert!(m.armadillo_next_peek > 0);

    // `ArmadilloBallUp.tick`: в SCARED на земле с угрозой — событие 64.
    m.armadillo_state = ARMADILLO_SCARED;
    m.armadillo_state_time = 0;
    m.armadillo_next_peek = 0;
    m.armadillo_danger_was_around = true;
    m.out.clear();
    assert!(armadillo_ai_step(&mut m, &senses));
    assert!(
        m.out.iter().any(|o| matches!(o, goals::Out::ArmadilloPeek)),
        "нет события выглядывания: {:?}",
        m.out
    );
    assert!(m.armadillo_next_peek >= 50);
}

#[test]
fn raider_species_match_tag() {
    for species in [
        Species::Pillager,
        Species::Vindicator,
        Species::Evoker,
        Species::Illusioner,
        Species::Witch,
        Species::Ravager,
    ] {
        assert!(species.is_raider(), "{:?}", species);
    }
    assert!(!Species::Cow.is_raider());
    assert!(!Species::Zombie.is_raider());
}

#[test]
fn warden_species_matches_vanilla() {
    assert_eq!(Species::Warden.name(), "minecraft:warden");
    assert_eq!(Species::Warden.category(), Category::Monster);
    assert_eq!(Species::Warden.max_health(), 500.0);
    assert_eq!(Species::Warden.size(), (0.9, 2.9));
    assert_eq!(Species::Warden.attack_damage(), 30.0);
    assert_eq!(Species::Warden.follow_range(), 24.0);
    assert_eq!(Species::Warden.volume(), 4.0);
}

#[test]
fn warden_anger_matches_vanilla() {
    assert_eq!(Mob::warden_anger_level(0), 0);
    assert_eq!(Mob::warden_anger_level(39), 0);
    assert_eq!(Mob::warden_anger_level(40), 1);
    assert_eq!(Mob::warden_anger_level(79), 1);
    assert_eq!(Mob::warden_anger_level(80), 2);
    assert_eq!(Mob::warden_anger_level(150), 2);

    let mut m = Mob::new(Species::Warden, [0.5, 64.0, 0.5], 1);
    assert_eq!(m.sound("ambient"), "minecraft:entity.warden.ambient");
    assert_eq!(m.warden_increase_anger(0xaaaa, 35), 35);
    assert_eq!(m.sound("ambient"), "minecraft:entity.warden.ambient");
    assert_eq!(m.warden_increase_anger(0xbbbb, 100), 100);
    assert_eq!(m.sound("ambient"), "minecraft:entity.warden.angry");
    assert_eq!(m.warden_increase_anger(0xbbbb, 100), 150);
    m.target = Some(0xaaaa);
    assert_eq!(m.warden_active_anger(), 35);
    assert_eq!(m.warden_anger_level_now(), 0);
    m.target = None;
    assert_eq!(m.warden_active_anger(), 150);

    // Сортировка: ANGRY раньше остальных, игрок при равной злости раньше моба.
    let mut s = Mob::new(Species::Warden, [0.5, 64.0, 0.5], 1);
    s.warden_increase_anger(0x1, 90);
    s.warden_increase_anger(0x2, 120);
    s.warden_increase_anger(0x3, 100);
    s.warden_sort_anger(|u| u == 0x3);
    assert_eq!(s.warden_anger[0], (0x3, 100));
    assert_eq!(s.warden_top_target(|_| true).map(|(u, _)| u), Some(0x3));
    assert_eq!(s.warden_top_target(|u| u != 0x3).map(|(u, _)| u), Some(0x2));

    // Затухание: -1 каждые 20 тиков, 1 и 0 удаляются.
    s.warden_clear_anger(0x2);
    s.warden_clear_anger(0x3);
    assert_eq!(s.warden_anger_for(0x1), 90);
    for _ in 0..89 {
        s.warden_decay_anger();
    }
    assert_eq!(s.warden_anger_for(0x1), 1);
    s.warden_decay_anger();
    assert!(s.warden_anger.is_empty());
    assert_eq!(s.warden_highest_anger, 0);
}

#[test]
fn warden_hurt_angers_and_targets_attacker() {
    let mut w = Mob::new(Species::Warden, [0.5, 64.0, 0.5], 1);
    let attacker = 0x1234_5678u128;
    let r = hurt(
        &mut w,
        1.0,
        Source::at([1.5, 64.0, 0.5], Some(attacker)),
        0.0,
    );
    assert_eq!(r, Some(false));
    assert_eq!(w.warden_anger_for(attacker), 100);
    assert_eq!(w.target, Some(attacker));
    assert_eq!(w.sonic_cooldown, 200);
    assert!(!Mob::warden_can_listen("minecraft:flap"));
    assert!(Mob::warden_can_listen("minecraft:step"));
    assert!(Mob::warden_can_listen("minecraft:block_place"));
}

#[test]
fn illusioner_species_matches_vanilla() {
    assert_eq!(
        Species::from_name("minecraft:illusioner"),
        Some(Species::Illusioner)
    );
    assert_eq!(Species::Illusioner.name(), "minecraft:illusioner");
    assert_eq!(Species::Illusioner.category(), Category::Monster);
    assert_eq!(Species::Illusioner.max_health(), 32.0);
    assert_eq!(Species::Illusioner.speed(), 0.5);
    assert_eq!(Species::Illusioner.follow_range(), 18.0);
    assert_eq!(Species::Illusioner.size(), (0.6, 1.95));
    assert_eq!(Species::Illusioner.eye_height(), 1.6575);
    assert_eq!(Species::Illusioner.loot(), "minecraft:entities/illusioner");
    assert!(Species::Illusioner.is_raider());
    assert!(ravager_is_illager(Species::Illusioner));
    let mut m = Mob::new(Species::Illusioner, [0.5, 64.0, 0.5], 1);
    assert_eq!(m.sound("celebrate"), "minecraft:entity.illusioner.ambient");
    m.raider_celebrating = true;
    assert!(m.raider_celebrating);
}

#[test]
fn copper_golem_weathering_advances_stages() {
    let mut m = Mob::new(Species::CopperGolem, [0.0; 3], 1);
    // Первый тик назначает таймер в диапазоне ванили.
    copper_golem_weathering(&mut m);
    assert!(
        (504_000..=552_000).contains(&m.next_weather_age),
        "таймер вне диапазона: {}",
        m.next_weather_age
    );
    // Досрочная смена стадии (в NBT пришло `next_weather_age`).
    m.next_weather_age = 1;
    m.ticks = 2;
    copper_golem_weathering(&mut m);
    assert_eq!(m.weather_state, WeatherState::Exposed);
    m.next_weather_age = 1;
    copper_golem_weathering(&mut m);
    assert_eq!(m.weather_state, WeatherState::Weathered);
    m.next_weather_age = 1;
    copper_golem_weathering(&mut m);
    assert_eq!(m.weather_state, WeatherState::Oxidized);
    // Воск (`-2`) останавливает окисление.
    m.next_weather_age = -2;
    for _ in 0..5 {
        copper_golem_weathering(&mut m);
    }
    assert_eq!(m.weather_state, WeatherState::Oxidized);
    // Снятие воска (`-1`) снова включает таймер.
    m.next_weather_age = -1;
    copper_golem_weathering(&mut m);
    assert!(m.next_weather_age >= 504_000);
}

#[test]
fn wither_ignores_projectiles_in_second_phase() {
    // `WitherBoss.hurtServer`: `isPowered` (здоровье <= max/2)
    // отбрасывает урон стрел и ветряных зарядов.
    let mut full = Mob::new(Species::Wither, [0.0; 3], 1);
    assert_eq!(
        hurt(&mut full, 10.0, Source::projectile([0.0; 3], None), 0.0),
        Some(false)
    );
    assert_eq!(full.wither_break, 20, "через секунду сломает блоки вокруг");
    let mut weak = Mob::new(Species::Wither, [0.0; 3], 1);
    weak.health = weak.max_health() / 2.0;
    assert_eq!(
        hurt(&mut weak, 10.0, Source::projectile([0.0; 3], None), 0.0),
        None
    );
    assert_eq!(
        hurt(&mut weak, 10.0, Source::at([0.0; 3], None), 0.0),
        Some(false)
    );
}

/// Снежок и яйцо бьют на 0, но толкают; `calculateHorizontalHurtKnockbackDirection`
/// отбрасывает по полёту.
#[test]
fn harmless_throw_still_pushes() {
    let mut m = Mob::new(Species::Cow, [0.0; 3], 1);
    m.on_ground = true;
    let health = m.health;
    let from = Source::projectile([-1.0, 0.0, 0.0], None);
    assert_eq!(hurt(&mut m, 0.0, from, 0.4), Some(false));
    assert_eq!(m.health, health);
    assert!((m.vel[0] - 0.4).abs() < 1e-9 && (m.vel[1] - 0.4).abs() < 1e-9);
}

/// `AbsorptionMobEffect.applyEffectTick`: сердца кончились — эффекта нет.
#[test]
fn absorption_effect_ends_with_its_hearts() {
    use chunkwake_mechanics::survival::{Effect, EffectKinds};
    let kinds = EffectKinds {
        absorption: Some(22),
        ..Default::default()
    };
    let mut m = Mob::new(Species::Cow, [0.0; 3], 1);
    m.effects.push(Effect::plain(22, 0, 100));
    m.absorption = 4.0;
    m.tick_effects(kinds);
    assert_eq!(m.effects.len(), 1);
    m.absorption = 0.0;
    m.tick_effects(kinds);
    assert!(m.effects.is_empty());
}

/// `Enderman.hurtServer`: снаряд не ранит и запускает телепорт, удар
/// живого существа ранит без телепорта.
#[test]
fn enderman_projectiles_teleport_and_melee_hurts() {
    use EndermanHit::{Deflect, Plain, Teleport};
    assert_eq!(enderman_hit(true, false, 0), Deflect);
    assert_eq!(enderman_hit(true, true, 0), Deflect);
    assert_eq!(enderman_hit(false, true, 0), Plain);
    assert_eq!(enderman_hit(false, false, 0), Plain);
    assert_eq!(enderman_hit(false, false, 1), Teleport);
    assert_eq!(enderman_hit(false, false, 9), Teleport);

    let mut m = Mob::new(Species::Enderman, [0.0; 3], 1);
    let health = m.health;
    assert_eq!(
        hurt(&mut m, 5.0, Source::projectile([0.0; 3], Some(7)), 0.0),
        None
    );
    assert_eq!(m.health, health);
    assert!(m.enderman_teleport);
    assert_eq!(m.enderman_teleport_attempts, 64);

    m.enderman_teleport = false;
    m.enderman_teleport_attempts = 0;
    assert_eq!(
        hurt(&mut m, 5.0, Source::at([0.0; 3], Some(7)), 0.0),
        Some(false)
    );
    assert_eq!(m.health, health - 5.0);
    assert!(!m.enderman_teleport);
    assert_eq!(m.enderman_teleport_attempts, 0);
}

#[test]
fn summoned_wither_charges_up_and_bursts() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut rnd = || 0.5;
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let mut s = dragon_senses(&[], &mut rnd, &sight);
    let mut m = Mob::new(Species::Wither, [0.5, 64.0, 0.5], 1);
    m.health = m.max_health() / 3.0;
    m.wither_invul = WITHER_SPAWN_TICKS;
    for n in 1..=WITHER_SPAWN_TICKS {
        assert!(!m.wither_burst, "рано: {n}");
        tick(&mut m, &w, &mut s);
    }
    assert!(m.wither_burst);
    assert_eq!(m.health, m.max_health());
}

fn dragon_senses<'a>(
    players: &'a [Prey],
    rnd: &'a mut dyn FnMut() -> f64,
    sight: &'a dyn Fn([f64; 3], [f64; 3]) -> bool,
) -> Senses<'a> {
    Senses {
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players,
        rand: rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight,
        difficulty: 2,
        entity_id: 3,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    }
}

#[test]
fn weather_state_ids_match_vanilla() {
    assert_eq!(WeatherState::Unaffected.id(), 0);
    assert_eq!(WeatherState::Exposed.id(), 1);
    assert_eq!(WeatherState::Weathered.id(), 2);
    assert_eq!(WeatherState::Oxidized.id(), 3);
    assert_eq!(
        WeatherState::Unaffected.previous(),
        WeatherState::Unaffected
    );
    assert_eq!(WeatherState::Exposed.previous(), WeatherState::Unaffected);
    assert_eq!(WeatherState::Weathered.previous(), WeatherState::Exposed);
    assert_eq!(WeatherState::Oxidized.previous(), WeatherState::Weathered);
}

#[test]
fn leash_rules_match_vanilla() {
    assert!(Species::Cow.can_be_leashed());
    assert!(Species::Wolf.can_be_leashed());
    assert!(Species::Camel.can_be_leashed());
    assert!(!Species::Zombie.can_be_leashed());
    assert!(!Species::Panda.can_be_leashed());
    assert!(Species::Hoglin.can_be_leashed());
    assert!(Species::Zoglin.can_be_leashed());
    assert!(!Species::Bat.can_be_leashed());
    assert!(!Species::Cod.can_be_leashed());
    assert!(!Species::Turtle.can_be_leashed());
}

#[test]
fn ambient_intervals_match_vanilla() {
    assert_eq!(Species::Cow.ambient_interval(), 80);
    assert_eq!(Species::Horse.ambient_interval(), 400);
    assert_eq!(Species::Donkey.ambient_interval(), 400);
    assert_eq!(Species::Mule.ambient_interval(), 400);
    assert_eq!(Species::Llama.ambient_interval(), 400);
    assert_eq!(Species::TraderLlama.ambient_interval(), 400);
    assert_eq!(Species::Cat.ambient_interval(), 120);
    assert_eq!(Species::Ocelot.ambient_interval(), 900);
    assert_eq!(Species::Turtle.ambient_interval(), 200);
    let mut m = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
    assert_eq!(m.ambient, 0);
    m.ambient = -Species::Cow.ambient_interval();
    assert_eq!(m.ambient, -80);
}

#[test]
fn turtle_sounds_follow_age_and_land() {
    let mut m = Mob::new(Species::Turtle, [0.5, 64.0, 0.5], 1);
    assert_eq!(m.sound("hurt"), "minecraft:entity.turtle.hurt");
    assert_eq!(m.sound("death"), "minecraft:entity.turtle.death");
    assert_eq!(m.sound("step"), "minecraft:entity.turtle.shamble");
    assert_eq!(m.sound("swim"), "minecraft:entity.turtle.swim");
    assert_eq!(m.sound("ambient"), "minecraft:entity.turtle.ambient_land");
    m.age = BABY_AGE;
    assert_eq!(m.sound("hurt"), "minecraft:entity.turtle.hurt_baby");
    assert_eq!(m.sound("death"), "minecraft:entity.turtle.death_baby");
    assert_eq!(m.sound("step"), "minecraft:entity.turtle.shamble_baby");
}

#[test]
fn eat_sounds_follow_species() {
    let frog = Mob::new(Species::Frog, [0.5, 64.0, 0.5], 1);
    let (sound, volume, pitch) = frog.eat_sound();
    assert_eq!(sound, "minecraft:entity.frog.eat");
    assert_eq!((volume, pitch), (2.0, 1.0));
    let fox = Mob::new(Species::Fox, [0.5, 64.0, 0.5], 1);
    assert_eq!(fox.eat_sound().0, "minecraft:entity.fox.eat");
    let sniffer = Mob::new(Species::Sniffer, [0.5, 64.0, 0.5], 1);
    assert_eq!(sniffer.eat_sound().0, "minecraft:entity.sniffer.eat");
    let armadillo = Mob::new(Species::Armadillo, [0.5, 64.0, 0.5], 1);
    assert_eq!(armadillo.eat_sound().0, "minecraft:entity.armadillo.eat");
    let mut goat = Mob::new(Species::Goat, [0.5, 64.0, 0.5], 1);
    assert_eq!(goat.eat_sound().0, "minecraft:entity.goat.eat");
    goat.goat_screaming = true;
    assert_eq!(goat.eat_sound().0, "minecraft:entity.goat.screaming.eat");
    let cow = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
    assert_eq!(cow.eat_sound().0, "");
}

#[test]
fn turtle_grows_up_and_drops_scute_once() {
    assert!(Species::age_crossed_adult(Species::Turtle, -1, 0));
    assert!(!Species::age_crossed_adult(Species::Turtle, -2, -1));
    assert!(!Species::age_crossed_adult(Species::Turtle, 0, -1));
    assert!(!Species::age_crossed_adult(Species::Cow, -1, 0));
}

#[test]
fn turtle_with_egg_cannot_fall_in_love() {
    let mut t = Mob::new(Species::Turtle, [0.5, 64.0, 0.5], 1);
    assert!(t.can_fall_in_love());
    t.turtle_has_egg = true;
    assert!(!t.can_fall_in_love());
    t.turtle_has_egg = false;
    t.love = 10;
    assert!(!t.can_fall_in_love());
    let cow = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
    assert!(cow.can_fall_in_love());
}

#[test]
fn oxidized_golem_turns_into_statue_but_waxed_does_not() {
    let mut m = Mob::new(Species::CopperGolem, [0.0; 3], 1);
    m.weather_state = WeatherState::Oxidized;
    m.next_weather_age = 0;
    for _ in 0..20_000 {
        copper_golem_weathering(&mut m);
        if m.statue {
            break;
        }
    }
    assert!(m.statue, "окисленный голем не стал статуей");

    let mut waxed = Mob::new(Species::CopperGolem, [0.0; 3], 2);
    waxed.weather_state = WeatherState::Oxidized;
    waxed.next_weather_age = -2;
    for _ in 0..20_000 {
        copper_golem_weathering(&mut waxed);
    }
    assert!(!waxed.statue, "вощёный голем стал статуей");
}

#[test]
fn copper_golem_sounds_follow_oxidation() {
    let mut m = Mob::new(Species::CopperGolem, [0.0; 3], 1);
    assert_eq!(m.sound("hurt"), "minecraft:entity.copper_golem.hurt");
    m.weather_state = WeatherState::Exposed;
    assert_eq!(m.sound("death"), "minecraft:entity.copper_golem.death");
    m.weather_state = WeatherState::Weathered;
    assert_eq!(
        m.sound("hurt"),
        "minecraft:entity.copper_golem_weathered.hurt"
    );
    m.weather_state = WeatherState::Oxidized;
    assert_eq!(
        m.sound("death"),
        "minecraft:entity.copper_golem_oxidized.death"
    );
}

use super::*;

#[test]
fn equipment_population_matches_vanilla() {
    // rng = 0: броня есть (0 < 0.15), все три апгрейда типа дают 3
    // (кольчуга), после шлема `partial` стоп; оружие зомби — меч.
    let mut zero = || 0.0f32;
    let gear = random_equipment(Species::Zombie, 2, 1.0, &mut zero);
    assert!(gear.contains(&(5, "minecraft:chainmail_helmet")));
    assert!(!gear.iter().any(|(slot, _)| *slot == 4));
    assert!(gear.contains(&(0, "minecraft:iron_sword")));

    // rng = 0.99: ни брони, ни оружия; скелет всё равно с луком.
    let mut high = || 0.99f32;
    assert!(random_equipment(Species::Zombie, 2, 1.0, &mut high).is_empty());
    assert_eq!(
        random_equipment(Species::Skeleton, 0, 0.0, &mut high),
        vec![(0, "minecraft:bow")]
    );

    // Тип 1 (медь) и полный комплект: броня не прерывается.
    let seq = [0.1f32, 0.5, 0.9, 0.9, 0.9, 0.9, 0.9, 0.9, 0.9];
    let mut i = 0;
    let mut rng = || {
        let v = seq[i % seq.len()];
        i += 1;
        v
    };
    let gear = random_equipment(Species::Zombie, 2, 1.0, &mut rng);
    for (slot, piece) in [(5usize, 0usize), (4, 1), (3, 2), (2, 3)] {
        assert!(gear.contains(&(slot, ARMOR_NAMES[piece][1])));
    }
    assert!(!gear.iter().any(|(slot, _)| *slot == 0));

    // Броню катают только зомби и скелеты: корова, утопленник, визер-скелет
    // и зомби-пиглин её не получают даже при rng = 0.
    let mut zero = || 0.0f32;
    assert!(random_equipment(Species::Cow, 3, 1.0, &mut zero).is_empty());
    assert_eq!(
        random_equipment(Species::WitherSkeleton, 3, 1.0, &mut zero),
        vec![(0, "minecraft:stone_sword")]
    );
    assert_eq!(
        random_equipment(Species::ZombifiedPiglin, 3, 1.0, &mut zero),
        vec![(0, "minecraft:golden_spear")]
    );
    assert_eq!(
        random_equipment(Species::ZombifiedPiglin, 3, 1.0, &mut high),
        vec![(0, "minecraft:golden_sword")]
    );
    // Утопленник: > 0.9 — оружие, 0.99 × 16 = 15 ≥ 10 — удочка.
    assert!(random_equipment(Species::Drowned, 3, 1.0, &mut zero).is_empty());
    assert_eq!(
        random_equipment(Species::Drowned, 3, 1.0, &mut high),
        vec![(0, "minecraft:fishing_rod")]
    );
    // Обмороженный: ледяной шар при броске больше 0.75.
    assert_eq!(
        random_equipment(Species::Frostbite, 3, 1.0, &mut high),
        vec![(0, "minecraft:ice_ball")]
    );
    assert!(
        random_equipment(Species::Stray, 3, 1.0, &mut zero)
            .contains(&(5, "minecraft:chainmail_helmet"))
    );
}

/// Форма блока для тестового мира.
type ShapeFn<'a> = Box<dyn Fn([i32; 3]) -> &'static [[f64; 6]] + 'a>;
/// Вода в блоке для тестового мира.
type WaterFn = Box<dyn Fn([i32; 3]) -> bool>;

fn floor(p: [i32; 3]) -> bool {
    p[1] < 64
}

/// Мир-пол без воды: пара владеемых замыканий под `World`.
fn flat_world(f: &dyn Fn([i32; 3]) -> bool) -> (ShapeFn<'_>, WaterFn) {
    let shape = move |p: [i32; 3]| if f(p) { FULL } else { &[] };
    (Box::new(shape), Box::new(|_: [i32; 3]| false))
}

fn settle(m: &mut Mob, w: &World) {
    for _ in 0..60 {
        travel(m, 0.0, w);
    }
}

/// Без целей, путь к `to` (`navigation.moveTo`): проверка ходьбы отдельно от ИИ.
fn walk_to(m: &mut Mob, w: &World, to: [f64; 3], speed: f64) {
    m.goals = Selector::default();
    m.targets = Selector::default();
    let walk = walker(m, w, 2, false);
    let found = m.nav.path_to(w, &walk, to, 1, m.follow_range());
    assert!(m.nav.move_to(w, &walk, found, speed), "нет пути к {to:?}");
}

/// Детерминированный ГСЧ (LCG) для целей со случайными точками.
fn lcg(seed: u64) -> impl FnMut() -> f64 {
    let mut s = seed;
    move || {
        s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (s >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Скорость ходьбы закреплена на ванильном значении.
///
/// Сверено с байткодом 26.3. `travelInAir` передаёт в `moveRelative`
/// `getFrictionInfluencedSpeed(f)`, а `input.zza` у моба равен его скорости
/// (`Mob.setSpeed` вызывает `setZza(f)`). На обычном блоке
/// `f = computeModifiedFriction(0.6, friction_modifier=1.0) = 0.6`, поэтому
/// `getFrictionInfluencedSpeed = getSpeed() * 0.216 / f³ = getSpeed()`.
/// Итоговое ускорение за тик — `speed²`, установившаяся скорость —
/// `speed² / (1 - 0.6 * 0.91)`: для коровы (0.2) это 0.0881 блока за тик.
#[test]
fn slime_player_touch_hits_every_overlapping_player() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Slime, [8.5, 64.0, 8.5], 1);
    m.set_size(4, true);
    m.on_ground = true;
    let prey = [
        Prey {
            kind: crate::PreyKind::Player,
            uuid: 7,
            pos: [8.5, 64.0, 8.5],
            swimming: false,
            gold: false,
            sprinting: false,
            sneaking: false,
            species: None,
            baby: false,
            body: crate::Body::PLAYER,
        },
        Prey {
            kind: crate::PreyKind::Player,
            uuid: 8,
            pos: [9.5, 64.0, 8.5],
            swimming: false,
            gold: false,
            sprinting: false,
            sneaking: false,
            species: None,
            baby: false,
            body: crate::Body::PLAYER,
        },
    ];
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let mut rnd = || 0.5;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &prey,
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &prey,
        tempters: &[],
        kin: &[],
        sight: &sight,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    tick(&mut m, &w, &mut s);
    assert_eq!(m.touch_strikes, vec![7, 8]);
}

#[test]
fn lava_counts_as_liquid_for_cube_mobs() {
    let shape = |_: [i32; 3]| FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell {
        kind: path::PathType::Lava,
        flags: 0,
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let m = Mob::new(Species::Slime, [0.5, 64.0, 0.5], 1);
    assert!(in_liquid(&m, &w));
}

#[test]
fn walk_speed_matches_vanilla() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
    m.on_ground = true;
    // Путь не длиннее `follow_range` (16): цель в его пределах.
    walk_to(&mut m, &w, [15.5, 64.0, 0.5], 1.0);
    let mut rnd = || 0.5;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    // Первые тики — разгон от нуля (за 30 тиков скорость сходится до 1e-8).
    for _ in 0..30 {
        tick(&mut m, &w, &mut s);
    }
    let start = m.pos;
    let ticks = 100u32;
    for _ in 0..ticks {
        tick(&mut m, &w, &mut s);
    }
    let per_tick = (m.pos[0] - start[0]) / ticks as f64;
    let speed = Species::Cow.speed();
    let expected = friction_speed(speed, 0.6) * speed / (1.0 - GROUND_FRICTION);
    assert!(
        (per_tick - expected).abs() < 1e-4,
        "cow walks {per_tick:.5} blocks/tick, vanilla gives {expected:.5}"
    );
    // И это заметно медленнее прежней ошибочной формулы (speed/(1-slip)).
    assert!(per_tick < 0.09, "cow still too fast: {per_tick:.5}");
}

#[test]
fn falls_and_lands() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Cow, [0.5, 70.0, 0.5], 1);
    settle(&mut m, &w);
    assert!((m.pos[1] - 64.0).abs() < 1e-6, "{:?}", m.pos);
    assert!(m.on_ground);
}

#[test]
fn chicken_egg_timer_pauses_and_uses_current_variant() {
    let mut hen = Mob::new(Species::Chicken, [0.5, 64.0, 0.5], 1);
    assert!((6000..12000).contains(&hen.egg_time));
    hen.egg_time = 2;
    hen.age = BABY_AGE;
    assert_eq!(hen.tick_chicken_egg(), None);
    assert_eq!(hen.egg_time, 2);
    hen.age = 0;
    assert_eq!(hen.tick_chicken_egg(), None);
    hen.chicken_jockey = true;
    for _ in 0..20 {
        assert_eq!(hen.tick_chicken_egg(), None);
    }
    assert_eq!(hen.egg_time, 1);
    hen.chicken_variant = CHICKEN_VARIANT_COLD;
    hen.chicken_jockey = false;
    assert_eq!(hen.tick_chicken_egg(), Some("minecraft:blue_egg"));
    assert!((6000..12000).contains(&hen.egg_time));
    assert_eq!(hen.tick_chicken_egg(), None);
    hen.egg_time = 0;
    hen.chicken_variant = CHICKEN_VARIANT_WARM;
    assert_eq!(hen.tick_chicken_egg(), Some("minecraft:brown_egg"));
    hen.egg_time = 1;
    hen.chicken_variant = CHICKEN_VARIANT_TEMPERATE;
    assert_eq!(hen.tick_chicken_egg(), Some("minecraft:egg"));
}

#[test]
fn chicken_glides() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut c = Mob::new(Species::Chicken, [0.5, 80.0, 0.5], 1);
    let mut p = Mob::new(Species::Pig, [0.5, 80.0, 0.5], 2);
    for _ in 0..10 {
        travel(&mut c, 0.0, &w);
        travel(&mut p, 0.0, &w);
    }
    assert!(c.pos[1] > p.pos[1] + 1.0, "{} {}", c.pos[1], p.pos[1]);
}

/// Пол y < 64 и неполный блок `top` в столбце x = 3 на y = 64.
fn ledge(top: &'static [[f64; 6]]) -> impl Fn([i32; 3]) -> &'static [[f64; 6]] {
    move |p| {
        if p[1] < 64 {
            FULL
        } else if p[1] == 64 && p[0] == 3 {
            top
        } else {
            &[]
        }
    }
}

const SLAB: &[[f64; 6]] = &[[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]];
const PATH: &[[f64; 6]] = &[[0.0, 0.0, 0.0, 1.0, 0.9375, 1.0]];

#[test]
fn rests_on_partial_blocks() {
    for (top, y) in [(SLAB, 64.5), (PATH, 64.9375)] {
        let w = World {
            shape: &ledge(top),
            water: &|_| false,
            cell: None,
            info: None,
            surface: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Cow, [3.5, 70.0, 0.5], 1);
        settle(&mut m, &w);
        assert!((m.pos[1] - y).abs() < 1e-9, "{:?} on {top:?}", m.pos);
        assert!(m.on_ground);
    }
}

#[test]
fn steps_onto_slab_without_jump() {
    let w = World {
        shape: &ledge(SLAB),
        water: &|_| false,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Pig, [0.5, 64.0, 0.5], 1);
    m.on_ground = true;
    m.set_speed(0.25);
    let mut highest: f64 = 64.0;
    for _ in 0..60 {
        m.yaw = -90.0;
        travel(&mut m, 0.25, &w);
        highest = highest.max(m.pos[1]);
        if m.pos[0] > 3.6 {
            break;
        }
    }
    assert!(m.pos[0] > 3.0, "stuck at {:?}", m.pos);
    assert!(
        (highest - 64.5).abs() < 1e-9,
        "climbed to {highest}, not a slab step"
    );
}

#[test]
fn walks_through_flowers() {
    let w = World {
        shape: &ledge(&[]),
        water: &|_| false,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Cow, [3.5, 70.0, 0.5], 1);
    settle(&mut m, &w);
    assert!((m.pos[1] - 64.0).abs() < 1e-9, "{:?}", m.pos);
}

#[test]
fn wall_stops_and_jumps() {
    // Стена из одного блока на x = 3: моб упирается, прыгает и забирается.
    let wall = |p: [i32; 3]| p[1] < 64 || (p[0] == 3 && p[1] == 64);
    let (shape, water) = flat_world(&wall);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Pig, [0.5, 64.0, 0.5], 1);
    m.on_ground = true;
    walk_to(&mut m, &w, [10.5, 64.0, 0.5], 1.0);
    let mut rnd = || 0.9;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    let mut max_x: f64 = 0.0;
    for _ in 0..200 {
        tick(&mut m, &w, &mut s);
        max_x = max_x.max(m.pos[0]);
        // Внутри стены не бывает.
        assert!(
            !(m.pos[0] + 0.45 > 3.0 + EPS && m.pos[0] - 0.45 < 4.0 && m.pos[1] < 65.0 - EPS),
            "{:?}",
            m.pos
        );
    }
    assert!(max_x > 4.0, "{max_x}");
}

#[test]
fn panics_away_from_attacker() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
    m.on_ground = true;
    let hit = Source::at([-2.0, 64.0, 0.5], None);
    assert_eq!(hurt(&mut m, 1.0, hit, KNOCKBACK), Some(false));
    // Повторный такой же удар в неуязвимости не проходит.
    assert_eq!(hurt(&mut m, 1.0, hit, KNOCKBACK), None);
    // `PanicGoal` бежит в случайную точку `DefaultRandomPos.getPos(5, 4)`, не
    // обязательно прочь от обидчика: важно, что бежит и с `panic_speed`.
    let mut rnd = lcg(7);
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    let start = m.pos;
    let mut ran = false;
    for _ in 0..40 {
        tick(&mut m, &w, &mut s);
        ran |= m.panicking() && m.nav.speed == Species::Cow.panic_speed();
    }
    assert!(ran, "не запаниковала");
    assert!(dist2(m.pos, start) > 4.0, "{:?}", m.pos);
    assert_eq!(m.health, 9.0);
}

#[test]
fn dies_and_despawns() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Chicken, [0.5, 64.0, 0.5], 1);
    assert_eq!(hurt(&mut m, 10.0, Source::default(), 0.0), Some(true));
    let mut rnd = || 0.5;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    let gone = (0..30).position(|_| tick(&mut m, &w, &mut s));
    assert_eq!(gone, Some(19));
}

#[test]
fn follows_food() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Sheep, [0.5, 64.0, 0.5], 1);
    m.on_ground = true;
    let food = [Temper {
        pos: [0.5, 64.0, 8.5],
        yaw: 0.0,
        pitch: 0.0,
        kind: 0,
    }];
    let mut rnd = || 0.99;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &food,
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    for _ in 0..100 {
        tick(&mut m, &w, &mut s);
    }
    assert!(m.pos[2] > 5.0 && m.pos[2] < 7.0, "{:?}", m.pos);
}

/// Строка выгрузки накрывает измеримое, поведение остаётся встроенным.
#[test]
fn vanilla_data_overrides_builtin() {
    let row = |line: &str| {
        let f: Vec<&str> = line.split(';').collect();
        let num = |i: usize| f[i].parse::<f64>().ok();
        chunkwake_data::world::EntityTypeInfo {
            name: f[0].into(),
            tracking_range: 8,
            update_interval: 3,
            width: f[3].parse().unwrap(),
            height: f[4].parse().unwrap(),
            category: f[5].into(),
            fire_immune: false,
            eye_height: f[7].parse().unwrap(),
            attributes: Some(chunkwake_data::world::DefaultAttributes {
                max_health: num(8).unwrap(),
                movement_speed: num(9).unwrap(),
                follow_range: num(10).unwrap(),
                attack_damage: num(11),
                armor: num(12).unwrap(),
                knockback_resistance: num(13).unwrap(),
                step_height: num(14).unwrap(),
                safe_fall_distance: num(15).unwrap(),
            }),
        }
    };
    let types = [row(
        "minecraft:zombie;8;3;0.6;1.95;monster;false;1.74;20.0;0.23000000417232513;35.0;3.0;2.0;0.0;0.6;3.0",
    )];
    let z = merge(&BUILTIN[Species::Zombie as usize], &types);
    assert_eq!(z.speed, 0.23000000417232513);
    assert_eq!((z.follow_range, z.attack_damage, z.armor), (35.0, 3.0, 2.0));
    assert!(z.burns_in_sun && z.category == Category::Monster);
    // Нет строки — встроенные значения как есть.
    assert_eq!(merge(&BUILTIN[0], &types), BUILTIN[0]);
    // Встроенные совпадают с ванилью до f32.
    assert_eq!(
        BUILTIN[Species::Zombie as usize].speed as f32,
        z.speed as f32
    );
}

#[test]
fn effects_merge_tick_and_expire() {
    use chunkwake_mechanics::survival::{Effect, EffectKinds};
    let mut m = Mob::new(Species::Cow, [0.0; 3], 1);
    m.add_effect(Effect::plain(1, 0, 100));
    // Слабже и короче — не заменяет.
    m.add_effect(Effect::plain(1, 0, 50));
    assert_eq!(m.effects[0].duration, 100);
    // Сильнее — заменяет целиком.
    m.add_effect(Effect::plain(1, 1, 40));
    assert_eq!((m.effects[0].amplifier, m.effects[0].duration), (1, 40));

    let kinds = EffectKinds {
        poison: Some(2),
        ..EffectKinds::default()
    };
    m.add_effect(Effect::plain(2, 0, 25));
    assert!(m.tick_effects(kinds).poison);
    assert_eq!(m.effects[1].duration, 24);
    for _ in 0..24 {
        m.tick_effects(kinds);
    }
    assert!(!m.has_effect(2), "яд должен истечь: {:?}", m.effects);
}

#[test]
fn effects_change_speed_and_damage() {
    use chunkwake_mechanics::survival::{Effect, EffectKinds};
    let mut m = Mob::new(Species::Zombie, [0.0; 3], 1);
    let base = m.speed();
    let damage = m.attack_damage();
    assert_eq!(damage, 3.0);
    m.add_effect(Effect::plain(10, 0, 100));
    m.add_effect(Effect::plain(12, 0, 100));
    let kinds = EffectKinds {
        speed: Some(10),
        weakness: Some(12),
        ..EffectKinds::default()
    };
    m.tick_effects(kinds);
    assert!((m.speed() - base * 1.2).abs() < 1e-9);
    assert_eq!(m.attack_damage(), 0.0);
    // Замедление складывается с ускорением: 1 + 0.2 − 0.15.
    m.add_effect(Effect::plain(11, 0, 100));
    let kinds = EffectKinds {
        speed: Some(10),
        slowness: Some(11),
        weakness: Some(12),
        ..EffectKinds::default()
    };
    m.tick_effects(kinds);
    assert!((m.speed() - base * 1.05).abs() < 1e-9);
}

#[test]
fn jump_boost_raises_jump_and_safe_fall() {
    assert!((jump_power(None) - 0.42).abs() < 1e-9);
    assert!((jump_power(Some(0)) - 0.52).abs() < 1e-9);
    assert!((jump_power(Some(2)) - 0.72).abs() < 1e-9);
    assert_eq!(safe_fall_distance(3.0, None), 3.0);
    assert_eq!(safe_fall_distance(3.0, Some(0)), 4.0);
    assert_eq!(safe_fall_distance(3.0, Some(4)), 8.0);
    assert_eq!(
        fall_damage(10.0, safe_fall_distance(3.0, Some(3)), Landing::HARD),
        3.0
    );
}

#[test]
fn fall_damage_starts_above_safe_distance() {
    assert_eq!(fall_damage(3.0, 3.0, Landing::HARD), 0.0);
    // `calculateFallDamage`: `Mth.floor`, неполный блок не ранит.
    assert_eq!(fall_damage(3.9, 3.0, Landing::HARD), 0.0);
    assert_eq!(fall_damage(4.0, 3.0, Landing::HARD), 1.0);
    // Тег `#fall_damage_immune`.
    assert_eq!(
        fall_damage_for(Species::Chicken, 50.0, 3.0, Landing::HARD),
        0.0
    );
    assert_eq!(fall_damage(10.0, 3.0, Landing::HARD), 7.0);
    assert_eq!(fall_damage(0.0, 3.0, Landing::HARD), 0.0);
    // `Frog.calculateFallDamage`: −5 к базовому урону, не ниже нуля.
    assert_eq!(
        fall_damage_for(Species::Frog, 10.0, 3.0, Landing::HARD),
        2.0
    );
    assert_eq!(fall_damage_for(Species::Frog, 8.0, 3.0, Landing::HARD), 0.0);
    assert_eq!(fall_damage_for(Species::Frog, 6.0, 3.0, Landing::HARD), 0.0);
    assert_eq!(fall_damage_for(Species::Cow, 10.0, 3.0, Landing::HARD), 7.0);
    // Данные `DefaultAttributes` доходят до вида.
    assert_eq!(Species::Cow.safe_fall(), 3.0);
}

#[test]
fn species_names() {
    assert_eq!(Species::from_name("minecraft:cow"), Some(Species::Cow));
    assert_eq!(Species::from_name("sheep"), Some(Species::Sheep));
    assert!(Species::Pig.is_food("minecraft:carrot"));
}

/// Зомби на полу y = 64 и игрок в `at`; `sight` — видимость.
fn zombie_run(
    at: [f64; 3],
    sight: &dyn Fn([f64; 3], [f64; 3]) -> bool,
    ticks: usize,
) -> (Mob, Vec<usize>) {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
    m.on_ground = true;
    let prey = [Prey {
        kind: crate::PreyKind::Other,
        uuid: 7,
        pos: at,
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    }];
    let players = prey;
    // 0.05: выбор цели (< 0.1) проходит, прогулка (< 1/120) — нет.
    let mut rnd = || 0.05;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &players,
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &prey,
        tempters: &[],
        kin: &[],
        sight,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    let mut strikes = Vec::new();
    for t in 0..ticks {
        tick(&mut m, &w, &mut s);
        if m.strike == Some(7) {
            strikes.push(t);
        }
    }
    (m, strikes)
}

#[test]
fn zombie_chases_and_strikes_every_second() {
    let (m, strikes) = zombie_run([8.5, 64.0, 0.5], &always_visible, 200);
    assert_eq!(m.target, Some(7));
    assert!(m.pos[0] > 6.0 && m.pos[0] < 8.5, "{:?}", m.pos);
    assert!(strikes.len() >= 4, "{strikes:?}");
    // Дойдя до игрока, зомби завершает путь: `MeleeAttackGoal` встаёт
    // (`canContinueToUse` — `!navigation.isDone()`) и через 20 тиков проверки
    // `canUse` запускается снова, а `start` обнуляет `ticksUntilNextAttack`.
    // Поэтому второй удар раньше (как в байткоде), дальше — ровно раз в 20.
    assert!(
        strikes[1] - strikes[0] <= ATTACK_INTERVAL as usize,
        "{strikes:?}"
    );
    for pair in strikes[1..].windows(2) {
        assert_eq!(pair[1] - pair[0], ATTACK_INTERVAL as usize, "{strikes:?}");
    }
}

/// Стена в два блока между зомби и игроком: раньше зомби упирался в неё,
/// теперь обходит по пути и бьёт.
#[test]
fn zombie_walks_around_wall() {
    let wall = |p: [i32; 3]| p[1] < 64 || (p[0] == 3 && (-3..=3).contains(&p[2]) && p[1] < 66);
    let (shape, water) = flat_world(&wall);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
    m.on_ground = true;
    let at = [6.5, 64.0, 0.5];
    let prey = [Prey {
        kind: crate::PreyKind::Other,
        uuid: 7,
        pos: at,
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    }];
    let players = prey;
    let mut rnd = || 0.05;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &players,
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &prey,
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    let mut hit = None;
    for t in 0..400 {
        tick(&mut m, &w, &mut s);
        assert!(
            !(m.pos[0] + 0.3 > 3.0 && m.pos[0] - 0.3 < 4.0 && m.pos[2].abs() < 3.6),
            "inside the wall at {:?}",
            m.pos
        );
        if m.strike == Some(7) {
            hit = Some(t);
            break;
        }
    }
    assert!(hit.is_some(), "never reached the player: {:?}", m.pos);
}

/// Загон из `mob_path_probe`: забор-«П» (передняя стенка z−4, боковые x±3
/// до z−8), зомби в нём, игрок снаружи. Ваниль 26.3 проходит клетки
/// (0,−6) (1,−7) (2,−8) (2,−9) (3,−9) (4,−9) (4,−8)…(4,−3) (3,−2) (2,−1)
/// (1,0) и подходит на 1.5 блока за 131 тик движения.
#[test]
fn zombie_leaves_fence_pen_like_vanilla() {
    let pen =
        |x: i32, z: i32| (z == -4 && x.abs() <= 3) || (x.abs() == 3 && (-8..=-5).contains(&z));
    const POST: [f64; 6] = [0.375, 0.0, 0.375, 0.625, 1.5, 0.625];
    let shapes: std::collections::HashMap<[i32; 3], Vec<[f64; 6]>> = (-3..=3)
        .flat_map(|x| (-8..=-4).map(move |z| [x, 64, z]))
        .filter(|p| pen(p[0], p[2]))
        .map(|p| {
            let mut v = vec![POST];
            let arm = |dx: i32, dz: i32| pen(p[0] + dx, p[2] + dz);
            if arm(1, 0) {
                v.push([0.625, 0.0, 0.375, 1.0, 1.5, 0.625]);
            }
            if arm(-1, 0) {
                v.push([0.0, 0.0, 0.375, 0.375, 1.5, 0.625]);
            }
            if arm(0, 1) {
                v.push([0.375, 0.0, 0.625, 0.625, 1.5, 1.0]);
            }
            if arm(0, -1) {
                v.push([0.375, 0.0, 0.0, 0.625, 1.5, 0.375]);
            }
            (p, v)
        })
        .collect();
    let shape = |p: [i32; 3]| -> &[[f64; 6]] {
        if p[1] < 64 {
            FULL
        } else {
            shapes.get(&p).map_or(&[], |v| v.as_slice())
        }
    };
    let cell = |p: [i32; 3]| {
        if p[1] < 64 {
            path::Cell {
                kind: path::PathType::Blocked,
                flags: path::Cell::SOLID,
            }
        } else if shapes.contains_key(&p) {
            path::Cell {
                kind: path::PathType::Fence,
                flags: path::Cell::SOLID | path::Cell::FENCE,
            }
        } else {
            path::Cell::AIR_CELL
        }
    };
    let w = World {
        shape: &shape,
        water: &|_| false,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Zombie, [0.5, 64.0, -5.5], 1);
    m.on_ground = true;
    // После `/summon` зомби несколько тиков стоит: гравитация успевает
    // прижать его к полу, и первый шаг идёт уже с земли.
    settle(&mut m, &w);
    let at = [0.5, 64.0, 0.5];
    let prey = [Prey {
        kind: crate::PreyKind::Other,
        uuid: 7,
        pos: at,
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    }];
    let players = prey;
    let mut rnd = || 0.05;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &players,
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &prey,
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    // `mob_path_probe` на `server.jar`: (тик движения, x, z) относительно
    // игрока по шаговым дельтам `move_entity` (трекер шлёт раз в 3 тика).
    const VANILLA: &[(i32, f64, f64)] = &[
        (1, 0.0530, -6.0000),
        (3, 0.1895, -6.0984),
        (5, 0.3396, -6.2493),
        (6, 0.4158, -6.3323),
        (9, 0.6453, -6.5906),
        (12, 0.8833, -6.8455),
        (15, 1.1255, -7.0974),
        (18, 1.3687, -7.3486),
        (21, 1.6118, -7.5996),
        (24, 1.7520, -7.9087),
        (27, 1.8391, -8.2444),
        (30, 1.9143, -8.5854),
        (33, 2.1584, -8.7749),
        (36, 2.4810, -8.8806),
        (39, 2.8218, -8.9421),
        (42, 3.1697, -8.9663),
        (45, 3.5186, -8.9792),
        (48, 3.7771, -8.8542),
        (51, 3.8918, -8.5503),
        (54, 3.9492, -8.2114),
        (57, 3.9707, -7.8640),
        (60, 3.9792, -7.5149),
        (63, 3.9829, -7.1655),
        (66, 3.9854, -6.8159),
        (69, 3.9885, -6.4666),
        (72, 3.9905, -6.1169),
        (75, 3.9919, -5.7676),
        (78, 3.9939, -5.4180),
        (81, 3.9946, -5.0684),
        (84, 3.9954, -4.7188),
        (87, 3.9966, -4.3694),
        (90, 3.9971, -4.0198),
        (93, 3.9976, -3.6702),
        (96, 3.9678, -3.3301),
        (99, 3.7988, -3.0359),
        (102, 3.5925, -2.7563),
        (105, 3.3784, -2.4805),
        (108, 3.1536, -2.2134),
        (111, 2.9153, -1.9578),
        (114, 2.6743, -1.7046),
        (117, 2.4326, -1.4519),
        (120, 2.1895, -1.2009),
        (123, 1.9438, -0.9521),
        (126, 1.6980, -0.7039),
        (129, 1.4519, -0.4556),
    ];
    let start = m.pos;
    let mut moving = 0;
    let mut arrived = None;
    let mut worst = (0.0f64, 0);
    for _ in 0..400 {
        tick(&mut m, &w, &mut s);
        if m.pos == start && moving == 0 {
            continue;
        }
        moving += 1;
        assert_eq!(m.pos[1], 64.0, "сошёл с пола на тике {moving}");
        if let Some(&(_, x, z)) = VANILLA.iter().find(|v| v.0 == moving) {
            let d = (m.pos[0] - 0.5 - x).hypot(m.pos[2] - 0.5 - z);
            if d > worst.0 {
                worst = (d, moving);
            }
        }
        if (m.pos[0] - at[0]).hypot(m.pos[2] - at[2]) < 1.5 {
            arrived = Some(moving);
            break;
        }
    }
    // Остаток в сотые доли блока набегает на повороте у узла (4,−9);
    // его не видно по 3-тиковым пакетам ванили, а клетки и время те же.
    assert!(
        worst.0 < 0.02,
        "отклонение {:.4} на тике {}",
        worst.0,
        worst.1
    );
    let t = arrived.expect("не дошёл");
    assert!((t - 131).abs() <= 2, "{t} тиков против 131 в ванили");
}

#[test]
fn zombie_needs_sight_and_range() {
    let (m, strikes) = zombie_run([8.5, 64.0, 0.5], &|_, _| false, 100);
    assert_eq!(m.target, None);
    assert!(strikes.is_empty());
    // Дальше 35 блоков не замечает.
    let (m, _) = zombie_run([40.5, 64.0, 0.5], &always_visible, 100);
    assert_eq!(m.target, None);
    // Игрока ищут `getNearestPlayer` без рамки по высоте: на 8 блоков выше
    // в дальности и на виду — цель (прежняя рамка ±4 была не из ванили).
    let (m, _) = zombie_run([3.5, 72.0, 0.5], &always_visible, 20);
    assert_eq!(m.target, Some(7));
}

#[test]
fn zombie_forgets_unseen_target() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
    m.on_ground = true;
    let prey = [Prey {
        kind: crate::PreyKind::Other,
        uuid: 7,
        pos: [20.5, 64.0, 0.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    }];
    let visible = std::cell::Cell::new(true);
    let sight = |_: [f64; 3], _: [f64; 3]| visible.get();
    let mut rnd = || 0.05;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &prey,
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &prey,
        tempters: &[],
        kin: &[],
        sight: &sight,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    tick(&mut m, &w, &mut s);
    assert_eq!(m.target, Some(7));
    // `TargetGoal.canContinueToUse` считает невидимые полные проходы
    // селектора (раз в 2 тика) до `reducedTickDelay(60)` = 30.
    visible.set(false);
    for _ in 0..UNSEEN_MEMORY {
        tick(&mut m, &w, &mut s);
    }
    assert_eq!(m.target, Some(7));
    for _ in 0..3 {
        tick(&mut m, &w, &mut s);
    }
    assert_eq!(m.target, None);
}

/// `HurtByTargetGoal`: обидчика берёт целью без взгляда и дальности поиска,
/// зовёт своих (`alertOthers`); творческого (нет в `prey`) — нет.
#[test]
fn zombie_targets_attacker_and_alerts() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let player = Prey {
        kind: crate::PreyKind::Other,
        uuid: 7,
        pos: [10.5, 64.0, 0.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    };
    for (prey, want) in [(vec![player], Some(7)), (vec![], None)] {
        let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        let mut rnd = || 0.9;
        let mut s = Senses {
            nautilus_targets: &[],
            level: &crate::PLAIN_LEVEL,
            team: None,
            players: &[player],
            untouchable: &[],
            grudges: &[],
            crowd: &[],
            rand: &mut rnd,
            prey: &prey,
            tempters: &[],
            kin: &[],
            sight: &|_, _| false,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        tick(&mut m, &w, &mut s);
        assert_eq!(m.target, None);
        hurt(&mut m, 1.0, Source::at(player.pos, Some(7)), KNOCKBACK);
        tick(&mut m, &w, &mut s);
        let mut alerted = m.out.contains(&Out::Alert(7));
        tick(&mut m, &w, &mut s);
        alerted |= m.out.contains(&Out::Alert(7));
        assert_eq!(m.target, want);
        assert_eq!(alerted, want.is_some());
    }
}

#[test]
fn monsters_do_not_panic_and_babies_stay_babies() {
    let mut z = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
    z.age = -1;
    hurt(&mut z, 1.0, Source::at([2.0, 64.0, 0.5], None), KNOCKBACK);
    assert!(z.vel[0] < 0.0, "knockback {:?}", z.vel);
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut rnd = || 0.9;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    for _ in 0..10 {
        tick(&mut z, &w, &mut s);
    }
    assert!(!z.panicking());
    assert!(z.is_baby());
    assert!((z.speed() - 0.345).abs() < 1e-9);
    assert_eq!(Species::Zombie.xp(true, 0.0), 12);
    assert_eq!(Species::Zombie.xp(false, 0.0), 5);
    assert_eq!(Species::Cow.xp(false, 0.999), 3);
}

#[test]
fn sky_darkens_at_night_and_in_rain() {
    // Полдень и полночь.
    assert_eq!(sky_darken(6000.0, 0.0, 0.0), 0);
    assert_eq!(sky_darken(18000.0, 0.0, 0.0), 11);
    // Рассвет нового мира (тик 0): таймлайн уже почти поднялся до 1.
    assert_eq!(sky_darken(0.0, 0.0, 0.0), 0);
    assert_eq!(sky_darken(3.0, 0.0, 0.0), 0);
    // Середина заката: 15 × (1 − 0.733 × 1133 / 1803) = 8.09.
    assert_eq!(sky_darken(13000.0, 0.0, 0.0), 6);
    // Дождь и гроза днём.
    assert_eq!(sky_darken(6000.0, 1.0, 0.0), 3);
    assert_eq!(sky_darken(6000.0, 1.0, 1.0), 5);
}

#[test]
fn zombies_burn_only_in_bright_sun() {
    assert!(sun_burn_tick(15, 0, true, false, 0.0));
    // Бросок: (1.0 − 0.4) × 2 / 30 = 4 % на тик.
    assert!(!sun_burn_tick(15, 0, true, false, 0.05));
    assert!(!sun_burn_tick(15, 4, true, false, 0.0));
    assert!(!sun_burn_tick(15, 0, false, false, 0.0));
    assert!(!sun_burn_tick(15, 0, true, true, 0.0));
    // Яркость выше 0.5 — с уровня 12: во `float` 12/15 даёт 0.50000001,
    // как и в ванили (`LightTexture.getBrightness`).
    assert!(!sun_burn_tick(11, 0, true, false, 0.0));
    assert!(sun_burn_tick(12, 0, true, false, 0.0));
}

#[test]
fn monster_light_rules() {
    let mut high = || 0.999;
    let mut low = || 0.0;
    // Днём под небом — нет: сырая яркость 15.
    assert!(!dark_enough(
        15,
        0,
        0,
        false,
        MonsterLight::OVERWORLD,
        &mut high
    ));
    // Ночью под небом: 15 − 11 = 4 ≤ 7 при высоком броске.
    assert!(dark_enough(
        15,
        0,
        11,
        false,
        MonsterLight::OVERWORLD,
        &mut high
    ));
    // Небесный свет 15 больше `nextInt(32)` = 0.
    assert!(!dark_enough(
        15,
        0,
        11,
        false,
        MonsterLight::OVERWORLD,
        &mut low
    ));
    // В пещере темно; факел (блочный свет 1+) запрещает.
    assert!(dark_enough(
        0,
        0,
        0,
        false,
        MonsterLight::OVERWORLD,
        &mut low
    ));
    assert!(!dark_enough(
        0,
        1,
        0,
        false,
        MonsterLight::OVERWORLD,
        &mut high
    ));
    // В Аду блочный свет до 7 не мешает.
    assert!(dark_enough(0, 7, 0, false, MonsterLight::NETHER, &mut low));
    assert!(!dark_enough(0, 8, 0, false, MonsterLight::NETHER, &mut low));
    assert!(bright_enough(15, 0));
    assert!(!bright_enough(0, 8));
}

#[test]
fn despawn_rules() {
    let none = DespawnCtx::default();
    let mut z = Mob::new(Species::Zombie, [0.0; 3], 1);
    assert!(check_despawn(&mut z, none, Some(129.0 * 129.0), false, 0.5));
    assert!(!check_despawn(&mut z, none, None, false, 0.0));
    z.no_action = 700;
    assert!(check_despawn(&mut z, none, Some(40.0 * 40.0), false, 0.0));
    assert!(!check_despawn(&mut z, none, Some(40.0 * 40.0), false, 0.5));
    assert_eq!(z.no_action, 700, "дальше 32 блоков счётчик не сбрасывается");
    assert!(!check_despawn(&mut z, none, Some(10.0 * 10.0), false, 0.0));
    assert_eq!(z.no_action, 0);
    // Помеченный навсегда остаётся, но без игрока рядом тоже бездельничает.
    let mut kept = Mob::new(Species::Cow, [0.0; 3], 1);
    (kept.persistent, kept.no_action) = (true, 700);
    assert!(!check_despawn(&mut kept, none, Some(1e9), false, 0.0));
    assert_eq!(kept.no_action, 700);
    assert!(!check_despawn(&mut kept, none, Some(1.0), false, 0.0));
    assert_eq!(kept.no_action, 0);
    assert!(check_despawn(&mut z, none, Some(1.0), true, 0.5));
    // Имя без бирки моба не держит (`/summon` с `CustomName`), бирка — да.
    let mut named = Mob::new(Species::Zombie, [0.0; 3], 1);
    named.custom_name = Some("Боб".into());
    assert!(check_despawn(&mut named, none, Some(1e9), false, 0.0));
    named.persistent = true;
    assert!(!check_despawn(&mut named, none, Some(1e9), false, 0.0));
    // Рыбу с именем держит `AbstractFish.removeWhenFarAway`.
    let mut fish = Mob::new(Species::Cod, [0.0; 3], 1);
    assert!(check_despawn(&mut fish, none, Some(1e9), false, 0.0));
    fish.custom_name = Some("Немо".into());
    assert!(!check_despawn(&mut fish, none, Some(1e9), false, 0.0));
    // Наездник и разбойник рейда держатся.
    let rider = DespawnCtx {
        passenger: true,
        ..none
    };
    assert!(!check_despawn(&mut z, rider, Some(1e9), false, 0.0));
    let mut pillager = Mob::new(Species::Pillager, [0.0; 3], 1);
    let raid = DespawnCtx {
        in_raid: true,
        ..none
    };
    assert!(!check_despawn(&mut pillager, raid, Some(1e9), false, 0.0));
    assert!(check_despawn(&mut pillager, none, Some(1e9), false, 0.0));
    // Животные, големы и хранитель вдали не исчезают.
    let mut cow = Mob::new(Species::Cow, [0.0; 3], 1);
    assert!(!check_despawn(&mut cow, none, Some(1e9), true, 0.0));
    for species in Species::ALL {
        if species.stays_far() || species == Species::Allay {
            let mut m = Mob::new(species, [0.0; 3], 1);
            assert!(
                !check_despawn(&mut m, none, Some(1e9), false, 0.0),
                "{species:?}"
            );
        }
    }
    let mut warden = Mob::new(Species::Warden, [0.0; 3], 1);
    assert!(!check_despawn(&mut warden, none, Some(1e9), false, 0.0));
    // Мирная: шалкер, пиглин и дракон остаются, иссушитель — нет.
    for kept in [Species::Shulker, Species::Piglin, Species::EnderDragon] {
        let mut m = Mob::new(kept, [0.0; 3], 1);
        m.persistent = true;
        assert!(
            !check_despawn(&mut m, none, Some(1.0), true, 0.0),
            "{kept:?}"
        );
    }
    let mut wither = Mob::new(Species::Wither, [0.0; 3], 1);
    assert!(!check_despawn(&mut wither, none, Some(1e9), false, 0.0));
    assert!(check_despawn(&mut wither, none, Some(1.0), true, 0.5));
    // Бродячая кошка уходит только прожив 2400 тиков.
    let mut cat = Mob::new(Species::Cat, [0.0; 3], 1);
    assert!(!check_despawn(&mut cat, none, Some(1e9), false, 0.0));
    cat.tick_count = 2401;
    assert!(check_despawn(&mut cat, none, Some(1e9), false, 0.0));
}

/// Период — у животных 400 тиков; нулевой лимит гасит и общий предел.
#[test]
fn spawn_rule_defaults_follow_categories() {
    assert_eq!(
        SpawnRule::vanilla(Category::Creature),
        SpawnRule {
            limit: 10,
            period: 400
        }
    );
    assert_eq!(
        SpawnRule::vanilla(Category::Monster),
        SpawnRule {
            limit: 70,
            period: 1
        }
    );
    assert_eq!(mob_cap(0, 289), 0);
    assert_eq!(mob_cap(35, 578), 70);
}

#[test]
fn spawn_packs_cap_and_unknown_species() {
    let zombie = [SpawnEntry {
        species: Some(Species::Zombie),
        weight: 95,
        min: 4,
        max: 4,
    }];
    let mut rnd = || 0.99;
    let got = spawn_packs(
        [8, 64, 8],
        &zombie,
        &mut |_| None,
        &mut |_| Some(1000.0),
        &mut |_, _, _| true,
        &mut rnd,
    );
    assert_eq!(got.len(), MAX_CLUSTER as usize);
    assert!(
        got.iter()
            .all(|(s, p, _)| *s == Species::Zombie && p[1] == 64)
    );
    // Рядом с игроком (ближе 24) — никого.
    let got = spawn_packs(
        [8, 64, 8],
        &zombie,
        &mut |_| None,
        &mut |_| Some(100.0),
        &mut |_, _, _| true,
        &mut rnd,
    );
    assert!(got.is_empty());
    // Только неизвестный вид — никого, и место даже не проверяется.
    let other = [SpawnEntry {
        species: None,
        weight: 100,
        min: 4,
        max: 4,
    }];
    let got = spawn_packs(
        [8, 64, 8],
        &other,
        &mut |_| None,
        &mut |_| Some(1000.0),
        &mut |_, _, _| panic!("unknown species checked"),
        &mut rnd,
    );
    assert!(got.is_empty());
    // `spawn_overrides` структуры заменяют биомный список в точке.
    let cow = [SpawnEntry {
        species: Some(Species::Cow),
        weight: 1,
        min: 1,
        max: 1,
    }];
    let witch = Some(vec![SpawnEntry {
        species: Some(Species::Witch),
        weight: 1,
        min: 1,
        max: 1,
    }]);
    let got = spawn_packs(
        [8, 64, 8],
        &cow,
        &mut |_| witch.clone(),
        &mut |_| Some(1000.0),
        &mut |_, _, _| true,
        &mut rnd,
    );
    assert!(!got.is_empty());
    assert!(got.iter().all(|(s, _, _)| *s == Species::Witch));
    assert_eq!(mob_cap(Category::Monster.max(), 289), 70);
    assert_eq!(mob_cap(Category::Creature.max(), 578), 20);
    assert_eq!(spawn_cap_chunks(&[(3, -2)]), 289);
    assert_eq!(
        mob_cap(Category::Monster.max(), spawn_cap_chunks(&[(3, -2)])),
        70
    );
    // Категории из `MobCategory`, включая амбиент и воду.
    assert_eq!(mob_cap(Category::Ambient.max(), 289), 15);
    assert_eq!(mob_cap(Category::WaterCreature.max(), 289), 5);
    assert_eq!(mob_cap(Category::WaterAmbient.max(), 289), 20);
    assert!(Category::Ambient.despawns());
    assert!(Category::WaterCreature.despawns());
    assert!(!Category::Creature.despawns());
    assert!(Category::WaterCreature.is_water());
    assert_eq!(Category::WaterAmbient.despawn_distance(), 64.0);
    assert_eq!(Category::WaterCreature.despawn_distance(), 128.0);
    assert_eq!(Category::ALL.len(), 7);
    assert_eq!(
        Category::from_key("underground_water_creature"),
        Some(Category::UndergroundWaterCreature)
    );
    assert_eq!(Species::Bat.category(), Category::Ambient);
    assert_eq!(Species::Cod.category(), Category::WaterCreature);
    assert_eq!(Species::Salmon.category(), Category::WaterAmbient);
    assert_eq!(
        Species::GlowSquid.category(),
        Category::UndergroundWaterCreature
    );
    assert_eq!(Species::Squid.category(), Category::WaterCreature);
    // Соседние игроки делят квадраты: 17 × 18, а не 2 × 289.
    assert_eq!(spawn_cap_chunks(&[(0, 0), (1, 0)]), 306);
    assert_eq!(spawn_cap_chunks(&[]), 0);
}

/// Спрут: данные вида, лут и водная навигация.
#[test]
fn blaze_charge_and_volley_follow_vanilla_steps() {
    let mut m = Mob::new(Species::Blaze, [0.5, 64.0, 0.5], 1);
    let far = 100.0;
    assert!(!blaze_attack_tick(&mut m, true, far));
    assert_eq!((m.blaze_step, m.blaze_time), (1, 60));
    assert!(m.blaze_charged);
    for step in 2..=4 {
        m.blaze_time = 1;
        assert!(blaze_attack_tick(&mut m, true, far));
        assert_eq!(m.blaze_step, step);
        assert_eq!(m.blaze_time, 6);
    }
    m.blaze_time = 1;
    assert!(!blaze_attack_tick(&mut m, true, far));
    assert_eq!((m.blaze_step, m.blaze_time), (0, 100));
    assert!(!m.blaze_charged);
    // Без линии видимости и в ближнем бою залп не идёт.
    m.blaze_step = 1;
    m.blaze_time = 1;
    assert!(!blaze_attack_tick(&mut m, false, far));
    m.blaze_time = 1;
    assert!(!blaze_attack_tick(&mut m, true, 2.0));

    // Ближний бой: BlazeAttackGoal бьёт в упор раз в 20 тиков и
    // подлетает к цели, не выходя из `d² < 4`.
    let target = Prey {
        uuid: 7,
        pos: [1.5, 64.0, 0.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
        kind: PreyKind::Player,
    };
    let prey = [target];
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let mut rnd = || 0.5;
    let s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &prey,
        tempters: &[],
        kin: &[],
        items: &[],
        trusted_hurts: &[],
        sight: &sight,
        difficulty: 1,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
    };
    m.target = Some(7);
    m.blaze_time = 0;
    m.strike = None;
    blaze_ai_step(&mut m, &s);
    assert_eq!(m.blaze_time, 20);
    assert_eq!(m.strike, Some(7));
    assert_eq!(m.move_ctl.wanted, [1.5, 64.0, 0.5]);
    m.blaze_time = 5;
    m.strike = None;
    blaze_ai_step(&mut m, &s);
    assert_eq!(m.blaze_time, 4);
    assert_eq!(m.strike, None);
}

/// `Ghast`: 4×4, 10 HP, без гравитации, дальность цели 100.
#[test]
fn ghast_is_a_flying_nether_monster() {
    let m = Mob::new(Species::Ghast, [0.5, 64.0, 0.5], 1);
    assert_eq!(m.size(), (4.0, 4.0));
    assert_eq!(m.max_health(), 10.0);
    assert_eq!(m.species.eye_height(), 2.5);
    assert_eq!(m.species.category(), Category::Monster);
    assert_eq!(m.follow_range(), 100.0);
    assert!(m.species.info().fire_immune);

    // `GhastMoveControl` толкает прямо к точке, в том числе вверх.
    let shape = |_: [i32; 3]| -> &'static [[f64; 6]] { &[] };
    let water = |_: [i32; 3]| false;
    let w = World {
        shape: &shape,
        water: &water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut ghast = Mob::new(Species::Ghast, [0.5, 64.0, 0.5], 1);
    ghast.move_ctl.set_wanted([0.5, 70.0, 0.5], 1.0);
    ghast::move_control(&mut ghast, &w, &mut || 0.5);
    assert!((ghast.vel[1] - 0.1).abs() < 1e-9);
    assert_eq!([ghast.vel[0], ghast.vel[2]], [0.0; 2]);
    // Без тяжести: скорость гаснет только сопротивлением 0.91.
    travel(&mut ghast, 0.0, &w);
    assert!((ghast.vel[1] - 0.091).abs() < 1e-6, "{:?}", ghast.vel);

    // `GhastLookGoal`: на цель в 64 блоках, иначе по вектору движения.
    let prey = [Prey {
        uuid: 7,
        pos: [10.5, 64.0, 0.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
        kind: PreyKind::Player,
    }];
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let mut rnd = || 0.5;
    let s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &prey,
        tempters: &[],
        kin: &[],
        items: &[],
        trusted_hurts: &[],
        sight: &sight,
        difficulty: 1,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
    };
    ghast.target = Some(7);
    ghast.yaw = 0.0;
    ghast.head_yaw = 0.0;
    ghast_face_movement_direction(&mut ghast, &s);
    assert!((ghast.yaw + 90.0).abs() < 0.01);
    assert_eq!(ghast.head_yaw, ghast.yaw);
    ghast.target = None;
    ghast.vel = [0.0, 0.0, 1.0];
    ghast_face_movement_direction(&mut ghast, &s);
    assert!(ghast.yaw.abs() < 0.01);
}

/// Счастливый гаст: размеры, детёныш, еда и упряжь.
#[test]
fn happy_ghast_basics() {
    let mut m = Mob::new(Species::HappyGhast, [0.5, 64.0, 0.5], 1);
    assert_eq!(m.size(), (4.0, 4.0));
    assert_eq!(m.max_health(), 20.0);
    assert_eq!(m.species.category(), Category::Creature);
    assert_eq!(m.species.follow_range(), 16.0);
    assert!(!m.can_fall_in_love() && m.species.never_falls());
    assert!(m.species.is_food("minecraft:snowball"));
    assert!(mount_armor_acceptable(
        Species::HappyGhast,
        "minecraft:blue_harness"
    ));
    assert!(!mount_armor_acceptable(
        Species::HappyGhast,
        "minecraft:iron_horse_armor"
    ));
    assert_eq!(m.leash_reach(), (16.0, 10.0));
    // Без упряжи или в покое игрок гастом не правит.
    m.ridden = true;
    assert!(!m.steered());
    m.body_armor = Some(Stack::new(1, 1));
    assert!(m.steered());
    m.set_still(3);
    assert!(!m.steered());
    m.age = BABY_AGE;
    assert!((m.size().0 - 0.95).abs() < 1e-6, "{:?}", m.size());
}

/// `HappyGhast.setServerStillTimeout`: покой держится, пока над спиной игрок.
#[test]
fn happy_ghast_waits_for_players_on_its_back() {
    let mut m = Mob::new(Species::HappyGhast, [0.5, 64.0, 0.5], 1);
    m.tick_count = 100;
    assert!(ghast::stands_above(&m, [0.5, 68.0, 0.5]));
    assert!(!ghast::stands_above(&m, [0.5, 67.9, 0.5]));
    assert!(!ghast::stands_above(&m, [4.0, 68.0, 0.5]));
    assert!(!ghast::stands_above(&m, [0.5, 70.0, 0.5]));
    assert!(ghast::happy_tick(&mut m, true));
    assert!(m.stays_still());
    assert!(!ghast::happy_tick(&mut m, true));
    for _ in 0..ghast::STILL_TICKS {
        assert!(m.stays_still());
        ghast::happy_tick(&mut m, false);
    }
    assert!(!m.stays_still());
    // Первый седок опускает очки, последний поднимает, и гаст замирает.
    let down = ghast::passengers_changed(&mut m, 1, false);
    assert!(down.is_some_and(|s| s.ends_with("goggles_down")));
    assert_eq!(m.ambient_interval(), 480);
    assert_eq!(ghast::passengers_changed(&mut m, 2, false), None);
    assert_eq!(ghast::passengers_changed(&mut m, 1, false), None);
    m.home = Some(([0; 3], 64));
    let up = ghast::passengers_changed(&mut m, 0, false);
    assert!(up.is_some_and(|s| s.ends_with("goggles_up")));
    assert!(m.stays_still() && m.home.is_none());
}

/// `GhastMoveControl.canReach`: стена на пути отменяет полёт, а замерший
/// гаст стоит и смотрит по сторонам света.
#[test]
fn happy_ghast_flies_only_through_free_space() {
    let wall = |p: [i32; 3]| p[0] == 6;
    let (shape, water) = flat_world(&wall);
    let w = World {
        shape: &shape,
        water: &water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let fly = |to: [f64; 3]| {
        let mut m = Mob::new(Species::HappyGhast, [0.5, 64.0, 0.5], 1);
        m.move_ctl.set_wanted(to, 1.0);
        ghast::move_control(&mut m, &w, &mut || 0.5);
        m
    };
    assert!(fly([-9.5, 64.0, 0.5]).vel[0] < 0.0);
    let stuck = fly([12.5, 64.0, 0.5]);
    assert_eq!(stuck.vel, [0.0; 3]);
    assert_eq!(stuck.move_ctl.op, path::MoveOp::Wait);
    // Осторожный гаст не садится и вплотную к стене.
    assert_eq!(fly([3.4, 64.0, 0.5]).vel, [0.0; 3]);

    let mut m = fly([-9.5, 64.0, 0.5]);
    m.set_still(5);
    m.yaw = 130.0;
    ghast::move_control(&mut m, &w, &mut || 0.5);
    ghast::happy_look(&mut m);
    assert_eq!((m.vel, m.yaw), ([0.0; 3], 90.0));
}

/// Дом: 64 блока без упряжи, 32 с ней; далеко улетевший заводит новый.
#[test]
fn happy_ghast_keeps_near_home() {
    let (shape, water) = flat_world(&|_| false);
    let w = World {
        shape: &shape,
        water: &water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let mut rnd = || 0.5;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        items: &[],
        trusted_hurts: &[],
        sight: &sight,
        difficulty: 1,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
    };
    let mut m = Mob::new(Species::HappyGhast, [0.5, 64.0, 0.5], 1);
    ghast::happy_step(&mut m, &w, &mut s);
    assert_eq!(m.home, Some(([0, 64, 0], 64)));
    assert!(m.within_home([60.0, 64.0, 0.0]) && !m.within_home([70.0, 64.0, 0.0]));
    m.pos[0] = 50.5;
    ghast::happy_step(&mut m, &w, &mut s);
    assert_eq!(m.home, Some(([0, 64, 0], 64)));
    m.body_armor = Some(Stack::new(1, 1));
    ghast::happy_step(&mut m, &w, &mut s);
    assert_eq!(m.home, Some(([50, 64, 0], 32)));
    m.pos[0] = 200.5;
    ghast::happy_step(&mut m, &w, &mut s);
    assert_eq!(m.home, Some(([200, 64, 0], 32)));
}

/// Детёныш летит за взрослым зверем и живёт без целей взрослого.
#[test]
fn ghastling_follows_a_friendly_adult() {
    let (shape, water) = flat_world(&|p| p[1] < 64);
    let w = World {
        shape: &shape,
        water: &water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::HappyGhast, [0.5, 65.0, 0.5], 1);
    m.age = BABY_AGE;
    let mut rnd = lcg(7);
    let kin = [Kin {
        hunted_recently: false,
        school_leader: None,
        school_size: 1,
        armadillo_scared: false,
        id: 9,
        species: Species::Cow,
        pos: [6.5, 64.0, 0.5],
        age: 0,
        in_love: false,
        panicking: false,
        tamed: false,
        leashed: false,
        caravan_head: None,
        caravan_tail: false,
    }];
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let mut near = f64::MAX;
    for t in 0..1000 {
        m.tick_count = t;
        let mut s = Senses {
            nautilus_targets: &[],
            level: &crate::PLAIN_LEVEL,
            team: None,
            players: &[],
            untouchable: &[],
            grudges: &[],
            crowd: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &kin,
            items: &[],
            trusted_hurts: &[],
            sight: &sight,
            difficulty: 1,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
        };
        tick(&mut m, &w, &mut s);
        // Первая прогулка начинается до того, как датчики найдут корову.
        near = near.min((m.pos[0] - 6.5).hypot(m.pos[2] - 0.5));
    }
    assert!(m.goals.goals.iter().all(|g| !g.running));
    assert!(near < 3.0, "{near} {:?}", m.pos);
}

/// `Shulker`: 30 HP, 1×1, без гравитации, цель в 16 блоках.
#[test]
fn shulker_is_a_fire_immune_turret() {
    let m = Mob::new(Species::Shulker, [0.5, 64.0, 0.5], 1);
    assert_eq!(m.size(), (1.0, 1.0));
    assert_eq!(m.max_health(), 30.0);
    assert_eq!(m.species.eye_height(), 0.5);
    assert_eq!(m.species.category(), Category::Monster);
    assert_eq!(m.follow_range(), 16.0);
    assert!(m.no_gravity);
    assert!(m.species.info().fire_immune);
    assert_eq!(m.shulker_color, 16);
}

/// `Shulker.getDefaultDimensions`: при DOWN крышка растит рамку.
#[test]
fn shulker_peek_grows_bounding_box() {
    let mut m = Mob::new(Species::Shulker, [0.5, 64.0, 0.5], 1);
    assert_eq!(m.size().1, 1.0);
    m.shulker_peek_amount = 1.0;
    assert_eq!(m.size().1, 2.0);
    m.shulker_attach = 1;
    assert_eq!(m.size().1, 1.0);
}

#[test]
fn shulker_attack_timing_range_peaceful_and_peek() {
    let prey = [Prey {
        uuid: 7,
        pos: [5.5, 64.0, 0.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
        kind: PreyKind::Player,
    }];
    // ShulkerAttackGoal не проверяет прямую видимость перед выстрелом.
    let sight = |_: [f64; 3], _: [f64; 3]| false;
    let mut rnd = || 0.0;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &prey,
        tempters: &[],
        kin: &[],
        items: &[],
        trusted_hurts: &[],
        sight: &sight,
        difficulty: 1,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
    };
    let mut m = Mob::new(Species::Shulker, [0.5, 64.0, 0.5], 1);
    assert_eq!(m.shulker_attack_time, 20);
    m.target = Some(7);
    for tick in 0..19 {
        m.out.clear();
        shulker_ai_step(&mut m, &mut s);
        assert!(
            !m.out.iter().any(|o| matches!(o, Out::ShulkerBullet { .. })),
            "преждевременный выстрел на тике {tick}"
        );
    }
    m.out.clear();
    shulker_ai_step(&mut m, &mut s);
    assert!(
        m.out
            .iter()
            .any(|o| matches!(o, Out::ShulkerBullet { target: 7 }))
    );
    assert_eq!(m.shulker_attack_time, 20);
    assert_eq!(m.shulker_peek, 100);

    // Дальше 20 блоков цель сбрасывается.
    m.pos = [30.5, 64.0, 0.5];
    m.target = Some(7);
    m.out.clear();
    shulker_ai_step(&mut m, &mut s);
    assert_eq!(m.target, None);
    assert!(m.out.is_empty());

    // На мирной сложности цель снимается и выстрелов нет.
    m.pos = [0.5, 64.0, 0.5];
    m.target = Some(7);
    s.difficulty = 0;
    m.out.clear();
    shulker_ai_step(&mut m, &mut s);
    assert_eq!(m.target, None);
    assert!(m.out.is_empty());

    // Без цели ShulkerPeekGoal с шансом 1/40 поднимает крышку на 20–60 тиков.
    m.shulker_peek = 0;
    m.shulker_peek_time = 0;
    let mut peek_rnd = || 0.0;
    let mut peek_s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut peek_rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        items: &[],
        trusted_hurts: &[],
        sight: &sight,
        difficulty: 1,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
    };
    shulker_ai_step(&mut m, &mut peek_s);
    assert_eq!(m.shulker_peek, 30);
    assert_eq!(m.shulker_peek_time, 20);
    for _ in 0..20 {
        shulker_ai_step(&mut m, &mut peek_s);
    }
    assert_eq!(m.shulker_peek, 0);
}

/// Размеры, здоровье и солнечный ожог новых враждебных видов.
#[test]
fn new_hostile_variants_match_vanilla() {
    for (species, size, health, burns) in [
        (Species::Husk, (0.6, 1.95), 20.0, false),
        (Species::Stray, (0.6, 1.99), 20.0, true),
        (Species::CaveSpider, (0.7, 0.5), 12.0, false),
        (Species::Silverfish, (0.4, 0.3), 8.0, false),
        (Species::Endermite, (0.4, 0.3), 8.0, false),
        (Species::ElderGuardian, (1.9975, 1.9975), 80.0, false),
        (Species::Hoglin, (1.3964844, 1.4), 40.0, false),
        (Species::Zoglin, (1.3964844, 1.4), 40.0, false),
        (Species::PiglinBrute, (0.6, 1.95), 50.0, false),
        (Species::Bogged, (0.6, 1.99), 16.0, true),
        (Species::Breeze, (0.6, 1.77), 30.0, false),
        (Species::Creaking, (0.9, 2.7), 1.0, false),
        (Species::Giant, (3.6, 12.0), 100.0, false),
        (Species::ZombieHorse, (1.396_484_4, 1.6), 25.0, false),
    ] {
        assert_eq!(species.size(), size, "{species:?}");
        assert_eq!(species.max_health(), health, "{species:?}");
        assert_eq!(species.burns_in_sun(), burns, "{species:?}");
    }
    assert_eq!(Species::ElderGuardian.xp(false, 0.0), 10);
    assert!(Species::Zoglin.info().fire_immune);
    assert!(!Species::Hoglin.info().fire_immune);
    assert!(Species::Breeze.safe_fall() > 100.0);
    assert_eq!(Species::Creaking.info().step_height, 1.0625);
    // `Hoglin`: животное с категорией MONSTER, ест багровый гриб.
    assert!(Species::Hoglin.is_animal());
    assert!(Species::Hoglin.is_ageable());
    assert!(Species::Hoglin.is_food("minecraft:crimson_fungus"));
    assert!(!Species::Hoglin.is_food("minecraft:warped_fungus"));
}

#[test]
fn zoglin_and_brute_targets_match_vanilla() {
    assert!(zoglin_target(Species::Cow));
    assert!(zoglin_target(Species::IronGolem));
    assert!(!zoglin_target(Species::Zoglin));
    assert!(!zoglin_target(Species::Creeper));
    assert!(piglin_brute_target(Species::IronGolem));
    assert!(piglin_brute_target(Species::WitherSkeleton));
    assert!(!piglin_brute_target(Species::Cow));
    assert!(!piglin_brute_target(Species::Zoglin));
}

/// `Silverfish.hurtServer`: удар запускает поиск заражённых блоков.
#[test]
fn silverfish_hurt_schedules_wake_up() {
    let mut m = Mob::new(Species::Silverfish, [0.5, 64.0, 0.5], 1);
    let _ = hurt(&mut m, 1.0, Source::at([0.0, 64.0, 0.0], None), 0.0);
    assert_eq!(m.silverfish_wake, 20);
    assert!(!m.silverfish_wake_ready);
}

/// `PiglinAi`: 119 тиков любования золотом заканчиваются бартером,
/// а удар с обидчиком отключает любование на 400 тиков.
#[test]
fn piglin_admire_timer_barters_and_hurt_disables_admiring() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Piglin, [0.5, 64.0, 0.5], 1);
    m.on_ground = true;
    m.piglin_admiring = 2;
    m.set_item(1, Some(Stack::new(1, 1)));
    let mut rnd = || 0.5;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    tick(&mut m, &w, &mut s);
    assert_eq!(m.piglin_admiring, 1);
    assert!(!m.out.iter().any(|o| matches!(o, Out::PiglinBarter)));
    tick(&mut m, &w, &mut s);
    assert_eq!(m.piglin_admiring, 0);
    assert!(m.out.iter().any(|o| matches!(o, Out::PiglinBarter)));

    let mut m = Mob::new(Species::Piglin, [0.5, 64.0, 0.5], 1);
    m.set_item(1, Some(Stack::new(1, 1)));
    let _ = hurt(&mut m, 1.0, Source::at([0.0, 64.0, 0.0], Some(7)), 0.0);
    let foe = [Prey {
        kind: PreyKind::Player,
        uuid: 7,
        pos: [3.0, 64.0, 0.5],
        swimming: false,
        gold: true,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: Body::PLAYER,
    }];
    s.players = &foe;
    tick(&mut m, &w, &mut s);
    assert_eq!(m.piglin_admiring_disabled, PIGLIN_ADMIRE_DISABLED_TICKS);
    assert!(m.out.iter().any(|o| matches!(o, Out::PiglinLetGo)));
    s.players = &[];
    // Без удара счётчик остаётся 0, а не уходит в минус.
    let mut fresh = Mob::new(Species::Piglin, [0.5, 64.0, 0.5], 1);
    tick(&mut fresh, &w, &mut s);
    tick(&mut fresh, &w, &mut s);
    assert_eq!(fresh.piglin_admiring_disabled, 0);
}

#[test]
fn guardian_beam_charges_and_fires() {
    let mut m = Mob::new(Species::Guardian, [0.5, 64.0, 0.5], 1);
    let target = 7;
    let mut started = false;
    for _ in 0..10 {
        let (start, _, _) = guardian_attack_tick(&mut m, true, 100.0, target);
        started |= start;
    }
    assert!(started);
    assert!(m.guardian_beam);
    assert_eq!(m.guardian_attack_time, 0);
    let mut hits = 0;
    for _ in 0..80 {
        let (_, hit, stop) = guardian_attack_tick(&mut m, true, 100.0, target);
        assert!(!stop);
        hits += i32::from(hit);
    }
    assert_eq!(hits, 1);
    assert!(!m.guardian_beam);
    assert_eq!(m.guardian_attack_time, -10);
    m.guardian_beam = true;
    let (_, _, stop) = guardian_attack_tick(&mut m, true, 9.0, target);
    assert!(stop, "ближе 3 блоков луч выключается");
    assert!(!m.guardian_beam);
}

#[test]
fn structure_mobs_data_matches_vanilla() {
    let cases = [
        (
            Species::Blaze,
            "minecraft:blaze",
            (0.6, 1.8),
            20.0,
            true,
            "minecraft:entities/blaze",
        ),
        (
            Species::WitherSkeleton,
            "minecraft:wither_skeleton",
            (0.7, 2.4),
            20.0,
            true,
            "minecraft:entities/wither_skeleton",
        ),
        (
            Species::MagmaCube,
            "minecraft:magma_cube",
            (0.52, 0.52),
            1.0,
            true,
            "minecraft:entities/magma_cube",
        ),
        (
            Species::Guardian,
            "minecraft:guardian",
            (0.85, 0.85),
            30.0,
            false,
            "minecraft:entities/guardian",
        ),
        (
            Species::ZombifiedPiglin,
            "minecraft:zombified_piglin",
            (0.6, 1.95),
            20.0,
            true,
            "minecraft:entities/zombified_piglin",
        ),
    ];
    for (species, name, size, health, fire_immune, loot) in cases {
        let info = species.info();
        assert_eq!(Species::from_name(name), Some(species));
        assert_eq!(info.name, name);
        assert_eq!(info.size, size);
        assert_eq!(info.max_health, health);
        assert_eq!(info.fire_immune, fire_immune);
        assert_eq!(info.category, Category::Monster);
        assert_eq!(info.loot, loot);
    }
    assert_eq!(Species::Blaze.attack_damage(), 6.0);
    assert_eq!(Species::Guardian.follow_range(), 16.0);
    assert_eq!(Species::WitherSkeleton.eye_height(), 2.1);
}

#[test]
fn magma_cube_uses_cube_stats_and_sounds() {
    let mut m = Mob::new(Species::MagmaCube, [0.5, 64.0, 0.5], 1);
    m.set_size(2, true);
    assert_eq!(m.max_health(), 4.0);
    assert_eq!(m.attack_damage(), 2.0);
    assert_eq!(m.size(), (1.04, 1.04));
    assert_eq!(m.volume(), 0.8);
    assert_eq!(m.sound("hurt"), "minecraft:entity.magma_cube.hurt");
    m.set_size(1, true);
    assert_eq!(m.sound("hurt"), "minecraft:entity.magma_cube.hurt_small");
    assert!(m.species.is_cube());
    assert!(!Species::Guardian.is_cube());
}

#[test]
fn structure_mob_goals_are_hostile() {
    let has = |s: Species, f: fn(&goals::Goal) -> bool| {
        goals::for_species(s).0.goals.iter().any(|g| f(&g.goal))
    };
    assert!(!has(Species::Blaze, |g| matches!(g, goals::Goal::Melee(_))));
    assert!(has(Species::WitherSkeleton, |g| matches!(
        g,
        goals::Goal::Melee(_)
    )));
    assert!(has(Species::MagmaCube, |g| matches!(
        g,
        goals::Goal::CubeAttack { .. }
    )));
    // У стража нет ближнего боя: только луч и прогулки (`RandomStrollGoal`).
    assert!(!has(Species::Guardian, |g| matches!(
        g,
        goals::Goal::Melee(_)
    )));
    assert!(has(Species::Guardian, |g| matches!(
        g,
        goals::Goal::Stroll {
            swim: false,
            interval: 80,
            ..
        }
    )));
    // Зомбифицированный пиглин нейтрален: целится только после удара.
    let (_, targets) = goals::for_species(Species::ZombifiedPiglin);
    assert_eq!(targets.goals.len(), 3);
    assert!(matches!(targets.goals[0].goal, goals::Goal::HurtBy { .. }));
}

#[test]
fn squid_species_data_and_water_navigation() {
    assert_eq!(Species::Squid.max_health(), 10.0);
    assert_eq!(Species::Squid.size(), (0.8, 0.8));
    assert_eq!(Species::Squid.speed(), 0.7);
    assert_eq!(Species::Squid.info().loot, "minecraft:entities/squid");
    let m = Mob::new(Species::Squid, [0.5, 64.0, 0.5], 1);
    assert!(matches!(m.nav.kind, path::NavKind::Water { .. }));
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let walk = walker(&m, &w, 2, true);
    assert_eq!(walk.malus(path::PathType::Water), 0.0);
}

/// Дельфин: данные вида, океанский спавн и `allowBreaching` в навигации.
#[test]
fn dolphin_species_data_and_breaching_navigation() {
    assert_eq!(Species::Dolphin.category(), Category::WaterCreature);
    assert_eq!(Species::Dolphin.max_health(), 10.0);
    assert_eq!(Species::Dolphin.size(), (0.9, 0.6));
    assert_eq!(Species::Dolphin.speed(), 1.2);
    assert_eq!(Species::Dolphin.info().loot, "minecraft:entities/dolphin");
    let m = Mob::new(Species::Dolphin, [0.5, 64.0, 0.5], 1);
    assert!(matches!(
        m.nav.kind,
        path::NavKind::Water { breaching: true }
    ));
}

/// Тропическая рыба: данные вида, водная навигация и имя для ведра/спавна.
#[test]
fn tropical_fish_species_data_and_water_navigation() {
    assert_eq!(
        Species::from_name("minecraft:tropical_fish"),
        Some(Species::TropicalFish)
    );
    assert_eq!(Species::TropicalFish.category(), Category::WaterAmbient);
    assert_eq!(Species::TropicalFish.max_health(), 3.0);
    assert_eq!(Species::TropicalFish.size(), (0.5, 0.4));
    assert_eq!(Species::TropicalFish.speed(), 0.7);
    assert_eq!(
        Species::TropicalFish.info().loot,
        "minecraft:entities/tropical_fish"
    );
    let m = Mob::new(Species::TropicalFish, [0.5, 64.0, 0.5], 1);
    assert!(matches!(
        m.nav.kind,
        path::NavKind::Water { breaching: false }
    ));
    assert_eq!(tropical_variant(3, 4, 5), 0x0300 | (4 << 16) | (5 << 24));
    assert_eq!(tropical_variant(0, 0, 0), 0);
    // `Pattern.STRIPEY`: крупная форма, второй узор.
    assert_eq!(tropical_variant(7, 0, 0), 0x0101);
}

/// Иглобрюх: данные вида, водная навигация и имя для ведра/спавна.
#[test]
fn pufferfish_species_data_and_water_navigation() {
    assert_eq!(
        Species::from_name("minecraft:pufferfish"),
        Some(Species::Pufferfish)
    );
    assert_eq!(Species::Pufferfish.category(), Category::WaterAmbient);
    assert_eq!(Species::Pufferfish.max_health(), 3.0);
    assert_eq!(Species::Pufferfish.size(), (0.7, 0.7));
    assert_eq!(Species::Pufferfish.speed(), 0.7);
    assert_eq!(
        Species::Pufferfish.info().loot,
        "minecraft:entities/pufferfish"
    );
    let m = Mob::new(Species::Pufferfish, [0.5, 64.0, 0.5], 1);
    assert!(matches!(
        m.nav.kind,
        path::NavKind::Water { breaching: false }
    ));
}

/// Аксолотль: данные вида, категория `axolotls` и амфибийная навигация.
#[test]
fn axolotl_species_data_and_amphibious_navigation() {
    assert_eq!(
        Species::from_name("minecraft:axolotl"),
        Some(Species::Axolotl)
    );
    assert_eq!(Species::Axolotl.category(), Category::Axolotls);
    assert!(Species::Axolotl.category().is_water());
    assert_eq!(Species::Axolotl.max_health(), 14.0);
    assert_eq!(Species::Axolotl.size(), (0.75, 0.42));
    assert_eq!(Species::Axolotl.speed(), 1.0);
    assert_eq!(Species::Axolotl.info().loot, "minecraft:entities/axolotl");
    let m = Mob::new(Species::Axolotl, [0.5, 64.0, 0.5], 1);
    assert!(matches!(m.nav.kind, path::NavKind::Amphibious));
}

#[test]
fn donkey_accepts_chest_only_when_tamed_and_bare() {
    let mut m = Mob::new(Species::Donkey, [0.5, 64.0, 0.5], 1);
    assert_eq!(
        Species::from_name("minecraft:donkey"),
        Some(Species::Donkey)
    );
    assert_eq!(Species::Donkey.size(), (1.396_484_4, 1.5));
    assert!(!accepts_donkey_chest(&m), "дикий осёл не берёт сундук");
    m.tamed = true;
    assert!(accepts_donkey_chest(&m));
    m.chested = true;
    assert!(!accepts_donkey_chest(&m), "второй сундук не надевается");
    m.chested = false;
    m.age = -24000;
    assert!(!accepts_donkey_chest(&m), "детёныш не берёт сундук");
}

#[test]
fn axolotl_play_dead_roll_matches_vanilla() {
    // 1/3 (nextInt(3) == 0), урон больше nextInt(3), удар не смертельный.
    assert!(axolotl_plays_dead(0, 0, 1.0, 10.0));
    assert!(axolotl_plays_dead(3, 1, 2.0, 10.0));
    assert!(!axolotl_plays_dead(1, 0, 1.0, 10.0));
    assert!(!axolotl_plays_dead(0, 2, 2.0, 10.0));
    assert!(!axolotl_plays_dead(0, 0, 10.0, 10.0));
}

#[test]
fn axolotl_dries_out_after_air_runs_out() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Axolotl, [0.5, 64.0, 0.5], 1);
    m.axolotl_air = -19;
    let before = m.health;
    let mut rnd = || 0.5;
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &sight,
        difficulty: 2,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    tick(&mut m, &w, &mut s);
    assert_eq!(m.axolotl_air, 0);
    assert_eq!(m.health, before - 2.0);
}

#[test]
fn axolotl_stays_still_while_playing_dead() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Axolotl, [0.5, 64.0, 0.5], 1);
    m.axolotl_play_dead = 2;
    let mut rnd = || 0.5;
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &sight,
        difficulty: 2,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    let pos = m.pos;
    tick(&mut m, &w, &mut s);
    assert_eq!(m.axolotl_play_dead, 1);
    assert_eq!(m.pos[0], pos[0]);
    assert_eq!(m.pos[2], pos[2]);
    tick(&mut m, &w, &mut s);
    assert_eq!(m.axolotl_play_dead, 0);
}

/// Иглобрюх раздувается у игрока и на контакте выдаёт `1 + puff` урона
/// и яд на `60 × puff` тиков.
#[test]
fn pufferfish_puffs_and_stings_nearby_player() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Pufferfish, [0.5, 64.5, 0.5], 1);
    let prey = [Prey {
        kind: crate::PreyKind::Other,
        uuid: 7,
        pos: [0.5, 64.5, 0.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    }];
    let mut rnd = || 0.5;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &prey,
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    tick(&mut m, &w, &mut s);
    assert_eq!(m.puff_state, 1);
    assert!(m.out.iter().any(|o| matches!(
        o,
        goals::Out::PufferSting {
            target: 7,
            damage,
            poison: 60
        } if *damage == 2.0
    )));
    for _ in 0..45 {
        tick(&mut m, &w, &mut s);
    }
    assert_eq!(m.puff_state, 2);
    assert!(m.out.iter().any(|o| matches!(
        o,
        goals::Out::PufferSting {
            target: 7,
            damage,
            poison: 120
        } if *damage == 3.0
    )));
}

/// Пчела собирает нектар у цветка и начинает цикл роста урожая.
#[test]
fn bee_collects_nectar_at_flower() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Bee, [0.5, 64.5, 0.5], 1);
    m.flower_target = Some([0, 64, 0]);
    let mut rnd = || 0.5;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    tick(&mut m, &w, &mut s);
    assert!(m.has_nectar);
    assert_eq!(m.crops_grown, 0);
    assert!(m.flower_target.is_none());
}

/// Пчела с нектаром возвращается в свой улей и входит в него.
#[test]
fn bee_returns_and_enters_hive() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Bee, [0.5, 64.5, 0.5], 1);
    m.has_nectar = true;
    m.hive_pos = Some([0, 64, 0]);
    let mut rnd = || 0.5;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    tick(&mut m, &w, &mut s);
    assert_eq!(m.enter_hive, Some([0, 64, 0]));
}

/// `Bee.customServerAiStep`: без жала пчела умирает примерно через 1200 тиков.
#[test]
fn bee_dies_after_sting() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Bee, [0.5, 66.0, 0.5], 1);
    m.has_stung = true;
    m.time_since_sting = 1199;
    let mut rnd = || 0.0;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    tick(&mut m, &w, &mut s);
    assert!(!m.alive(), "bee survived the stinger death roll");
}

/// Дельфин плывёт к цели-предмету (`Dolphin.ItemGoal`).
#[test]
fn dolphin_swims_to_item_target() {
    let shape = |p: [i32; 3]| if floor(p) { FULL } else { &[][..] };
    let water = |p: [i32; 3]| (64..=70).contains(&p[1]);
    let w = World {
        shape: &shape,
        water: &water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Dolphin, [0.5, 64.5, 0.5], 1);
    m.item_target = Some([5.0, 64.5, 0.5]);
    m.item_target_id = Some(1);
    let mut rnd = || 0.5;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    for _ in 0..80 {
        tick(&mut m, &w, &mut s);
    }
    assert!(m.pos[0] > 2.0, "dolphin did not chase item: {:?}", m.pos);
}

/// Дельфин даёт `Dolphin's Grace` только плывущему игроку в 16 блоках.
#[test]
fn dolphin_grace_only_for_swimming_player() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Dolphin, [0.5, 64.0, 0.5], 1);
    let swimmer = [Prey {
        kind: crate::PreyKind::Other,
        uuid: 7,
        pos: [2.5, 64.0, 0.5],
        swimming: true,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    }];
    let walker = [Prey {
        kind: crate::PreyKind::Other,
        uuid: 8,
        pos: [2.5, 64.0, 0.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    }];
    let mut rnd = || 0.5;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &swimmer,
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    tick(&mut m, &w, &mut s);
    assert!(
        m.out
            .iter()
            .any(|o| matches!(o, goals::Out::DolphinGrace { target: 7 }))
    );
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &walker,
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    tick(&mut m, &w, &mut s);
    assert!(
        !m.out
            .iter()
            .any(|o| matches!(o, goals::Out::DolphinGrace { .. }))
    );
}

/// `AgeableMob`-поле (16) шлётся только видам с детёнышем; иначе Bat
/// получает Boolean в `DATA_ID_FLAGS` и клиент падает.
#[test]
fn ageable_metadata_only_for_ageable_mobs() {
    assert!(!Species::Bat.is_ageable());
    assert!(!Species::IronGolem.is_ageable());
    assert!(Species::Bee.is_ageable());
    assert!(Species::Dolphin.is_ageable());
    assert!(Species::Squid.is_ageable());
}

/// `PotentialCalculator` и локальный лимит на игрока.
#[test]
fn spawn_potential_and_local_caps_match_vanilla() {
    let mut potential = SpawnPotential::default();
    assert_eq!(potential.energy([0, 0, 0], 1.0), 0.0);
    potential.add([0, 0, 0], 2.0);
    assert!(potential.energy([0, 0, 0], 1.0).is_infinite());
    assert!((potential.energy([4, 0, 0], 1.0) - 0.5).abs() < 1e-9);
    assert!((potential.energy([4, 0, 0], 2.0) - 1.0).abs() < 1e-9);

    assert!(local_cap_allows(&[69, 70], 70));
    assert!(!local_cap_allows(&[70, 70], 70));
    assert!(!local_cap_allows(&[10], 10));

    // Центр чанка (8, 8); 128 блоков — строго меньше.
    let players = [[8.0, 0.0, 8.0], [136.0, 0.0, 8.0], [135.0, 64.0, 8.0]];
    assert_eq!(players_near_chunk(&players, (0, 0)), vec![0, 2]);
}

#[test]
fn pick_entry_keeps_weights() {
    let e = [
        SpawnEntry {
            species: Some(Species::Zombie),
            weight: 95,
            min: 4,
            max: 4,
        },
        SpawnEntry {
            species: None,
            weight: 100,
            min: 4,
            max: 4,
        },
    ];
    assert_eq!(pick_entry(&e, 0.0).unwrap().species, Some(Species::Zombie));
    assert_eq!(
        pick_entry(&e, 94.0 / 195.0).unwrap().species,
        Some(Species::Zombie)
    );
    assert_eq!(pick_entry(&e, 96.0 / 195.0).unwrap().species, None);
    assert_eq!(pick_entry(&e, 0.99999).unwrap().species, None);
}

#[test]
fn structure_spawn_lookup_takes_matching_category() {
    let mut spawns = std::collections::HashMap::new();
    let witch = StructureSpawn {
        full_box: false,
        entries: vec![SpawnEntry {
            species: Some(Species::Witch),
            weight: 1,
            min: 1,
            max: 1,
        }],
    };
    spawns.insert(
        "minecraft:swamp_hut".to_owned(),
        std::collections::HashMap::from([("monster".to_owned(), witch)]),
    );
    let names = std::collections::HashSet::from(["minecraft:swamp_hut".to_owned()]);
    let empty = std::collections::HashSet::new();
    let found = structure_spawn_for(&names, &empty, &spawns, Category::Monster).unwrap();
    assert_eq!(found.entries[0].species, Some(Species::Witch));
    assert!(structure_spawn_for(&names, &empty, &spawns, Category::Creature).is_none());
    assert!(
        structure_spawn_for(
            &std::collections::HashSet::from(["minecraft:plains".to_owned()]),
            &empty,
            &spawns,
            Category::Monster
        )
        .is_none()
    );
    // `bounding_box: full` ищется по рамке старта, а не по кускам.
    let pillager = StructureSpawn {
        full_box: true,
        entries: vec![SpawnEntry {
            species: Some(Species::Pillager),
            weight: 1,
            min: 1,
            max: 1,
        }],
    };
    spawns.insert(
        "minecraft:pillager_outpost".to_owned(),
        std::collections::HashMap::from([("monster".to_owned(), pillager)]),
    );
    let outpost = std::collections::HashSet::from(["minecraft:pillager_outpost".to_owned()]);
    assert!(
        structure_spawn_for(&empty, &outpost, &spawns, Category::Monster).is_some(),
        "точка между кусками внутри полной рамки"
    );
    assert!(
        structure_spawn_for(&outpost, &empty, &spawns, Category::Monster).is_none(),
        "кусок без полной рамки не подходит для full"
    );
}

#[test]
fn spawn_space_checks() {
    let ground = |p: [i32; 3]| if p[1] < 64 { FULL } else { &[] as &[[f64; 6]] };
    assert!(box_free([0.5, 64.0, 0.5], 0.6, 1.95, &ground));
    assert!(!box_free([0.5, 63.5, 0.5], 0.6, 1.95, &ground));
    let low_ceiling = |p: [i32; 3]| {
        if p[1] < 64 || p[1] == 65 {
            FULL
        } else {
            &[] as &[[f64; 6]]
        }
    };
    assert!(!box_free([0.5, 64.0, 0.5], 0.6, 1.95, &low_ceiling));
    assert!(sturdy_top(FULL));
    assert!(!sturdy_top(&[[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]]));
    assert!(full_block(FULL));
    assert!(!full_block(&[[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]]));
    assert!(spawn_floor_forbidden("minecraft:oak_leaves"));
    assert!(spawn_floor_forbidden("minecraft:white_stained_glass"));
    assert!(!spawn_floor_forbidden("minecraft:stone"));
    assert!(spawn_cell_forbidden("minecraft:powered_rail"));
    assert!(!spawn_cell_forbidden("minecraft:short_grass"));
}

#[test]
fn zombie_name_round_trip() {
    assert_eq!(
        Species::from_name("minecraft:zombie"),
        Some(Species::Zombie)
    );
    assert_eq!(Species::Zombie.short(), "zombie");
    assert!(Species::Zombie.is_monster());
}

/// Прогон монстра `species` на мире `solid` против игрока в `at`.
/// Возвращает моба и события тиков (`Out`) с номерами тиков.
#[allow(clippy::too_many_arguments)]
fn monster_run(
    species: Species,
    from: [f64; 3],
    at: [f64; 3],
    solid: &dyn Fn([i32; 3]) -> bool,
    brightness: f32,
    difficulty: u8,
    rnd: &mut dyn FnMut() -> f64,
    ticks: usize,
) -> (Mob, Vec<(usize, Out)>) {
    monster_run_armed(
        species, from, at, solid, brightness, difficulty, rnd, ticks, None, false,
    )
}

/// `monster_run` с предметом в главной руке.
#[allow(clippy::too_many_arguments)]
fn monster_run_armed(
    species: Species,
    from: [f64; 3],
    at: [f64; 3],
    solid: &dyn Fn([i32; 3]) -> bool,
    brightness: f32,
    difficulty: u8,
    rnd: &mut dyn FnMut() -> f64,
    ticks: usize,
    hand: Option<Stack>,
    gold: bool,
) -> (Mob, Vec<(usize, Out)>) {
    let (shape, water) = flat_world(solid);
    let info = move |_: [i32; 3]| CellInfo {
        brightness,
        ..CellInfo::default()
    };
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: Some(&info),
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(species, from, 1);
    m.on_ground = true;
    m.equipment[0] = hand;
    let prey = [Prey {
        kind: crate::PreyKind::Player,
        uuid: 7,
        pos: at,
        swimming: false,
        gold,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    }];
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &prey,
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: rnd,
        prey: &prey,
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    let mut outs = Vec::new();
    for t in 0..ticks {
        let gone = tick(&mut m, &w, &mut s);
        outs.extend(m.out.iter().map(|o| (t, *o)));
        if gone {
            break;
        }
    }
    (m, outs)
}

/// `SwellGoal`: в двух блоках крипер встаёт, шипит один раз и через
/// `maxSwell` = 30 тиков набухания взрывается с мощностью 3.
#[test]
fn creeper_swells_and_explodes() {
    let mut rnd = || 0.05;
    let (m, outs) = monster_run(
        Species::Creeper,
        [0.5, 64.0, 0.5],
        [2.5, 64.0, 0.5],
        &floor,
        0.0,
        2,
        &mut rnd,
        100,
    );
    let primed: Vec<usize> = outs
        .iter()
        .filter(|(_, o)| *o == Out::Primed)
        .map(|(t, _)| *t)
        .collect();
    let boom: Vec<(usize, Out)> = outs
        .iter()
        .filter(|(_, o)| matches!(o, Out::Explode(_)))
        .copied()
        .collect();
    assert_eq!(primed.len(), 1, "{outs:?}");
    assert_eq!(boom.len(), 1, "{outs:?}");
    // Набухание считается в `Creeper.tick` до ИИ: шипение на тике после
    // `SwellGoal.tick`, взрыв ещё через 29.
    assert_eq!(boom[0].0 - primed[0], 29, "{outs:?}");
    assert_eq!(boom[0].1, Out::Explode(3.0));
    assert_eq!(m.swell, 30);
}

/// Без цели крипер сдувается; заряженный бахает вдвое сильнее.
#[test]
fn creeper_deflates_and_powered_doubles() {
    let mut m = Mob::new(Species::Creeper, [0.5, 64.0, 0.5], 1);
    m.swell = 10;
    let mut rnd = || 0.99;
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    for _ in 0..12 {
        assert!(!tick(&mut m, &w, &mut s));
    }
    assert_eq!(m.swell, 0);
    let mut c = Mob::new(Species::Creeper, [0.5, 64.0, 0.5], 1);
    c.powered = true;
    c.ignited = true;
    c.swell = 29;
    assert!(creeper_tick(&mut c));
    assert_eq!(c.out, vec![Out::Explode(6.0)]);
}

/// `Creeper.causeFallDamage`: `swell += (int)(fall * 1.5)`, но не выше
/// `maxSwell - 5`; не-криперы от падения не набухают.
#[test]
fn creeper_swells_from_fall_damage() {
    let mut c = Mob::new(Species::Creeper, [0.5, 64.0, 0.5], 1);
    creeper_fall_swell(&mut c, 10.0);
    assert_eq!(c.swell, 15);
    creeper_fall_swell(&mut c, 20.0);
    assert_eq!(c.swell, 25, "cap is maxSwell - 5");
    creeper_fall_swell(&mut c, 0.0);
    assert_eq!(c.swell, 25);
    let mut z = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
    creeper_fall_swell(&mut z, 10.0);
    assert_eq!(z.swell, 0);
}

/// `charged_creeper/*`: головы только у этих пяти видов.
#[test]
fn charged_creeper_heads_match_loot_tables() {
    assert_eq!(
        charged_creeper_head(Species::Creeper),
        Some("minecraft:creeper_head")
    );
    assert_eq!(
        charged_creeper_head(Species::Zombie),
        Some("minecraft:zombie_head")
    );
    assert_eq!(
        charged_creeper_head(Species::Skeleton),
        Some("minecraft:skeleton_skull")
    );
    assert_eq!(
        charged_creeper_head(Species::WitherSkeleton),
        Some("minecraft:wither_skeleton_skull")
    );
    assert_eq!(
        charged_creeper_head(Species::Piglin),
        Some("minecraft:piglin_head")
    );
    assert_eq!(charged_creeper_head(Species::Husk), None);
    assert_eq!(charged_creeper_head(Species::Cow), None);
}

/// `RangedBowAttackGoal`: натяжение 20 тиков, затем пауза 40 (20 на сложной).
#[test]
fn skeleton_shoots_at_bow_interval() {
    for (difficulty, period) in [(2u8, 60usize), (3, 40)] {
        let mut rnd = lcg(5);
        let (m, outs) = monster_run(
            Species::Skeleton,
            [0.5, 64.0, 0.5],
            [8.5, 64.0, 0.5],
            &floor,
            0.0,
            difficulty,
            &mut rnd,
            300,
        );
        let shots: Vec<usize> = outs
            .iter()
            .filter_map(|(t, o)| match o {
                Out::Shoot { target: 7, power } => {
                    assert_eq!(*power, 1.0);
                    Some(*t)
                }
                _ => None,
            })
            .collect();
        assert!(shots.len() >= 3, "{shots:?}");
        for pair in shots.windows(2) {
            assert_eq!(pair[1] - pair[0], period, "{difficulty}: {shots:?}");
        }
        assert!(m.aggressive);
    }
    assert_eq!(goals::bow_power(20), 1.0);
    assert!((goals::bow_power(10) - 0.41666666).abs() < 1e-6);
}

/// `RangedCrossbowAttackGoal`: разбойник с арбалетом в 6 блоках стоит,
/// заряжает 25 тиков, ждёт 20–39 и стреляет; без арбалета не стреляет.
#[test]
fn pillager_charges_and_fires_crossbow() {
    set_crossbow_item(Some(1));
    let mut rnd = lcg(3);
    let (m, outs) = monster_run_armed(
        Species::Pillager,
        [0.5, 64.0, 0.5],
        [6.5, 64.0, 0.5],
        &floor,
        0.0,
        2,
        &mut rnd,
        300,
        Some(Stack::new(1, 1)),
        false,
    );
    let shots: Vec<usize> = outs
        .iter()
        .filter_map(|(t, o)| matches!(o, Out::ShootCrossbow { target: 7 }).then_some(*t))
        .collect();
    assert!(shots.len() >= 3, "{shots:?}");
    for pair in shots.windows(2) {
        let gap = pair[1] - pair[0];
        assert!((45..=70).contains(&gap), "{shots:?}");
    }
    // Щелчки на 5-м и 13-м тиках из 25, затем готовый заряд.
    let pulls: Vec<_> = outs
        .iter()
        .filter_map(|(t, o)| match o {
            Out::Crossbow(pull) => Some((*t, *pull)),
            _ => None,
        })
        .take(3)
        .collect();
    let start = pulls[0].0;
    assert_eq!(
        pulls,
        [
            (start, goals::CrossbowPull::Start),
            (start + 8, goals::CrossbowPull::Middle),
            (start + 20, goals::CrossbowPull::Loaded),
        ]
    );
    assert!(shots[0] >= start + 40);
    assert!(m.aggressive);
    let mut rnd = lcg(3);
    let (_, outs) = monster_run(
        Species::Pillager,
        [0.5, 64.0, 0.5],
        [6.5, 64.0, 0.5],
        &floor,
        0.0,
        2,
        &mut rnd,
        300,
    );
    assert!(
        !outs
            .iter()
            .any(|(_, o)| matches!(o, Out::ShootCrossbow { .. }))
    );
}

/// Пиглин с арбалетом стреляет в игрока без золота и не трогает игрока
/// в золотой броне.
#[test]
fn piglin_spares_gold_wearers() {
    set_crossbow_item(Some(1));
    for (gold, shoots) in [(false, true), (true, false)] {
        let mut rnd = lcg(4);
        let (m, outs) = monster_run_armed(
            Species::Piglin,
            [0.5, 64.0, 0.5],
            [6.5, 64.0, 0.5],
            &floor,
            0.0,
            2,
            &mut rnd,
            200,
            Some(Stack::new(1, 1)),
            gold,
        );
        let fired = outs
            .iter()
            .any(|(_, o)| matches!(o, Out::ShootCrossbow { target: 7 }));
        assert_eq!(fired, shoots, "gold {gold}");
        assert_eq!(m.target.is_some(), shoots, "gold {gold}");
    }
}

/// Видя цель 20 тиков в 15 блоках, скелет встаёт и кружит боком.
#[test]
fn skeleton_strafes_in_range() {
    let mut rnd = lcg(9);
    let (m, _) = monster_run(
        Species::Skeleton,
        [0.5, 64.0, 0.5],
        [8.5, 64.0, 0.5],
        &floor,
        0.0,
        2,
        &mut rnd,
        60,
    );
    assert!(m.nav.is_done());
    assert!(m.xxa.abs() > 0.1, "xxa = {}", m.xxa);
    assert_eq!(m.pos[1], 64.0);
}

/// Паук, упёршись в стену, лезет вверх (`onClimbable`: 0.2 вверх) и
/// забирается на неё.
#[test]
fn spider_climbs_wall() {
    let wall = |p: [i32; 3]| p[1] < 64 || (p[0] >= 3 && p[1] < 68);
    let mut rnd = lcg(3);
    let (m, _) = monster_run(
        Species::Spider,
        [0.5, 64.0, 0.5],
        [6.5, 68.0, 0.5],
        &wall,
        0.0,
        2,
        &mut rnd,
        200,
    );
    assert!(m.pos[1] >= 68.0, "{:?}", m.pos);
    assert!(m.pos[0] > 3.0, "{:?}", m.pos);
}

/// Днём (яркость ≥ 0.5) паук не берёт цель, ночью — берёт.
#[test]
fn spider_neutral_in_light() {
    for (light, hunts) in [(1.0, false), (0.0, true)] {
        let mut rnd = || 0.05;
        let (m, _) = monster_run(
            Species::Spider,
            [0.5, 64.0, 0.5],
            [6.5, 64.0, 0.5],
            &floor,
            light,
            2,
            &mut rnd,
            20,
        );
        assert_eq!(m.target.is_some(), hunts, "яркость {light}");
    }
}

/// `LeapAtTargetGoal`: в 2–4 блоках от цели паук прыгает на 0.4 вверх и к ней.
#[test]
fn spider_leaps_at_target() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Spider, [0.5, 64.0, 0.5], 1);
    m.on_ground = true;
    m.target = Some(7);
    let prey = [Prey {
        kind: crate::PreyKind::Other,
        uuid: 7,
        pos: [3.5, 64.0, 0.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    }];
    let mut rnd = || 0.0;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &prey,
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &prey,
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    let y0 = m.pos[1];
    tick(&mut m, &w, &mut s);
    assert!(m.pos[1] > y0 + 0.3, "{:?}", m.pos);
    assert!(m.vel[0] > 0.2, "{:?}", m.vel);
}

#[test]
fn nautilus_water_path_and_attributes() {
    let shape = |p: [i32; 3]| if p[1] < 64 { FULL } else { &[][..] };
    let water = |p: [i32; 3]| (64..=70).contains(&p[1]);
    let w = World {
        shape: &shape,
        water: &water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    for (kind, cat, speed) in [
        (Species::Nautilus, Category::WaterCreature, 1.0),
        (
            Species::ZombieNautilus,
            Category::Monster,
            f64::from(1.1_f32),
        ),
    ] {
        assert_eq!(Species::from_name(kind.name()), Some(kind));
        assert_eq!(kind.category(), cat);
        assert_eq!(kind.max_health(), 15.0);
        assert_eq!(kind.attack_damage(), 3.0);
        assert_eq!(kind.speed(), speed);
        assert_eq!(kind.size(), (0.875, 0.95));
        assert_eq!(kind.is_undead(), kind == Species::ZombieNautilus);
        assert!(!kind.is_zombie_like());
        let mut m = Mob::new(kind, [0.5, 65.0, 0.5], 1);
        assert!(matches!(m.nav.kind, path::NavKind::Water { .. }));
        let walk = walker(&m, &w, 2, true);
        assert!(
            m.nav
                .path_to(&w, &walk, [5.0, 67.0, 0.5], 1, 16.0)
                .is_some()
        );
        knockback(&mut m, 1.0, 1.0, 0.0);
        assert!((m.vel[0] + 0.7).abs() < 1e-6);
        m.vel = [0.0; 3];
        travel(&mut m, 0.0, &w);
        assert_eq!(m.vel[1], 0.0);
    }
}

/// Треска (`WaterBoundPathNavigation`) плывёт по воде: путь строится,
/// `MoveControl` ведёт её вперёд, из воды она не выходит.
#[test]
fn cod_swims_along_water_path() {
    let shape = |p: [i32; 3]| if p[1] < 64 { FULL } else { &[][..] };
    let water = |p: [i32; 3]| (64..=70).contains(&p[1]);
    let w = World {
        shape: &shape,
        water: &water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Cod, [0.5, 65.0, 0.5], 1);
    m.on_ground = false;
    let walk = walker(&m, &w, 2, true);
    let found = m.nav.path_to(&w, &walk, [6.0, 66.0, 0.5], 1, 16.0);
    assert!(found.is_some(), "no water path");
    assert!(m.nav.move_to(&w, &walk, found, 1.0));
    let mut rnd = || 0.99;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    for _ in 0..200 {
        tick(&mut m, &w, &mut s);
        assert!(
            (64..=70).contains(&(m.pos[1].floor() as i32)),
            "left water: {:?}",
            m.pos
        );
    }
    assert!(m.pos[0] > 2.0, "did not swim: {:?}", m.pos);
}

/// `Allay.travel` — `travelFlying`: без активной цели аллей не падает.
#[test]
fn allay_flies_without_gravity_when_idle() {
    let floor = |p: [i32; 3]| p[1] < 64;
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Allay, [0.5, 70.0, 0.5], 1);
    m.no_gravity = false;
    for _ in 0..60 {
        travel(&mut m, 0.0, &w);
    }
    assert!(m.pos[1] > 69.0, "аллей упал без цели: {:?}", m.pos);
}

/// `PhantomMoveControl`: летит к `move_target` без гравитации
/// (`travelFlying`), разгоняется и не падает; флаг `NoGravity` не ставится.
#[test]
fn phantom_move_control_flies_to_target() {
    let shape = |p: [i32; 3]| if p[1] < 64 { FULL } else { &[][..] };
    let water = |_: [i32; 3]| false;
    let w = World {
        shape: &shape,
        water: &water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Phantom, [0.5, 68.5, 0.5], 1);
    m.on_ground = false;
    m.goals = Selector::default();
    m.targets = Selector::default();
    m.phantom_move_target = [12.5, 70.0, 0.5];
    let mut rnd = || 0.99;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    for _ in 0..200 {
        tick(&mut m, &w, &mut s);
        assert!((64.0..=72.0).contains(&m.pos[1]), "{:?}", m.pos);
    }
    assert!(!m.no_gravity, "Phantom не выставляет NoGravity");
    assert!(m.pos[0] > 10.0, "не долетел: {:?}", m.pos);
    // `PhantomMoveControl.tick`: при `horizontalCollision` разворот на
    // 180° и сброс `speed` к 0.1.
    let mut hit = Mob::new(Species::Phantom, [0.5, 70.0, 0.5], 1);
    hit.yaw = 10.0;
    hit.horizontal_collision = true;
    hit.phantom_speed = 1.8;
    path::move_control(&mut hit, &w, false);
    // Разворот на 180° (`10 + 180`), затем доворот к точке на 4°:
    // `wrapDegrees(190 + 90) = -80` → `-76`, `yRot = -166`.
    assert_eq!(hit.yaw, -166.0);
    // Разница 4° ≥ 3° — скорость подтягивается к 0.2 на 0.025.
    assert!((hit.phantom_speed - 0.125).abs() < 1e-6);
}

/// `Phantom.getDefaultDimensions`/`updatePhantomSizeInfo`: масштаб
/// `1 + 0.15·size`, урон `6 + size`, размер ограничен 0..=64.
#[test]
fn phantom_size_scales_dimensions_and_damage() {
    let mut m = Mob::new(Species::Phantom, [0.5, 64.0, 0.5], 1);
    assert_eq!(m.species.size(), (0.9, 0.5));
    assert!((m.attack_damage() - 6.0).abs() < 1e-6);
    m.set_phantom_size(2);
    let k = 1.3;
    assert!((m.size().0 - 0.9 * k).abs() < 1e-9);
    assert!((m.size().1 - 0.5 * k).abs() < 1e-9);
    assert!((m.eye_height() - 0.175 * k).abs() < 1e-9);
    assert!((m.attack_damage() - 8.0).abs() < 1e-6);
    m.set_phantom_size(-5);
    assert_eq!(m.phantom_size, 0);
    m.set_phantom_size(100);
    assert_eq!(m.phantom_size, 64);
    assert!((m.size().0 - 0.9 * (1.0 + 0.15 * 64.0)).abs() < 1e-9);
    assert!((m.attack_damage() - 70.0).abs() < 1e-6);
    assert!(Species::Phantom.burns_in_sun());
}

/// `PhantomSpawner`: DifficultyInstance без inhabitedTime/луны и
/// проверка клетки `NaturalSpawner.isValidEmptySpawnBlock` для фантома.
#[test]
fn phantom_spawner_difficulty_and_cell_rules() {
    assert_eq!(phantom_effective_difficulty(0, 1_000), 0.0);
    assert_eq!(phantom_effective_difficulty(1, 1_000), 0.75);
    assert_eq!(phantom_effective_difficulty(2, 1_000), 1.5);
    assert_eq!(phantom_effective_difficulty(3, 1_000), 2.25);
    assert_eq!(phantom_effective_difficulty(2, 72_000 + 1_440_000), 2.0);
    assert_eq!(phantom_effective_difficulty(3, 72_000 + 2_880_000), 3.0);
    assert!(phantom_spawn_cell_ok(
        "minecraft:air",
        false,
        false,
        false,
        false
    ));
    assert!(!phantom_spawn_cell_ok(
        "minecraft:stone",
        true,
        false,
        false,
        false
    ));
    assert!(!phantom_spawn_cell_ok(
        "minecraft:air",
        false,
        true,
        false,
        false
    ));
    assert!(!phantom_spawn_cell_ok(
        "minecraft:air",
        false,
        false,
        true,
        false
    ));
    assert!(!phantom_spawn_cell_ok(
        "minecraft:air",
        false,
        false,
        false,
        true
    ));
    assert!(!phantom_spawn_cell_ok(
        "minecraft:lava",
        false,
        false,
        false,
        false
    ));
    assert!(!phantom_spawn_cell_ok(
        "minecraft:sweet_berry_bush",
        false,
        false,
        false,
        false
    ));
    assert!(chunkwake_mechanics::redstone::is_signal_source(
        "minecraft:redstone_block"
    ));
    assert!(chunkwake_mechanics::redstone::is_signal_source(
        "minecraft:observer"
    ));
    assert!(!chunkwake_mechanics::redstone::is_signal_source(
        "minecraft:stone"
    ));
}

/// Утопленник ходит `AmphibiousPathNavigation`: вода дешевле суши,
/// проходимый блок — дороже, граница воды — посередине.
#[test]
fn drowned_uses_amphibious_navigation() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let m = Mob::new(Species::Drowned, [0.5, 64.0, 0.5], 1);
    assert!(matches!(m.nav.kind, path::NavKind::Amphibious));
    let walk = walker(&m, &w, 2, false);
    assert_eq!(walk.malus(path::PathType::Water), 0.0);
    assert_eq!(walk.malus(path::PathType::Walkable), 6.0);
    assert_eq!(walk.malus(path::PathType::WaterBorder), 4.0);
}

/// Пчела злится, летит к игроку и жалит (`strike`), после укуса злость
/// сбрасывается.
#[test]
fn bee_stings_target_and_anger_expires() {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Bee, [0.5, 66.0, 0.5], 1);
    assert!(matches!(m.nav.kind, path::NavKind::Fly));
    m.target = Some(7);
    m.anger_time = 400;
    let prey = [Prey {
        kind: crate::PreyKind::Other,
        uuid: 7,
        pos: [3.5, 66.0, 0.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    }];
    let mut rnd = || 0.5;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &prey,
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    let mut stung = false;
    for _ in 0..100 {
        tick(&mut m, &w, &mut s);
        if m.strike == Some(7) {
            stung = true;
            break;
        }
    }
    assert!(stung, "bee did not sting: {:?}", m.pos);
    assert!(m.no_gravity);
    assert!(m.pos[0] > 1.0, "bee did not fly: {:?}", m.pos);
    assert_eq!(m.anger_time, 0);
}

#[test]
fn strider_warm_blocks_prevent_suffocation() {
    use crate::goals::CellInfo;
    let shape = |_: [i32; 3]| &[] as &[[f64; 6]];
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell {
        kind: path::PathType::Open,
        flags: path::Cell::AIR,
    };
    let m = Mob::new(Species::Strider, [0.5, 64.0, 0.5], 1);
    let warm_info = |_: [i32; 3]| CellInfo {
        warm: true,
        ..CellInfo::default()
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: Some(&warm_info),
        surface: None,
        min_y: -64,
    };
    assert!(
        !strider_suffocating(&m, &w),
        "warm block must not suffocate"
    );
    let cold_info = |_: [i32; 3]| CellInfo::default();
    let cold = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: Some(&cold_info),
        surface: None,
        min_y: -64,
    };
    assert!(strider_suffocating(&m, &cold));
}

#[test]
fn strider_boost_roll_and_tick() {
    assert_eq!(strider_boost_total(0), STRIDER_BOOST_MIN);
    assert_eq!(strider_boost_total(560), STRIDER_BOOST_MAX);
    assert_eq!(strider_boost_total(561), STRIDER_BOOST_MIN);
    let mut m = Mob::new(Species::Pig, [0.0; 3], 1);
    m.strider_boosting = true;
    m.strider_boost = 140;
    // `boostTime++ > total`: 142-й вызов гасит рывок.
    for _ in 0..141 {
        m.tick_boost();
        assert!(m.strider_boosting);
    }
    m.tick_boost();
    assert!(!m.strider_boosting);
    assert_eq!(m.strider_boost, 0);
}

/// `Pig.getControllingPassenger`: нужны седло и удочка в руках седока.
#[test]
fn pig_obeys_only_a_rider_with_a_carrot_on_a_stick() {
    let mut m = Mob::new(Species::Pig, [0.0; 3], 1);
    m.ridden = true;
    m.horse_saddle = true;
    assert!(!m.steered());
    m.steer_held = true;
    assert!(m.steered());
    m.tick_steered(400.0, 30.0);
    assert_eq!((m.yaw, m.head_yaw, m.pitch), (40.0, 40.0, 15.0));
    assert!(Species::Pig.is_tempted("minecraft:carrot_on_a_stick"));
    assert!(!Species::Pig.is_food("minecraft:carrot_on_a_stick"));
    assert_eq!(
        food_on_a_stick("minecraft:carrot_on_a_stick"),
        Some((Species::Pig, 7))
    );
    // Лошадь без седла везёт, но не слушается.
    let mut horse = Mob::new(Species::Horse, [0.0; 3], 1);
    horse.ridden = true;
    assert!(!horse.steered());
    horse.horse_saddle = true;
    assert!(horse.steered());
}

#[test]
fn strider_walks_on_lava_and_floats() {
    let shape = |_: [i32; 3]| &[] as &[[f64; 6]];
    let water = |_: [i32; 3]| false;
    let cell = |p: [i32; 3]| {
        if p[1] <= 63 {
            path::Cell {
                kind: path::PathType::Lava,
                flags: 0,
            }
        } else {
            path::Cell {
                kind: path::PathType::Open,
                flags: path::Cell::AIR,
            }
        }
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Strider, [0.5, 63.2, 0.5], 1);
    assert_eq!(
        walker(&m, &w, 1, false).malus(path::PathType::Lava),
        0.0,
        "strider must path through lava"
    );
    strider_float(&mut m, &w, 63.2);
    assert_eq!((m.pos[1], m.vel[1], m.on_ground), (63.2, 0.05, false));
    strider_float(&mut m, &w, 63.6);
    assert!(m.on_ground);
    assert!((m.pos[1] - 63.5).abs() < 1e-9, "pos={:?}", m.pos);
}

#[test]
fn sniffer_remembers_up_to_twenty_positions() {
    let mut m = Mob::new(Species::Sniffer, [0.5, 64.0, 0.5], 1);
    for i in 0..25 {
        remember_sniff(&mut m, [i, 63, 0]);
    }
    assert_eq!(m.sniffer_explored.len(), 20);
    assert_eq!(m.sniffer_explored[0], [24, 63, 0]);
    assert!(!m.sniffer_explored.contains(&[0, 63, 0]));
    remember_sniff(&mut m, [24, 63, 0]);
    assert_eq!(m.sniffer_explored.len(), 20);
    assert_eq!(m.sniffer_explored[0], [24, 63, 0]);
}

#[test]
fn strider_settles_on_lava_surface() {
    let shape = |p: [i32; 3]| {
        if p[1] < 99 { FULL } else { &[] as &[[f64; 6]] }
    };
    let water = |_: [i32; 3]| false;
    let cell = |p: [i32; 3]| match p[1] {
        99 => path::Cell {
            kind: path::PathType::Lava,
            flags: 0,
        },
        y if y < 99 => path::Cell {
            kind: path::PathType::Blocked,
            flags: path::Cell::SOLID,
        },
        _ => path::Cell {
            kind: path::PathType::Open,
            flags: path::Cell::AIR | path::Cell::LAND,
        },
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Strider, [0.5, 100.0, 0.5], 1);
    let mut rnd = || 0.5;
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        items: &[],
        trusted_hurts: &[],
        sight: &sight,
        difficulty: 1,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
    };
    for _ in 0..40 {
        tick(&mut m, &w, &mut s);
    }
    assert!(m.alive(), "strider died in lava");
    assert!(
        (m.pos[1] - 99.5).abs() < 0.1,
        "strider did not settle on lava: {:?}",
        m.pos
    );
}

#[test]
fn sniffer_digs_after_cooldown() {
    use crate::goals::CellInfo;
    let shape = |p: [i32; 3]| {
        if p[1] < 64 { FULL } else { &[] as &[[f64; 6]] }
    };
    let water = |_: [i32; 3]| false;
    let cell = |p: [i32; 3]| {
        if p[1] < 64 {
            path::Cell {
                kind: path::PathType::Blocked,
                flags: path::Cell::SOLID,
            }
        } else {
            path::Cell {
                kind: path::PathType::Open,
                flags: path::Cell::AIR | path::Cell::LAND,
            }
        }
    };
    let info = |p: [i32; 3]| CellInfo {
        sniffable: p[1] == 63,
        ..CellInfo::default()
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: Some(&info),
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Sniffer, [0.5, 64.0, 0.5], 1);
    m.on_ground = true;
    let mut rnd = || 0.5;
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        items: &[],
        trusted_hurts: &[],
        sight: &sight,
        difficulty: 1,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
    };
    let mut dug = false;
    for _ in 0..600 {
        tick(&mut m, &w, &mut s);
        if m.out.iter().any(|o| matches!(o, Out::SnifferDig)) {
            dug = true;
            break;
        }
        m.out.clear();
    }
    assert!(dug, "sniffer did not dig: state={}", m.sniffer_state);
    m.out.clear();
    let mut happy = false;
    for _ in 0..120 {
        tick(&mut m, &w, &mut s);
        if m.sniffer_state == SNIFFER_FEELING_HAPPY {
            happy = true;
            break;
        }
        m.out.clear();
    }
    assert!(happy, "sniffer never felt happy: {}", m.sniffer_state);
    let mut dug_again = false;
    for _ in 0..600 {
        m.out.clear();
        tick(&mut m, &w, &mut s);
        if m.out.iter().any(|o| matches!(o, Out::SnifferDig)) {
            dug_again = true;
            break;
        }
    }
    assert!(!dug_again, "sniffer dug again inside the 8-minute cooldown");
}

#[test]
fn camel_sitting_dimensions_are_shorter() {
    let mut m = Mob::new(Species::Camel, [0.5, 64.0, 0.5], 1);
    m.camel_last_pose_tick = -1;
    let (w, h) = m.size();
    assert!(
        (w - 1.7).abs() < 1e-9 && (h - 0.945).abs() < 1e-9,
        "{w} {h}"
    );
    assert!((m.eye_height() - 0.845).abs() < 1e-9);
    m.age = -1;
    m.camel_last_pose_tick = 1;
    let (w, h) = m.size();
    assert!((w - 0.95).abs() < 1e-9 && (h - 1.4).abs() < 1e-9, "{w} {h}");
    assert!((m.eye_height() - 1.38).abs() < 1e-9);
    m.camel_last_pose_tick = -1;
    let (w, h) = m.size();
    assert!(
        (w - 0.95).abs() < 1e-9 && (h - 0.425).abs() < 1e-9,
        "{w} {h}"
    );
    assert!((m.eye_height() - 0.41).abs() < 1e-9);
}

#[test]
fn skeleton_trap_triggers_near_a_player_and_becomes_persistent() {
    let shape = |_: [i32; 3]| &[] as &[[f64; 6]];
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell {
        kind: path::PathType::Open,
        flags: path::Cell::AIR | path::Cell::LAND,
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::SkeletonHorse, [0.5, 64.0, 0.5], 1);
    m.skeleton_trap = true;
    let players = [Prey {
        kind: crate::PreyKind::Other,
        uuid: 7,
        pos: [4.5, 64.0, 0.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    }];
    let mut rnd = || 0.0;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &players,
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        items: &[],
        trusted_hurts: &[],
        sight: &|_, _| true,
        difficulty: 1,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
    };
    tick(&mut m, &w, &mut s);
    assert!(!m.skeleton_trap);
    assert!(m.tamed);
    assert!(m.persistent);
    assert!(m.out.iter().any(|o| matches!(o, Out::SkeletonTrap)));
}

#[test]
fn camel_has_two_ride_seats() {
    use crate::Species;
    assert_eq!(ride_seats(Species::Camel), 2);
    assert_eq!(ride_seats(Species::HappyGhast), 4);
    // Второго места у остальных верховых мобов нет.
    assert_eq!(ride_seats(Species::Horse), 1);
}

#[test]
fn camel_husk_species_rules() {
    use crate::Species;
    let s = Species::CamelHusk;
    assert_eq!(s.category(), Category::Monster);
    assert_eq!(s.size(), (1.7, 2.375));
    assert_eq!(s.eye_height(), 2.275);
    assert_eq!(s.max_health(), 32.0);
    assert!((s.speed() - 0.09).abs() < 1e-9);
    assert_eq!(s.follow_range(), 16.0);
    assert!(s.is_animal() && s.is_undead() && s.is_monster());
    assert!(s.is_food("minecraft:rabbit_foot"));
    assert!(!s.is_food("minecraft:cactus"));
    assert!(s.can_be_leashed());
    assert!(s.is_ageable());
    assert!(!s.can_age_lock());
    assert!(mount_can_equip_saddle(s));
    assert!(horse_can_be_ridden(s, false, false, false));
    assert!(horse_can_be_ridden(s, false, true, false));
    assert!(!horse_can_be_ridden(s, true, true, true));
    assert!(horse_can_mount(s, false, false, false));
    assert_eq!(ride_seats(s), 2);
    let mut m = Mob::new(s, [0.5, 64.0, 0.5], 1);
    m.age = BABY_AGE;
    assert!(!m.is_baby());
    assert!(!m.can_fall_in_love());
    m.camel_last_pose_tick = -1;
    let (w, h) = m.size();
    assert!((w - 1.7).abs() < 1e-9 && (h - 0.945).abs() < 1e-9);
    assert!((m.eye_height() - 0.845).abs() < 1e-9);
    m.camel_last_pose_tick = 5;
    assert!((m.size().1 - 2.375).abs() < 1e-9);
}

#[test]
fn fox_eats_food_from_mouth_after_wait() {
    use crate::{FOX_SLEEPING, FoxEat, Mob, Species};
    let mut m = Mob::new(Species::Fox, [0.5, 64.0, 0.5], 1);
    m.on_ground = true;
    m.fox_ticks_since_eaten = 600;
    assert_eq!(m.fox_eat_tick(true, 0.5), FoxEat::Finish);
    assert_eq!(m.fox_ticks_since_eaten, 0);

    m.fox_ticks_since_eaten = 561;
    assert_eq!(m.fox_eat_tick(true, 0.05), FoxEat::Sound);
    assert_eq!(m.fox_eat_tick(true, 0.5), FoxEat::None);

    m.fox_ticks_since_eaten = 600;
    m.target = Some(1);
    assert_eq!(m.fox_eat_tick(true, 0.5), FoxEat::None);
    m.target = None;
    m.on_ground = false;
    assert_eq!(m.fox_eat_tick(true, 0.5), FoxEat::None);
    m.on_ground = true;
    m.set_fox_flag(FOX_SLEEPING, true);
    assert_eq!(m.fox_eat_tick(true, 0.5), FoxEat::None);
    m.set_fox_flag(FOX_SLEEPING, false);
    assert_eq!(m.fox_eat_tick(false, 0.5), FoxEat::None);
}

/// `EntityAttachments`: наездник садится на точку скакуна, а не на макушку.
#[test]
fn riders_sit_on_vanilla_attachment_points() {
    let adult = |s| Mob::new(s, [0.0; 3], 1);
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let height = |mount: &Mob, rider: &Mob| {
        riding::seat(mount).0 - riding::sink(rider, Some(mount.size().0))
    };
    let zombie = adult(Species::Zombie);
    assert!(near(height(&adult(Species::Pig), &zombie), 0.16875));
    assert!(near(height(&adult(Species::Horse), &zombie), 0.74375));
    let skeleton = adult(Species::Skeleton);
    assert!(near(height(&adult(Species::Spider), &skeleton), 0.065));
    let mut baby = adult(Species::Zombie);
    baby.age = -1;
    assert!(near(height(&adult(Species::Chicken), &baby), 0.5125));
    assert!(near(riding::seat(&adult(Species::Chicken)).1, -0.1));
}

/// `Enderman.customServerAiStep`: днём под открытым небом цель держится
/// 600 тиков, потом эндермен бросает её и уходит.
#[test]
fn enderman_leaves_target_in_daylight() {
    let mut m = Mob::new(Species::Enderman, [0.0; 3], 1);
    m.tick_count = 700;
    m.target = Some(7);
    assert!(!m.enderman_shuns_sun(true, 1.0, true, 0.0), "цель новая");
    m.tick_count = 1299;
    assert!(!m.enderman_shuns_sun(true, 1.0, true, 0.0));
    m.tick_count = 1300;
    assert!(!m.enderman_shuns_sun(false, 1.0, true, 0.0), "ночь");
    assert!(!m.enderman_shuns_sun(true, 0.5, true, 0.0), "темно");
    assert!(!m.enderman_shuns_sun(true, 1.0, false, 0.0), "крыша");
    // Порог броска: (1.0 − 0.4) · 2 / 30 = 0.04.
    assert!(!m.enderman_shuns_sun(true, 1.0, true, 0.05));
    assert!(m.enderman_shuns_sun(true, 1.0, true, 0.03));
    assert_eq!(m.target, None);
}

#[test]
fn support_is_the_block_nearest_to_the_feet() {
    const BED: &[[f64; 6]] = &[[0.0, 0.1875, 0.0, 1.0, 0.5625, 1.0]];
    // Пол под одной клеткой и кровать над соседней.
    let shape = |c: [i32; 3]| match c {
        [0, 63, 0] => FULL,
        [2, 64, 0] => BED,
        _ => &[],
    };
    let w = World {
        shape: &shape,
        water: &|_| false,
        cell: None,
        info: None,
        surface: None,
        min_y: 0,
    };
    // Центр уже над пустотой, но край ещё держится.
    let edge = [1.2, 64.0, 0.5];
    assert_eq!(support(edge, 0.6, &w), Some([0, 63, 0]));
    assert_eq!(on_cell(edge, 0.6, 0.2, &w), [0, 63, 0]);
    // Стоящий на границе клеток лежит на кровати, а не рядом с ней.
    let bed = [2.0, 64.5625, 0.0];
    assert_eq!(support(bed, 0.6, &w), Some([2, 64, 0]));
    let border = [3.0, 64.5625, 1.0];
    assert_eq!(on_cell(border, 0.6, 0.2, &w), [2, 64, 0]);
    // В воздухе опоры нет: клетка под центром.
    let air = [1.5, 70.0, 0.5];
    assert_eq!(support(air, 0.6, &w), None);
    assert_eq!(on_cell(air, 0.6, 0.2, &w), [1, 69, 0]);
}

/// `Panda.Gene.getVariantFromGenes`: рецессивный ген проявляется только парой.
#[test]
fn recessive_panda_genes_need_a_pair() {
    assert_eq!(panda_variant(PANDA_WEAK, PANDA_LAZY), PANDA_NORMAL);
    assert_eq!(panda_variant(PANDA_BROWN, PANDA_BROWN), PANDA_BROWN);
    assert_eq!(panda_variant(PANDA_LAZY, PANDA_WEAK), PANDA_LAZY);
}

/// Прибавка `finalizeSpawn` множит дальность и видна как модификатор, а
/// круг «в NBT и обратно» её не удваивает.
#[test]
fn spawn_bonus_round_trips_through_attribute_states() {
    let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
    let base = m.follow_range();
    m.follow_bonus = 0.1;
    m.knock_bonus = 0.04;
    m.reinforcement_chance = 0.07;
    assert!((m.follow_range() - base * 1.1).abs() < 1e-9);
    let states = m.attr_states();
    let mut copy = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 2);
    copy.set_attr_states(states);
    assert!((copy.follow_range() - m.follow_range()).abs() < 1e-9);
    assert!((copy.knockback_resistance() - m.knockback_resistance()).abs() < 1e-9);
    assert_eq!(copy.reinforcement_chance, 0.07);
    assert_eq!(copy.attr_states().len(), m.attr_states().len());
    // Правка атрибута не теряет прибавку.
    copy.edit_attr("minecraft:follow_range", |s| s.base = Some(20.0));
    assert!((copy.follow_range() - 22.0).abs() < 1e-9);
}

/// `ZombieHorse.randomizeAttributes`: прыжок и скорость случайны и хранятся.
#[test]
fn zombie_horse_rolls_its_speed_and_jump() {
    for id in 0..50 {
        let m = Mob::new(Species::ZombieHorse, [0.5, 64.0, 0.5], id);
        assert!((0.5..=0.7).contains(&m.horse_jump), "{}", m.horse_jump);
        assert!(
            (0.213..=0.285).contains(&m.horse_speed),
            "{}",
            m.horse_speed
        );
        let mut copy = Mob::new(Species::ZombieHorse, [0.5, 64.0, 0.5], 99);
        copy.set_attr_states(m.attr_states());
        assert_eq!(
            (copy.horse_speed, copy.horse_jump),
            (m.horse_speed, m.horse_jump)
        );
    }
}

/// `AgeableMobGroupData.babySpawnChance` по видам; первый всегда взрослый.
#[test]
fn natural_groups_have_the_vanilla_share_of_babies() {
    for (species, chance) in [
        (Species::Cow, 0.05),
        (Species::Rabbit, 1.0),
        (Species::Panda, 0.2),
        (Species::Wolf, 0.0),
        (Species::Zombie, 0.0),
    ] {
        assert_eq!(group_baby_chance(species, 0), 0.0);
        assert_eq!(group_baby_chance(species, 1), chance, "{species:?}");
    }
    assert_eq!(group_baby_chance(Species::Fox, 1), 0.0);
    assert_eq!(group_baby_chance(Species::Fox, 2), 1.0);
}

/// Варианты появления: доли по биому, обычные рыбы — из списка ванили.
#[test]
fn spawn_variants_follow_the_vanilla_shares() {
    let count = |white, gold, id| {
        (0..100)
            .filter(|&r| rabbit_variant_for_spawn(r, white, gold) == id)
            .count()
    };
    assert_eq!([0, 2, 5].map(|id| count(false, false, id)), [50, 10, 40]);
    assert_eq!([1, 3].map(|id| count(true, false, id)), [80, 20]);
    assert_eq!(count(false, true, 4), 100);
    let salmon = |size| {
        (0..95)
            .filter(|&r| salmon_size_for_spawn(r) == size)
            .count()
    };
    assert_eq!(
        [SALMON_SMALL, SALMON_MEDIUM, SALMON_LARGE].map(salmon),
        [30, 50, 15]
    );
    let (fish, common) = tropical_for_spawn(0.5, 7);
    assert!(common && tropical_is_common(fish));
    assert!(!tropical_for_spawn(0.95, 7).1);
}

/// Луна входит в особую сложность: полнолуние опаснее новолуния.
#[test]
fn moon_raises_the_special_multiplier() {
    let day = |n: i64| cube::special_multiplier(3, 24_000 * n);
    assert!(day(64) > day(68));
    assert!((day(68) - (3.0f32 * 1.0 - 2.0) / 2.0).abs() < 0.02);
    assert_eq!(cube::special_multiplier(0, 24_000 * 64), 0.0);
}

/// `Frostbite`: ледяной шар летит с дистанции (на норме пауза 20–40 тиков по
/// расстоянию), вблизи — удары раз в 30 тиков.
#[test]
fn frostbite_throws_from_afar_and_strikes_slowly() {
    let run = |at: [f64; 3], throws: bool| {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            surface: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Frostbite, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        m.throws = throws;
        let prey = [Prey {
            kind: crate::PreyKind::Player,
            uuid: 7,
            pos: at,
            swimming: false,
            gold: false,
            sprinting: false,
            sneaking: false,
            species: None,
            baby: false,
            body: crate::Body::PLAYER,
        }];
        let mut rnd = lcg(4);
        let mut s = Senses {
            nautilus_targets: &[],
            level: &crate::PLAIN_LEVEL,
            team: None,
            players: &prey,
            untouchable: &[],
            grudges: &[],
            crowd: &[],
            rand: &mut rnd,
            prey: &prey,
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        let mut balls = Vec::new();
        let mut hits = Vec::new();
        for t in 0..400usize {
            tick(&mut m, &w, &mut s);
            m.pos = [0.5, 64.0, 0.5];
            if m.strike == Some(7) {
                hits.push(t);
            }
            if m.out
                .iter()
                .any(|o| matches!(o, Out::IceBall { target: 7 }))
            {
                balls.push(t);
            }
        }
        (balls, hits)
    };
    let (balls, hits) = run([8.5, 64.0, 0.5], true);
    assert!(balls.len() >= 5, "{balls:?}");
    assert!(hits.is_empty());
    let gaps: Vec<usize> = balls.windows(2).map(|p| p[1] - p[0]).collect();
    assert!(
        gaps.iter().all(|g| (20..=40).contains(g) && *g == gaps[0]),
        "{gaps:?}"
    );
    // Без шара в руке не бросает, вблизи бьёт.
    assert!(run([8.5, 64.0, 0.5], false).0.is_empty());
    let (balls, hits) = run([1.5, 64.0, 0.5], true);
    assert!(balls.is_empty(), "{balls:?}");
    assert!(hits.len() >= 5, "{hits:?}");
    assert!(hits.windows(2).all(|p| p[1] - p[0] == 30), "{hits:?}");
    assert_eq!(goals::ice_ball_interval(1), (60, 60));
    assert_eq!(goals::ice_ball_interval(3), (15, 30));
}

/// `active_effects` из NBT ваниль берёт без `canBeAffected`.
#[test]
fn saved_effects_skip_immunity() {
    use chunkwake_mechanics::survival::Effect;
    let mut zombie = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
    // Номер вне реестра: остальным тестам имя не мешает.
    set_effect_names([("minecraft:regeneration", 900)].into_iter());
    let regeneration = Effect::plain(900, 0, 100);
    zombie.add_effect(regeneration);
    assert!(!zombie.has_effect(900));
    zombie.load_effect(regeneration);
    assert!(zombie.has_effect(900));
}

/// Рыхлый снег держит упавшего на 0.9 блока, пока высота не сброшена.
#[test]
fn powder_snow_catches_a_long_fall() {
    let mut cow = Mob::new(Species::Cow, [0.5, 64.0 + f64::from(0.9f32), 0.5], 1);
    cow.on_ground = true;
    assert!(perched_on_snow(&cow, 6.0));
    assert!(!perched_on_snow(&cow, 0.0));
    cow.pos[1] = 64.8;
    assert!(!perched_on_snow(&cow, 6.0));
}

/// Прогон с произвольным видом уровня: игрок 7 стоит в `at`.
fn level_run(m: &mut Mob, level: &LevelView, at: [f64; 3], ticks: usize) -> Vec<Out> {
    let (shape, water) = flat_world(&floor);
    let w = World {
        shape: &*shape,
        water: &*water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let prey = [Prey {
        kind: crate::PreyKind::Player,
        uuid: 7,
        pos: at,
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    }];
    let mut rnd = lcg(11);
    let mut s = Senses {
        nautilus_targets: &[],
        level,
        team: None,
        players: &prey,
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        // Голем ищет в добыче только монстров.
        prey: if m.species == Species::IronGolem {
            &[]
        } else {
            &prey
        },
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    let mut outs = Vec::new();
    for _ in 0..ticks {
        tick(m, &w, &mut s);
        outs.append(&mut m.out);
    }
    outs
}

/// `DefendVillageTargetGoal`: голем бьёт того, кого невзлюбил житель рядом,
/// и не трогает остальных.
#[test]
fn golem_defends_villagers_from_offenders_only() {
    for (foes, angry) in [(vec![7u128], true), (Vec::new(), false)] {
        let level = LevelView {
            villagers: vec![VillagerView {
                pos: [3.5, 64.0, 0.5],
                wants_golem: false,
                foes,
            }],
            ..LevelView::default()
        };
        let mut m = Mob::new(Species::IronGolem, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        level_run(&mut m, &level, [5.5, 64.0, 3.5], 60);
        assert_eq!(m.target == Some(7), angry);
    }
}

/// `MoveBackToVillageGoal`: ушедший голем возвращается к деревне.
#[test]
fn golem_walks_back_to_the_village() {
    let level = LevelView {
        village_sections: vec![[0, 4, 0]],
        ..LevelView::default()
    };
    let mut m = Mob::new(Species::IronGolem, [70.5, 64.0, 8.5], 1);
    m.on_ground = true;
    level_run(&mut m, &level, [900.0, 64.0, 900.0], 1500);
    assert!(m.pos[0] < 50.0, "{:?}", m.pos);
}

/// `Mob.getNavigation`: скелет на пауке стреляет сам, а идёт под ним паук.
#[test]
fn skeleton_rider_shoots_and_drives_the_spider() {
    let target = [30.5, 64.0, 0.5];
    let mut spider = Mob::new(Species::Spider, [0.5, 64.0, 0.5], 1);
    spider.on_ground = true;
    let mut rider = Mob::new(Species::Skeleton, [0.5, 64.6, 0.5], 2);
    rider.passenger = true;
    assert!(riding::holds_reins(&rider, &spider));
    let mut shots = 0;
    for _ in 0..500 {
        riding::take_reins(&mut rider, &mut spider, -64, 2);
        rider.target = Some(7);
        for o in level_run(&mut rider, &PLAIN_LEVEL, target, 1) {
            shots += usize::from(matches!(o, Out::Shoot { target: 7, .. }));
        }
        level_run(&mut spider, &PLAIN_LEVEL, target, 1);
        riding::drop_reins(&mut rider, &mut spider);
        spider.led = false;
        assert_eq!(rider.pos[0], rider.pos[0].clamp(-1.0, 60.0));
        rider.pos = [spider.pos[0], spider.pos[1] + 0.6, spider.pos[2]];
    }
    assert!(shots >= 3, "{shots}");
    assert!(spider.pos[0] > 10.0, "{:?}", spider.pos);
    assert!(spider.nav.climber && !rider.nav.climber);
}

/// `Ravager.updateControlFlags`: рейдер на спине не мешает разорителю думать.
#[test]
fn who_holds_the_reins() {
    let mob = |s| Mob::new(s, [0.5, 64.0, 0.5], 1);
    for (rider, mount, led) in [
        (Species::Skeleton, Species::Spider, true),
        (Species::Zombie, Species::Chicken, true),
        (Species::Pillager, Species::Ravager, false),
        (Species::Zombie, Species::Ravager, true),
        (Species::Slime, Species::Spider, false),
    ] {
        assert_eq!(riding::holds_reins(&mob(rider), &mob(mount)), led);
    }
}

/// Визер против игрока в 12 блоках: средняя голова раз в 40 тиков, боковые
/// сами находят ту же цель, все три смотрят на неё.
#[test]
fn wither_uses_all_three_heads() {
    let mut m = Mob::new(Species::Wither, [0.5, 64.0, 0.5], 1);
    let outs = level_run(&mut m, &PLAIN_LEVEL, [12.5, 64.0, 0.5], 400);
    let shots = |n: u8| {
        outs.iter()
            .filter(|o| matches!(o, Out::ShootSkull { head, target: 7 } if *head == n))
            .count()
    };
    assert!((8..=10).contains(&shots(0)), "{}", shots(0));
    // Боковые: `40 + nextInt(20)` между выстрелами.
    for head in [1, 2] {
        assert!((6..=10).contains(&shots(head)), "{head}: {}", shots(head));
    }
    assert_eq!(m.wither_heads.as_ref().unwrap().targets, [Some(7); 3]);
    // Полный здоровья держится выше цели на пять блоков.
    assert!(m.pos[1] > 66.0, "{:?}", m.pos);
}

/// Без добычи боковые головы скучают и пускают синие черепа наугад.
#[test]
fn bored_wither_spits_blue_skulls() {
    let mut m = Mob::new(Species::Wither, [0.5, 64.0, 0.5], 1);
    let outs = level_run(&mut m, &PLAIN_LEVEL, [500.0, 64.0, 0.5], 1200);
    let mut spits = 0;
    for o in &outs {
        match o {
            Out::WitherSpit { head, to } => {
                assert!((1..=2).contains(head));
                assert!((to[1] - m.pos[1]).abs() < 20.0);
                spits += 1;
            }
            Out::ShootSkull { .. } => panic!("{o:?}"),
            _ => {}
        }
    }
    // 17 проверок по 10–19 тиков на голову.
    assert!((6..=14).contains(&spits), "{spits}");
}

/// Щит второй половины здоровья держит стрелы, но не снежки; удар злит.
#[test]
fn wither_shield_repels_arrows_only() {
    let shot = |name| Source::projectile([3.0, 64.0, 0.0], Some(7)).via(Some((5, name)));
    let mut m = Mob::new(Species::Wither, [0.5, 64.0, 0.5], 1);
    m.health = 100.0;
    assert_eq!(hurt(&mut m, 5.0, shot("minecraft:arrow"), 0.0), None);
    assert_eq!(hurt(&mut m, 5.0, shot("minecraft:ice_ball"), 0.0), None);
    assert_eq!(m.wither_break, 0);
    assert!(hurt(&mut m, 5.0, shot("minecraft:fireball"), 0.0).is_some());
    assert_eq!(m.wither_break, 20);
}

/// Море глубиной 63 (дно `y = 40`), справа с `x = 6` — берег вровень с водой.
fn sea_run(
    m: &mut Mob,
    target: Option<[f64; 3]>,
    day: bool,
    ticks: usize,
    seen: &mut dyn FnMut(&Mob),
) -> Vec<Out> {
    let solid = |p: [i32; 3]| p[1] <= 40 || (p[0] >= 6 && p[1] <= 62);
    let shape = move |p: [i32; 3]| -> &'static [[f64; 6]] {
        if solid(p) {
            &[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]]
        } else {
            &[]
        }
    };
    let water = move |p: [i32; 3]| !solid(p) && p[1] <= 62;
    let info = move |p: [i32; 3]| goals::CellInfo {
        water: water(p),
        air: !solid(p) && !water(p),
        ..Default::default()
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: None,
        info: Some(&info),
        surface: None,
        min_y: -64,
    };
    let prey: Vec<Prey> = target
        .map(|pos| Prey {
            kind: crate::PreyKind::Player,
            uuid: 7,
            pos,
            swimming: false,
            gold: false,
            sprinting: false,
            sneaking: false,
            species: None,
            baby: false,
            body: crate::Body::PLAYER,
        })
        .into_iter()
        .collect();
    let mut rnd = lcg(5);
    let mut s = Senses {
        nautilus_targets: &[],
        level: &LevelView::default(),
        team: None,
        players: &prey,
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &prey,
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: day,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    let mut outs = Vec::new();
    for _ in 0..ticks {
        m.eye_in_water = water(m.eye().map(|v| v.floor() as i32));
        tick(m, &w, &mut s);
        seen(m);
        outs.append(&mut m.out);
    }
    outs
}

/// `Drowned.addBehaviourGoals`: ночью всплывает и выходит на берег, днём нет.
#[test]
fn drowned_comes_ashore_at_night_only() {
    let mut night = Mob::new(Species::Drowned, [2.5, 45.0, 2.5], 3);
    let mut top = 45.0f64;
    let mut lay = false;
    sea_run(&mut night, None, false, 3000, &mut |m| {
        top = top.max(m.pos[1]);
        lay |= m.swims;
    });
    assert!(lay, "плывёт лёжа, пока ищет берег");
    assert!(top > 60.0, "всплыл до {top}");
    let mut day = Mob::new(Species::Drowned, [2.5, 41.0, 2.5], 3);
    let mut top = 41.0f64;
    sea_run(&mut day, None, true, 1500, &mut |m| top = top.max(m.pos[1]));
    assert!(top < 50.0, "днём остаётся у дна, а не на {top}");
}

/// `Drowned.okTarget`: днём сухой игрок не добыча, мокрый — добыча.
#[test]
fn drowned_ignores_dry_players_by_day() {
    let shore = [7.5, 63.0, 2.5];
    let picked = |at, day| {
        let mut m = Mob::new(Species::Drowned, [4.5, 60.0, 2.5], 3);
        let mut any = false;
        sea_run(&mut m, Some(at), day, 100, &mut |m| {
            any |= m.target == Some(7)
        });
        any
    };
    assert!(!picked(shore, true));
    assert!(picked(shore, false));
    assert!(picked([1.5, 60.0, 2.5], true));
}

/// `DrownedTridentAttackGoal`: броски раз в 40 тиков, только с трезубцем.
#[test]
fn drowned_throws_its_trident() {
    let throws = |armed| {
        let mut m = Mob::new(Species::Drowned, [0.5, 60.0, 0.5], 3);
        m.throws = armed;
        let outs = sea_run(&mut m, Some([4.5, 60.0, 0.5]), false, 200, &mut |_| {});
        outs.iter()
            .filter(|o| matches!(o, Out::ThrowTrident { target: 7 }))
            .count()
    };
    let n = throws(true);
    assert!((3..=5).contains(&n), "бросков {n}");
    assert_eq!(throws(false), 0);
}

/// Край в разрезе: плита на `y = 60` и подиум в центре до `y = 66`.
fn end_shape(p: [i32; 3]) -> &'static [[f64; 6]] {
    let podium = p[0].abs() <= 1 && p[2].abs() <= 1 && p[1] <= 66;
    if p[1] <= 60 || podium {
        &[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]]
    } else {
        &[]
    }
}

/// `ticks` тиков дракона в Крае; `seen` смотрит на него после каждого.
fn end_run(
    m: &mut Mob,
    player: Option<[f64; 3]>,
    ticks: usize,
    seen: &mut dyn FnMut(&Mob) -> bool,
) {
    let w = World {
        shape: &end_shape,
        water: &|_| false,
        cell: None,
        info: None,
        surface: None,
        min_y: 0,
    };
    let players: Vec<Prey> = player
        .map(|pos| Prey {
            kind: crate::PreyKind::Player,
            uuid: 7,
            pos,
            swimming: false,
            gold: false,
            sprinting: false,
            sneaking: false,
            species: None,
            baby: false,
            body: crate::Body::PLAYER,
        })
        .into_iter()
        .collect();
    let mut rnd = lcg(3);
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let mut s = dragon_senses(&players, &mut rnd, &sight);
    for _ in 0..ticks {
        tick(m, &w, &mut s);
        if seen(m) {
            break;
        }
    }
}

fn end_dragon(pos: [f64; 3], phase: u8) -> Mob {
    let mut m = Mob::new(Species::EnderDragon, pos, 1);
    m.dragon_phase = phase;
    m.dragon_crystals = 0;
    m
}

/// Без боя дракон висит (`DragonHoverPhase`).
#[test]
fn dragon_hovers_until_a_fight_starts() {
    let mut m = Mob::new(Species::EnderDragon, [0.5, 80.0, 0.5], 1);
    assert_eq!(m.dragon_phase, DRAGON_HOVERING);
    end_run(&mut m, Some([0.5, 61.0, 9.5]), 300, &mut |m| {
        assert_eq!(m.dragon_phase, DRAGON_HOVERING);
        assert!(
            dist2(m.pos, [0.5, 80.0, 0.5]) < 225.0,
            "уплыл в {:?}",
            m.pos
        );
        false
    });
}

/// `DragonHoldingPatternPhase`: с кристаллами облетает остров далеко от
/// центра, а спина (`yaw`) смотрит туда, куда он летит.
#[test]
fn dragon_circles_the_island() {
    let mut m = end_dragon([0.5, 128.0, 0.5], DRAGON_HOLDING);
    m.dragon_crystals = 10;
    let (mut quarters, mut far, mut backwards) = ([false; 4], 0.0f64, 0);
    let mut prev = m.pos;
    end_run(&mut m, None, 2500, &mut |m| {
        if m.dragon_phase == DRAGON_HOLDING {
            far = far.max(m.pos[0].hypot(m.pos[2]));
            quarters[usize::from(m.pos[0] > 0.0) * 2 + usize::from(m.pos[2] > 0.0)] = true;
            let yaw = f64::from(m.yaw).to_radians();
            let step = [m.pos[0] - prev[0], m.pos[2] - prev[2]];
            backwards += usize::from(yaw.sin() * step[0] - yaw.cos() * step[1] < 0.0);
        }
        prev = m.pos;
        false
    });
    assert_eq!(quarters, [true; 4]);
    assert!((40.0..90.0).contains(&far), "радиус {far}");
    assert!(backwards < 250, "летел задом {backwards} тиков");
}

/// Полный бой с игроком у подиума проходит через все фазы.
#[test]
fn dragon_goes_through_every_phase() {
    let mut seen = [false; 11];
    let (mut breaths, mut fireballs) = (0, 0);
    for player in [[4.5, 61.0, 4.5], [30.5, 61.0, 8.5]] {
        let mut m = end_dragon([0.5, 100.0, 0.5], DRAGON_HOLDING);
        end_run(&mut m, Some(player), 12_000, &mut |m| {
            seen[usize::from(m.dragon_phase)] = true;
            for o in &m.out {
                breaths += usize::from(matches!(o, Out::DragonBreathAt(_)));
                fireballs += usize::from(matches!(o, Out::DragonFireball { target: 7 }));
            }
            false
        });
    }
    assert_eq!(seen[..9], [true; 9], "фазы 0..=8");
    assert!(breaths > 0 && fireballs > 0, "{breaths} {fireballs}");
}

/// `handleKillingBlow`: 1 HP, `DYING`, полёт к подиуму и 200 тиков смерти.
#[test]
fn dragon_dies_over_the_podium() {
    let mut m = end_dragon([50.5, 90.0, 0.5], DRAGON_HOLDING);
    let blow = Source::at([0.0; 3], Some(7)).kind("minecraft:player_attack");
    assert_eq!(hurt(&mut m, 4000.0, blow, 0.0), Some(false));
    assert_eq!((m.dragon_phase, m.health), (DRAGON_DYING, 1.0));
    assert_eq!(hurt(&mut m, 4000.0, blow, 0.0), None);
    end_run(&mut m, None, 600, &mut |m| m.death_time > 0);
    assert_eq!(m.health, 0.0);
    assert!(dist2(m.pos, [0.5, 67.0, 0.5]) < 100.0, "умер в {:?}", m.pos);
    let y = m.pos[1];
    end_run(&mut m, None, 100, &mut |_| false);
    assert!((m.pos[1] - y - 10.0).abs() < 0.01, "поднимается по 0.1");
}

/// `EnderDragon.hurt`: тело берёт четверть удара, голова — весь; сидящего не
/// ранят стрелы, а четверть здоровья поднимает его в воздух.
#[test]
fn dragon_takes_blows_by_part_and_phase() {
    let blow = Source::at([0.0; 3], Some(7)).kind("minecraft:player_attack");
    let lost = |phase, head, src: Source| {
        let mut m = end_dragon([0.5, 70.0, 0.5], phase);
        m.dragon_head_hit = head;
        let _ = hurt(&mut m, 8.0, src, 0.0);
        200.0 - m.health
    };
    assert_eq!(lost(DRAGON_HOLDING, true, blow), 8.0);
    assert_eq!(lost(DRAGON_HOLDING, false, blow), 3.0);
    let arrow = Source::at([0.0; 3], Some(7)).kind("minecraft:arrow");
    assert_eq!(lost(DRAGON_HOLDING, true, arrow), 8.0);
    assert_eq!(lost(DRAGON_SITTING_SCANNING, true, arrow), 0.0);
    let golem = Source::at([0.0; 3], Some(9)).kind("minecraft:mob_attack");
    assert_eq!(lost(DRAGON_HOLDING, true, golem), 0.0);
    assert_eq!(
        lost(DRAGON_HOLDING, true, Source::of("minecraft:explosion")),
        8.0
    );

    let mut m = end_dragon([0.5, 70.0, 0.5], DRAGON_SITTING_SCANNING);
    for (hit, phase) in [(40.0, DRAGON_SITTING_SCANNING), (20.0, DRAGON_TAKEOFF)] {
        m.dragon_head_hit = true;
        m.invulnerable = 0;
        let _ = hurt(&mut m, hit, blow, 0.4);
        assert_eq!(m.dragon_phase, phase);
        assert_eq!(m.vel, [0.0; 3], "сидящего не толкнуть");
    }
}

/// `EnderDragon.tickPart`: голова в 6.5 блоках по курсу, хвост позади.
#[test]
fn dragon_parts_lie_along_the_body() {
    let mut m = Mob::new(Species::EnderDragon, [0.0, 80.0, 0.0], 1);
    m.yaw = 180.0;
    let p = dragon_parts(&m);
    let z = |i: usize| p[i].pos[2];
    assert!((z(DRAGON_HEAD) - 6.5).abs() < 0.01, "{:?}", p[0]);
    assert!((z(DRAGON_NECK) - 5.5).abs() < 0.01);
    assert!(z(3) < -3.0 && z(5) < z(4) && z(4) < z(3));
    let wings = DRAGON_WINGS.map(|i| p[i].pos[0]);
    assert!((wings[0] + wings[1]).abs() < 0.01 && wings[0].abs() > 4.4);
}

/// `xpReward` по классам ванили и прибавка за снаряжение.
#[test]
fn experience_matches_vanilla_classes() {
    for (species, want) in [
        (Species::Zombie, 5),
        (Species::Blaze, 10),
        (Species::Guardian, 10),
        (Species::Breeze, 10),
        (Species::Evoker, 10),
        (Species::Ravager, 20),
        (Species::PiglinBrute, 20),
        (Species::Wither, 50),
        (Species::Endermite, 3),
        (Species::Vex, 3),
        (Species::Creaking, 0),
        (Species::EnderDragon, 0),
        (Species::IronGolem, 0),
        (Species::Bat, 0),
        (Species::ZombieHorse, 1),
    ] {
        assert_eq!(species.xp(false, 0.0), want, "{species:?}");
    }
    assert_eq!(Species::Hoglin.xp(true, 0.0), 3);
    assert_eq!(Species::Piglin.xp(true, 0.0), 5);

    let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
    m.equipment = Default::default();
    assert_eq!(m.xp_reward(&mut || 0.99), 5);
    m.equipment[0] = Some(Stack::new(1, 1));
    m.equipment[4] = Some(Stack::new(2, 1));
    assert_eq!(m.xp_reward(&mut || 0.99), 11);
}

/// Стеклянный бассейн 9×9×9: как моб живёт в воде сам по себе.
/// `(высота над дном, скорость вдоль, доля стоянки)` за вторую половину.
fn pool(species: Species, seed: u64) -> (f64, f64, f64) {
    use rand::{Rng, SeedableRng};
    let inside = |p: [i32; 3]| (0..9).contains(&p[0]) && (0..9).contains(&p[2]);
    let wall = |p: [i32; 3]| !inside(p) && (-1..10).contains(&p[0]) && (-1..10).contains(&p[2]);
    let shape = |p: [i32; 3]| match p[1] {
        ..64 => FULL,
        64..77 if wall(p) => FULL,
        _ => &[][..],
    };
    let water = |p: [i32; 3]| inside(p) && (64..73).contains(&p[1]);
    // Стекло: ходить по нему можно, но точкой прогулки оно не станет.
    let cell = |p: [i32; 3]| match (water(p), shape(p).is_empty()) {
        (true, _) => path::Cell {
            kind: path::PathType::Water,
            flags: path::Cell::LAND,
        },
        (_, true) => path::Cell::AIR_CELL,
        // Вокруг бассейна — трава, как на стенде.
        _ if p[1] < 64 && !inside(p) && !wall(p) => path::Cell {
            kind: path::PathType::Blocked,
            flags: path::Cell::SOLID | path::Cell::RENDERS,
        },
        _ => path::Cell {
            kind: path::PathType::Blocked,
            flags: path::Cell::SOLID,
        },
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
    let mut m = Mob::new(species, [2.5, 68.0, 2.5], 1);
    let mut rnd = || rng.r#gen::<f64>();
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &[],
        tempters: &[],
        kin: &[],
        sight: &always_visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    let (mut high, mut far, mut still) = (0.0, 0.0, 0);
    let mut last = m.pos;
    for t in 1..=1200 {
        m.out.clear();
        m.no_action = 0;
        tick(&mut m, &w, &mut s);
        if t > 600 && t % 10 == 0 {
            let step = (m.pos[0] - last[0]).hypot(m.pos[2] - last[2]) * 2.0;
            high += m.pos[1] - 64.0;
            far += step;
            still += usize::from(step < 0.05);
        }
        if t % 10 == 0 {
            last = m.pos;
        }
    }
    (high / 60.0, far / 60.0, still as f64 / 60.0)
}

/// Средние по восьми бассейнам рядом с замером `vanilla_pool.py` у server.jar.
#[test]
fn pool_life_matches_vanilla() {
    let mean = |s: Species| {
        let runs: Vec<_> = (0..8).map(|i| pool(s, i)).collect();
        let of = |f: fn(&(f64, f64, f64)) -> f64| runs.iter().map(f).sum::<f64>() / 8.0;
        (of(|r| r.0), of(|r| r.1), of(|r| r.2))
    };
    // Рыба, дельфин, черепаха, наутилус и головастик живут в толще воды и не
    // стоят на месте.
    for (s, speed) in [
        (Species::Cod, 0.75),
        (Species::Salmon, 0.85),
        (Species::Tadpole, 1.02),
        (Species::Dolphin, 2.02),
        (Species::Turtle, 1.39),
        (Species::Nautilus, 1.08),
        (Species::Guardian, 0.85),
    ] {
        let (high, far, still) = mean(s);
        assert!((0.5..7.5).contains(&high), "{s:?}: высота {high}");
        assert!((speed * 0.4..speed * 2.2).contains(&far), "{s:?}: {far}");
        assert!(still < 0.65, "{s:?}: стоит {still}");
    }
    // Кто не умеет плавать, лежит на дне.
    for s in [
        Species::Zombie,
        Species::IronGolem,
        Species::SkeletonHorse,
        Species::Strider,
    ] {
        assert!(mean(s).0 < 0.2, "{s:?} не утонул");
    }
    // Звери всплывают и не бродят: стекло берега — не место для прогулки.
    for s in [Species::Cow, Species::Rabbit, Species::Enderman] {
        let (high, _, still) = mean(s);
        assert!(high > 7.0, "{s:?} не всплыл: {high}");
        assert!(still > 0.95, "{s:?} бродит");
    }
}

/// `Wolf.applyTamingSideEffects`: 40 здоровья ручному, 8 — дикому.
#[test]
fn taming_a_wolf_raises_its_health() {
    let mut m = Mob::new(Species::Wolf, [0.5, 64.0, 0.5], 1);
    assert_eq!(m.max_health(), 8.0);
    m.set_tame(true);
    assert_eq!((m.max_health(), m.health), (40.0, 40.0));
    m.set_tame(false);
    assert_eq!((m.max_health(), m.health), (8.0, 8.0));
    let mut cat = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 1);
    let before = cat.max_health();
    cat.set_tame(true);
    assert_eq!(cat.max_health(), before);
}

/// `/kill` не ждёт, пока пройдёт счётчик после прошлого удара.
#[test]
fn kill_ignores_the_hurt_cooldown() {
    let mut m = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
    let blow = |kind| Source::at([0.0, 64.0, 0.0], None).kind(kind);
    assert_eq!(
        hurt(&mut m, 1.0, blow("minecraft:mob_attack"), 0.0),
        Some(false)
    );
    assert_eq!(hurt(&mut m, 1.0, blow("minecraft:mob_attack"), 0.0), None);
    let dead = hurt(&mut m, f32::MAX, blow("minecraft:generic_kill"), 0.0);
    assert_eq!(dead, Some(true));
}

/// `AbstractHorse.createOffspringAttribute`.
#[test]
fn offspring_attribute_reflects_from_the_bounds() {
    let even = |a, b, rolls| offspring_attribute(a, b, 15.0, 30.0, rolls);
    assert_eq!(even(20.0, 24.0, [0.5; 3]), 22.0);
    // Разброс 4 + 0,15 * 15 * 2 = 8,5: при тройке единиц — плюс половина.
    assert_eq!(even(20.0, 24.0, [1.0; 3]), 26.25);
    // 30 + 2,25 отражается в 27,75, снизу так же.
    assert_eq!(even(30.0, 30.0, [1.0; 3]), 27.75);
    assert_eq!(even(15.0, 15.0, [0.0; 3]), 17.25);
}

#[test]
fn mixed_pairs_and_their_children() {
    use Species::*;
    assert!(can_mate(Horse, Donkey) && can_mate(Donkey, Horse));
    assert!(can_mate(Llama, TraderLlama));
    assert!(!can_mate(Cow, Mooshroom) && !can_mate(Mule, Horse));
    assert_eq!(offspring_species(Donkey, Horse), Mule);
    assert_eq!(offspring_species(Cow, Cow), Cow);
    assert!(can_be_baby(Cow) && can_be_baby(Zombie));
    assert!(!can_be_baby(Parrot) && !can_be_baby(Creeper));
}

/// `LivingEntity.getSoundVolume` тех, кто его переопределяет.
#[test]
fn quiet_and_loud_species() {
    assert_eq!(Species::Cow.volume(), 0.4);
    assert_eq!(Species::Bat.volume(), 0.1);
    assert_eq!(Species::Ghast.volume(), 5.0);
    assert_eq!(Species::Zombie.volume(), 1.0);
}

/// Меню каждого вида — тег `<вид>_food` из данных ванили.
#[test]
fn food_matches_vanilla_tags() {
    let Some(root) = std::env::var_os("CHUNKWAKE_DATA").map(std::path::PathBuf::from) else {
        return;
    };
    let read = |path: std::path::PathBuf| -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    let tags = root.join("data/minecraft/tags/item");
    let mut bad = Vec::new();
    let registries = read(root.join("reports/registries.json"));
    let items = registries["minecraft:item"]["entries"].as_object().unwrap();
    for (species, tag) in [
        (Species::Armadillo, "armadillo"),
        (Species::Axolotl, "axolotl"),
        (Species::Bee, "bee"),
        (Species::Camel, "camel"),
        (Species::CamelHusk, "camel_husk"),
        (Species::Cat, "cat"),
        (Species::Chicken, "chicken"),
        (Species::Cow, "cow"),
        (Species::Mooshroom, "cow"),
        (Species::Fox, "fox"),
        (Species::Frog, "frog"),
        (Species::Goat, "goat"),
        (Species::Hoglin, "hoglin"),
        (Species::Horse, "horse"),
        (Species::Donkey, "horse"),
        (Species::Llama, "llama"),
        (Species::TraderLlama, "llama"),
        (Species::Ocelot, "ocelot"),
        (Species::Panda, "panda"),
        (Species::Pig, "pig"),
        (Species::Rabbit, "rabbit"),
        (Species::Sheep, "sheep"),
        (Species::Sniffer, "sniffer"),
        (Species::Strider, "strider"),
        (Species::Turtle, "turtle"),
        (Species::Wolf, "wolf"),
        (Species::ZombieHorse, "zombie_horse"),
    ] {
        let mut want = std::collections::BTreeSet::new();
        let mut queue = vec![format!("{tag}_food")];
        while let Some(name) = queue.pop() {
            for v in read(tags.join(name + ".json"))["values"]
                .as_array()
                .unwrap()
            {
                let v = v.as_str().unwrap();
                match v.strip_prefix("#minecraft:") {
                    Some(inner) => queue.push(inner.to_owned()),
                    None => {
                        want.insert(v.to_owned());
                    }
                }
            }
        }
        for item in items.keys() {
            if species.is_food(item) != want.contains(item) {
                bad.push(format!("{species:?} {item}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

/// `Creaking.hurtServer`: пока цело сердце, крикун неуязвим и отдаёт удар
/// сердцу раз в восемь тиков; без сердца ранится даже под взглядом.
#[test]
fn creaking_hands_blows_to_its_heart() {
    let hit = || Source::at([1.0, 64.0, 0.0], Some(7)).kind("minecraft:player_attack");
    let struck = |m: &Mob| {
        let hits = m.out.iter();
        hits.filter(|o| matches!(o, goals::Out::CreakingStruck { by: Some(7) }))
            .count()
    };
    let mut m = Mob::new(Species::Creaking, [0.0, 64.0, 0.0], 1);
    m.creaking_home = Some([0, 63, 5]);
    m.tick_count = 100;
    let health = m.health;
    assert_eq!(hurt(&mut m, 1.0, hit(), KNOCKBACK), Some(false));
    assert_eq!(hurt(&mut m, 1.0, hit(), KNOCKBACK), None);
    m.tick_count += 8;
    assert_eq!(hurt(&mut m, 1.0, hit(), KNOCKBACK), Some(false));
    assert_eq!((m.health, struck(&m)), (health, 2));
    // Обидчика помнят пять секунд, потом среда крикуну нипочём.
    m.tick_count += 100;
    assert_eq!(hurt(&mut m, 1.0, Source::of("minecraft:lava"), 0.0), None);

    let mut m = Mob::new(Species::Creaking, [0.0, 64.0, 0.0], 1);
    m.creaking_observed = true;
    assert_eq!(hurt(&mut m, 1.0, hit(), KNOCKBACK), Some(true));
}

/// `GlowSquid.hurtServer` гасит свет на 100 тиков, `Squid.hurtServer`
/// пускает чернила, только если есть обидчик.
#[test]
fn hurt_squid_inks_and_glow_squid_goes_dark() {
    let inks = |m: &Mob| m.out.iter().any(|o| matches!(o, goals::Out::Ink));
    for (species, dark) in [(Species::Squid, 0), (Species::GlowSquid, 100)] {
        let mut m = Mob::new(species, [0.0; 3], 1);
        hurt(&mut m, 1.0, Source::of("minecraft:dry_out"), 0.0);
        assert!(!inks(&m), "{species:?}");
        assert_eq!(m.glow_dark, 0, "{species:?}: обидчика нет");
        let mut m = Mob::new(species, [0.0; 3], 1);
        hurt(&mut m, 1.0, Source::at([1.0, 0.0, 0.0], Some(7)), KNOCKBACK);
        assert!(inks(&m), "{species:?}");
        assert_eq!(m.glow_dark, dark);
    }
}

/// `Camel.isTamed` всегда `true`: призванный верблюд ест кактус и размножается.
#[test]
fn summoned_camel_falls_in_love() {
    let mut m = Mob::new(Species::Camel, [0.0; 3], 1);
    let meal = m.horse_eat("minecraft:cactus").expect("ест");
    assert!(meal.love && m.love == 600);
    assert!(m.horse_eat("minecraft:cactus").is_none(), "сыт и влюблён");
}

/// `Camel.getPassengerAttachmentPoint`: числа — из класса 26.4.1.
#[test]
fn camel_seats_sit_below_the_hump() {
    let mut m = Mob::new(Species::Camel, [0.5, 64.0, 0.5], 1);
    m.yaw = 0.0;
    let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1.0e-6);
    assert!(near(riding::seat_pos(&m, 0), [0.5, 66.0, 1.0]));
    assert!(near(riding::seat_pos(&m, 1), [0.5, 66.0, -0.2]));
    // Удар поднимает лежачего.
    m.camel_last_pose_tick = -5;
    assert!(riding::seat_pos(&m, 0)[1] < 65.0);
    hurt(
        &mut m,
        1.0,
        Source::at([1.0, 64.0, 0.5], Some(7)),
        KNOCKBACK,
    );
    assert_eq!(m.camel_last_pose_tick, 0);
}
