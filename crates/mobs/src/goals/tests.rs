//! Тесты целей.

use super::*;

#[test]
fn reduced_delay() {
    assert_eq!(reduced(0), 0);
    assert_eq!(reduced(1), 1);
    assert_eq!(reduced(10), 5);
    assert_eq!(reduced(60), 30);
    assert_eq!(reduced(79), 40);
}

#[test]
fn species_priorities_match_register_goals() {
    let pri = |s: Species| -> Vec<(u8, &'static str)> {
        for_species(s)
            .0
            .goals
            .iter()
            .map(|g| {
                (
                    g.priority,
                    match g.goal {
                        Goal::Float => "float",
                        Goal::Panic { .. } => "panic",
                        Goal::Breed { .. } => "breed",
                        Goal::Tempt { .. } => "tempt",
                        Goal::FollowParent { .. } => "follow",
                        Goal::EatBlock { .. } => "eat",
                        Goal::RandomStand { .. } => "stand",
                        Goal::FoxEatBerries { .. } => "fox_eat_berries",
                        Goal::FoxSearchForItems { .. } => "fox_search_items",
                        Goal::RabbitRaidGarden { .. } => "rabbit_raid_garden",
                        Goal::SilverfishMerge { .. } => "merge",
                        Goal::Stroll { .. } => "stroll",
                        Goal::Roam(_) => "roam",
                        Goal::LookAtPlayer { .. } => "look",
                        Goal::LookAround { .. } => "around",
                        Goal::Muse(_) => "muse",
                        Goal::Melee(_) => "melee",
                        Goal::Swell { .. } => "swell",
                        Goal::RangedBow(_) => "bow",
                        Goal::RangedCrossbow(_) => "crossbow",
                        Goal::Patrol { .. } => "patrol",
                        Goal::RestrictSun => "restrict_sun",
                        Goal::FleeSun { .. } => "flee_sun",
                        Goal::AvoidPlayer { .. } => "avoid_player",
                        Goal::AvoidKin { kind, .. } => match kind {
                            AvoidKind::Wolf | AvoidKind::WolfAll => "avoid_wolf",
                            AvoidKind::PolarBear => "avoid_polar_bear",
                            AvoidKind::Cat => "avoid_cat",
                            AvoidKind::Ocelot => "avoid_ocelot",
                            AvoidKind::Creaking => "avoid_creaking",
                            AvoidKind::Armadillo => "avoid_armadillo",
                            AvoidKind::Guardian => "avoid_guardian",
                            AvoidKind::Llama => "avoid_llama",
                            AvoidKind::Monster => "avoid_monster",
                        },
                        Goal::Spellcast => "spellcast",
                        Goal::NearestPrey { .. } => "nearest_prey",
                        Goal::DefendTrusted { .. } => "defend_trusted",
                        Goal::TraderDefend { .. } => "trader_defend",
                        Goal::OcelotAttack { .. } => "ocelot_attack",
                        Goal::GoatRam { .. } => "goat_ram",
                        Goal::LongJump(_) => "long_jump",
                        Goal::Croak { .. } => "croak",
                        Goal::Shore(_) => "shore",
                        Goal::PandaSneeze => "panda_sneeze",
                        Goal::FrogTongue { .. } => "frog_tongue",
                        Goal::SnifferDig { .. } => "sniffer_dig",
                        Goal::TurtleLayEgg { .. } => "turtle_lay_egg",
                        Goal::TurtleGoWater { .. } => "turtle_go_water",
                        Goal::TurtleGoHome { .. } => "turtle_go_home",
                        Goal::TurtleTravel { .. } => "turtle_travel",
                        Goal::AllayPickup { .. } => "allay_pickup",
                        Goal::AllayDeliver { .. } => "allay_deliver",
                        Goal::AllayFollow { .. } => "allay_follow",
                        Goal::StriderLava { .. } => "strider_lava",
                        Goal::RunCrazy { .. } => "crazy",
                        Goal::LlamaSpit { .. } => "llama_spit",
                        Goal::LlamaCaravan { .. } => "llama_caravan",
                        Goal::Leap { .. } => "leap",
                        Goal::HoldGround { .. } => "hold_ground",
                        Goal::CatRelax => "cat_relax",
                        Goal::CatSitOnBlock => "cat_sit_on_block",
                        Goal::CatLieOnBlock => "cat_lie_on_block",
                        Goal::CubeFloat => "cube_float",
                        Goal::CubeAttack { .. } => "cube_attack",
                        Goal::CubeRandomDir { .. } => "cube_direction",
                        Goal::CubeKeepJumping => "cube_jump",
                        Goal::FloatAround { .. } => "float_around",
                        Goal::GhastTempt { .. } => "ghast_tempt",
                        Goal::SulfurTempt { .. } => "sulfur_tempt",
                        Goal::SulfurSearch { .. } => "sulfur_search",
                        Goal::BreakDoor(_) => "break_door",
                        Goal::FollowOwner { .. } => "follow_owner",
                        Goal::ObtainBanner { .. } => "obtain_banner",
                        Goal::RaidPathfind { .. } => "raid_path",
                        Goal::RaidMoveVillage { .. } => "raid_village",
                        Goal::RaidCelebration => "raid_celebration",
                        Goal::Lob(_) => "lob",
                        Goal::HeadHome { .. } => "head_home",
                        Goal::PushDoor { .. } => "push_door",
                        Goal::Spear(_) => "spear",
                        Goal::Lance(_) => "lance",
                        Goal::Errand(ref e) => e.key(),
                        Goal::Fox(ref f) => f.key(),
                        Goal::Panda(ref p) => p.key(),
                        Goal::Visit(ref v) => v.key(),
                        Goal::Spell(ref s) => s.key(),
                        _ => "?",
                    },
                )
            })
            .collect()
    };
    assert_eq!(
        pri(Species::Cow),
        [
            (0, "float"),
            (1, "panic"),
            (2, "breed"),
            (3, "tempt"),
            (4, "follow"),
            (5, "stroll"),
            (6, "look"),
            (7, "around")
        ]
    );
    assert_eq!(
        pri(Species::Pig),
        [
            (0, "float"),
            (1, "panic"),
            (3, "breed"),
            (4, "tempt"),
            (5, "follow"),
            (6, "stroll"),
            (7, "look"),
            (8, "around")
        ]
    );
    assert_eq!(
        pri(Species::Sheep),
        [
            (0, "float"),
            (1, "panic"),
            (2, "breed"),
            (3, "tempt"),
            (4, "follow"),
            (5, "eat"),
            (6, "stroll"),
            (7, "look"),
            (8, "around")
        ]
    );
    assert_eq!(
        pri(Species::Ocelot),
        [
            (1, "float"),
            (3, "tempt"),
            (4, "avoid_player"),
            (7, "leap"),
            (8, "ocelot_attack"),
            (9, "breed"),
            (10, "stroll"),
            (11, "look")
        ]
    );
    assert_eq!(
        pri(Species::Fox),
        [
            (0, "float"),
            (0, "climb_on_top_of_powder_snow"),
            (1, "fox_faceplant"),
            (2, "panic"),
            (3, "breed"),
            (4, "avoid_player"),
            (4, "avoid_wolf"),
            (4, "avoid_polar_bear"),
            (5, "fox_stalk_prey"),
            (6, "fox_pounce"),
            (6, "fox_seek_shelter"),
            (7, "melee"),
            (7, "fox_sleep"),
            (8, "follow"),
            (9, "fox_stroll_through_village"),
            (10, "fox_eat_berries"),
            (10, "leap"),
            (11, "stroll"),
            (11, "fox_search_items"),
            (12, "look"),
            (13, "fox_perch_and_search")
        ]
    );
    assert_eq!(
        pri(Species::Goat),
        [
            (0, "float"),
            (1, "panic"),
            (1, "breed"),
            (2, "tempt"),
            (2, "goat_ram"),
            (2, "long_jump"),
            (3, "follow"),
            (4, "muse")
        ]
    );
    assert_eq!(
        pri(Species::Panda),
        [
            (0, "float"),
            (2, "panic"),
            (2, "breed"),
            (3, "melee"),
            (4, "tempt"),
            (6, "avoid_player"),
            (6, "avoid_monster"),
            (7, "panda_sit"),
            (8, "panda_lie_on_back"),
            (8, "panda_sneeze"),
            (9, "look"),
            (10, "around"),
            (12, "panda_roll"),
            (13, "follow"),
            (14, "stroll")
        ]
    );
    assert_eq!(
        pri(Species::Frog),
        [
            (1, "panic"),
            (1, "breed"),
            (2, "tempt"),
            (2, "frog_tongue"),
            (3, "long_jump"),
            (4, "shore"),
            (5, "croak"),
            (5, "stroll"),
            (6, "muse")
        ]
    );
    assert_eq!(
        pri(Species::Sniffer),
        [
            (0, "float"),
            (1, "panic"),
            (1, "breed"),
            (2, "tempt"),
            (2, "sniffer_dig"),
            (4, "muse")
        ]
    );
    assert_eq!(
        pri(Species::Strider),
        [
            (1, "panic"),
            (2, "breed"),
            (3, "tempt"),
            (4, "strider_lava"),
            (5, "follow"),
            (7, "stroll"),
            (8, "look"),
            (8, "around"),
            (9, "look_at_player")
        ]
    );
    assert_eq!(
        pri(Species::Turtle),
        [
            (0, "panic"),
            (1, "breed"),
            (1, "turtle_lay_egg"),
            (2, "tempt"),
            (3, "turtle_go_water"),
            (4, "turtle_go_home"),
            (7, "turtle_travel"),
            (8, "look"),
            (9, "stroll")
        ]
    );
    assert_eq!(
        pri(Species::Allay),
        [
            (0, "float"),
            (0, "panic"),
            (1, "allay_deliver"),
            (2, "allay_pickup"),
            (3, "allay_follow"),
            (4, "roam"),
            (5, "muse")
        ]
    );
    assert_eq!(
        pri(Species::Tadpole),
        [(1, "panic"), (3, "tempt"), (4, "stroll"), (6, "muse")]
    );
    assert_eq!(
        pri(Species::Camel),
        [
            (0, "float"),
            (1, "panic"),
            (1, "breed"),
            (2, "tempt"),
            (5, "follow"),
            (5, "muse")
        ]
    );
    assert_eq!(
        pri(Species::Horse),
        [
            (0, "float"),
            (1, "panic"),
            (2, "breed"),
            (3, "tempt"),
            (4, "follow"),
            (5, "eat"),
            (6, "stroll"),
            (7, "look"),
            (8, "around"),
            (9, "stand"),
            (1, "crazy")
        ]
    );
    assert_eq!(
        pri(Species::Mule),
        [
            (0, "float"),
            (1, "panic"),
            (3, "tempt"),
            (4, "follow"),
            (5, "eat"),
            (6, "stroll"),
            (7, "look"),
            (8, "around"),
            (9, "stand"),
            (1, "crazy")
        ]
    );
    assert_eq!(
        pri(Species::SkeletonHorse),
        [
            (4, "follow"),
            (6, "stroll"),
            (7, "look"),
            (8, "around"),
            (9, "stand")
        ]
    );
    assert_eq!(
        pri(Species::Llama),
        [
            (0, "float"),
            (3, "panic"),
            (2, "llama_caravan"),
            (3, "llama_spit"),
            (4, "breed"),
            (5, "tempt"),
            (6, "follow"),
            (7, "stroll"),
            (8, "look"),
            (9, "around"),
            (1, "crazy")
        ]
    );
    assert_eq!(
        pri(Species::Zombie),
        [
            (1, "break_door"),
            (2, "spear"),
            (3, "melee"),
            (4, "zombie_attack_turtle_egg"),
            (6, "move_through_village"),
            (7, "stroll"),
            (8, "look"),
            (8, "around")
        ]
    );
    assert_eq!(
        pri(Species::Creeper),
        [
            (1, "float"),
            (2, "swell"),
            (3, "avoid_ocelot"),
            (3, "avoid_cat"),
            (4, "melee"),
            (5, "stroll"),
            (6, "look"),
            (6, "around")
        ]
    );
    assert_eq!(
        pri(Species::Skeleton),
        [
            (2, "restrict_sun"),
            (3, "flee_sun"),
            (3, "avoid_wolf"),
            (4, "bow"),
            (4, "melee"),
            (5, "stroll"),
            (6, "look"),
            (6, "around")
        ]
    );
    assert_eq!(
        pri(Species::Spider),
        [
            (1, "float"),
            (2, "avoid_armadillo"),
            (3, "leap"),
            (4, "melee"),
            (5, "stroll"),
            (6, "look"),
            (6, "around")
        ]
    );
    assert_eq!(
        pri(Species::Slime),
        [
            (1, "cube_float"),
            (4, "cube_direction"),
            (5, "cube_jump"),
            (2, "cube_attack")
        ]
    );
    assert_eq!(
        pri(Species::Blaze),
        [(5, "head_home"), (7, "stroll"), (8, "look"), (8, "around")]
    );
    assert_eq!(pri(Species::Ghast), [(5, "float_around")]);
    assert_eq!(
        pri(Species::HappyGhast),
        [(3, "float"), (4, "ghast_tempt"), (5, "float_around")]
    );
    assert_eq!(
        pri(Species::Guardian),
        [
            (5, "head_home"),
            (7, "stroll"),
            (8, "look"),
            (8, "look_at_player"),
            (9, "around")
        ]
    );
    assert_eq!(
        pri(Species::Silverfish),
        [
            (1, "float"),
            (1, "climb_on_top_of_powder_snow"),
            (4, "melee"),
            (5, "merge")
        ]
    );
    assert_eq!(
        pri(Species::Endermite),
        [
            (1, "float"),
            (1, "climb_on_top_of_powder_snow"),
            (2, "melee"),
            (3, "stroll"),
            (7, "look"),
            (8, "around")
        ]
    );
}

