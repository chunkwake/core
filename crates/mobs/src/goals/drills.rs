//! Проверки целей на ровной площадке: копьё, дом, дверь, дыбы медведя.

use super::*;
use chunkwake_protocol::inventory::Stack;

fn foe(uuid: u128, pos: [f64; 3]) -> Prey {
    Prey {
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
    }
}

/// Тикает моба `ticks` раз: пол на 63, игроки из `foes`, `each` — после тика.
fn drill(m: &mut Mob, foes: &[Prey], ticks: u32, each: impl FnMut(&mut Mob, u32)) {
    drill_with(m, foes, &[], &[], ticks, each);
}

/// То же с предметами на земле и ссорами хозяев.
fn drill_with(
    m: &mut Mob,
    foes: &[Prey],
    items: &[crate::GroundItem],
    hurts: &[crate::TrustedHurt],
    ticks: u32,
    mut each: impl FnMut(&mut Mob, u32),
) {
    let shape = |p: [i32; 3]| if p[1] < 64 { crate::FULL } else { &[][..] };
    let dry = |_: [i32; 3]| false;
    let w = World {
        shape: &shape,
        water: &dry,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let mut seed = 5u32;
    let mut rand = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(seed >> 8) / f64::from(1 << 24)
    };
    // Разбойники видны рядом, но добычей не считаются.
    let raider = |p: &&Prey| !p.species.is_some_and(Species::is_raider);
    let prey: Vec<Prey> = foes.iter().filter(raider).cloned().collect();
    for tick in 0..ticks {
        let mut s = Senses {
            nautilus_targets: &[],
            level: &crate::PLAIN_LEVEL,
            team: None,
            players: &prey,
            untouchable: &[],
            grudges: &[],
            crowd: foes,
            rand: &mut rand,
            prey: &prey,
            tempters: &[],
            kin: &[],
            items,
            trusted_hurts: hurts,
            sight: &sight,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
        };
        crate::tick(m, &w, &mut s);
        each(m, tick);
    }
}

/// `SpearUseGoal`: опускает копьё с десяти блоков, пробегает сквозь цель,
/// возвращается и отдыхает, когда срок копья вышел.
#[test]
fn zombie_charges_with_the_spear() {
    const SPEAR: i32 = 777_001;
    crate::set_kinetic_items(|| vec![(SPEAR, 100)]);
    let mut m = Mob::new(Species::Zombie, [16.5, 64.0, 0.5], 1);
    m.on_ground = true;
    m.equipment[0] = Some(Stack::new(SPEAR, 1));
    let foes = [foe(7, [0.5, 64.0, 0.5])];
    let (mut lowered, mut raised, mut near) = (None, None, f64::MAX);
    let mut used = 0;
    drill(&mut m, &foes, 400, |m, tick| {
        if m.using_item.is_some() && lowered.is_none() {
            lowered = Some((tick, m.pos[0]));
        }
        if lowered.is_some() && raised.is_none() {
            near = near.min((m.pos[0] - 0.5).hypot(m.pos[2] - 0.5));
            if m.using_item.is_none() {
                raised = Some(tick);
            }
        }
        for o in m.out.drain(..) {
            if let Out::Stab { used: t } = o {
                used = used.max(t);
            }
        }
    });
    let (at, x) = lowered.expect("копьё не опущено");
    assert!((8.5..=10.6).contains(&x), "опустил в {x}");
    let end = raised.expect("копьё не поднято");
    // `reducedTickDelay(100)` тиков цели — сто обычных.
    assert!((98..=102).contains(&(end - at)), "держал {}", end - at);
    assert!(near < 2.5, "не добежал: {near}");
    assert!(used >= 98, "{used}");
}

