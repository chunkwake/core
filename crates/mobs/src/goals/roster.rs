//! Набор целей каждого вида (`registerGoals`).

use super::*;

/// Цели вида; у приручаемых лошадей к ним добавляется `RunAroundLikeCrazyGoal`.
pub fn for_species(species: Species) -> (Selector, Selector) {
    let (mut goals, targets) = registered(species);
    if crate::horse_tameable(species) {
        let to = [0.0; 3];
        goals.goals.push(Wrapped {
            priority: 1,
            running: false,
            removed: false,
            goal: Goal::RunCrazy { speed: 1.2, to },
        });
    }
    (goals, targets)
}

/// Цели вида (`registerGoals`, `addBehaviourGoals`): движение и выбор цели.
fn registered(species: Species) -> (Selector, Selector) {
    let info = species.info();
    let stroll_at = |p, speed| {
        (
            p,
            Goal::Stroll {
                speed,
                interval: 120,
                avoid_water: true,
                swim: false,
                to: [0.0; 3],
            },
        )
    };
    let look = |p, range| {
        (
            p,
            Goal::LookAtPlayer {
                range,
                at: None,
                time: 0,
            },
        )
    };
    let glance = |p, kind, range, chance| (p, Goal::Errand(Errand::look(kind, range, chance)));
    let spell = |kind| Goal::Spell(Spell::new(kind));
    let around = |p| {
        (
            p,
            Goal::LookAround {
                rel: [0.0; 2],
                time: 0,
            },
        )
    };
    let hurt_by = |p, alert| {
        (
            p,
            Goal::HurtBy {
                alert,
                timestamp: 0,
                tg: TargetState::default(),
            },
        )
    };
    let nearest = |p, day_neutral| {
        (
            p,
            Goal::NearestPlayer {
                interval: reduced(10),
                day_neutral,
                found: None,
                tg: TargetState::default(),
            },
        )
    };
    let of_kind = |p, kind, see, day_neutral, unseen_memory| {
        (
            p,
            Goal::NearestOfKind {
                kind,
                interval: reduced(10),
                see,
                day_neutral,
                tg: TargetState {
                    unseen_memory,
                    ..TargetState::default()
                },
            },
        )
    };
    // `Zombie.addBehaviourGoals`: обидчик, игрок, житель сквозь стены, голем и
    // детёныш черепахи на суше.
    let zombie_foes = |more: Vec<(u8, Goal)>| {
        let mut list = vec![
            hurt_by(1, true),
            of_kind(2, PreyKind::Player, true, false, 60),
            of_kind(3, PreyKind::Villager, false, false, 60),
            of_kind(3, PreyKind::IronGolem, true, false, 60),
        ];
        list.extend(more);
        list.push(of_kind(5, PreyKind::Other, true, false, 60));
        list
    };
    match species {
        // `Vex.registerGoals`; полёт — `vex_move_control`.
        Species::Vex => {
            let tg = TargetState::default();
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (4, Goal::Errand(Errand::VexCharge)),
                    (8, Goal::Errand(Errand::VexHover)),
                    glance(9, LookKind::Player, 3.0, 1.0),
                    glance(10, LookKind::Mob, 8.0, 0.02),
                ]),
                Selector::new(vec![
                    hurt_by(1, true),
                    (2, Goal::Errand(Errand::CopyOwner { tg })),
                    nearest(3, false),
                ]),
            );
        }
        // `Evoker.registerGoals`.
        Species::Evoker => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (1, Goal::Spellcast),
                    (
                        2,
                        Goal::AvoidPlayer {
                            walk: 0.6,
                            sprint: 1.0,
                            range: 8.0,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (
                        3,
                        Goal::AvoidKin {
                            walk: 0.6,
                            sprint: 1.0,
                            range: 8.0,
                            kind: AvoidKind::Creaking,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (4, spell(SpellKind::SummonVex)),
                    (5, spell(SpellKind::Fangs)),
                    (6, spell(SpellKind::Wololo)),
                    (1, Goal::ObtainBanner { item: None }),
                    (
                        3,
                        Goal::RaidPathfind {
                            speed: 1.0,
                            next_recruit: 0,
                        },
                    ),
                    (4, patrol()),
                    (
                        4,
                        Goal::RaidMoveVillage {
                            speed: 1.05,
                            poi: None,
                            visited: Vec::new(),
                            stuck: false,
                        },
                    ),
                    (5, Goal::RaidCelebration),
                    (
                        8,
                        Goal::Stroll {
                            speed: 0.6,
                            interval: 120,
                            avoid_water: false,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    glance(9, LookKind::Player, 3.0, 1.0),
                    glance(10, LookKind::Mob, 8.0, 0.02),
                ]),
                Selector::new(vec![
                    hurt_by(1, true),
                    of_kind(2, PreyKind::Player, true, false, 300),
                    of_kind(3, PreyKind::Villager, false, false, 300),
                    of_kind(3, PreyKind::IronGolem, false, false, 60),
                ]),
            );
        }
        // `Illusioner.registerGoals`.
        Species::Illusioner => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (1, Goal::Spellcast),
                    (
                        3,
                        Goal::AvoidKin {
                            walk: 1.0,
                            sprint: 1.2,
                            range: 8.0,
                            kind: AvoidKind::Creaking,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (4, spell(SpellKind::Disappear)),
                    (5, spell(SpellKind::Blindness)),
                    (
                        6,
                        Goal::RangedBow(Box::new(RangedBow::with_interval(0.5, 20))),
                    ),
                    (1, Goal::ObtainBanner { item: None }),
                    (
                        3,
                        Goal::RaidPathfind {
                            speed: 1.0,
                            next_recruit: 0,
                        },
                    ),
                    (4, patrol()),
                    (
                        4,
                        Goal::RaidMoveVillage {
                            speed: 1.05,
                            poi: None,
                            visited: Vec::new(),
                            stuck: false,
                        },
                    ),
                    (5, Goal::RaidCelebration),
                    (
                        8,
                        Goal::Stroll {
                            speed: 0.6,
                            interval: 120,
                            avoid_water: false,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    glance(9, LookKind::Player, 3.0, 1.0),
                    glance(10, LookKind::Mob, 8.0, 0.02),
                ]),
                Selector::new(vec![
                    hurt_by(1, true),
                    of_kind(2, PreyKind::Player, true, false, 300),
                    of_kind(3, PreyKind::Villager, false, false, 300),
                    of_kind(3, PreyKind::IronGolem, false, false, 300),
                ]),
            );
        }
        // `Vindicator.registerGoals`.
        Species::Vindicator => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        1,
                        Goal::AvoidKin {
                            walk: 1.0,
                            sprint: 1.2,
                            range: 8.0,
                            kind: AvoidKind::Creaking,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (2, Goal::BreakDoor(BreakDoor::new())),
                    (3, Goal::PushDoor { door: [0; 3] }),
                    (4, Goal::HoldGround { radius_sqr: 100.0 }),
                    (5, Goal::Melee(Box::new(Melee::new(1.0, false)))),
                    (1, Goal::ObtainBanner { item: None }),
                    (
                        3,
                        Goal::RaidPathfind {
                            speed: 1.0,
                            next_recruit: 0,
                        },
                    ),
                    (4, patrol()),
                    (
                        4,
                        Goal::RaidMoveVillage {
                            speed: 1.05,
                            poi: None,
                            visited: Vec::new(),
                            stuck: false,
                        },
                    ),
                    (5, Goal::RaidCelebration),
                    (
                        8,
                        Goal::Stroll {
                            speed: 0.6,
                            interval: 120,
                            avoid_water: false,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    glance(9, LookKind::Player, 3.0, 1.0),
                    glance(10, LookKind::Mob, 8.0, 0.02),
                ]),
                Selector::new(vec![
                    hurt_by(1, true),
                    of_kind(2, PreyKind::Player, true, false, 60),
                    of_kind(3, PreyKind::Villager, true, false, 60),
                    of_kind(3, PreyKind::IronGolem, true, false, 60),
                    of_kind(4, PreyKind::Any, true, false, 60),
                ]),
            );
        }
        // `Ravager.registerGoals`; удар, оглушение и рёв держат его на месте.
        Species::Ravager => {
            let mut melee = Melee::new(1.0, false);
            melee.follow = true;
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (4, Goal::Melee(Box::new(melee))),
                    stroll_at(5, 0.4),
                    look(6, 6.0),
                    glance(10, LookKind::Mob, 8.0, 0.02),
                    (1, Goal::ObtainBanner { item: None }),
                    (
                        3,
                        Goal::RaidPathfind {
                            speed: 1.0,
                            next_recruit: 0,
                        },
                    ),
                    (4, patrol()),
                    (
                        4,
                        Goal::RaidMoveVillage {
                            speed: 1.05,
                            poi: None,
                            visited: Vec::new(),
                            stuck: false,
                        },
                    ),
                    (5, Goal::RaidCelebration),
                ]),
                Selector::new(vec![
                    hurt_by(2, true),
                    of_kind(3, PreyKind::Player, true, false, 60),
                    of_kind(4, PreyKind::Villager, true, false, 60),
                    of_kind(4, PreyKind::IronGolem, true, false, 60),
                ]),
            );
        }
        // `Shulker.registerGoals`: не ходит; атака — в `shulker_ai_step`.
        // Цели: обидчик (1), игрок (2), чужие `Enemy` при своей команде (3).
        Species::Shulker => {
            let look = Errand::Look {
                kind: LookKind::Player,
                range: 8.0,
                chance: 0.02,
                flat: true,
                at: None,
                time: 0,
            };
            return (
                Selector::new(vec![(1, Goal::Errand(look)), around(8)]),
                Selector::new(vec![
                    hurt_by(1, true),
                    nearest(2, false),
                    of_kind(3, PreyKind::Enemy, true, false, 60),
                ]),
            );
        }
        // `Hoglin`: ближний бой; в Верхнем мире превращается в зоглина.
        Species::Hoglin => {
            let mut attack = Melee::new(1.0, true);
            attack.follow = true;
            attack.interval = 40;
            return (
                Selector::new(vec![
                    (1, shun()),
                    (2, Goal::Retreat),
                    (
                        2,
                        Goal::Breed {
                            speed: 0.6,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (3, Goal::Melee(Box::new(attack))),
                    (
                        4,
                        Goal::FollowParent {
                            speed: 0.6,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (5, Goal::Roam(Roam::new(0.4, (30, 60)))),
                    look(6, 8.0),
                ]),
                Selector::new(vec![
                    // Сородичей зовёт `nether::hurt`.
                    hurt_by(1, false),
                    of_kind(2, PreyKind::Player, true, false, 60),
                ]),
            );
        }
        // `Zoglin.getActivities`: бросается на всех, кроме своих и криперов.
        Species::Zoglin => {
            let mut attack = Melee::new(1.0, true);
            attack.follow = true;
            attack.interval = 40;
            return (
                Selector::new(vec![
                    (3, Goal::Melee(Box::new(attack))),
                    (5, Goal::Roam(Roam::new(0.4, (30, 60)))),
                    look(6, 8.0),
                ]),
                Selector::new(vec![
                    hurt_by(1, false),
                    of_kind(2, PreyKind::Any, true, false, 60),
                ]),
            );
        }
        // `PiglinBruteAi`: обидчик, игрок, затем скелет-иссушитель и иссушитель.
        Species::PiglinBrute => {
            let mut attack = Melee::new(1.0, true);
            attack.follow = true;
            return (
                Selector::new(vec![
                    (3, Goal::Melee(Box::new(attack))),
                    (5, Goal::Roam(Roam::new(0.6, (30, 60)))),
                    look(6, 8.0),
                ]),
                Selector::new(vec![
                    hurt_by(1, false),
                    of_kind(2, PreyKind::Player, true, false, 60),
                    of_kind(3, PreyKind::Other, true, false, 60),
                ]),
            );
        }
        // `BreezeAi`: стреляет, прыгает и скользит; врукопашную не ходит.
        Species::Breeze => {
            return (
                Selector::new(vec![(0, Goal::Float), (1, Goal::Breeze(Box::default()))]),
                Selector::new(vec![
                    of_kind(1, PreyKind::Any, true, false, 100),
                    hurt_by(2, false),
                ]),
            );
        }
        // `CreakingAi`: гонится, пока на него не смотрят.
        Species::Creaking => {
            let mut attack = Melee::new(1.0, true);
            attack.follow = true;
            attack.interval = 40;
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (3, Goal::Melee(Box::new(attack))),
                    (5, Goal::Roam(Roam::new(0.3, (30, 60)))),
                    look(6, 8.0),
                ]),
                Selector::new(vec![of_kind(2, PreyKind::Player, true, false, 1)]),
            );
        }
        // `AbstractHorse.registerGoals`: float/panic/breed/tempt/follow,
        // прогулка 0.7 (избегает воды), взгляд 6, осмотр 8.
        Species::Horse => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        1,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        2,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        3,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        4,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (5, Goal::EatBlock { tick: 0 }),
                    (
                        6,
                        Goal::Stroll {
                            speed: 0.7,
                            interval: 120,
                            avoid_water: true,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        7,
                        Goal::LookAtPlayer {
                            range: 6.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        8,
                        Goal::LookAround {
                            rel: [0.0; 2],
                            time: 0,
                        },
                    ),
                    (9, Goal::RandomStand { time: 0 }),
                ]),
                Selector::default(),
            );
        }
        // `Mule`: как `AbstractHorse`, но `canMate` = false — без `BreedGoal`.
        Species::Mule => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        1,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        3,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        4,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (5, Goal::EatBlock { tick: 0 }),
                    (
                        6,
                        Goal::Stroll {
                            speed: 0.7,
                            interval: 120,
                            avoid_water: true,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        7,
                        Goal::LookAtPlayer {
                            range: 6.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        8,
                        Goal::LookAround {
                            rel: [0.0; 2],
                            time: 0,
                        },
                    ),
                    (9, Goal::RandomStand { time: 0 }),
                ]),
                Selector::default(),
            );
        }
        // `SkeletonHorse.addBehaviourGoals` пуст: без float/panic/tempt и
        // без размножения (`canMate` = false).
        Species::SkeletonHorse => {
            return (
                Selector::new(vec![
                    (
                        4,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (
                        6,
                        Goal::Stroll {
                            speed: 0.7,
                            interval: 120,
                            avoid_water: true,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        7,
                        Goal::LookAtPlayer {
                            range: 6.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        8,
                        Goal::LookAround {
                            rel: [0.0; 2],
                            time: 0,
                        },
                    ),
                    (9, Goal::RandomStand { time: 0 }),
                ]),
                Selector::default(),
            );
        }
        // `Llama.registerGoals`: float/panic/breed/tempt/follow/stroll/look.
        Species::Llama | Species::TraderLlama => {
            let mut target_goals = vec![(
                1,
                Goal::HurtBy {
                    alert: false,
                    timestamp: 0,
                    tg: TargetState::default(),
                },
            )];
            // `TraderLlama.registerGoals` добавляет защиту торговца тем же
            // приоритетом 1 после унаследованного `HurtBy`.
            if species == Species::TraderLlama {
                target_goals.push((
                    1,
                    Goal::TraderDefend {
                        target: None,
                        timestamp: 0,
                        tg: TargetState::default(),
                    },
                ));
            }
            // `LlamaAttackWolfGoal` (приоритет 2) наследуется торговой ламой;
            // её дополнительные цели на зомби и разбойников идут тем же
            // приоритетом через общий список добычи.
            target_goals.push((
                2,
                Goal::NearestPrey {
                    interval: reduced(10),
                    // Торговая лама ищет зомби и разбойников только в прямой
                    // видимости (`mustSee = true`); унаследованный волк —
                    // без неё, но список добычи общий на вид.
                    see: species == Species::TraderLlama,
                    tg: TargetState::default(),
                },
            ));
            let mut goals = Selector::new(vec![
                (0, Goal::Float),
                (
                    3,
                    Goal::Panic {
                        speed: 1.2,
                        to: [0.0; 3],
                    },
                ),
                (
                    2,
                    Goal::LlamaCaravan {
                        speed: 2.1,
                        dist_check: 0,
                    },
                ),
                (
                    3,
                    Goal::LlamaSpit {
                        attack_time: -1,
                        see_time: 0,
                    },
                ),
                (
                    4,
                    Goal::Breed {
                        speed: 1.0,
                        partner: None,
                        love_time: 0,
                    },
                ),
                (
                    5,
                    Goal::Tempt {
                        speed: info.tempt_speed,
                        calm_down: 0,
                        player: None,
                        can_scare: false,
                        anchor: None,
                    },
                ),
                (
                    6,
                    Goal::FollowParent {
                        speed: info.follow_parent_speed,
                        parent: None,
                        recalc: 0,
                    },
                ),
                (
                    7,
                    Goal::Stroll {
                        speed: 0.7,
                        interval: 120,
                        avoid_water: true,
                        swim: false,
                        to: [0.0; 3],
                    },
                ),
                (
                    8,
                    Goal::LookAtPlayer {
                        range: 6.0,
                        at: None,
                        time: 0,
                    },
                ),
                (
                    9,
                    Goal::LookAround {
                        rel: [0.0; 2],
                        time: 0,
                    },
                ),
            ]);
            if species == Species::TraderLlama {
                let panic = Goal::Panic {
                    speed: 2.0,
                    to: [0.0; 3],
                };
                goals.goals.extend(Selector::new(vec![(1, panic)]).goals);
            }
            return (goals, Selector::new(target_goals));
        }
        // `Giant` не имеет целей ИИ — только стоит.
        Species::Giant => return (Selector::default(), Selector::default()),
        // `ZombieHorse.addBehaviourGoals`: только всплытие и приманка.
        Species::ZombieHorse => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        3,
                        Goal::Tempt {
                            speed: 1.25,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        4,
                        Goal::FollowParent {
                            speed: 1.0,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    stroll_at(6, 0.7),
                    look(7, 6.0),
                    around(8),
                    (9, Goal::RandomStand { time: 0 }),
                ]),
                Selector::default(),
            );
        }
        // `HappyGhast.registerGoals`; детёнышем правит `ghast::ghastling_step`.
        Species::HappyGhast => {
            return (
                Selector::new(vec![
                    (3, Goal::Float),
                    (
                        4,
                        Goal::GhastTempt {
                            calm_down: 0,
                            player: None,
                        },
                    ),
                    (5, Goal::FloatAround { blocks: 16 }),
                ]),
                Selector::default(),
            );
        }
        // `Ghast.registerGoals`: RandomFloatAroundGoal(5); GhastLookGoal(7) и
        // GhastShootFireballGoal(7) ведёт `ghast_face_movement_direction` и
        // зарядка шара в `tick`.
        Species::Ghast => {
            return (
                Selector::new(vec![(5, Goal::FloatAround { blocks: 0 })]),
                Selector::new(vec![nearest(1, false)]),
            );
        }
        // `Warden`: цели и рык — через `AngerManagement`/вибрации в
        // `tick_mobs`; ближний бой и прогулка как в `WardenAi`.
        Species::Warden => {
            return (
                Selector::new(
                    vec![
                        (1, Goal::Float),
                        (3, Goal::Melee(Box::new(Melee::new(1.2, false)))),
                        (7, muse(species)),
                    ]
                    .into_iter()
                    .collect(),
                ),
                Selector::default(),
            );
        }
        // `Frostbite.addBehaviourGoals`: бросок ледяных шаров, удар раз в 30 тиков.
        Species::Frostbite => {
            let mut attack = Melee::new(1.0, true);
            attack.interval = 30;
            return (
                Selector::new(vec![
                    (1, Goal::BreakDoor(BreakDoor::new())),
                    (1, Goal::ZombieThrow { attack_time: -1 }),
                    (2, Goal::Melee(Box::new(attack))),
                    (
                        3,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 120,
                            avoid_water: false,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    look(8, 8.0),
                    around(8),
                ]),
                Selector::new(zombie_foes(vec![])),
            );
        }
        // `Drowned.addBehaviourGoals`.
        Species::Drowned => {
            return (
                Selector::new(vec![
                    (1, Goal::DrownedToWater { to: [0.0; 3] }),
                    (
                        2,
                        Goal::DrownedTrident {
                            attack_time: -1,
                            see_time: 0,
                        },
                    ),
                    (2, Goal::Melee(Box::new(Melee::new(1.0, true)))),
                    // Из `Zombie.registerGoals`.
                    (4, Goal::Visit(Box::new(Visit::eggs()))),
                    (
                        5,
                        Goal::DrownedToBeach {
                            block: [0; 3],
                            next_start: 0,
                            tries: 0,
                            max_stay: 0,
                        },
                    ),
                    (6, Goal::DrownedSwimUp { stuck: false }),
                    (
                        7,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 120,
                            avoid_water: false,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    look(8, 8.0),
                    around(8),
                ]),
                Selector::new(zombie_foes(vec![of_kind(
                    3,
                    PreyKind::Axolotl,
                    true,
                    false,
                    60,
                )])),
            );
        }
        Species::Zombie | Species::ZombieVillager | Species::Husk => {
            return (
                Selector::new(vec![
                    (1, Goal::BreakDoor(BreakDoor::new())),
                    (2, Goal::Spear(Box::default())),
                    (3, Goal::Melee(Box::new(Melee::new(1.0, true)))),
                    (4, Goal::Visit(Box::new(Visit::eggs()))),
                    (6, Goal::Visit(Box::new(Visit::points()))),
                    stroll_at(7, 1.0),
                    look(8, 8.0),
                    around(8),
                ]),
                Selector::new(zombie_foes(vec![])),
            );
        }
        Species::Creeper => {
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (2, Goal::Swell { target: None }),
                    // `Creeper.registerGoals`: `AvoidEntityGoal<Ocelot>` и
                    // `<Cat>` в 6 блоках, спринт 1.0, шаг 1.2.
                    (
                        3,
                        Goal::AvoidKin {
                            walk: 1.0,
                            sprint: 1.2,
                            range: 6.0,
                            kind: AvoidKind::Ocelot,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (
                        3,
                        Goal::AvoidKin {
                            walk: 1.0,
                            sprint: 1.2,
                            range: 6.0,
                            kind: AvoidKind::Cat,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (4, Goal::Melee(Box::new(Melee::new(1.0, false)))),
                    stroll_at(5, 0.8),
                    look(6, 8.0),
                    around(6),
                ]),
                Selector::new(vec![nearest(1, false), hurt_by(2, false)]),
            );
        }
        // `Pillager.registerGoals`: избегает крикинга, стреляет из арбалета;
        // цели — игрок, житель (без требования видимости) и железный голем.
        Species::Pillager => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (1, Goal::ObtainBanner { item: None }),
                    (
                        1,
                        Goal::AvoidKin {
                            walk: 1.0,
                            sprint: 1.2,
                            range: 8.0,
                            kind: AvoidKind::Creaking,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (2, Goal::HoldGround { radius_sqr: 100.0 }),
                    (3, Goal::RangedCrossbow(Box::new(RangedCrossbow::new(1.0)))),
                    (
                        3,
                        Goal::RaidPathfind {
                            speed: 1.0,
                            next_recruit: 0,
                        },
                    ),
                    (4, patrol()),
                    (
                        4,
                        Goal::RaidMoveVillage {
                            speed: 1.05,
                            poi: None,
                            visited: Vec::new(),
                            stuck: false,
                        },
                    ),
                    (5, Goal::RaidCelebration),
                    (
                        8,
                        Goal::Stroll {
                            speed: 0.6,
                            interval: 120,
                            avoid_water: false,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    glance(9, LookKind::Player, 15.0, 1.0),
                    glance(10, LookKind::Mob, 15.0, 0.02),
                ]),
                Selector::new(vec![
                    hurt_by(1, true),
                    of_kind(2, PreyKind::Player, true, false, 60),
                    of_kind(3, PreyKind::Villager, false, false, 60),
                    of_kind(3, PreyKind::IronGolem, true, false, 60),
                ]),
            );
        }
        Species::Skeleton | Species::Stray | Species::Bogged | Species::Parched => {
            return (
                Selector::new(vec![
                    (2, Goal::RestrictSun),
                    (
                        3,
                        Goal::FleeSun {
                            speed: 1.0,
                            to: [0.0; 3],
                        },
                    ),
                    // `AbstractSkeleton.registerGoals`: `AvoidEntityGoal<Wolf>`
                    // в 6 блоках, шаг 1.0, спринт 1.2 (все волки).
                    (
                        3,
                        Goal::AvoidKin {
                            walk: 1.0,
                            sprint: 1.2,
                            range: 6.0,
                            kind: AvoidKind::WolfAll,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    // `reassessWeaponGoal`: с луком стреляет, без лука бьёт.
                    (4, Goal::RangedBow(Box::new(RangedBow::new(1.0)))),
                    (
                        4,
                        Goal::Melee(Box::new(Melee::new(f64::from(1.2f32), false))),
                    ),
                    stroll_at(5, 1.0),
                    look(6, 8.0),
                    around(6),
                ]),
                Selector::new(vec![
                    hurt_by(1, false),
                    of_kind(2, PreyKind::Player, true, false, 60),
                    of_kind(3, PreyKind::IronGolem, true, false, 60),
                    of_kind(3, PreyKind::Turtle, true, false, 60),
                ]),
            );
        }
        // `Spider.registerGoals`: боится не свернувшегося броненосца,
        // цели — игрок и железный голем (днём на свету не ищет).
        Species::Spider | Species::CaveSpider => {
            let mut attack = Melee::new(1.0, false);
            attack.follow = true;
            attack.spider = true;
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (
                        2,
                        Goal::AvoidKin {
                            walk: 1.0,
                            sprint: 1.2,
                            range: 6.0,
                            kind: AvoidKind::Armadillo,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (
                        3,
                        Goal::Leap {
                            y: f64::from(0.4f32),
                            target: None,
                        },
                    ),
                    (4, Goal::Melee(Box::new(attack))),
                    stroll_at(5, 0.8),
                    look(6, 8.0),
                    around(6),
                ]),
                Selector::new(vec![
                    hurt_by(1, false),
                    of_kind(2, PreyKind::Player, true, true, 60),
                    of_kind(3, PreyKind::IronGolem, true, true, 60),
                ]),
            );
        }
        // `SulfurCube`: `AbstractCubeMob.registerGoals` + `Tempt`/`SearchForItems`.
        Species::SulfurCube => {
            return (
                Selector::new(vec![
                    (1, Goal::CubeFloat),
                    (
                        4,
                        Goal::CubeRandomDir {
                            chosen: 0.0,
                            next: 0,
                        },
                    ),
                    (5, Goal::CubeKeepJumping),
                    (
                        2,
                        Goal::SulfurTempt {
                            calm_down: 0,
                            player: None,
                        },
                    ),
                    (3, Goal::SulfurSearch { target: None }),
                ]),
                Selector::default(),
            );
        }
        // `AbstractCubeMob.registerGoals` + `Slime`: атака (2) после
        // направления и прыжков; цели — игрок (не дальше 4 по Y) и голем.
        Species::Slime | Species::MagmaCube => {
            return (
                Selector::new(vec![
                    (1, Goal::CubeFloat),
                    (
                        4,
                        Goal::CubeRandomDir {
                            chosen: 0.0,
                            next: 0,
                        },
                    ),
                    (5, Goal::CubeKeepJumping),
                    (2, Goal::CubeAttack { tired: 0 }),
                ]),
                Selector::new(vec![
                    of_kind(1, PreyKind::Player, true, false, 60),
                    of_kind(3, PreyKind::IronGolem, true, false, 60),
                ]),
            );
        }
        // `Blaze.registerGoals`: BlazeAttackGoal(4) — ближний бой и залпы
        // ведёт `blaze_ai_step` каждый тик; в селекторе остаются
        // RandomStrollGoal(7), LookAtPlayer(8), RandomLookAround(8).
        Species::Blaze => {
            return (
                Selector::new(vec![
                    (5, Goal::HeadHome { to: [0.0; 3] }),
                    stroll_at(7, 1.0),
                    look(8, 8.0),
                    around(8),
                ]),
                Selector::new(vec![hurt_by(1, true), nearest(2, false)]),
            );
        }
        // `WitherSkeleton`: цели скелета, но с мечом, и ненависть к пиглинам.
        Species::WitherSkeleton => {
            let attack = Melee::new(f64::from(1.2f32), false);
            return (
                Selector::new(vec![
                    (2, Goal::RestrictSun),
                    (
                        3,
                        Goal::FleeSun {
                            speed: 1.0,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        3,
                        Goal::AvoidKin {
                            walk: 1.0,
                            sprint: 1.2,
                            range: 6.0,
                            kind: AvoidKind::WolfAll,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (4, Goal::Melee(Box::new(attack))),
                    stroll_at(5, 1.0),
                    look(6, 8.0),
                    around(6),
                ]),
                Selector::new(vec![
                    hurt_by(1, false),
                    of_kind(2, PreyKind::Player, true, false, 60),
                    of_kind(3, PreyKind::Piglin, true, false, 60),
                    of_kind(3, PreyKind::IronGolem, true, false, 60),
                    of_kind(3, PreyKind::Turtle, true, false, 60),
                ]),
            );
        }
        // `ZombifiedPiglin.addBehaviourGoals` поверх `Zombie.registerGoals`.
        Species::ZombifiedPiglin => {
            return (
                Selector::new(vec![
                    (1, Goal::Spear(Box::default())),
                    (2, Goal::Melee(Box::new(Melee::new(1.0, true)))),
                    (4, Goal::Visit(Box::new(Visit::eggs()))),
                    stroll_at(7, 1.0),
                    look(8, 8.0),
                    around(8),
                ]),
                Selector::new(vec![
                    hurt_by(1, true),
                    angry_player(2),
                    reset_anger(3, true),
                ]),
            );
        }
        // `Enderman.registerGoals`; кто смотрит в глаза, говорит `play`.
        Species::Enderman => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (1, Goal::EndermanFreeze),
                    (2, Goal::Melee(Box::new(Melee::new(1.0, false)))),
                    stroll_at(7, 1.0),
                    look(8, 8.0),
                    around(8),
                    (10, Goal::EndermanHands { leave: true }),
                    (11, Goal::EndermanHands { leave: false }),
                ]),
                Selector::new(vec![
                    (
                        1,
                        Goal::EndermanLook {
                            pending: None,
                            aggro: 0,
                            tg: TargetState::default(),
                        },
                    ),
                    hurt_by(2, false),
                    of_kind(3, PreyKind::Endermite, true, false, 60),
                    reset_anger(4, false),
                ]),
            );
        }
        // Аксолотль: вода/суша (`AmphibiousPathNavigation`), охота на
        // `#minecraft:axolotl_hunt_targets` (`MeleeAttack(20)`, урон 2) и
        // случайное плавание.
        Species::Axolotl => {
            let mut attack = Melee::new(0.6, false);
            attack.follow = true;
            return (
                Selector::new(vec![
                    // `AxolotlAi.initIdleActivity`: пара, затем корм в руке.
                    (
                        1,
                        Goal::Breed {
                            speed: 0.2,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (2, Goal::Melee(Box::new(attack))),
                    (
                        2,
                        Goal::Tempt {
                            speed: 0.5,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        2,
                        Goal::FollowParent {
                            speed: f64::from(0.6f32),
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (3, Goal::Shore(Shore::default())),
                    (
                        4,
                        Goal::Stroll {
                            speed: 0.5,
                            interval: 1,
                            avoid_water: false,
                            swim: true,
                            to: [0.0; 3],
                        },
                    ),
                    (6, muse(species)),
                ]),
                Selector::default(),
            );
        }
        // `Dolphin.registerGoals`. Предметы (`MoveToItemGoal`) ведёт
        // `dolphin_ai_step`.
        Species::Dolphin => {
            return (
                Selector::new(vec![
                    (0, Goal::Aqua(Aqua::BreathAir)),
                    (1, Goal::Aqua(Aqua::Treasure { stuck: false })),
                    (2, Goal::Aqua(Aqua::SwimWithPlayer { player: None })),
                    (
                        4,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 10,
                            avoid_water: false,
                            swim: true,
                            to: [0.0; 3],
                        },
                    ),
                    around(4),
                    look(5, 6.0),
                    (5, Goal::Aqua(Aqua::Jump { breached: false })),
                    (
                        6,
                        Goal::Melee(Box::new(Melee::new(f64::from(1.2f32), true))),
                    ),
                    (
                        8,
                        Goal::Aqua(Aqua::Escort {
                            recalc: 0,
                            ahead: false,
                        }),
                    ),
                    (
                        9,
                        Goal::AvoidKin {
                            walk: 1.0,
                            sprint: 1.0,
                            range: 8.0,
                            kind: AvoidKind::Guardian,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                ]),
                Selector::new(vec![hurt_by(1, true)]),
            );
        }
        // `TadpoleAi`: плавание и приманка слизнем.
        Species::Tadpole => {
            return (
                Selector::new(vec![
                    (
                        1,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        3,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        4,
                        Goal::Stroll {
                            speed: 0.5,
                            interval: 1,
                            avoid_water: false,
                            swim: true,
                            to: [0.0; 3],
                        },
                    ),
                    (6, muse(species)),
                ]),
                Selector::default(),
            );
        }
        Species::Nautilus | Species::ZombieNautilus => {
            let mut goals = Vec::new();
            if species == Species::Nautilus {
                goals.push((
                    0,
                    Goal::Panic {
                        speed: 1.6,
                        to: [0.0; 3],
                    },
                ));
                goals.push((
                    1,
                    Goal::Breed {
                        speed: 0.4,
                        partner: None,
                        love_time: 0,
                    },
                ));
            }
            goals.push((
                2,
                Goal::Tempt {
                    speed: if species == Species::Nautilus {
                        1.3
                    } else {
                        0.9
                    },
                    calm_down: 0,
                    player: None,
                    can_scare: false,
                    anchor: None,
                },
            ));
            goals.push((
                4,
                Goal::Stroll {
                    speed: 1.0,
                    interval: 40,
                    avoid_water: false,
                    swim: true,
                    to: [0.0; 3],
                },
            ));
            return (Selector::new(goals), Selector::default());
        }
        // Спрут плывёт толчками, без навигации (`squid::think`).
        Species::Squid | Species::GlowSquid => {
            return (Selector::default(), Selector::default());
        }
        // `AbstractFish.registerGoals`; стая — у `AbstractSchoolingFish`.
        Species::Cod | Species::Salmon | Species::TropicalFish | Species::Pufferfish => {
            let mut goals = vec![
                (
                    0,
                    Goal::Panic {
                        speed: 1.25,
                        to: [0.0; 3],
                    },
                ),
                (
                    2,
                    Goal::AvoidPlayer {
                        walk: 1.6,
                        sprint: 1.4,
                        range: 8.0,
                        from: [0.0; 3],
                        to: [0.0; 3],
                    },
                ),
                (
                    4,
                    Goal::Stroll {
                        speed: 1.0,
                        interval: 40,
                        avoid_water: false,
                        swim: true,
                        to: [0.0; 3],
                    },
                ),
            ];
            if shoals(species) {
                goals.push((
                    5,
                    Goal::Aqua(Aqua::School {
                        wait: None,
                        recalc: 0,
                    }),
                ));
            }
            return (Selector::new(goals), Selector::default());
        }
        // `Guardian.registerGoals`: луч (4) ведёт `guardian_ai_step`.
        Species::Guardian | Species::ElderGuardian => {
            return (
                Selector::new(vec![
                    (5, Goal::HeadHome { to: [0.0; 3] }),
                    (
                        7,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 80,
                            avoid_water: false,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    look(8, 8.0),
                    glance(8, LookKind::Own, 12.0, 0.01),
                    around(9),
                ]),
                Selector::new(vec![nearest(1, false)]),
            );
        }
        // `Silverfish.registerGoals`: Float, MeleeAttackGoal(4),
        // SilverfishMergeWithStoneGoal(5) — он же RandomStrollGoal с
        // интервалом 10. Пробуждение сородичей — отдельный таймер в play.
        Species::Silverfish => {
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (1, Goal::Errand(Errand::ClimbSnow)),
                    (4, Goal::Melee(Box::new(Melee::new(1.0, false)))),
                    (
                        5,
                        Goal::SilverfishMerge {
                            pos: None,
                            to: [0.0; 3],
                        },
                    ),
                ]),
                Selector::new(vec![hurt_by(1, true), nearest(2, false)]),
            );
        }
        // `Endermite.registerGoals`: Float, MeleeAttackGoal(2),
        // WaterAvoidingRandomStrollGoal(3), LookAtPlayerGoal(7, 8),
        // RandomLookAroundGoal(8).
        Species::Endermite => {
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (1, Goal::Errand(Errand::ClimbSnow)),
                    (2, Goal::Melee(Box::new(Melee::new(1.0, false)))),
                    stroll_at(3, 1.0),
                    look(7, 8.0),
                    around(8),
                ]),
                Selector::new(vec![hurt_by(1, true), nearest(2, false)]),
            );
        }
        Species::Bat => {
            return (Selector::default(), Selector::default());
        }
        Species::Bee => {
            let bee = |priority, goal| (priority, Goal::Bee(Box::new(goal)));
            let mut attack = Melee::new(f64::from(1.4f32), false);
            attack.follow = true;
            return (
                Selector::new(vec![
                    (0, Goal::Melee(Box::new(attack))),
                    bee(1, BeeGoal::EnterHive),
                    (
                        2,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        3,
                        Goal::Tempt {
                            speed: 1.25,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    bee(3, BeeGoal::validate_hive()),
                    bee(3, BeeGoal::validate_flower()),
                    bee(4, BeeGoal::pollinate()),
                    (
                        5,
                        Goal::FollowParent {
                            speed: 1.25,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    bee(5, BeeGoal::LocateHive),
                    bee(5, BeeGoal::go_to_hive()),
                    bee(6, BeeGoal::GoToFlower { ticks: 0 }),
                    bee(7, BeeGoal::GrowCrop),
                    bee(8, BeeGoal::Wander),
                    (9, Goal::Float),
                ]),
                Selector::new(vec![
                    hurt_by(1, true),
                    angry_player(2),
                    reset_anger(3, true),
                ]),
            );
        }
        // `PiglinAi`: нападает на игроков без золота и охотится на взрослых
        // хоглинов (кроме `CannotHunt`/`HUNTED_RECENTLY`); золото и бартер —
        // в `play/mobs.rs`.
        Species::Piglin => {
            let mut attack = Melee::new(1.0, true);
            attack.follow = true;
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (1, Goal::Covet(Covet::default())),
                    (2, Goal::RangedCrossbow(Box::new(RangedCrossbow::new(1.0)))),
                    (2, Goal::Lance(Box::default())),
                    (3, Goal::Melee(Box::new(attack))),
                    (4, Goal::Retreat),
                    (5, shun()),
                    (6, Goal::PiglinLife(Box::default())),
                ]),
                Selector::new(vec![
                    hurt_by(1, false),
                    of_kind(2, PreyKind::Other, true, false, 60),
                    of_kind(3, PreyKind::Player, true, false, 60),
                    (
                        4,
                        Goal::HuntHoglin {
                            tg: TargetState::default(),
                        },
                    ),
                ]),
            );
        }
        // `Witch.registerGoals`: питьё — в `play/mobs`.
        Species::Witch => {
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (2, Goal::Lob(Lob::new(1.0, 60, 10.0))),
                    stroll_at(2, 1.0),
                    look(3, 8.0),
                    around(3),
                    (1, Goal::ObtainBanner { item: None }),
                    (
                        3,
                        Goal::RaidPathfind {
                            speed: 1.0,
                            next_recruit: 0,
                        },
                    ),
                    (4, patrol()),
                    (
                        4,
                        Goal::RaidMoveVillage {
                            speed: 1.05,
                            poi: None,
                            visited: Vec::new(),
                            stuck: false,
                        },
                    ),
                    (5, Goal::RaidCelebration),
                ]),
                Selector::new(vec![
                    hurt_by(1, false),
                    (
                        2,
                        Goal::Errand(Errand::HealRaider {
                            tg: TargetState::default(),
                        }),
                    ),
                    nearest(3, false),
                ]),
            );
        }
        // `Wolf.registerGoals`. Месть за хозяина (`OwnerHurtBy`, `OwnerHurt`)
        // ведёт `DefendTrusted`.
        Species::Wolf => {
            let mut attack = Melee::new(1.0, false);
            attack.follow = true;
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (
                        1,
                        Goal::Panic {
                            speed: 1.5,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        3,
                        Goal::AvoidKin {
                            walk: 1.5,
                            sprint: 1.5,
                            range: 24.0,
                            kind: AvoidKind::Llama,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (
                        4,
                        Goal::Leap {
                            y: f64::from(0.4f32),
                            target: None,
                        },
                    ),
                    (5, Goal::Melee(Box::new(attack))),
                    (
                        6,
                        Goal::FollowOwner {
                            speed: 1.0,
                            start: 10.0,
                            stop: 2.0,
                            recalc: 0,
                        },
                    ),
                    (
                        7,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    stroll_at(8, 1.0),
                    (
                        9,
                        Goal::Errand(Errand::Beg {
                            player: None,
                            time: 0,
                        }),
                    ),
                    look(10, 8.0),
                    around(10),
                ]),
                Selector::new(vec![
                    (
                        1,
                        Goal::DefendTrusted {
                            dealt: false,
                            target: None,
                            timestamp: 0,
                            tg: TargetState::default(),
                        },
                    ),
                    (
                        2,
                        Goal::DefendTrusted {
                            dealt: true,
                            target: None,
                            timestamp: 0,
                            tg: TargetState::default(),
                        },
                    ),
                    hurt_by(3, true),
                    angry_player(4),
                    (
                        5,
                        Goal::NearestPrey {
                            interval: reduced(10),
                            see: false,
                            tg: TargetState::default(),
                        },
                    ),
                    of_kind(7, PreyKind::Skeleton, false, false, 60),
                    reset_anger(8, true),
                ]),
            );
        }
        // `SnowGolem.registerGoals`; цели — `Enemy`.
        Species::SnowGolem => {
            return (
                Selector::new(vec![
                    (1, Goal::Lob(Lob::new(1.25, 20, 10.0))),
                    stroll_at(2, 1.0),
                    look(3, 6.0),
                    around(4),
                ]),
                Selector::new(vec![(
                    1,
                    Goal::NearestPrey {
                        interval: reduced(10),
                        see: true,
                        tg: TargetState::default(),
                    },
                )]),
            );
        }
        // `IronGolem.registerGoals`: `MeleeAttackGoal(1.0, true)`, прогулка
        // 0.6, взгляд; цели — обидчик и `Enemy && !Creeper`.
        Species::IronGolem => {
            let mut attack = Melee::new(1.0, false);
            attack.follow = true;
            return (
                Selector::new(vec![
                    (1, Goal::Melee(Box::new(attack))),
                    (
                        2,
                        Goal::MoveTowardsTarget {
                            speed: 0.9,
                            within: 32.0,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        2,
                        Goal::MoveBackToVillage {
                            speed: 0.6,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        4,
                        Goal::GolemStroll {
                            speed: 0.6,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        5,
                        Goal::OfferFlower {
                            ticks: 0,
                            target: None,
                        },
                    ),
                    look(7, 6.0),
                    around(8),
                ]),
                Selector::new(vec![
                    (
                        1,
                        Goal::DefendVillage {
                            foe: None,
                            tg: TargetState::default(),
                        },
                    ),
                    hurt_by(2, false),
                    angry_player(3),
                    reset_anger(4, false),
                    (
                        3,
                        Goal::NearestPrey {
                            interval: reduced(5),
                            see: false,
                            tg: TargetState::default(),
                        },
                    ),
                ]),
            );
        }
        // `CopperGolemAi`: `AnimalPanic(1.5)`, `SetEntityLookTargetSometimes`
        // (игрок в 6 блоках), `RunOne` с прогулкой 1.0 (2×2) при кулдауне.
        Species::CopperGolem => {
            return (
                Selector::new(vec![
                    (
                        1,
                        Goal::Panic {
                            speed: 1.5,
                            to: [0.0; 3],
                        },
                    ),
                    stroll_at(5, 1.0),
                    (6, muse(species)),
                ]),
                Selector::default(),
            );
        }
        // `Phantom.registerGoals`: стратегия (1, флагов нет), пикирование (2,
        // MOVE), кружение (3, MOVE); цель — только бессонные игроки (1, TARGET).
        Species::Phantom => {
            return (
                Selector::new(vec![
                    (1, Goal::PhantomAttackStrategy { next_sweep: 0 }),
                    (
                        2,
                        Goal::PhantomSweepAttack {
                            cat_search_tick: 0,
                            scared: false,
                        },
                    ),
                    (
                        3,
                        Goal::PhantomCircleAroundAnchor {
                            angle: 0.0,
                            distance: 0.0,
                            height: 0.0,
                            clockwise: 0.0,
                        },
                    ),
                ]),
                Selector::new(vec![(
                    1,
                    Goal::PhantomTarget {
                        next_scan: reduced(20),
                        found: None,
                    },
                )]),
            );
        }
        Species::Wither => {
            return (
                Selector::new(vec![
                    (0, Goal::WitherCharge),
                    (
                        2,
                        Goal::WitherSkulls {
                            attack_time: -1,
                            see_time: 0,
                        },
                    ),
                    (
                        5,
                        Goal::FlyingStroll {
                            speed: 1.0,
                            to: [0.0; 3],
                        },
                    ),
                    look(6, 8.0),
                    around(7),
                ]),
                Selector::new(vec![
                    hurt_by(1, false),
                    (
                        2,
                        Goal::NearestPrey {
                            interval: 0,
                            see: false,
                            tg: TargetState::default(),
                        },
                    ),
                ]),
            );
        }
        // Не `Mob`: целей нет.
        Species::Mannequin => return Default::default(),
        Species::EnderDragon | Species::EndCrystal => return Default::default(),
        // `Parrot.registerGoals`.
        Species::Parrot => {
            return (
                Selector::new(vec![
                    (
                        0,
                        Goal::Panic {
                            speed: 1.25,
                            to: [0.0; 3],
                        },
                    ),
                    (0, Goal::Float),
                    look(1, 8.0),
                    (
                        2,
                        Goal::FollowOwner {
                            speed: 1.0,
                            start: 5.0,
                            stop: 1.0,
                            recalc: 0,
                        },
                    ),
                    (2, Goal::Errand(Errand::Wander { to: [0.0; 3] })),
                    (3, Goal::Errand(Errand::Shoulder)),
                    (
                        3,
                        Goal::Errand(Errand::FollowMob {
                            stop: 3.0,
                            area: 7.0,
                            leader: None,
                            recalc: 0,
                        }),
                    ),
                ]),
                Selector::default(),
            );
        }
        // `Ocelot.registerGoals` + `reassessTrustingGoals`: приманка рыбой
        // (3), убегание от игрока без доверия (4), прыжок (7), своя атака (8),
        // размножение (9), прогулка (10), взгляд (11). Цель — курица и
        // детёныш черепахи на суше (`Turtle.BABY_ON_LAND_SELECTOR`).
        Species::Ocelot => {
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (
                        3,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: true,
                            anchor: None,
                        },
                    ),
                    (
                        4,
                        Goal::AvoidPlayer {
                            walk: 0.8,
                            sprint: 1.33,
                            range: 16.0,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (
                        7,
                        Goal::Leap {
                            y: 0.3,
                            target: None,
                        },
                    ),
                    (
                        8,
                        Goal::OcelotAttack {
                            target: None,
                            attack_time: 0,
                        },
                    ),
                    (
                        9,
                        Goal::Breed {
                            speed: 0.8,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        10,
                        Goal::Stroll {
                            speed: 0.8,
                            interval: 120,
                            avoid_water: true,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        11,
                        Goal::LookAtPlayer {
                            range: 10.0,
                            at: None,
                            time: 0,
                        },
                    ),
                ]),
                Selector::new(vec![(
                    1,
                    Goal::NearestPrey {
                        interval: reduced(10),
                        see: false,
                        tg: TargetState::default(),
                    },
                )]),
            );
        }
        // `Fox.registerGoals` (без сна): паника 2.2, размножение 1.0,
        // убегание от игроков 1.6/1.4, волков и белых медведей по 8 блоков,
        // охота на кур и кроликов, поедание ягод на 10, прыжок 0.4, ближний
        // бой 1.2, родитель 1.25, прогулка и подбор предметов на 11, взгляд 24.
        Species::Fox => {
            let mut melee = Melee::new(1.2, false);
            melee.follow = true;
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (0, Goal::Errand(Errand::ClimbSnow)),
                    (1, Goal::Fox(FoxGoal::Faceplant { left: 0 })),
                    (
                        2,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        3,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        4,
                        Goal::AvoidPlayer {
                            walk: 1.6,
                            sprint: 1.4,
                            range: 16.0,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (
                        4,
                        Goal::AvoidKin {
                            walk: 1.6,
                            sprint: 1.4,
                            range: 8.0,
                            kind: AvoidKind::Wolf,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (
                        4,
                        Goal::AvoidKin {
                            walk: 1.6,
                            sprint: 1.4,
                            range: 8.0,
                            kind: AvoidKind::PolarBear,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (5, Goal::Fox(FoxGoal::Stalk)),
                    (6, Goal::Fox(FoxGoal::Pounce)),
                    (
                        6,
                        Goal::Fox(FoxGoal::Shelter {
                            wait: reduced(100),
                            to: [0.0; 3],
                        }),
                    ),
                    (7, Goal::Melee(Box::new(melee))),
                    (
                        7,
                        Goal::Fox(FoxGoal::Sleep {
                            wait: rand::random::<u32>() as i32 & 63,
                        }),
                    ),
                    (
                        8,
                        Goal::FollowParent {
                            speed: 1.25,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (9, Goal::Visit(Box::new(Visit::Stroll { to: [0; 3] }))),
                    (
                        10,
                        Goal::FoxEatBerries {
                            target: None,
                            wait: 0,
                            next_start: 0,
                            try_ticks: 0,
                            max_stay: 0,
                        },
                    ),
                    (
                        10,
                        Goal::Leap {
                            y: 0.4,
                            target: None,
                        },
                    ),
                    (
                        11,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 120,
                            avoid_water: true,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    (11, Goal::FoxSearchForItems { target: None }),
                    (
                        12,
                        Goal::LookAtPlayer {
                            range: 24.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        13,
                        Goal::Fox(FoxGoal::Perch {
                            rel: [0.0; 2],
                            time: 0,
                            looks: 0,
                        }),
                    ),
                ]),
                Selector::new(vec![
                    (
                        3,
                        Goal::DefendTrusted {
                            dealt: false,
                            target: None,
                            timestamp: 0,
                            tg: TargetState::default(),
                        },
                    ),
                    (4, Goal::Fox(FoxGoal::hunt(true))),
                    (6, Goal::Fox(FoxGoal::hunt(false))),
                ]),
            );
        }
        // `GoatAi`: паника 2.0, размножение 1.0, приманка 1.1, таран
        // (600–6000 тиков, крикун 100–300), родитель 1.25, прогулка 1.0,
        // взгляд на игрока 6; длинный прыжок — раз в 600–6000 тиков.
        Species::Goat => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        1,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        1,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        2,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        2,
                        Goal::GoatRam {
                            cooldown: -1,
                            target: None,
                            prepare: 0,
                            ram: 0,
                        },
                    ),
                    (2, Goal::LongJump(Box::default())),
                    (
                        3,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (4, muse(species)),
                ]),
                Selector::default(),
            );
        }
        // `Panda.registerGoals`: паника 2.0, размножение 1.0, атака 1.2,
        // приманка бамбуком 1.0, сидит/лежит/кувыркается, взгляд 6,
        // родитель 1.25, прогулка 1.0; цель — только обидчик.
        Species::Panda => {
            let mut melee = Melee::new(1.2, false);
            melee.follow = true;
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        2,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        2,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (3, Goal::Melee(Box::new(melee))),
                    (
                        4,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        6,
                        Goal::AvoidPlayer {
                            walk: 2.0,
                            sprint: 2.0,
                            range: 8.0,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (
                        6,
                        Goal::AvoidKin {
                            walk: 2.0,
                            sprint: 2.0,
                            range: 4.0,
                            kind: AvoidKind::Monster,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (7, Goal::Panda(PandaGoal::Sit { wait: 0 })),
                    (8, Goal::Panda(PandaGoal::Lie { wait: 0 })),
                    (8, Goal::PandaSneeze),
                    (
                        9,
                        Goal::LookAtPlayer {
                            range: 6.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        10,
                        Goal::LookAround {
                            rel: [0.0; 2],
                            time: 0,
                        },
                    ),
                    (12, Goal::Panda(PandaGoal::Roll)),
                    (
                        13,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (
                        14,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 120,
                            avoid_water: true,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                ]),
                Selector::new(vec![hurt_by(1, true)]),
            );
        }
        // `FrogAi`: паника 2.0, размножение 1.0, приманка слизнем 1.25, язык по
        // мелким кубам, дальний прыжок, выход на берег, кваканье и прогулка.
        // Ни `FloatGoal`, ни следования за родителем у лягушки нет.
        Species::Frog => {
            return (
                Selector::new(vec![
                    (
                        1,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        1,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        2,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        2,
                        Goal::FrogTongue {
                            target: None,
                            shun: None,
                            time: -1,
                            wait: 0,
                            left: 0,
                        },
                    ),
                    (3, Goal::LongJump(Box::default())),
                    (4, Goal::Shore(Shore::default())),
                    (5, Goal::Croak { left: 0 }),
                    (
                        5,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 1,
                            avoid_water: false,
                            swim: true,
                            to: [0.0; 3],
                        },
                    ),
                    (6, muse(species)),
                ]),
                Selector::default(),
            );
        }
        // `SnifferAi`: паника, размножение и приманка torchflower seeds,
        // выкапывание древних семян (SCENTING→SNIFFING→SEARCHING→DIGGING→
        // RISING), родитель 1.25, прогулка 1.0, взгляд 6.
        Species::Sniffer => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        1,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        1,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        2,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        2,
                        Goal::SnifferDig {
                            cooldown: 0,
                            phase: 0,
                            time: 0,
                            target: None,
                        },
                    ),
                    (4, muse(species)),
                ]),
                Selector::default(),
            );
        }
        // `Strider.registerGoals`: паника 1.65, размножение 1.0, приманка
        // warped fungus 1.4, родитель 1.0, прогулка 1.0/60, взгляд 8.
        Species::Strider => {
            return (
                Selector::new(vec![
                    (
                        1,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        2,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        3,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (4, Goal::StriderLava { target: None }),
                    (
                        5,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (
                        7,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 60,
                            avoid_water: false,
                            swim: true,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        8,
                        Goal::LookAtPlayer {
                            range: 8.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        8,
                        Goal::LookAround {
                            rel: [0.0; 2],
                            time: 0,
                        },
                    ),
                    glance(9, LookKind::Own, 8.0, 0.02),
                ]),
                Selector::default(),
            );
        }
        // `Turtle.registerGoals`: паника 1.2, размножение/кладка 1.0,
        // приманка seagrass 1.1, родитель 1.0, взгляд 8, прогулка 1.0/100.
        Species::Turtle => {
            return (
                Selector::new(vec![
                    (
                        0,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        1,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        1,
                        Goal::TurtleLayEgg {
                            time: 0,
                            cooldown: 0,
                        },
                    ),
                    (
                        2,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        3,
                        Goal::TurtleGoWater {
                            target: None,
                            wait: 0,
                            tries: 0,
                        },
                    ),
                    (
                        4,
                        Goal::TurtleGoHome {
                            stuck: false,
                            tries: 0,
                        },
                    ),
                    (7, Goal::TurtleTravel { stuck: false }),
                    (
                        8,
                        Goal::LookAtPlayer {
                            range: 8.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        9,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 100,
                            avoid_water: false,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                ]),
                Selector::default(),
            );
        }
        // `AllayAi`: полёт, случайная прогулка, взгляд на игрока и вокруг.
        Species::Allay => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        0,
                        Goal::Panic {
                            speed: 2.5,
                            to: [0.0; 3],
                        },
                    ),
                    (1, Goal::AllayDeliver { to: [0.0; 3] }),
                    (
                        2,
                        Goal::AllayPickup {
                            target: None,
                            to: [0.0; 3],
                        },
                    ),
                    (3, Goal::AllayFollow { to: [0.0; 3] }),
                    (4, Goal::Roam(Roam::new(1.0, (30, 60)))),
                    (5, muse(species)),
                ]),
                Selector::default(),
            );
        }
        // `CamelAi`/`AbstractHorse`: плавание, паника 1.6, размножение 1.0,
        // приманка кактусом 1.25, родитель 1.0, прогулка 1.0/60, взгляд 8.
        Species::Camel | Species::CamelHusk => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        1,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        1,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        2,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        5,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (5, muse(species)),
                ]),
                Selector::default(),
            );
        }
        // `PolarBear.registerGoals`.
        Species::PolarBear => {
            let mut attack = Melee::new(1.25, false);
            attack.follow = true;
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (1, Goal::Melee(Box::new(attack))),
                    (
                        1,
                        Goal::Panic {
                            speed: 2.0,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        4,
                        Goal::FollowParent {
                            speed: 1.25,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (
                        5,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 120,
                            avoid_water: false,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    look(6, 6.0),
                    around(7),
                ]),
                Selector::new(vec![
                    hurt_by(1, true),
                    (
                        2,
                        Goal::Errand(Errand::GuardCub {
                            tg: TargetState::default(),
                        }),
                    ),
                    angry_player(3),
                    (
                        4,
                        Goal::NearestPrey {
                            interval: reduced(10),
                            see: true,
                            tg: TargetState::default(),
                        },
                    ),
                    reset_anger(5, false),
                ]),
            );
        }
        // `Cat.registerGoals`; сидеть по приказу — в `server_ai_step`.
        Species::Cat => {
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (
                        1,
                        Goal::Panic {
                            speed: 1.5,
                            to: [0.0; 3],
                        },
                    ),
                    (3, Goal::CatRelax),
                    (
                        4,
                        Goal::Tempt {
                            speed: 0.6,
                            calm_down: 0,
                            player: None,
                            can_scare: true,
                            anchor: None,
                        },
                    ),
                    (
                        4,
                        Goal::AvoidPlayer {
                            walk: 0.8,
                            sprint: 1.33,
                            range: 16.0,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (5, Goal::CatLieOnBlock),
                    (
                        6,
                        Goal::FollowOwner {
                            speed: 1.0,
                            start: 10.0,
                            stop: 5.0,
                            recalc: 0,
                        },
                    ),
                    (7, Goal::CatSitOnBlock),
                    (
                        8,
                        Goal::Leap {
                            y: f64::from(0.3f32),
                            target: None,
                        },
                    ),
                    (
                        9,
                        Goal::OcelotAttack {
                            target: None,
                            attack_time: 0,
                        },
                    ),
                    (
                        10,
                        Goal::Breed {
                            speed: 0.8,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    stroll_at(11, 0.8),
                    look(12, 10.0),
                ]),
                Selector::new(vec![(
                    1,
                    Goal::NearestPrey {
                        interval: reduced(10),
                        see: false,
                        tg: TargetState::default(),
                    },
                )]),
            );
        }
        // `Rabbit.registerGoals`; кролик-убийца — [`killer_rabbit`].
        Species::Rabbit => {
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (1, Goal::Errand(Errand::ClimbSnow)),
                    (
                        1,
                        Goal::Panic {
                            speed: 2.2,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        2,
                        Goal::Breed {
                            speed: 0.8,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        3,
                        Goal::Tempt {
                            speed: 1.0,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        4,
                        Goal::AvoidPlayer {
                            walk: 2.2,
                            sprint: 2.2,
                            range: 8.0,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (
                        4,
                        Goal::AvoidKin {
                            walk: 2.2,
                            sprint: 2.2,
                            range: 10.0,
                            kind: AvoidKind::WolfAll,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (
                        4,
                        Goal::AvoidKin {
                            walk: 2.2,
                            sprint: 2.2,
                            range: 4.0,
                            kind: AvoidKind::Monster,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (
                        5,
                        Goal::RabbitRaidGarden {
                            target: None,
                            next_start: 0,
                            try_ticks: 0,
                            max_stay: 0,
                            can_raid: false,
                        },
                    ),
                    stroll_at(6, 0.6),
                    look(11, 10.0),
                ]),
                Selector::default(),
            );
        }
        _ => {}
    }
    // Животные: `Cow`, `Pig`, `Sheep`, `Chicken`. У овцы своя нумерация:
    // `EatBlockGoal` на 5, прогулка и взгляд сдвинуты на единицу.
    let sheep = species == Species::Sheep;
    let pig = u8::from(species == Species::Pig);
    let shift = u8::from(sheep) + pig;
    let mut goals = vec![
        (0, Goal::Float),
        (
            1,
            Goal::Panic {
                speed: info.panic_speed,
                to: [0.0; 3],
            },
        ),
        (
            2 + pig,
            Goal::Breed {
                speed: 1.0,
                partner: None,
                love_time: 0,
            },
        ),
        (
            3 + pig,
            Goal::Tempt {
                speed: info.tempt_speed,
                calm_down: 0,
                player: None,
                can_scare: false,
                anchor: None,
            },
        ),
        (
            4 + pig,
            Goal::FollowParent {
                speed: info.follow_parent_speed,
                parent: None,
                recalc: 0,
            },
        ),
    ];
    if sheep {
        goals.push((5, Goal::EatBlock { tick: 0 }));
    }
    if species == Species::Armadillo {
        goals.push((5, muse(species)));
        return (Selector::new(goals), Selector::default());
    }
    goals.push(stroll_at(5 + shift, 1.0));
    goals.push(look(6 + shift, 6.0));
    goals.push(around(7 + shift));
    (Selector::new(goals), Selector::default())
}

/// Чем мобы с «мозгом» заняты без дела (`initIdleActivity`).
fn muse(species: Species) -> Goal {
    let shares = |stroll, follow, gaze, sit, rest| Shares {
        stroll,
        follow,
        gaze,
        sit,
        rest,
    };
    let base = Habits {
        speed: 1.0,
        shares: Shares::default(),
        idle: (30, 60),
        glance: Some((30, 60)),
        around: false,
        patient: false,
    };
    Goal::Muse(Box::new(Muse::new(match species {
        Species::Armadillo => Habits {
            shares: shares(1, 1, 0, 0, 1),
            around: true,
            patient: true,
            ..base
        },
        Species::Camel | Species::CamelHusk => Habits {
            speed: 2.0,
            shares: shares(1, 1, 0, 1, 1),
            around: true,
            patient: true,
            ..base
        },
        Species::Goat => Habits {
            shares: shares(2, 2, 0, 0, 1),
            ..base
        },
        Species::Sniffer => Habits {
            shares: shares(1, 2, 1, 0, 2),
            idle: (5, 20),
            glance: None,
            ..base
        },
        Species::Warden => Habits {
            speed: 0.5,
            shares: shares(2, 0, 0, 0, 1),
            glance: None,
            ..base
        },
        Species::CopperGolem => Habits {
            glance: Some((40, 80)),
            ..base
        },
        _ => base,
    })))
}

/// `NearestAttackableTargetGoal<Player>` с `isAngryAt`.
fn angry_player(priority: u8) -> (u8, Goal) {
    let tg = TargetState::default();
    (priority, Goal::AngryPlayer { tg })
}

fn reset_anger(priority: u8, alert: bool) -> (u8, Goal) {
    let timestamp = 0;
    (priority, Goal::ResetAnger { alert, timestamp })
}

/// `Rabbit.setVariant(EVIL)`: кролик-убийца нападает на игроков и волков.
pub fn killer_rabbit() -> (Selector, Selector) {
    let (mut goals, _) = for_species(Species::Rabbit);
    let mut attack = Melee::new(1.4, false);
    attack.follow = true;
    let more = Selector::new(vec![(4, Goal::Melee(Box::new(attack)))]);
    goals.goals.extend(more.goals);
    let of_kind = |kind| {
        let goal = Goal::NearestOfKind {
            kind,
            interval: reduced(10),
            see: true,
            day_neutral: false,
            tg: TargetState::default(),
        };
        (2, goal)
    };
    let revenge = Goal::HurtBy {
        alert: true,
        timestamp: 0,
        tg: TargetState::default(),
    };
    let targets = vec![
        (1, revenge),
        of_kind(PreyKind::Player),
        of_kind(PreyKind::Wolf),
    ];
    (goals, Selector::new(targets))
}

fn shun() -> Goal {
    Goal::Shun {
        to: [0.0; 3],
        speed: 1.0,
    }
}