/// Иллюзионист и эвокер: лук, каст, избегание крикинга и цели на игрока,
/// жителей и железного голема.
/// Иллюзионист, эвокер, разбойники, пауки и слизни: лук, каст,
/// избегание крикинга/броненосца и цели на игрока, жителей и големов.
#[test]
fn hostile_mob_goals_match_vanilla() {
    let kinds = |s: Species| -> Vec<(u8, PreyKind, bool, bool, i32)> {
        for_species(s)
            .1
            .goals
            .iter()
            .filter_map(|g| match &g.goal {
                Goal::NearestOfKind {
                    kind,
                    see,
                    day_neutral,
                    tg,
                    ..
                } => Some((g.priority, *kind, *see, *day_neutral, tg.unseen_memory)),
                _ => None,
            })
            .collect()
    };
    let avoid = |s: Species, kind: AvoidKind| {
        for_species(s).0.goals.iter().any(|g| {
            matches!(
                &g.goal,
                Goal::AvoidKin {
                    kind: k,
                    ..
                } if *k == kind
            )
        })
    };

    let (ill, ill_targets) = for_species(Species::Illusioner);
    assert!(
        ill.goals
            .iter()
            .any(|g| g.priority == 1 && g.goal == Goal::Spellcast)
    );
    assert!(avoid(Species::Illusioner, AvoidKind::Creaking));
    assert!(ill.goals.iter().any(|g| {
        g.priority == 6
            && matches!(
                &g.goal,
                Goal::RangedBow(b) if b.speed == 0.5 && b.fixed_interval == Some(20)
            )
    }));
    assert_eq!(
        kinds(Species::Illusioner),
        vec![
            (2, PreyKind::Player, true, false, 300),
            (3, PreyKind::Villager, false, false, 300),
            (3, PreyKind::IronGolem, false, false, 300),
        ]
    );
    assert!(matches!(ill_targets.goals[0].goal, Goal::HurtBy { .. }));

    let evoker = for_species(Species::Evoker);
    assert!(
        evoker
            .0
            .goals
            .iter()
            .any(|g| g.priority == 0 && matches!(&g.goal, Goal::Float))
    );
    assert!(
        evoker
            .0
            .goals
            .iter()
            .any(|g| g.priority == 1 && matches!(&g.goal, Goal::Spellcast))
    );
    assert!(
        evoker
            .0
            .goals
            .iter()
            .any(|g| g.priority == 2 && matches!(&g.goal, Goal::AvoidPlayer { .. }))
    );
    assert!(avoid(Species::Evoker, AvoidKind::Creaking));
    assert_eq!(
        kinds(Species::Evoker),
        vec![
            (2, PreyKind::Player, true, false, 300),
            (3, PreyKind::Villager, false, false, 300),
            (3, PreyKind::IronGolem, false, false, 60),
        ]
    );

    assert!(avoid(Species::Pillager, AvoidKind::Creaking));
    assert_eq!(
        kinds(Species::Pillager),
        vec![
            (2, PreyKind::Player, true, false, 60),
            (3, PreyKind::Villager, false, false, 60),
            (3, PreyKind::IronGolem, true, false, 60),
        ]
    );
    assert!(avoid(Species::Vindicator, AvoidKind::Creaking));
    assert_eq!(
        kinds(Species::Vindicator),
        vec![
            (2, PreyKind::Player, true, false, 60),
            (3, PreyKind::Villager, true, false, 60),
            (3, PreyKind::IronGolem, true, false, 60),
            (4, PreyKind::Any, true, false, 60),
        ]
    );
    assert_eq!(
        kinds(Species::Ravager),
        vec![
            (3, PreyKind::Player, true, false, 60),
            (4, PreyKind::Villager, true, false, 60),
            (4, PreyKind::IronGolem, true, false, 60),
        ]
    );

    assert!(avoid(Species::Spider, AvoidKind::Armadillo));
    assert!(avoid(Species::CaveSpider, AvoidKind::Armadillo));
    assert_eq!(
        kinds(Species::Spider),
        vec![
            (2, PreyKind::Player, true, true, 60),
            (3, PreyKind::IronGolem, true, true, 60),
        ]
    );
    assert_eq!(
        kinds(Species::Slime),
        vec![
            (1, PreyKind::Player, true, false, 60),
            (3, PreyKind::IronGolem, true, false, 60),
        ]
    );
    assert_eq!(
        kinds(Species::MagmaCube),
        vec![
            (1, PreyKind::Player, true, false, 60),
            (3, PreyKind::IronGolem, true, false, 60),
        ]
    );
    assert_eq!(
        kinds(Species::Piglin),
        vec![
            (2, PreyKind::Other, true, false, 60),
            (3, PreyKind::Player, true, false, 60),
        ]
    );
    assert_eq!(
        kinds(Species::Shulker),
        vec![(3, PreyKind::Enemy, true, false, 60)]
    );
    assert!(
        for_species(Species::Piglin)
            .1
            .goals
            .iter()
            .any(|g| g.priority == 4 && matches!(&g.goal, Goal::HuntHoglin { .. }))
    );
}

#[test]
fn fox_defends_trusted_player() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell {
        kind: path::PathType::Open,
        flags: path::Cell::RENDERS,
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let trusted = 7u128;
    let attacker = 9u128;
    let hurts = [crate::TrustedHurt {
        trusted,
        attacker: Prey {
            kind: crate::PreyKind::Other,
            uuid: attacker,
            pos: [2.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
            sneaking: false,
            species: None,
            baby: false,
            body: crate::Body::PLAYER,
        },
        at: 42,
        dealt: false,
        tame: false,
        owner: None,
    }];
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    for trusted_ok in [true, false] {
        let mut m = Mob::new(Species::Fox, [0.5, 64.0, 0.5], 1);
        if trusted_ok {
            m.fox_trust(trusted);
        }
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
            items: &[],
            trusted_hurts: &hurts,
            sight: &sight,
            difficulty: 1,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::DefendTrusted {
            dealt: false,
            target: None,
            timestamp: 0,
            tg: TargetState::default(),
        };
        assert_eq!(can_use(&mut g, &mut m, &mut c), trusted_ok);
        if trusted_ok {
            start(&mut g, &mut m, &mut c);
            assert_eq!(m.target, Some(attacker));
            assert!(m.fox_flag(crate::FOX_DEFENDING));
        }
    }
}

#[test]
fn trader_llama_defends_its_wandering_trader() {
    let shape = |_: [i32; 3]| crate::FULL;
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
    let trader = 7u128;
    let attacker = 9u128;
    let hurts = [crate::TrustedHurt {
        trusted: trader,
        attacker: Prey {
            kind: crate::PreyKind::Other,
            uuid: attacker,
            pos: [2.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
            sneaking: false,
            species: None,
            baby: false,
            body: crate::Body::PLAYER,
        },
        at: 42,
        dealt: false,
        tame: false,
        owner: None,
    }];
    let sight = |_: [f64; 3], _: [f64; 3]| true;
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
        items: &[],
        trusted_hurts: &hurts,
        sight: &sight,
        difficulty: 1,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
    };
    let mut c = Ctx { w: &w, s: &mut s };
    let leashed = |species: Species| {
        let mut m = Mob::new(species, [0.5, 64.0, 0.5], 1);
        m.leash = Some(chunkwake_mechanics::leash::Leash::to(
            chunkwake_mechanics::leash::LeashHolder::Entity(uuid::Uuid::from_u128(trader)),
        ));
        m
    };
    let mut g = Goal::TraderDefend {
        target: None,
        timestamp: 0,
        tg: TargetState::default(),
    };
    let mut m = leashed(Species::TraderLlama);
    assert!(can_use(&mut g, &mut m, &mut c));
    start(&mut g, &mut m, &mut c);
    assert_eq!(m.target, Some(attacker));
    // Тот же удар повторно цель не включает.
    assert!(!can_use(&mut g, &mut m, &mut c));
    // Без поводка или обычной ламе защита торговца недоступна.
    let mut free = Goal::TraderDefend {
        target: None,
        timestamp: 0,
        tg: TargetState::default(),
    };
    let mut m = Mob::new(Species::TraderLlama, [0.5, 64.0, 0.5], 1);
    assert!(!can_use(&mut free, &mut m, &mut c));
    let mut plain = Goal::TraderDefend {
        target: None,
        timestamp: 0,
        tg: TargetState::default(),
    };
    let mut m = leashed(Species::Llama);
    assert!(!can_use(&mut plain, &mut m, &mut c));
}

#[test]
fn llama_joins_a_caravan_tail_or_a_leashed_head() {
    let shape = |_: [i32; 3]| crate::FULL;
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
    let llama = |id: i32, x: f64, leashed: bool, head: Option<i32>, tail: bool| Kin {
        hunted_recently: false,
        school_leader: None,
        school_size: 1,
        armadillo_scared: false,
        id,
        species: Species::Llama,
        pos: [x, 64.0, 0.5],
        age: 0,
        in_love: false,
        panicking: false,
        tamed: false,
        leashed,
        caravan_head: head,
        caravan_tail: tail,
    };
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let run = |kin: &[Kin], leash: bool| {
        let mut m = Mob::new(Species::Llama, [0.5, 64.0, 0.5], 1);
        if leash {
            m.leash = Some(chunkwake_mechanics::leash::Leash::to(
                chunkwake_mechanics::leash::LeashHolder::Knot([0, 64, 0]),
            ));
        }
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
            kin,
            items: &[],
            trusted_hurts: &[],
            sight: &sight,
            difficulty: 1,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::LlamaCaravan {
            speed: 2.1,
            dist_check: 0,
        };
        (can_use(&mut g, &mut m, &mut c), m)
    };
    // Одинокая лама на поводке становится головой каравана.
    let solo = [
        llama(1, 0.5, false, None, false),
        llama(2, 6.5, true, None, false),
    ];
    let (ok, m) = run(&solo, false);
    assert!(ok);
    assert_eq!(m.caravan_head, Some(2));
    assert!(
        m.out
            .iter()
            .any(|o| matches!(o, Out::LlamaJoinCaravan { head: 2 }))
    );
    // Лама на поводке сама в караван не встаёт.
    assert!(!run(&solo, true).0);
    // Второй хвост идёт за первым, а не за головой.
    let chain = [
        llama(1, 0.5, false, None, false),
        llama(2, 6.5, false, Some(3), false),
        llama(3, 12.5, true, None, true),
    ];
    let (ok, m) = run(&chain, false);
    assert!(ok);
    assert_eq!(m.caravan_head, Some(2));
    // Ближе двух блоков караван не образуется.
    let close = [
        llama(1, 0.5, false, None, false),
        llama(2, 1.5, true, None, false),
    ];
    assert!(!run(&close, false).0);
}

#[test]
fn rabbit_raids_carrot_garden() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell {
        kind: path::PathType::Open,
        flags: path::Cell::RENDERS,
    };
    let carrot = [0, 64, 2];
    let info = move |p: [i32; 3]| CellInfo {
        carrot_age: (p == carrot).then_some(7),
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
    let mut m = Mob::new(Species::Rabbit, [0.5, 64.0, 1.9], 1);
    m.more_carrot_ticks = 0;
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
        items: &[],
        trusted_hurts: &[],
        sight: &|_: [f64; 3], _: [f64; 3]| true,
        difficulty: 1,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
    };
    let mut c = Ctx { w: &w, s: &mut s };
    let mut g = Goal::RabbitRaidGarden {
        target: None,
        next_start: 0,
        try_ticks: 0,
        max_stay: 0,
        can_raid: false,
    };
    assert!(can_use(&mut g, &mut m, &mut c));
    start(&mut g, &mut m, &mut c);
    let mut raided = None;
    for _ in 0..20 {
        tick(&mut g, &mut m, &mut c);
        if let Some(Out::RabbitRaid { pos, age }) =
            m.out.iter().find(|o| matches!(o, Out::RabbitRaid { .. }))
        {
            raided = Some((*pos, *age));
            break;
        }
    }
    assert_eq!(raided, Some((carrot, Some(6))));
    assert_eq!(m.more_carrot_ticks, 40);
}