/// `SpearAttack` пиглина: срок копья считается каждый тик, а не через один,
/// и выпад повторяется.
#[test]
fn piglin_charges_with_the_spear_again_and_again() {
    const SPEAR: i32 = 777_001;
    crate::set_kinetic_items(|| vec![(SPEAR, 100)]);
    let mut m = Mob::new(Species::Piglin, [16.5, 64.0, 0.5], 1);
    m.on_ground = true;
    m.equipment[0] = Some(Stack::new(SPEAR, 1));
    let foes = [foe(7, [0.5, 64.0, 0.5])];
    let (mut spans, mut since, mut first) = (Vec::new(), None, None);
    drill(&mut m, &foes, 600, |m, tick| {
        assert!(m.strike.take().is_none(), "ударил копьём как мечом");
        match (m.using_item.is_some(), since) {
            (true, None) => {
                since = Some(tick);
                first.get_or_insert(m.pos[0]);
            }
            (false, Some(from)) => {
                spans.push(tick - from);
                since = None;
            }
            _ => {}
        }
    });
    let x = first.expect("копьё не опущено");
    assert!((8.5..=10.6).contains(&x), "опустил в {x}");
    assert!(spans.len() >= 3, "{spans:?}");
    assert!(spans.iter().all(|t| (99..=101).contains(t)), "{spans:?}");
}

/// Без копья в руке таран не начинается: обычный бой.
#[test]
fn bare_handed_zombie_never_lowers_a_spear() {
    let mut m = Mob::new(Species::Zombie, [8.5, 64.0, 0.5], 1);
    m.on_ground = true;
    drill(&mut m, &[foe(7, [0.5, 64.0, 0.5])], 200, |m, _| {
        assert!(m.using_item.is_none());
    });
}

/// `MoveTowardsRestrictionGoal` и `GoalUtils.isRestricted`.
#[test]
fn homed_mob_returns_and_stays_near() {
    let mut m = Mob::new(Species::Blaze, [40.5, 64.0, 0.5], 1);
    m.on_ground = true;
    m.home = Some(([0, 64, 0], 12));
    let (mut far, mut back) = (0.0f64, None);
    drill(&mut m, &[], 3000, |m, tick| {
        if back.is_none() && m.within_home(m.pos) {
            back = Some(tick);
        }
        if back.is_some() {
            far = far.max(m.pos[0].hypot(m.pos[2]));
        }
    });
    assert!(back.is_some(), "не вернулся: {:?}", m.pos);
    assert!(far < 14.0, "ушёл из дома на {far}");
}

/// `PolarBearMeleeAttackGoal`: рядом с целью встаёт на дыбы и рычит, на
/// ударе опускается.
#[test]
fn polar_bear_rears_before_the_blow() {
    let mut m = Mob::new(Species::PolarBear, [3.4, 64.0, 0.5], 1);
    m.on_ground = true;
    m.target = Some(7);
    m.anger_time = 400;
    let foes = [foe(7, [0.5, 64.0, 0.5])];
    let (mut stood, mut growled, mut struck) = (false, false, false);
    drill(&mut m, &foes, 200, |m, _| {
        m.target = Some(7);
        stood |= m.bear_standing;
        growled |= m
            .out
            .drain(..)
            .any(|o| matches!(o, Out::Sound("minecraft:entity.polar_bear.warning", _)));
        if m.strike.take().is_some() {
            struck = true;
            assert!(!m.bear_standing, "бьёт стоя");
        }
    });
    assert!(stood && growled, "дыбы {stood}, рык {growled}");
    assert!(struck);
}

const BAMBOO: i32 = 777_002;

/// `PandaSitGoal`: садится с бамбуком в лапах, съедает его и встаёт.
#[test]
fn panda_sits_and_eats_its_bamboo() {
    crate::set_panda_food(|| vec![BAMBOO]);
    let mut m = Mob::new(Species::Panda, [0.5, 64.0, 0.5], 1);
    m.on_ground = true;
    m.equipment[0] = Some(Stack::new(BAMBOO, 1));
    let (mut sat, mut chewed, mut most, mut left) = (false, 0, 0, None);
    drill(&mut m, &[], 6000, |m, _| {
        sat |= m.panda_flag(crate::PANDA_SITTING) && m.equipment[0].is_some();
        most = most.max(m.panda_eat);
        for o in m.out.drain(..) {
            match o {
                Out::Sound("minecraft:entity.panda.eat", _) => chewed += 1,
                Out::PandaPaw { drop } => {
                    left.get_or_insert(drop);
                }
                _ => {}
            }
        }
    });
    assert!(sat, "не села");
    // Доедает не раньше сотого такта; иначе бросает то, что в лапах.
    match left {
        Some(None) => assert!(most > 100 && chewed >= 20, "{most} {chewed}"),
        Some(Some(held)) => assert_eq!(held.item, BAMBOO),
        None => panic!("бамбук так и остался в лапах"),
    }
}