#[test]
fn fox_searches_for_items_with_empty_mouth() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell {
        kind: path::PathType::Open,
        flags: path::Cell::RENDERS,
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let items = [crate::GroundItem {
        id: 7,
        pos: [0.5, 64.0, 3.5],
        item: 1,
        count: 1,
        pickup_delay: 0,
        ominous_banner: false,
        swallowable: false,
        loved: false,
    }];
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    for occupied in [false, true] {
        let mut m = Mob::new(Species::Fox, [0.5, 64.0, 0.5], 1);
        if occupied {
            m.equipment[0] = Some(chunkwake_protocol::inventory::Stack::new(1, 1));
        }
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
            items: &items,
            trusted_hurts: &[],
            sight: &sight,
            difficulty: 1,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::FoxSearchForItems { target: None };
        assert_eq!(can_use(&mut g, &mut m, &mut c), !occupied);
        if !occupied {
            assert_eq!(g, Goal::FoxSearchForItems { target: Some(7) });
        }
    }
}

#[test]
fn allay_seeks_only_matching_item_while_holding() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell {
        kind: path::PathType::Open,
        flags: path::Cell::RENDERS,
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let items = [
        crate::GroundItem {
            id: 7,
            pos: [0.5, 64.0, 3.5],
            item: 1,
            count: 5,
            pickup_delay: 0,
            ominous_banner: false,
            swallowable: false,
            loved: false,
        },
        crate::GroundItem {
            id: 8,
            pos: [0.5, 64.0, 4.5],
            item: 2,
            count: 5,
            pickup_delay: 0,
            ominous_banner: false,
            swallowable: false,
            loved: false,
        },
    ];
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let check = |held: Option<chunkwake_protocol::inventory::Stack>, griefing, dancing| {
        let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
        m.equipment[0] = held;
        m.allay_dancing = dancing;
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
            items: &items,
            trusted_hurts: &[],
            sight: &sight,
            difficulty: 1,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: griefing,
            jump_boost: None,
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::AllayPickup {
            target: None,
            to: [0.0; 3],
        };
        let ok = can_use(&mut g, &mut m, &mut c);
        (ok, g)
    };
    let stack = |count| Some(chunkwake_protocol::inventory::Stack::new(1, count));
    assert!(!check(None, true, false).0);
    let (ok, g) = check(stack(1), true, false);
    assert!(ok);
    assert_eq!(
        g,
        Goal::AllayPickup {
            target: Some(7),
            to: [0.5, 64.0, 3.5]
        }
    );
    assert!(!check(stack(64), true, false).0);
    assert!(!check(stack(1), false, false).0);
    // `AllayAi`: танец мозгу не мешает.
    assert!(check(stack(1), true, true).0);
}

#[test]
fn allay_delivers_to_note_block_and_liked_player() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell {
        kind: path::PathType::Open,
        flags: path::Cell::RENDERS,
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let run = |m: &mut Mob, players: &[Prey]| {
        let mut rnd = || 0.5;
        let mut s = Senses {
            untouchable: &[],
            grudges: &[],
            crowd: &[],
            nautilus_targets: &[],
            level: &crate::PLAIN_LEVEL,
            team: None,
            players,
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
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::AllayDeliver { to: [0.0; 3] };
        let ok = can_use(&mut g, m, &mut c);
        if ok {
            tick(&mut g, m, &mut c);
        }
        (ok, g)
    };
    let stack = |count| Some(chunkwake_protocol::inventory::Stack::new(1, count));
    let player = Prey {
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
    };

    // `GoAndGiveItemsToTarget`: собранное сверх одного предмета летит
    // в игрока, который дал предмет, если он в 64 блоках.
    let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
    m.equipment[0] = stack(4);
    m.allay_liked = Some(7);
    let (ok, g) = run(&mut m, &[player]);
    assert!(ok);
    assert_eq!(
        g,
        Goal::AllayDeliver {
            to: [3.5, 64.0, 0.5]
        }
    );
    assert_eq!(m.out, vec![Out::AllayThrow([3.5, 64.0, 0.5])]);
    assert_eq!(m.allay_throw_cooldown, 60);

    // Услышанный блок нот важнее игрока и берётся центром блока.
    let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
    m.equipment[0] = stack(3);
    m.allay_liked = Some(7);
    m.allay_note_block = Some([0, 64, 2]);
    m.allay_note_block_until = 600;
    let (ok, g) = run(&mut m, &[player]);
    assert!(ok);
    assert_eq!(
        g,
        Goal::AllayDeliver {
            to: [0.5, 65.0, 2.5]
        }
    );
    assert_eq!(m.out, vec![Out::AllayThrow([0.5, 65.0, 2.5])]);

    // Нет собранного сверх предмета в руке, идёт танец или кулдаун —
    // доставка не начинается.
    let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
    m.equipment[0] = stack(1);
    m.allay_liked = Some(7);
    assert!(!run(&mut m, &[player]).0);
    let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
    m.equipment[0] = stack(3);
    m.allay_liked = Some(7);
    m.allay_dancing = true;
    assert!(run(&mut m, &[player]).0);
    let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
    m.equipment[0] = stack(3);
    m.allay_liked = Some(7);
    m.allay_throw_cooldown = 1;
    assert!(!run(&mut m, &[player]).0);

    // Просроченный блок нот забыт, а игрок дальше 64 блоков не цель.
    let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
    m.equipment[0] = stack(3);
    m.allay_liked = Some(7);
    m.allay_note_block = Some([0, 64, 2]);
    m.allay_note_block_until = 0;
    assert!(!run(&mut m, &[]).0);
    let far = Prey {
        pos: [80.5, 64.0, 0.5],
        ..player
    };
    let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
    m.equipment[0] = stack(3);
    m.allay_liked = Some(7);
    assert!(!run(&mut m, &[far]).0);
}

#[test]
fn allay_follows_liked_player_beyond_sixteen_blocks() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell {
        kind: path::PathType::Open,
        flags: path::Cell::RENDERS,
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let run = |m: &mut Mob, players: &[Prey]| {
        let mut rnd = || 0.5;
        let mut s = Senses {
            untouchable: &[],
            grudges: &[],
            crowd: &[],
            nautilus_targets: &[],
            level: &crate::PLAIN_LEVEL,
            team: None,
            players,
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
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::AllayFollow { to: [0.0; 3] };
        (can_use(&mut g, m, &mut c), g)
    };
    let player = Prey {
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
    };
    let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
    m.allay_liked = Some(7);
    let (ok, g) = run(&mut m, &[player]);
    assert!(ok);
    assert_eq!(g, Goal::AllayFollow { to: player.pos });

    let close = Prey {
        kind: crate::PreyKind::Other,
        pos: [10.5, 64.0, 0.5],
        ..player
    };
    let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
    m.allay_liked = Some(7);
    assert!(!run(&mut m, &[close]).0);

    let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
    assert!(!run(&mut m, &[player]).0, "no liked player");

    let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
    m.allay_liked = Some(7);
    m.allay_dancing = true;
    assert!(run(&mut m, &[player]).0, "dancing allay");

    let far = Prey {
        pos: [80.5, 64.0, 0.5],
        ..player
    };
    let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
    m.allay_liked = Some(7);
    assert!(!run(&mut m, &[far]).0, "player beyond 64 blocks");
}

#[test]
fn horse_eating_grass_sets_the_horse_flag() {
    let shape = |_: [i32; 3]| &[] as &[[f64; 6]];
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell {
        kind: path::PathType::Open,
        flags: path::Cell::AIR | path::Cell::LAND,
    };
    let info = |p: [i32; 3]| CellInfo {
        grass_block: p[1] == 63,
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
    let mut m = Mob::new(Species::Horse, [0.5, 64.0, 0.5], 1);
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
        items: &[],
        trusted_hurts: &[],
        sight: &|_, _| true,
        difficulty: 1,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
    };
    let mut c = Ctx { w: &w, s: &mut s };
    let mut g = Goal::EatBlock { tick: 0 };
    assert!(can_use(&mut g, &mut m, &mut c));
    start(&mut g, &mut m, &mut c);
    assert!(m.horse_eating, "horse did not enter the eating pose");
    stop(&mut g, &mut m, &mut c);
    assert!(!m.horse_eating, "horse stayed in the eating pose");
}

/// `MobGoals.removeGoal`: снятая цель не идёт, соседняя живёт дальше, возвращённая работает.
#[test]
fn removed_goal_never_runs() {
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
    let mut m = Mob::new(Species::Horse, [0.5, 64.0, 0.5], 1);
    m.tamed = true;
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
        items: &[],
        trusted_hurts: &[],
        sight: &|_, _| true,
        difficulty: 1,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
    };
    let mut c = Ctx { w: &w, s: &mut s };
    let mut list = Selector::new(vec![
        (1, Goal::RandomStand { time: 0 }),
        (2, Goal::RandomStand { time: 0 }),
    ]);
    list.goals[0].removed = true;
    list.tick(&mut m, &mut c);
    let running = |l: &Selector| l.goals.iter().map(|g| g.running).collect::<Vec<_>>();
    assert!(!running(&list)[0]);
    assert!(running(&list)[1]);
    list.goals[1].removed = true;
    list.tick(&mut m, &mut c);
    assert_eq!(running(&list), [false, false]);
    list.goals[0].removed = false;
    list.tick(&mut m, &mut c);
    assert!(running(&list)[0]);
}

/// Ключи `VanillaGoal` в порядке `Vindicator.registerGoals`.
#[test]
fn goal_keys_match_paper() {
    let keys = |s| {
        let (goals, targets) = for_species(s);
        let of = |l: &Selector| {
            l.goals
                .iter()
                .map(|g| names::key(&g.goal, s))
                .collect::<Vec<_>>()
        };
        (of(&goals), of(&targets))
    };
    let (cow, none) = keys(Species::Cow);
    assert_eq!(
        cow,
        [
            "float",
            "panic",
            "breed",
            "tempt",
            "follow_parent",
            "water_avoiding_random_stroll",
            "look_at_player",
            "random_look_around",
        ]
    );
    assert!(none.is_empty());
    let (goals, targets) = keys(Species::Vindicator);
    assert!(goals.iter().any(|k| k.contains("stroll")), "{goals:?}");
    assert!(targets.contains(&"nearest_attackable"), "{targets:?}");
}

#[test]
fn horse_random_stand_sets_and_clears_the_flag() {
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
    let mut m = Mob::new(Species::Horse, [0.5, 64.0, 0.5], 1);
    m.tamed = true;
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
        items: &[],
        trusted_hurts: &[],
        sight: &|_, _| true,
        difficulty: 1,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
    };
    let mut c = Ctx { w: &w, s: &mut s };
    let mut g = Goal::RandomStand { time: 0 };
    assert!(can_use(&mut g, &mut m, &mut c));
    let Goal::RandomStand { time } = &g else {
        panic!("wrong goal");
    };
    assert!((20..=39).contains(time), "stand duration {time}");
    start(&mut g, &mut m, &mut c);
    assert!(m.horse_standing);
    stop(&mut g, &mut m, &mut c);
    assert!(!m.horse_standing);
}