/// Идёт к бамбуку на земле, а не садится где стоит.
#[test]
fn panda_walks_to_bamboo_on_the_ground() {
    crate::set_panda_food(|| vec![BAMBOO]);
    let item = |item| crate::GroundItem {
        id: 5,
        pos: [5.5, 64.0, 0.5],
        item,
        count: 1,
        pickup_delay: 0,
        ominous_banner: false,
        swallowable: false,
        loved: false,
    };
    let near = |kind| {
        let mut m = Mob::new(Species::Panda, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        let mut best = f64::MAX;
        drill_with(&mut m, &[], &[item(kind)], &[], 60, |m, _| {
            assert!(!m.panda_flag(crate::PANDA_SITTING));
            best = best.min((m.pos[0] - 5.5).hypot(m.pos[2] - 0.5));
        });
        best
    };
    assert!(near(BAMBOO) < 1.5, "не дошла");
    assert!(near(1) > 3.0, "пошла за чужим предметом");
}

/// `PandaRollGoal` и `handleRoll`: детёныш кувыркается 32 тика вперёд.
#[test]
fn baby_panda_rolls_forward() {
    let mut m = Mob::new(Species::Panda, [0.5, 64.0, 0.5], 1);
    m.on_ground = true;
    m.age = -24_000;
    let (mut began, mut ended, mut from) = (None, None, [0.0; 3]);
    let mut way = 0.0;
    drill(&mut m, &[], 6000, |m, tick| {
        let rolls = m.panda_flag(crate::PANDA_ROLLING);
        if rolls && began.is_none() {
            began = Some(tick);
            from = m.pos;
        }
        if !rolls && began.is_some() && ended.is_none() {
            ended = Some(tick);
            way = (m.pos[0] - from[0]).hypot(m.pos[2] - from[2]);
        }
    });
    let (a, b) = (began.expect("не кувыркнулась"), ended.unwrap());
    assert_eq!(b - a, 33);
    assert!((1.0..4.0).contains(&way), "{way}");
}

/// `PandaLieOnBackGoal`: на спину ложится только ленивая.
#[test]
fn only_a_lazy_panda_lies_on_its_back() {
    for lazy in [true, false] {
        let mut m = Mob::new(Species::Panda, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        if lazy {
            m.panda_main_gene = crate::PANDA_LAZY;
        }
        let mut lay = false;
        drill(&mut m, &[], 6000, |m, _| {
            lay |= m.panda_flag(crate::PANDA_ON_BACK);
        });
        assert_eq!(lay, lazy);
    }
}

/// `OwnerHurtByTargetGoal`, `OwnerHurtTargetGoal`, `Wolf.wantsToAttack`.
#[test]
fn wolf_joins_its_owners_quarrels() {
    let owner = foe(7, [2.5, 64.0, 0.5]);
    let joins = |species: Option<Species>, dealt: bool, tame: bool, whose: u128, sits: bool| {
        let mut m = Mob::new(Species::Wolf, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        m.tamed = true;
        m.owner = Some(7);
        m.sitting = sits;
        let hurts = [crate::TrustedHurt {
            trusted: 7,
            attacker: Prey {
                kind: PreyKind::Other,
                species,
                ..foe(9, [6.5, 64.0, 0.5])
            },
            at: 5,
            dealt,
            tame,
            owner: tame.then_some(whose),
        }];
        let mut took = false;
        drill_with(&mut m, &[owner], &[], &hurts, 6, |m, _| {
            took |= m.target == Some(9);
        });
        took
    };
    for dealt in [false, true] {
        assert!(joins(Some(Species::Zombie), dealt, false, 0, false));
        assert!(joins(Some(Species::Cow), dealt, false, 0, false));
        // Сидящий волк не вступается.
        assert!(!joins(Some(Species::Zombie), dealt, false, 0, true));
        assert!(!joins(Some(Species::Creeper), dealt, false, 0, false));
        assert!(!joins(Some(Species::Ghast), dealt, false, 0, false));
        // Свой волк — нет, чужой ручной — да, прочие ручные звери — нет.
        assert!(!joins(Some(Species::Wolf), dealt, true, 7, false));
        assert!(joins(Some(Species::Wolf), dealt, true, 8, false));
        assert!(!joins(Some(Species::Horse), dealt, true, 8, false));
    }
}

/// `FollowPlayerRiddenEntityGoal`: дельфин догоняет лодку и плывёт рядом.
#[test]
fn dolphin_escorts_a_moving_boat() {
    let shape = |p: [i32; 3]| if p[1] < 40 { crate::FULL } else { &[][..] };
    let water = |p: [i32; 3]| (40..63).contains(&p[1]);
    let w = World {
        shape: &shape,
        water: &water,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let sight = |_: [f64; 3], _: [f64; 3]| true;
    let mut seed = 5u32;
    let mut rand = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(seed >> 8) / f64::from(1 << 24)
    };
    let mut m = Mob::new(Species::Dolphin, [0.5, 60.0, -4.5], 1);
    m.in_water = true;
    m.air = 4800;
    let mut boat = [0.5, 62.5, 0.5];
    for _ in 0..300 {
        // Лодка плывёт на юг: `yaw` 0.
        boat[2] += 0.2;
        m.escort = Some((7, boat, 0.0));
        m.air = 4800;
        let mut s = Senses {
            nautilus_targets: &[],
            level: &crate::PLAIN_LEVEL,
            team: None,
            players: &[],
            untouchable: &[],
            grudges: &[],
            crowd: &[],
            rand: &mut rand,
            prey: &[],
            tempters: &[],
            kin: &[],
            items: &[],
            trusted_hurts: &[],
            sight: &sight,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
        };
        crate::tick(&mut m, &w, &mut s);
    }
    let off = dist2(m.pos, boat).sqrt();
    assert!(off < 16.0, "отстал на {off}: {:?} против {boat:?}", m.pos);
    assert!(m.pos[2] > 40.0, "не сдвинулся: {:?}", m.pos);
}

/// `NearestHealableRaiderTargetGoal`: ведьма лечит разбойника только в рейде.
#[test]
fn witch_throws_at_a_raider_only_in_a_raid() {
    let mate = Prey {
        kind: PreyKind::Other,
        species: Some(Species::Pillager),
        ..foe(9, [6.5, 64.0, 0.5])
    };
    let throws = |raid: bool| {
        let mut m = Mob::new(Species::Witch, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        m.raider_raid_active = raid;
        let mut thrown = 0;
        drill(&mut m, &[mate], 200, |m, _| {
            let hit = |o: &Out| matches!(o, Out::WitchAttack { target: 9 });
            thrown += m.out.drain(..).filter(hit).count();
        });
        thrown
    };
    assert_eq!(throws(false), 0);
    assert!(throws(true) > 0);
}

/// `StayCloseToTarget(4, 16, 2.25)`: тихоня срывается с места, когда игрок
/// дальше 16 блоков, и подлетает почти вплотную.
#[test]
fn allay_flies_right_up_to_its_player() {
    let mut m = Mob::new(Species::Allay, [0.5, 65.0, 0.5], 1);
    m.allay_liked = Some(7);
    let player = [20.5, 64.0, 0.5];
    let (mut fastest, mut nearest) = (0.0f64, f64::MAX);
    drill(&mut m, &[foe(7, player)], 200, |m, _| {
        fastest = fastest.max(m.nav.speed);
        nearest = nearest.min(dist2(m.pos, player).sqrt());
    });
    assert!((fastest - 2.25).abs() < 1e-9, "скорость {fastest}");
    assert!(nearest < 6.0, "подлетел на {nearest}");
}

/// `AxolotlAi`: на суше аксолотль ползёт на 0.15, пара — на 0.2.
#[test]
fn axolotl_crawls_ashore() {
    let m = Mob::new(Species::Axolotl, [0.5, 64.0, 0.5], 1);
    assert_eq!(ashore_speed(&m, false, 0.6), f64::from(0.15f32));
    assert_eq!(ashore_speed(&m, false, 0.2), 0.2);
    assert_eq!(ashore_speed(&m, true, 0.6), 0.6);
    let cow = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
    assert_eq!(ashore_speed(&cow, false, 1.25), 1.25);
}