#[test]
fn strider_lava_goal_finds_nearest_lava() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |p: [i32; 3]| {
        if p == [3, 64, 0] {
            path::Cell {
                kind: path::PathType::Lava,
                flags: 0,
            }
        } else {
            path::Cell {
                kind: path::PathType::Open,
                flags: path::Cell::AIR | path::Cell::LAND,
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
    let mut m = Mob::new(Species::Strider, [0.5, 64.0, 0.5], 1);
    let mut rnd = || 0.0;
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
    let mut c = Ctx { w: &w, s: &mut s };
    let mut g = Goal::StriderLava { target: None };
    assert!(can_use(&mut g, &mut m, &mut c));
    assert_eq!(
        g,
        Goal::StriderLava {
            target: Some([3, 64, 0])
        }
    );
}

#[test]
fn sniffer_skips_explored_dig_position() {
    use crate::goals::CellInfo;
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell {
        kind: path::PathType::Blocked,
        flags: path::Cell::SOLID,
    };
    let info = |_: [i32; 3]| CellInfo {
        sniffable: true,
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
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let run = |explored: bool| {
        let mut m = Mob::new(Species::Sniffer, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        if explored {
            m.sniffer_explored.push([0, 63, 0]);
        }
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
            items: &[],
            trusted_hurts: &[],
            sight: &sight,
            difficulty: 1,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::SnifferDig {
            cooldown: 0,
            phase: 0,
            time: 0,
            target: None,
        };
        let ok = can_use(&mut g, &mut m, &mut c);
        (ok, g)
    };
    assert!(!run(true).0, "explored position must not be dug again");
    let (ok, g) = run(false);
    assert!(ok);
    assert_eq!(
        g,
        Goal::SnifferDig {
            cooldown: 0,
            phase: 0,
            time: 0,
            target: Some([0, 63, 0])
        }
    );
}

#[test]
fn llama_spits_after_forty_ticks() {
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
    let player = Prey {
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
    };
    let mut m = Mob::new(Species::Llama, [0.5, 64.0, 0.5], 1);
    m.target = Some(7);
    m.on_ground = true;
    let mut rnd = || 0.5;
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[player],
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
    let mut c = Ctx { w: &w, s: &mut s };
    let mut g = Goal::LlamaSpit {
        attack_time: -1,
        see_time: 0,
    };
    assert!(can_use(&mut g, &mut m, &mut c));
    start(&mut g, &mut m, &mut c);
    let mut spat = false;
    for _ in 0..45 {
        tick(&mut g, &mut m, &mut c);
        if m.out.iter().any(|o| matches!(o, Out::LlamaSpit { .. })) {
            spat = true;
            break;
        }
    }
    assert!(spat, "llama did not spit");
}

#[test]
fn turtle_goes_to_water_when_on_land() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |p: [i32; 3]| p == [3, 62, 0];
    let cell = |p: [i32; 3]| {
        if p == [3, 64, 0] {
            path::Cell {
                kind: path::PathType::Water,
                flags: path::Cell::LAND,
            }
        } else {
            path::Cell {
                kind: path::PathType::Open,
                flags: path::Cell::AIR | path::Cell::LAND,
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
    let mut m = Mob::new(Species::Turtle, [0.5, 64.0, 0.5], 1);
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
    let mut c = Ctx { w: &w, s: &mut s };
    let mut g = Goal::TurtleGoWater {
        target: None,
        wait: 0,
        tries: 0,
    };
    assert!(can_use(&mut g, &mut m, &mut c));
    assert!(matches!(
        g,
        Goal::TurtleGoWater {
            target: Some([3, 62, 0]),
            ..
        }
    ));
    // Следующий поиск — через 200–400 тиков.
    assert!(!can_use(&mut g, &mut m, &mut c));
}

#[test]
fn turtle_goes_home_with_egg() {
    let shape = |_: [i32; 3]| crate::FULL;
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
    let mut m = Mob::new(Species::Turtle, [0.5, 64.0, 0.5], 1);
    m.on_ground = true;
    m.turtle_home = Some([10, 64, 0]);
    m.turtle_has_egg = true;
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
    let mut c = Ctx { w: &w, s: &mut s };
    let mut g = Goal::TurtleGoHome {
        stuck: false,
        tries: 0,
    };
    assert!(can_use(&mut g, &mut m, &mut c));
    start(&mut g, &mut m, &mut c);
    assert!(m.turtle_going_home);
    assert!(can_continue(&mut g, &mut m, &mut c));
    m.pos = [10.5, 64.0, 0.5];
    assert!(!can_continue(&mut g, &mut m, &mut c));
}

#[test]
fn turtle_travels_only_in_water() {
    let shape = |_: [i32; 3]| &[] as &[[f64; 6]];
    let water = |_: [i32; 3]| true;
    let cell = |_: [i32; 3]| path::Cell {
        kind: path::PathType::Water,
        flags: path::Cell::LAND,
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut m = Mob::new(Species::Turtle, [0.5, 64.0, 0.5], 1);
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
    let mut c = Ctx { w: &w, s: &mut s };
    let mut g = Goal::TurtleTravel { stuck: false };
    assert!(can_use(&mut g, &mut m, &mut c));
    start(&mut g, &mut m, &mut c);
    assert!(m.turtle_travel.is_some());
    let dry = |_: [i32; 3]| false;
    let w2 = World {
        shape: &shape,
        water: &dry,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut c2 = Ctx { w: &w2, s: &mut s };
    let mut g2 = Goal::TurtleTravel { stuck: false };
    assert!(!can_use(&mut g2, &mut m, &mut c2));
}

#[test]
fn fox_eats_sweet_berries_after_wait() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell {
        kind: path::PathType::Open,
        flags: path::Cell::RENDERS,
    };
    let bush = [0, 64, 2];
    let info = move |p: [i32; 3]| CellInfo {
        sweet_berry_age: (p == bush).then_some(3),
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
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    for occupied in [false, true] {
        let mut m = Mob::new(Species::Fox, [0.5, 64.0, 1.9], 1);
        if occupied {
            m.equipment[0] = Some(chunkwake_protocol::inventory::Stack::new(1, 1));
        }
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
            sight: &sight,
            difficulty: 1,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::FoxEatBerries {
            target: None,
            wait: 0,
            next_start: 0,
            try_ticks: 0,
            max_stay: 0,
        };
        assert!(can_use(&mut g, &mut m, &mut c));
        start(&mut g, &mut m, &mut c);
        let mut eaten = None;
        for _ in 0..60 {
            tick(&mut g, &mut m, &mut c);
            if let Some(Out::FoxEatBerries {
                pos,
                glow,
                count,
                mouth,
            }) = m
                .out
                .iter()
                .find(|o| matches!(o, Out::FoxEatBerries { .. }))
            {
                eaten = Some((*pos, *glow, *count, *mouth));
                break;
            }
        }
        assert_eq!(
            eaten,
            Some((bush, false, if occupied { 3 } else { 2 }, !occupied))
        );
    }
}

#[test]
fn fox_avoids_wild_wolf_but_not_tamed() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell {
        kind: path::PathType::Open,
        flags: path::Cell::RENDERS,
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    for tamed in [false, true] {
        let mut m = Mob::new(Species::Fox, [0.5, 64.0, 0.5], 1);
        let kin = [Kin {
            hunted_recently: false,
            school_leader: None,
            school_size: 1,
            armadillo_scared: false,
            id: 2,
            species: Species::Wolf,
            pos: [3.5, 64.0, 0.5],
            age: 0,
            in_love: false,
            panicking: false,
            tamed,
            leashed: false,
            caravan_head: None,
            caravan_tail: false,
        }];
        let mut rnd = || 0.25;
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
            sight: &sight,
            difficulty: 1,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::AvoidKin {
            walk: 1.6,
            sprint: 1.4,
            range: 8.0,
            kind: AvoidKind::Wolf,
            from: [0.0; 3],
            to: [0.0; 3],
        };
        assert_eq!(can_use(&mut g, &mut m, &mut c), !tamed);
    }
}

#[test]
fn guardian_targets_only_prey_outside_three_blocks() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell::AIR_CELL;
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let mut rnd = || 0.0;
    let prey = [
        Prey {
            uuid: 1,
            pos: [2.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
            sneaking: false,
            species: None,
            baby: false,
            body: crate::Body::PLAYER,
            kind: PreyKind::Player,
        },
        Prey {
            uuid: 2,
            pos: [5.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
            sneaking: false,
            species: None,
            baby: false,
            body: crate::Body::PLAYER,
            kind: PreyKind::Other,
        },
    ];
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
    let mut c = Ctx { w: &w, s: &mut s };
    let mut m = Mob::new(Species::Guardian, [0.5, 64.0, 0.5], 1);
    let mut g = Goal::NearestPlayer {
        interval: 0,
        day_neutral: false,
        found: None,
        tg: TargetState::default(),
    };
    assert!(can_use(&mut g, &mut m, &mut c));
    assert!(matches!(g, Goal::NearestPlayer { found: Some(2), .. }));
    let mut tg = TargetState::default();
    m.target = Some(1);
    assert!(!target_continue(&mut tg, false, &mut m, &mut c));
    m.target = Some(2);
    assert!(target_continue(&mut tg, false, &mut m, &mut c));
    // В цели стража только NearestAttackableTargetGoal(2), без HurtBy.
    let (_, targets) = for_species(Species::Guardian);
    assert_eq!(targets.goals.len(), 1);
    assert!(matches!(targets.goals[0].goal, Goal::NearestPlayer { .. }));
}

#[test]
fn shulker_defense_targets_only_foreign_enemies_on_team() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell::AIR_CELL;
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let member = uuid::Uuid::from_u128(7).to_string();
    let ally = Prey {
        uuid: 8,
        pos: [2.5, 64.0, 0.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
        kind: PreyKind::Enemy,
    };
    let foreign = Prey {
        uuid: 9,
        pos: [5.5, 64.0, 0.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
        kind: PreyKind::Enemy,
    };
    let prey = [ally, foreign];
    let board = chunkwake_mechanics::team::Board::from_json(Some(&serde_json::json!([
        {
            "name": "defenders",
            "members": [member.clone(), uuid::Uuid::from_u128(8).to_string()]
        }
    ])));
    let team = crate::TeamView {
        board: &board,
        member: &member,
    };
    let mut rnd = || 0.0;
    let mut m = Mob::new(Species::Shulker, [0.5, 64.0, 0.5], 7);
    let mut goal = Goal::NearestOfKind {
        kind: PreyKind::Enemy,
        interval: 0,
        see: true,
        day_neutral: false,
        tg: TargetState::default(),
    };
    let mut s = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: Some(team),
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
    let mut c = Ctx { w: &w, s: &mut s };
    assert!(can_use(&mut goal, &mut m, &mut c));
    assert!(matches!(
        goal,
        Goal::NearestOfKind {
            tg: TargetState {
                target_mob: Some(9),
                ..
            },
            ..
        }
    ));

    // Цель из своей команды не продолжается; чужая — продолжается.
    let mut tg = TargetState::default();
    m.target = Some(8);
    assert!(!target_continue(&mut tg, true, &mut m, &mut c));
    m.target = Some(9);
    assert!(target_continue(&mut tg, true, &mut m, &mut c));

    // Боковая сторона крепления сужает область поиска до ±4 по X.
    m.shulker_attach = 4;
    m.target = None;
    let mut goal = Goal::NearestOfKind {
        kind: PreyKind::Enemy,
        interval: 0,
        see: true,
        day_neutral: false,
        tg: TargetState::default(),
    };
    assert!(!can_use(&mut goal, &mut m, &mut c));
    m.shulker_attach = 0;

    // Без команды `ShulkerDefenseAttackGoal.canUse` ложна.
    let mut no_team = Senses {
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
    let mut c = Ctx {
        w: &w,
        s: &mut no_team,
    };
    let mut goal = Goal::NearestOfKind {
        kind: PreyKind::Enemy,
        interval: 0,
        see: true,
        day_neutral: false,
        tg: TargetState::default(),
    };
    assert!(!can_use(&mut goal, &mut m, &mut c));

    // Игрок ищется по той же оси крепления (`ShulkerNearestAttackGoal`).
    let player = [Prey {
        uuid: 20,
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
    let mut with_player = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd,
        prey: &player,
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
    let mut c = Ctx {
        w: &w,
        s: &mut with_player,
    };
    m.target = None;
    let mut nearest = Goal::NearestPlayer {
        interval: 0,
        day_neutral: false,
        found: None,
        tg: TargetState::default(),
    };
    assert!(can_use(&mut nearest, &mut m, &mut c));
    m.shulker_attach = 4;
    let mut nearest = Goal::NearestPlayer {
        interval: 0,
        day_neutral: false,
        found: None,
        tg: TargetState::default(),
    };
    assert!(!can_use(&mut nearest, &mut m, &mut c));
}

#[test]
fn ghast_targets_only_players_within_four_vertical_blocks() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell::AIR_CELL;
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let mut rnd = || 0.0;
    let prey = [
        Prey {
            uuid: 1,
            pos: [0.5, 70.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
            sneaking: false,
            species: None,
            baby: false,
            body: crate::Body::PLAYER,
            kind: PreyKind::Player,
        },
        Prey {
            uuid: 2,
            pos: [0.5, 67.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
            sneaking: false,
            species: None,
            baby: false,
            body: crate::Body::PLAYER,
            kind: PreyKind::Player,
        },
    ];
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
    let mut c = Ctx { w: &w, s: &mut s };
    let mut m = Mob::new(Species::Ghast, [0.5, 64.0, 0.5], 1);
    let mut g = Goal::NearestPlayer {
        interval: 0,
        day_neutral: false,
        found: None,
        tg: TargetState::default(),
    };
    assert!(can_use(&mut g, &mut m, &mut c));
    assert!(matches!(g, Goal::NearestPlayer { found: Some(2), .. }));
    // Цель вне высоты ±4 теряется и при продолжении.
    m.target = Some(1);
    let mut tg = TargetState::default();
    assert!(!target_continue(&mut tg, false, &mut m, &mut c));
    m.target = Some(2);
    assert!(target_continue(&mut tg, false, &mut m, &mut c));
}

#[test]
fn sun_goals_skip_mobs_with_head_equipment() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell::AIR_CELL;
    let info = |p: [i32; 3]| {
        let here = p == [0, 64, 0];
        CellInfo {
            sky: here,
            brightness: if here { 0.5 } else { 1.0 },
            ..CellInfo::default()
        }
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: Some(&info),
        surface: None,
        min_y: -64,
    };
    let sight = |_: [f64; 3], _: [f64; 3]| true;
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
        items: &[],
        trusted_hurts: &[],
        sight: &sight,
        difficulty: 1,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
    };
    let mut c = Ctx { w: &w, s: &mut s };
    let mut m = Mob::new(Species::Skeleton, [0.5, 64.0, 0.5], 1);
    m.on_fire = true;
    let mut restrict = Goal::RestrictSun;
    let mut flee = Goal::FleeSun {
        speed: 1.0,
        to: [0.0; 3],
    };
    assert!(can_use(&mut restrict, &mut m, &mut c));
    assert!(can_use(&mut flee, &mut m, &mut c));
    m.equipment[5] = Some(chunkwake_protocol::inventory::Stack::new(1, 1));
    assert!(!can_use(&mut restrict, &mut m, &mut c));
    assert!(!can_use(&mut flee, &mut m, &mut c));
    m.equipment[5] = None;
    assert!(can_use(&mut restrict, &mut m, &mut c));
    assert!(can_use(&mut flee, &mut m, &mut c));
}

#[test]
fn skeleton_avoids_all_wolves() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell {
        kind: path::PathType::Open,
        flags: path::Cell::RENDERS,
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    for tamed in [false, true] {
        let mut m = Mob::new(Species::Skeleton, [0.5, 64.0, 0.5], 1);
        let kin = [Kin {
            hunted_recently: false,
            school_leader: None,
            school_size: 1,
            armadillo_scared: false,
            id: 2,
            species: Species::Wolf,
            pos: [3.5, 64.0, 0.5],
            age: 0,
            in_love: false,
            panicking: false,
            tamed,
            leashed: false,
            caravan_head: None,
            caravan_tail: false,
        }];
        let mut rnd = || 0.25;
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
            sight: &sight,
            difficulty: 1,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut all = Goal::AvoidKin {
            walk: 1.0,
            sprint: 1.2,
            range: 6.0,
            kind: AvoidKind::WolfAll,
            from: [0.0; 3],
            to: [0.0; 3],
        };
        assert!(can_use(&mut all, &mut m, &mut c));
        let mut wild = Goal::AvoidKin {
            walk: 1.0,
            sprint: 1.2,
            range: 6.0,
            kind: AvoidKind::Wolf,
            from: [0.0; 3],
            to: [0.0; 3],
        };
        assert_eq!(can_use(&mut wild, &mut m, &mut c), !tamed);
    }
}

#[test]
fn creeper_avoids_cat_and_ocelot() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell {
        kind: path::PathType::Open,
        flags: path::Cell::RENDERS,
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: Some(&cell),
        info: None,
        surface: None,
        min_y: -64,
    };
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    for (kind, species) in [
        (AvoidKind::Cat, Species::Cat),
        (AvoidKind::Ocelot, Species::Ocelot),
    ] {
        let mut m = Mob::new(Species::Creeper, [0.5, 64.0, 0.5], 1);
        let kin = [Kin {
            hunted_recently: false,
            school_leader: None,
            school_size: 1,
            armadillo_scared: false,
            id: 2,
            species,
            pos: [3.5, 64.0, 0.5],
            age: 0,
            in_love: false,
            panicking: false,
            tamed: false,
            leashed: false,
            caravan_head: None,
            caravan_tail: false,
        }];
        let mut rnd = || 0.25;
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
            sight: &sight,
            difficulty: 1,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::AvoidKin {
            walk: 1.0,
            sprint: 1.2,
            range: 6.0,
            kind,
            from: [0.0; 3],
            to: [0.0; 3],
        };
        assert!(
            can_use(&mut g, &mut m, &mut c),
            "{kind:?} не испугал крипера"
        );
    }
}

#[test]
fn break_door_goal_breaks_wooden_door_on_hard() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |p: [i32; 3]| path::Cell {
        kind: if p == [0, 65, 0] {
            path::PathType::DoorWoodClosed
        } else {
            path::PathType::Open
        },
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
    let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
    m.can_break_doors = true;
    m.horizontal_collision = true;
    m.nav.path = Some(path::Path {
        nodes: vec![([0, 64, 0], path::PathType::WalkableDoor)],
        next: 0,
        target: [0, 64, 0],
        reached: false,
        dist_to_target: 0.0,
    });
    let mut goals = Selector::new(vec![(1, Goal::BreakDoor(BreakDoor::new()))]);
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
        sight: &sight,
        difficulty: 3,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: true,
        jump_boost: None,
        items: &[],
        trusted_hurts: &[],
    };
    let mut c = Ctx { w: &w, s: &mut s };
    let mut last = -1;
    let mut broken = false;
    for _ in 0..240 {
        m.out.clear();
        goals.tick(&mut m, &mut c);
        for out in &m.out {
            match out {
                Out::DoorBreakProgress { progress, .. } => last = *progress,
                Out::DoorBroken(pos) => broken = *pos == [0, 65, 0],
                _ => {}
            }
        }
    }
    assert_eq!(last, 10);
    assert!(broken);
    let Goal::BreakDoor(g) = &goals.goals[0].goal else {
        panic!("цель сменилась");
    };
    assert_eq!(g.break_time, 240);
}

/// `TemptGoal.canScare`: игрок в 6 блоках не должен сдвинуться больше
/// 0.1 или повернуть больше 5°; оцелот пугается только без доверия.
#[test]
fn tempt_goal_scare_matches_vanilla() {
    fn step(
        g: &mut Goal,
        m: &mut Mob,
        temper: Temper,
        trusting: bool,
        run: impl FnOnce(&mut Goal, &mut Mob, &mut Ctx),
    ) {
        m.ocelot_trusting = trusting;
        let shape = |_: [i32; 3]| crate::FULL;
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
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let tempters = [temper];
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
            tempters: &tempters,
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
        let mut c = Ctx { w: &w, s: &mut s };
        run(g, m, &mut c);
    }
    let temper = Temper {
        pos: [0.5, 64.0, 3.5],
        yaw: 90.0,
        pitch: 0.0,
        kind: 0,
    };
    let make = || Goal::Tempt {
        speed: 1.0,
        calm_down: 0,
        player: None,
        can_scare: true,
        anchor: None,
    };
    // Оцелот без доверия: неподвижный игрок в 3 блоках (dist² = 9 < 36)
    // удерживает цель, сдвиг на 0.2 блока или поворот на 10° — нет.
    let mut m = Mob::new(Species::Ocelot, [0.5, 64.0, 0.5], 1);
    let mut g = make();
    let mut ok = false;
    step(&mut g, &mut m, temper, false, |g, m, c| {
        ok = can_use(g, m, c);
        start(g, m, c);
        let Goal::Tempt { anchor, .. } = g else {
            panic!("цель сменилась");
        };
        assert_eq!(*anchor, Some(temper));
        assert!(can_continue(g, m, c));
    });
    assert!(ok);
    let moved = Temper {
        pos: [0.7, 64.0, 3.5],
        ..temper
    };
    step(&mut g, &mut m, moved, false, |g, m, c| {
        assert!(!can_continue(g, m, c), "сдвиг больше 0.1 пугает");
        stop(g, m, c);
        let Goal::Tempt {
            calm_down,
            player,
            anchor,
            ..
        } = g
        else {
            panic!("цель сменилась");
        };
        assert_eq!(*calm_down, reduced(100));
        assert!(player.is_none());
        assert!(anchor.is_none());
    });
    // Доверенный оцелот и вид без canScare не пугаются.
    for (species, trusting, can_scare) in
        [(Species::Ocelot, true, true), (Species::Cow, false, false)]
    {
        let mut m = Mob::new(species, [0.5, 64.0, 0.5], 1);
        let mut g = Goal::Tempt {
            speed: 1.0,
            calm_down: 0,
            player: None,
            can_scare,
            anchor: None,
        };
        step(&mut g, &mut m, temper, trusting, |g, m, c| {
            assert!(can_use(g, m, c));
            start(g, m, c);
        });
        step(&mut g, &mut m, moved, trusting, |g, m, c| {
            assert!(can_continue(g, m, c), "{species:?}");
        });
    }
    // `CatTemptGoal`: у кошки Tempt с canScare, только пока она не приручена.
    let (cat_goals, _) = for_species(Species::Cat);
    assert!(cat_goals.goals.iter().any(|g| matches!(
        g.goal,
        Goal::Tempt {
            can_scare: true,
            ..
        }
    )));
    let mut cat = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 1);
    let mut cat_tempt = make();
    step(&mut cat_tempt, &mut cat, temper, false, |g, m, c| {
        assert!(can_use(g, m, c));
        start(g, m, c);
    });
    cat.tamed = true;
    step(&mut cat_tempt, &mut cat, temper, false, |g, m, c| {
        assert!(!can_use(g, m, c));
    });
}

/// `Raider.HoldGroundAttackGoal`: патрульный вне рейда держит дистанцию
/// 10 блоков, зовёт союзников в 8 блоках и атакует только вплотную.
#[test]
fn raider_hold_ground_goal_matches_vanilla() {
    let (pillager, _) = for_species(Species::Pillager);
    assert!(pillager.goals.iter().any(|g| {
        g.priority == 2
            && matches!(g.goal, Goal::HoldGround { radius_sqr } if (radius_sqr - 100.0).abs() < f64::EPSILON)
    }));
    let (vindicator, _) = for_species(Species::Vindicator);
    assert!(vindicator.goals.iter().any(|g| {
        g.priority == 4
            && matches!(g.goal, Goal::HoldGround { radius_sqr } if (radius_sqr - 100.0).abs() < f64::EPSILON)
    }));

    let player = Prey {
        kind: crate::PreyKind::Other,
        uuid: 7,
        pos: [0.5, 64.0, 15.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    };
    let mut m = Mob::new(Species::Pillager, [0.5, 64.0, 0.5], 1);
    assert!(!hold_ground_eligible(&m, &[player]));
    m.patrolling = true;
    assert!(!hold_ground_eligible(&m, &[player]));
    m.target = Some(7);
    assert!(hold_ground_eligible(&m, &[player]));
    m.raider_raid_id = Some(42);
    assert!(!hold_ground_eligible(&m, &[player]));
    m.raider_raid_id = None;
    m.aggressive = true;
    assert!(!hold_ground_eligible(&m, &[player]));
    m.aggressive = false;
    m.last_hurt_by = Some((7, 1));
    assert!(!hold_ground_eligible(&m, &[player]));
    m.last_hurt_by = Some((99, 1));
    assert!(hold_ground_eligible(&m, &[player]));
    m.last_hurt_by = None;

    fn with_ctx(
        m: &mut Mob,
        g: &mut Goal,
        player: Prey,
        run: impl FnOnce(&mut Mob, &mut Goal, &mut Ctx),
    ) {
        let shape = |_: [i32; 3]| crate::FULL;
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
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let players = [player];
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
            prey: &players,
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
        let mut c = Ctx { w: &w, s: &mut s };
        run(m, g, &mut c);
    }
    let mut g = Goal::HoldGround { radius_sqr: 100.0 };
    m.no_action = 123;
    with_ctx(&mut m, &mut g, player, |m, g, c| {
        start(g, m, c);
    });
    assert_eq!(m.no_action, 0);
    assert!(m.out.contains(&Out::RaiderShout {
        target: 7,
        attacking: false
    }));
    m.out.clear();
    with_ctx(&mut m, &mut g, player, |m, g, c| {
        super::tick(g, m, c);
    });
    assert!(!m.aggressive);
    assert_eq!(m.out, vec![Out::RaiderAmbient]);

    let close = Prey {
        kind: crate::PreyKind::Other,
        pos: [0.5, 64.0, 5.5],
        ..player
    };
    m.out.clear();
    with_ctx(&mut m, &mut g, close, |m, g, c| {
        super::tick(g, m, c);
        assert!(m.aggressive);
        stop(g, m, c);
    });
    assert_eq!(
        m.out,
        vec![Out::RaiderShout {
            target: 7,
            attacking: true
        }]
    );
}

/// Рейдовые цели разбойников: знамя капитана, путь к рейду, обход домов
/// и празднование поражения с флагом `IS_CELEBRATING`.
#[test]
fn raider_raid_goals_match_vanilla() {
    for species in [
        Species::Pillager,
        Species::Vindicator,
        Species::Evoker,
        Species::Illusioner,
        Species::Witch,
        Species::Ravager,
    ] {
        let (goals, _) = for_species(species);
        for (prio, name) in [
            (1, "banner"),
            (3, "pathfind"),
            (4, "village"),
            (5, "celebrate"),
        ] {
            assert!(
                goals.goals.iter().any(|g| {
                    g.priority == prio
                        && matches!(
                            (name, &g.goal),
                            ("banner", Goal::ObtainBanner { .. })
                                | ("pathfind", Goal::RaidPathfind { .. })
                                | ("village", Goal::RaidMoveVillage { .. })
                                | ("celebrate", Goal::RaidCelebration)
                        )
                }),
                "{species:?}: нет цели {name} на приоритете {prio}"
            );
        }
    }

    let items = [
        crate::GroundItem {
            id: 7,
            pos: [0.5, 64.0, 2.5],
            item: 1,
            count: 1,
            pickup_delay: 0,
            ominous_banner: false,
            swallowable: false,
            loved: false,
        },
        crate::GroundItem {
            id: 8,
            pos: [0.5, 64.0, 3.5],
            item: 2,
            count: 1,
            pickup_delay: 0,
            ominous_banner: true,
            swallowable: false,
            loved: false,
        },
    ];
    let homes = [[10, 64, 0], [11, 64, 0]];
    fn with_ctx(
        m: &mut Mob,
        items: &[crate::GroundItem],
        homes: &[[i32; 3]],
        run: impl FnOnce(&mut Mob, &mut Ctx),
    ) {
        let shape = |_: [i32; 3]| crate::FULL;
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
        let sight = |_: [f64; 3], _: [f64; 3]| true;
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
            items,
            trusted_hurts: &[],
            sight: &sight,
            difficulty: 1,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let _ = homes;
        run(m, &mut c);
    }

    // `PathfindToRaidGoal`: зов раз в 20 тиков и путь даже с целью.
    let mut m = Mob::new(Species::Pillager, [0.5, 64.0, 0.5], 1);
    m.raider_raid_calling = true;
    m.raider_raid_center = Some([0.0, 64.0, 0.0]);
    let mut g = Goal::RaidPathfind {
        speed: 1.0,
        next_recruit: 0,
    };
    with_ctx(&mut m, &items, &homes, |m, c| {
        assert!(can_use(&mut g, m, c));
        start(&mut g, m, c);
        tick(&mut g, m, c);
    });
    assert!(m.out.contains(&Out::RaidRecruit));
    assert_eq!(
        g,
        Goal::RaidPathfind {
            speed: 1.0,
            next_recruit: 20
        }
    );
    m.target = Some(7);
    with_ctx(&mut m, &items, &homes, |m, c| {
        assert!(can_continue(&mut g, m, c), "Pathfind идёт и с целью");
    });
    m.raider_raid_calling = false;
    with_ctx(&mut m, &items, &homes, |m, c| {
        assert!(!can_continue(&mut g, m, c));
    });

    // `RaiderMoveThroughVillageGoal`: дом в 48 блоках, посещённые не
    // выбираются, сброс poi на остановке рядом с домом.
    let mut m = Mob::new(Species::Vindicator, [0.5, 64.0, 0.5], 1);
    m.raider_raid_ongoing = true;
    m.raid_homes = homes.to_vec();
    let mut g = Goal::RaidMoveVillage {
        speed: 1.05,
        poi: None,
        visited: Vec::new(),
        stuck: false,
    };
    with_ctx(&mut m, &items, &homes, |m, c| {
        assert!(can_use(&mut g, m, c));
    });
    assert!(matches!(
        g,
        Goal::RaidMoveVillage {
            poi: Some([10, 64, 0]),
            ..
        }
    ));
    m.pos = [10.5, 64.0, 0.5];
    with_ctx(&mut m, &items, &homes, |m, c| {
        start(&mut g, m, c);
        stop(&mut g, m, c);
    });
    assert!(matches!(
        &g,
        Goal::RaidMoveVillage {
            poi: None,
            visited,
            ..
        } if visited == &vec![[10, 64, 0]]
    ));
    m.pos = [0.5, 64.0, 0.5];
    with_ctx(&mut m, &items, &homes, |m, c| {
        assert!(can_use(&mut g, m, c));
    });
    assert!(matches!(
        g,
        Goal::RaidMoveVillage {
            poi: Some([11, 64, 0]),
            ..
        }
    ));

    // `ObtainRaidLeaderBannerGoal`: берёт только зловещее знамя и только
    // при активном рейде без капитана.
    let mut m = Mob::new(Species::Pillager, [0.5, 64.0, 0.5], 1);
    m.raider_raid_ongoing = true;
    let mut g = Goal::ObtainBanner { item: None };
    with_ctx(&mut m, &items, &homes, |m, c| {
        assert!(can_use(&mut g, m, c));
        start(&mut g, m, c);
    });
    assert_eq!(g, Goal::ObtainBanner { item: Some(8) });
    m.raider_raid_has_leader = true;
    let mut blocked = Goal::ObtainBanner { item: None };
    with_ctx(&mut m, &items, &homes, |m, c| {
        assert!(!can_use(&mut blocked, m, c));
    });
    m.raider_raid_has_leader = false;
    let mut banner = chunkwake_protocol::inventory::Stack::new(1, 1);
    banner.extra = chunkwake_protocol::components::intern(chunkwake_protocol::components::Extra {
        custom_name: Some(r#"{"translate":"block.minecraft.ominous_banner"}"#.to_owned()),
        ..Default::default()
    });
    m.equipment[5] = Some(banner);
    assert!(cannot_pick_up_banner(&m));
    m.equipment[5] = None;
    m.pos = [0.5, 64.0, 3.2];
    m.out.clear();
    with_ctx(&mut m, &items, &homes, |m, c| {
        tick(&mut g, m, c);
    });
    assert!(m.out.contains(&Out::RaidBannerPickup(8)));
    with_ctx(&mut m, &items, &homes, |m, c| {
        stop(&mut g, m, c);
    });
    assert_eq!(g, Goal::ObtainBanner { item: None });

    // `RaiderCelebration`: флаг метаданных, прыжок и звук.
    let mut m = Mob::new(Species::Pillager, [0.5, 64.0, 0.5], 1);
    let mut g = Goal::RaidCelebration;
    with_ctx(&mut m, &items, &homes, |m, c| {
        assert!(!can_use(&mut g, m, c));
    });
    m.raider_raid_lost = true;
    m.out.clear();
    with_ctx(&mut m, &items, &homes, |m, c| {
        assert!(can_use(&mut g, m, c));
        start(&mut g, m, c);
        assert!(m.raider_celebrating);
        tick(&mut g, m, c);
    });
    assert!(m.jump);
    assert!(m.out.contains(&Out::RaiderCelebrate));
    with_ctx(&mut m, &items, &homes, |m, c| {
        stop(&mut g, m, c);
    });
    assert!(!m.raider_celebrating);
}

/// `CatRelaxOnOwnerGoal` и `CatAvoidEntityGoal`: неприрученная кошка
/// избегает игрока, прирученная отдыхает и ложится у спящего владельца.
#[test]
fn cat_relax_and_stray_avoid_match_vanilla() {
    let (goals, _) = for_species(Species::Cat);
    assert!(
        goals
            .goals
            .iter()
            .any(|g| { g.priority == 3 && matches!(g.goal, Goal::CatRelax) })
    );
    assert!(
        goals
            .goals
            .iter()
            .any(|g| { g.priority == 4 && matches!(g.goal, Goal::AvoidPlayer { .. }) })
    );
    assert!(
        goals
            .goals
            .iter()
            .any(|g| { g.priority == 5 && matches!(g.goal, Goal::CatLieOnBlock) })
    );
    assert!(
        goals
            .goals
            .iter()
            .any(|g| { g.priority == 7 && matches!(g.goal, Goal::CatSitOnBlock) })
    );

    let player = Prey {
        kind: crate::PreyKind::Other,
        uuid: 7,
        pos: [0.5, 64.0, 5.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    };
    fn with_ctx(m: &mut Mob, player: Prey, run: impl FnOnce(&mut Mob, &mut Ctx)) {
        let shape = |_: [i32; 3]| crate::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Open,
            flags: path::Cell::AIR | path::Cell::LAND | path::Cell::RENDERS,
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            surface: None,
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let players = [player];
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
            prey: &players,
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
        let mut c = Ctx { w: &w, s: &mut s };
        run(m, &mut c);
    }

    let mut cat = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 1);
    let mut avoid = Goal::AvoidPlayer {
        walk: 0.8,
        sprint: 1.33,
        range: 16.0,
        from: [0.0; 3],
        to: [0.0; 3],
    };
    with_ctx(&mut cat, player, |m, c| {
        assert!(can_use(&mut avoid, m, c));
    });
    cat.tamed = true;
    with_ctx(&mut cat, player, |m, c| {
        assert!(!can_use(&mut avoid, m, c));
    });

    let mut relax = Goal::CatRelax;
    with_ctx(&mut cat, player, |m, _| {
        m.cat_relax_target = Some([0, 64, 0]);
        m.cat_relax_owner_pos = Some([0.5, 64.0, 0.5]);
    });
    with_ctx(&mut cat, player, |m, c| {
        assert!(can_use(&mut relax, m, c));
    });
    for _ in 0..16 {
        with_ctx(&mut cat, player, |m, c| {
            cat_relax_tick(m, c);
        });
    }
    assert!(cat.cat_relaxed);
    assert!(!cat.cat_lying);
    with_ctx(&mut cat, player, |m, c| {
        cat_relax_tick(m, c);
    });
    assert!(cat.cat_lying);
    assert!(!cat.cat_relaxed);
    with_ctx(&mut cat, player, |m, c| {
        stop(&mut relax, m, c);
    });
    assert!(!cat.cat_lying);
    assert!(!cat.cat_relaxed);
    assert_eq!(cat.cat_relax_ticks, 0);
    assert!(cat.out.is_empty());

    // Владелец проспал полные 100 тиков — на остановке подарок.
    cat.cat_relax_owner_slept = true;
    with_ctx(&mut cat, player, |m, c| {
        stop(&mut relax, m, c);
    });
    assert!(!cat.cat_relax_owner_slept);
    assert!(cat.out.iter().any(|o| matches!(o, Out::CatMorningGift)));

    // `CatSitOnBlockGoal`: дошла до блока — села, цель сброшена.
    let mut sit_goal = Goal::CatSitOnBlock;
    let mut sit_cat = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 2);
    sit_cat.tamed = true;
    with_ctx(&mut sit_cat, player, |m, _| {
        m.cat_sit_target = Some([0, 64, 0]);
    });
    with_ctx(&mut sit_cat, player, |m, c| {
        assert!(can_use(&mut sit_goal, m, c));
        start(&mut sit_goal, m, c);
        cat_sit_tick(m, c);
    });
    assert!(sit_cat.sitting);
    assert!(sit_cat.cat_sit_target.is_none());
    with_ctx(&mut sit_cat, player, |m, c| {
        stop(&mut sit_goal, m, c);
    });
    assert!(!sit_cat.sitting);

    // `CatLieOnBlockGoal`: дошла до блока — легла; stop снимает лежание.
    let mut lie_goal = Goal::CatLieOnBlock;
    let mut lie_cat = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 3);
    lie_cat.tamed = true;
    with_ctx(&mut lie_cat, player, |m, _| {
        m.cat_lie_target = Some([0, 64, 0]);
    });
    with_ctx(&mut lie_cat, player, |m, c| {
        assert!(can_use(&mut lie_goal, m, c));
        start(&mut lie_goal, m, c);
        cat_lie_tick(m, c);
    });
    assert!(lie_cat.cat_lying);
    with_ctx(&mut lie_cat, player, |m, c| {
        assert!(can_continue(&mut lie_goal, m, c));
        stop(&mut lie_goal, m, c);
    });
    assert!(!lie_cat.cat_lying);
}

#[test]
fn turtle_walk_value_prefers_water_and_sand() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell {
        kind: path::PathType::Open,
        flags: path::Cell::AIR | path::Cell::LAND,
    };
    let water_cell = [1, 64, 1];
    let sand_cell = [2, 64, 1];
    let info = move |p: [i32; 3]| CellInfo {
        water: p == water_cell,
        sand_below: p == sand_cell,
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
    let sight = |_: [f64; 3], _: [f64; 3]| true;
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
        items: &[],
        trusted_hurts: &[],
        sight: &sight,
        difficulty: 1,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
    };
    let mut c = Ctx { w: &w, s: &mut s };
    let mut m = Mob::new(Species::Turtle, [0.5, 64.0, 0.5], 1);
    assert_eq!(walk_value(&m, &c, [3, 64, 1]), 0.0);
    assert_eq!(walk_value(&m, &c, water_cell), 10.0);
    assert_eq!(walk_value(&m, &c, sand_cell), 10.0);
    m.turtle_has_egg = true;
    assert_eq!(walk_value(&m, &c, water_cell), 0.0);
    assert_eq!(walk_value(&m, &c, sand_cell), 10.0);
    let _ = &mut c;
}

#[test]
fn silverfish_merge_goal_hides_in_adjacent_host_block() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let cell = |_: [i32; 3]| path::Cell::AIR_CELL;
    let info = |p: [i32; 3]| CellInfo {
        silverfish_host: p == [0, 63, 0],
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
    let sight = |_: [f64; 3], _: [f64; 3]| true;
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
        items: &[],
        trusted_hurts: &[],
        sight: &sight,
        difficulty: 1,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: true,
        jump_boost: None,
    };
    let mut c = Ctx { w: &w, s: &mut s };
    let mut m = Mob::new(Species::Silverfish, [0.5, 64.0, 0.5], 1);
    assert_eq!(walk_value(&m, &c, [0, 64, 0]), 10.0);
    assert_eq!(walk_value(&m, &c, [1, 64, 0]), 0.0);
    let mut g = Goal::SilverfishMerge {
        pos: None,
        to: [0.0; 3],
    };
    assert!(can_use(&mut g, &mut m, &mut c));
    assert!(matches!(
        g,
        Goal::SilverfishMerge {
            pos: Some([0, 63, 0]),
            ..
        }
    ));
    start(&mut g, &mut m, &mut c);
    assert!(m.discard);
    assert!(
        m.out
            .iter()
            .any(|o| matches!(o, Out::SilverfishMerge { pos: [0, 63, 0] }))
    );
    assert!(!can_continue(&mut g, &mut m, &mut c));

    // Цель с целью атаки не начинает слияние.
    let mut m = Mob::new(Species::Silverfish, [0.5, 64.0, 0.5], 1);
    m.target = Some(7);
    let mut g = Goal::SilverfishMerge {
        pos: Some([0, 63, 0]),
        to: [0.0; 3],
    };
    assert!(!can_use(&mut g, &mut m, &mut c));
    assert!(matches!(g, Goal::SilverfishMerge { pos: None, .. }));
}

/// `PhantomAttackPlayerTargetGoal`: сначала ждёт `nextScanTick`, затем
/// берёт самого высокого видимого игрока в области `inflate(16, 64, 16)`.
#[test]
fn phantom_target_scans_highest_player_on_cooldown() {
    let shape = |p: [i32; 3]| {
        if p[1] < 64 { crate::FULL } else { &[][..] }
    };
    let water = |_: [i32; 3]| false;
    let info = |p: [i32; 3]| CellInfo {
        sky: p[1] > 63,
        air: p[1] > 63,
        sea_level: 63,
        ..CellInfo::default()
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: None,
        info: Some(&info),
        surface: None,
        min_y: -64,
    };
    let player = |uuid, pos| Prey {
        kind: PreyKind::Player,
        uuid,
        pos,
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    };
    let prey = [
        player(10, [10.5, 64.0, 0.5]),
        player(11, [0.5, 66.0, 0.5]),
        // Слишком высоко и далеко — вне `inflate(16, 64, 16)`/64 блоков.
        player(12, [70.5, 70.0, 0.5]),
    ];
    let visible = |_: [f64; 3], _: [f64; 3]| true;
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
        prey: &prey,
        tempters: &[],
        kin: &[],
        items: &[],
        trusted_hurts: &[],
        sight: &visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: false,
        jump_boost: None,
    };
    let mut c = Ctx { w: &w, s: &mut s };
    let mut m = Mob::new(Species::Phantom, [0.5, 70.0, 0.5], 1);
    assert_eq!(m.targets.goals.len(), 1);
    assert_eq!(m.targets.goals[0].priority, 1);
    let mut g = Goal::PhantomTarget {
        next_scan: 1,
        found: None,
    };
    assert!(!can_use(&mut g, &mut m, &mut c));
    assert!(matches!(g, Goal::PhantomTarget { next_scan: 0, .. }));
    assert!(can_use(&mut g, &mut m, &mut c));
    assert!(matches!(
        g,
        Goal::PhantomTarget {
            found: Some(11),
            next_scan: 30
        }
    ));
    start(&mut g, &mut m, &mut c);
    assert_eq!(m.target, Some(11));
    assert!(can_continue(&mut g, &mut m, &mut c));
    // `stop` не сбрасывает выбранную цель (как в ванили).
    stop(&mut g, &mut m, &mut c);
    assert_eq!(m.target, Some(11));

    // Без линии видимости canContinueToUse ложна.
    let hidden = |_: [f64; 3], _: [f64; 3]| false;
    let mut s_hidden = Senses {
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
        sight: &hidden,
        difficulty: 2,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: false,
        jump_boost: None,
    };
    let mut c_hidden = Ctx {
        w: &w,
        s: &mut s_hidden,
    };
    assert!(!can_continue(&mut g, &mut m, &mut c_hidden));
}

/// Полный цикл фантома: цель → CIRCLE → SWOOP → укус → CIRCLE и
/// возврат якоря на высотную карту после потери цели.
#[test]
fn phantom_swoops_hits_and_updates_anchor() {
    let shape = |p: [i32; 3]| {
        if p[1] < 64 { crate::FULL } else { &[][..] }
    };
    let water = |_: [i32; 3]| false;
    let info = |p: [i32; 3]| CellInfo {
        sky: p[1] > 63,
        air: p[1] > 63,
        sea_level: 63,
        ..CellInfo::default()
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: None,
        info: Some(&info),
        surface: None,
        min_y: -64,
    };
    let player = Prey {
        kind: PreyKind::Player,
        uuid: 7,
        pos: [0.5, 64.0, 0.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    };
    let prey = [player];
    let visible = |_: [f64; 3], _: [f64; 3]| true;
    let mut rnd = || 0.9;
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
        items: &[],
        trusted_hurts: &[],
        sight: &visible,
        difficulty: 2,
        entity_id: 1,
        bright_outside: false,
        mob_griefing: false,
        jump_boost: None,
    };
    let mut m = Mob::new(Species::Phantom, [0.5, 82.0, 0.5], 1);
    m.on_ground = false;
    m.set_phantom_size(2);
    let mut saw_swoop = false;
    let mut hit = false;
    let mut hit_pos = None;
    for _ in 0..300 {
        crate::tick(&mut m, &w, &mut s);
        if m.out.iter().any(|o| matches!(o, Out::PhantomSwoop)) {
            saw_swoop = true;
        }
        if m.strike == Some(7) {
            hit = true;
            hit_pos = Some(m.pos);
            assert_eq!(m.phantom_phase, crate::PHANTOM_CIRCLE);
            assert!(m.out.iter().any(|o| matches!(o, Out::PhantomBite)));
            break;
        }
    }
    assert!(saw_swoop, "фантом не перешёл в SWOOP");
    assert!(hit, "фантом не укусил игрока");
    let hit_pos = hit_pos.unwrap();
    assert!(hit_pos[1] < 70.0, "фантом не спикировал: {hit_pos:?}");
    // После укуса цель сбрасывается, якорь уходит на высотную карту.
    for _ in 0..40 {
        crate::tick(&mut m, &w, &mut s);
    }
    assert_eq!(m.target, None);
    let anchor = m.phantom_anchor.expect("якорь");
    assert!(
        (74..=93).contains(&anchor[1]),
        "якорь не на высотной карте: {anchor:?}"
    );
    assert!((m.attack_damage() - 8.0).abs() < 1e-6);
}

/// `PhantomSweepAttackGoal`: кошка в 16 блоках шипит и сбрасывает
/// пикирование (`stop` очищает цель и возвращает CIRCLE).
#[test]
fn phantom_sweep_is_scared_by_cat() {
    let shape = |_: [i32; 3]| &[][..];
    let water = |_: [i32; 3]| false;
    let w = World {
        shape: &shape,
        water: &water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let player = Prey {
        kind: PreyKind::Player,
        uuid: 7,
        pos: [0.5, 64.0, 0.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    };
    let prey = [player];
    let cat = Kin {
        id: 42,
        species: Species::Cat,
        pos: [8.5, 64.0, 0.5],
        age: 0,
        in_love: false,
        panicking: false,
        tamed: false,
        leashed: false,
        caravan_head: None,
        caravan_tail: false,
        armadillo_scared: false,
        hunted_recently: false,
        school_leader: None,
        school_size: 1,
    };
    let kin = [cat];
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
        kin: &kin,
        items: &[],
        trusted_hurts: &[],
        sight: &sight,
        difficulty: 2,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: false,
        jump_boost: None,
    };
    let mut c = Ctx { w: &w, s: &mut s };
    let mut m = Mob::new(Species::Phantom, [0.5, 66.0, 0.5], 1);
    m.target = Some(7);
    m.phantom_phase = crate::PHANTOM_SWOOP;
    m.tick_count = 10;
    let mut g = Goal::PhantomSweepAttack {
        cat_search_tick: 0,
        scared: false,
    };
    assert!(!can_continue(&mut g, &mut m, &mut c));
    assert!(m.out.iter().any(|o| matches!(o, Out::CatHiss(42))));
    stop(&mut g, &mut m, &mut c);
    assert_eq!(m.target, None);
    assert_eq!(m.phantom_phase, crate::PHANTOM_CIRCLE);
}

/// `PhantomCircleAroundAnchorGoal`: старт задаёт радиус/высоту/направление
/// и точку на окружности, препятствия поднимают/опускают высоту.
#[test]
fn phantom_circle_around_anchor_and_block_avoidance() {
    let shape = |_: [i32; 3]| &[][..];
    let water = |_: [i32; 3]| false;
    // Всё не воздух: под и над фантомом есть блоки.
    let info = |_: [i32; 3]| CellInfo {
        air: false,
        sky: true,
        sea_level: 63,
        ..CellInfo::default()
    };
    let w = World {
        shape: &shape,
        water: &water,
        cell: None,
        info: Some(&info),
        surface: None,
        min_y: -64,
    };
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
        difficulty: 2,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: false,
        jump_boost: None,
    };
    let mut c = Ctx { w: &w, s: &mut s };
    let mut m = Mob::new(Species::Phantom, [0.5, 70.0, 0.5], 1);
    let mut g = Goal::PhantomCircleAroundAnchor {
        angle: 0.0,
        distance: 0.0,
        height: 0.0,
        clockwise: 0.0,
    };
    assert!(can_use(&mut g, &mut m, &mut c));
    start(&mut g, &mut m, &mut c);
    assert_eq!(m.phantom_anchor, Some([0, 70, 0]));
    let (distance, height) = match &g {
        Goal::PhantomCircleAroundAnchor {
            distance, height, ..
        } => (*distance, *height),
        _ => unreachable!(),
    };
    assert!((distance - 10.0).abs() < 1e-6);
    assert!((height - 0.5).abs() < 1e-6);
    let target = m.phantom_move_target;
    assert!((target[1] - 66.5).abs() < 1e-5, "{target:?}");
    let dx = target[0] - f64::from(m.phantom_anchor.unwrap()[0]);
    let dz = target[2] - f64::from(m.phantom_anchor.unwrap()[2]);
    assert!(((dx * dx + dz * dz).sqrt() - 10.0).abs() < 0.05);

    // Без случайных срабатываний (`rnd = 0.99`): точка ниже фантома и
    // под ним не воздух — высота поднимается до 1.0.
    let mut rnd2 = || 0.99;
    let mut s2 = Senses {
        nautilus_targets: &[],
        level: &crate::PLAIN_LEVEL,
        team: None,
        players: &[],
        untouchable: &[],
        grudges: &[],
        crowd: &[],
        rand: &mut rnd2,
        prey: &[],
        tempters: &[],
        kin: &[],
        items: &[],
        trusted_hurts: &[],
        sight: &sight,
        difficulty: 2,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: false,
        jump_boost: None,
    };
    let mut c2 = Ctx { w: &w, s: &mut s2 };
    m.phantom_move_target = [0.5, 66.0, 0.5];
    tick(&mut g, &mut m, &mut c2);
    let height = match &g {
        Goal::PhantomCircleAroundAnchor { height, .. } => *height,
        _ => unreachable!(),
    };
    assert!((height - 1.0).abs() < 1e-6, "height={height}");
    assert!((m.phantom_move_target[1] - 67.0).abs() < 1e-5);
    // Точка выше фантома и над ним не воздух — высота опускается к -1.
    m.phantom_move_target = [0.5, 72.0, 0.5];
    tick(&mut g, &mut m, &mut c2);
    let height = match &g {
        Goal::PhantomCircleAroundAnchor { height, .. } => *height,
        _ => unreachable!(),
    };
    assert!((height + 1.0).abs() < 1e-6, "height={height}");
    assert!((m.phantom_move_target[1] - 65.0).abs() < 1e-5);
}

/// `TargetingConditions.forCombat` → `Player.canBeSeenAsEnemy`: обидчик в
/// творческом режиме голему не цель, и начатая погоня за ним кончается.
#[test]
fn golem_ignores_creative_attacker() {
    let shape = |p: [i32; 3]| {
        if p[1] < 64 { crate::FULL } else { &[][..] }
    };
    let water = |_: [i32; 3]| false;
    let w = World {
        shape: &shape,
        water: &water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let players = [Prey {
        kind: PreyKind::Player,
        uuid: 7,
        pos: [2.5, 64.0, 0.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    }];
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    for (untouchable, attacks) in [(&[][..], true), (&[7][..], false)] {
        let mut rnd = || 0.5;
        let mut s = Senses {
            nautilus_targets: &[],
            level: &crate::PLAIN_LEVEL,
            team: None,
            players: &players,
            untouchable,
            grudges: &[],
            crowd: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            items: &[],
            trusted_hurts: &[],
            sight: &sight,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut m = Mob::new(Species::IronGolem, [0.5, 64.0, 0.5], 1);
        m.last_hurt_by = Some((7, 10));
        let (_, mut targets) = for_species(Species::IronGolem);
        let hurt = targets
            .goals
            .iter_mut()
            .find(|g| matches!(g.goal, Goal::HurtBy { .. }))
            .expect("цель обидчика");
        assert_eq!(can_use(&mut hurt.goal, &mut m, &mut c), attacks);
        m.target = Some(7);
        assert_eq!(can_continue(&mut hurt.goal, &mut m, &mut c), attacks);
    }
}

/// `TargetingConditions.checkLineOfSight`: `mustSee = false` помогает лишь
/// удержать цель — жителя за стеной зомби не заметит.
#[test]
fn hidden_villager_is_not_noticed_but_is_kept() {
    let shape = |_: [i32; 3]| &[][..];
    let water = |_: [i32; 3]| false;
    let w = World {
        shape: &shape,
        water: &water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let prey = [Prey {
        uuid: 9,
        pos: [5.5, 64.0, 0.5],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
        kind: PreyKind::Villager,
    }];
    let noticed = |clear: bool| {
        let sight = move |_: [f64; 3], _: [f64; 3]| clear;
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
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: true,
            jump_boost: None,
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 7);
        let mut goal = Goal::NearestOfKind {
            kind: PreyKind::Villager,
            interval: 0,
            see: false,
            day_neutral: false,
            tg: TargetState::default(),
        };
        let found = can_use(&mut goal, &mut m, &mut c);
        m.target = Some(9);
        let kept = target_continue(&mut TargetState::default(), false, &mut m, &mut c);
        (found, kept)
    };
    assert_eq!(noticed(true), (true, true));
    assert_eq!(noticed(false), (false, true));
}

/// `EndermanLookForPlayerGoal`: пойманный взгляд ждёт 5 тиков, потом игрок —
/// цель; под взглядом моб стоит, вплотную отскакивает, вдали прыгает к цели.
#[test]
fn enderman_waits_freezes_dodges_and_chases() {
    let shape = |_: [i32; 3]| crate::FULL;
    let water = |_: [i32; 3]| false;
    let w = World {
        shape: &shape,
        water: &water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let player = |z: f64| Prey {
        kind: crate::PreyKind::Player,
        uuid: 7,
        pos: [0.5, 64.0, z],
        swimming: false,
        gold: false,
        sprinting: false,
        sneaking: false,
        species: None,
        baby: false,
        body: crate::Body::PLAYER,
    };
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let mut rnd = || 0.5;
    let mut run = |g: &mut Goal, m: &mut Mob, z: f64, creative: bool, f: &mut Step| {
        let players = [player(z)];
        let mut s = Senses {
            nautilus_targets: &[],
            level: &crate::PLAIN_LEVEL,
            team: None,
            players: &players,
            untouchable: if creative { &[7] } else { &[] },
            grudges: &[],
            crowd: &[],
            rand: &mut rnd,
            prey: if creative { &[] } else { &players },
            tempters: &[],
            kin: &[],
            items: &[],
            trusted_hurts: &[],
            sight: &sight,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: true,
            jump_boost: None,
        };
        f(g, m, &mut Ctx { w: &w, s: &mut s })
    };
    let mut m = Mob::new(Species::Enderman, [0.5, 64.0, 0.5], 1);
    let mut hunt = Goal::EndermanLook {
        pending: None,
        aggro: 0,
        tg: TargetState::default(),
    };
    assert!(
        !run(&mut hunt, &mut m, 10.0, false, &mut can_use),
        "не смотрит"
    );
    m.enderman_watched = vec![7];
    assert!(!run(&mut hunt, &mut m, 10.0, true, &mut can_use), "креатив");
    assert!(run(&mut hunt, &mut m, 10.0, false, &mut can_use));
    run(&mut hunt, &mut m, 10.0, false, &mut |g, m, c| {
        start(g, m, c);
        tick(g, m, c);
        tick(g, m, c);
        assert!(m.enderman_stared && m.target.is_none());
        tick(g, m, c);
        m.target == Some(7)
    });
    assert_eq!(m.target, Some(7));
    // Замирает только ближе 16 блоков и только под взглядом.
    let mut freeze = Goal::EndermanFreeze;
    assert!(run(&mut freeze, &mut m, 10.0, false, &mut can_use));
    assert!(!run(&mut freeze, &mut m, 20.0, false, &mut can_use));
    let mut step = |g: &mut Goal, m: &mut Mob, c: &mut Ctx| {
        assert!(can_continue(g, m, c));
        tick(g, m, c);
        m.enderman_teleport
    };
    assert!(!run(&mut hunt, &mut m, 10.0, false, &mut step));
    assert!(run(&mut hunt, &mut m, 3.0, false, &mut step));
    assert_eq!(m.enderman_escape, "STARE");
    m.enderman_teleport = false;
    // Отвернулся и ушёл далеко: через 30 тиков рывок к нему.
    m.enderman_watched.clear();
    assert!(!run(&mut freeze, &mut m, 10.0, false, &mut can_use));
    for _ in 0..15 {
        assert!(!run(&mut hunt, &mut m, 60.0, false, &mut step));
    }
    assert!(run(&mut hunt, &mut m, 60.0, false, &mut step));
    assert!(m.enderman_toward.is_some_and(|d| d[2] < -0.9));
}

type Step<'a> = dyn FnMut(&mut Goal, &mut Mob, &mut Ctx) -> bool + 'a;
