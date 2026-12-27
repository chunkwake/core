use super::village::section;
use super::*;

fn raid() -> Raid {
    Raid::new(7, Dimension::Overworld, [0, 64, 0], 5, 1)
}

/// Базовые количества волн совпадают с `Raid.RaiderType`.
#[test]
fn raid_wave_counts_match_vanilla() {
    let counts = |kind: RaiderKind, wave: usize| kind.wave_counts()[wave];
    // Easy (3 волны): 4 пиллера, 2 виндикатора + 3 пиллера, 3 пиллера + раввагер.
    assert_eq!(counts(RaiderKind::Pillager, 1), 4);
    assert_eq!(counts(RaiderKind::Vindicator, 2), 2);
    assert_eq!(counts(RaiderKind::Pillager, 3), 3);
    assert_eq!(counts(RaiderKind::Ravager, 3), 1);
    // Normal (5 волн): ведьмы на 4-й, эвокер на 5-й.
    assert_eq!(counts(RaiderKind::Witch, 4), 3);
    assert_eq!(counts(RaiderKind::Evoker, 5), 1);
    // Hard (7 волн): финальная волна 5 виндикаторов, 2 раввагера.
    assert_eq!(counts(RaiderKind::Vindicator, 7), 5);
    assert_eq!(counts(RaiderKind::Ravager, 7), 2);
    assert_eq!(counts(RaiderKind::Witch, 7), 1);
}

/// `Raid.getBannerComponentPatch`: восемь слоёв в ванильном порядке.
#[test]
fn ominous_banner_layers_match_vanilla() {
    let patterns: HashMap<String, i32> = [
        ("minecraft:rhombus", 0),
        ("minecraft:stripe_bottom", 1),
        ("minecraft:stripe_center", 2),
        ("minecraft:border", 3),
        ("minecraft:stripe_middle", 4),
        ("minecraft:half_horizontal", 5),
        ("minecraft:circle", 6),
    ]
    .into_iter()
    .map(|(name, id)| (name.to_owned(), id))
    .collect();
    assert_eq!(
        ominous_banner_layers(&patterns),
        vec![
            (0, 9),
            (1, 8),
            (2, 7),
            (3, 8),
            (4, 15),
            (5, 8),
            (6, 8),
            (3, 15),
        ]
    );
    // Неизвестные шаблоны (как `addIfRegistered`) выпадают.
    let only = HashMap::from([("minecraft:border".to_owned(), 3)]);
    assert_eq!(ominous_banner_layers(&only), vec![(3, 8), (3, 15)]);
}

/// `Raid.spawnGroup`: раввагеры получают наездников только на
/// Normal-волне 5 и Hard-волнах 7+.
#[test]
fn ravager_riders_match_vanilla() {
    use crate::mobs::Species;
    assert_eq!(ravager_rider(4, 0), None);
    assert_eq!(ravager_rider(5, 0), Some(Species::Pillager));
    assert_eq!(ravager_rider(6, 0), None);
    assert_eq!(ravager_rider(7, 0), Some(Species::Evoker));
    assert_eq!(ravager_rider(7, 1), Some(Species::Vindicator));
}

/// `getPotentialBonusSpawns`: добавка сперва бросается до предела вида.
#[test]
fn bonus_spawns_match_vanilla() {
    use survival::Difficulty::{Easy, Hard, Normal};
    let roll = |kind, difficulty, wave, bonus| {
        let mut asked = Vec::new();
        let n = bonus_spawns(kind, difficulty, wave, bonus, &mut |n| {
            asked.push(n);
            n - 1
        });
        (n, asked)
    };
    assert_eq!(
        roll(RaiderKind::Vindicator, Easy, 1, false),
        (1, vec![2, 2])
    );
    assert_eq!(roll(RaiderKind::Pillager, Normal, 1, false), (1, vec![2]));
    assert_eq!(roll(RaiderKind::Pillager, Hard, 1, false), (2, vec![3]));
    assert_eq!(roll(RaiderKind::Witch, Easy, 5, false), (0, vec![]));
    assert_eq!(roll(RaiderKind::Witch, Normal, 4, false), (0, vec![]));
    assert_eq!(roll(RaiderKind::Witch, Normal, 3, false), (1, vec![2]));
    assert_eq!(roll(RaiderKind::Ravager, Hard, 7, false), (0, vec![]));
    assert_eq!(roll(RaiderKind::Ravager, Hard, 8, true), (1, vec![2]));
    assert_eq!(roll(RaiderKind::Evoker, Hard, 8, true), (0, vec![]));
}

/// Волна выходит у края деревни, а перед самым выходом — у центра.
#[test]
fn wave_comes_from_the_edge() {
    let far = spawn_columns([0, 64, 0], 300, 8, 0.0, &mut |_| 0);
    assert_eq!(far[0], [97, 0]);
    assert_eq!(far[4], [-1, 97]);
    let near = spawn_columns([0, 64, 0], 0, 20, 0.0, &mut |_| 2);
    assert_eq!(near[0], [-10, -2]);
    assert!(near.iter().flatten().all(|v| v.abs() <= 10));
}

#[test]
fn waves_and_the_bonus_wave() {
    let mut r = raid();
    r.omen_level = 1;
    r.cooldown = 0;
    r.groups = 5;
    assert!(!r.has_more_waves() && !r.group_due());
    r.omen_level = 2;
    assert!(r.has_more_waves() && r.group_due());
    r.groups = 6;
    assert!(!r.has_more_waves() && !r.group_due());
}

#[test]
fn bar_follows_the_health_of_the_wave() {
    let mut r = raid();
    r.add_member(1, 10, 1, 24.0, true);
    r.add_member(2, 11, 1, 24.0, true);
    assert_eq!(r.total_health, 48.0);
    r.raiders[0].health = 0.0;
    assert_eq!(r.living_health() / r.total_health, 0.5);
    // Разбойник с диска волну не усиливает.
    r.add_member(3, 12, 1, 24.0, false);
    assert_eq!(r.total_health, 48.0);
}

#[test]
fn village_is_sections_around_taken_points() {
    let village = Village([section([8, 64, 8])].into_iter().collect());
    assert!(village.has([31, 95, -16]));
    assert!(!village.has([32, 64, 8]));
    assert!(!village.has([8, 96, 8]));
    assert!(village.close([47, 64, 8], 2));
    // Центр рейда переезжает в середину ближайшей секции деревни.
    assert_eq!(village.nearest_center([40, 70, 8]), Some([24, 72, 8]));
    assert_eq!(village.nearest_center([90, 70, 8]), None);
}

/// Границы `Raid.updateRaiders`.
#[test]
fn raiders_leave_the_raid() {
    let village = Village([[0, 4, 0]].into_iter().collect());
    let at = |x: f64, ticks, no_action| SeenRaider {
        id: 1,
        pos: [x, 64.0, 0.0],
        health: 24.0,
        ticks,
        no_action,
        alive: true,
    };
    let mut outside = 0;
    let mut stays =
        |r: Option<SeenRaider>| raider_stays(r.as_ref(), [0, 64, 0], &village, &mut outside);
    assert!(!stays(None));
    assert!(stays(Some(at(111.9, 0, 0))));
    assert!(!stays(Some(at(112.0, 0, 0))));
    // Вне деревни и без дела дольше двух минут — 30 проверок.
    assert!(stays(Some(at(10.0, 700, 2401))));
    assert!(stays(Some(at(60.0, 700, 2400))));
    for _ in 0..29 {
        assert!(stays(Some(at(60.0, 700, 2401))));
    }
    assert!(!stays(Some(at(60.0, 700, 2401))));
}

#[test]
fn nearest_active_raid_within_96_blocks() {
    let near = raid();
    let mut far = raid();
    far.id = 8;
    far.center = [100, 64, 0];
    let all = [near, far];
    let at = |x| nearest(all.iter(), Dimension::Overworld, [x, 64, 0]).map(|r| r.id);
    assert_eq!(at(49), Some(7));
    assert_eq!(at(51), Some(8));
    assert_eq!(at(-95), Some(7));
    assert_eq!(at(-96), None);
    assert!(nearest(all.iter(), Dimension::End, [0, 64, 0]).is_none());
}

/// `applyRaidBuffs`: чары зависят от волны.
#[test]
fn raid_weapons_match_vanilla() {
    use crate::mobs::Species::{Pillager, Vindicator, Witch};
    let charm = |s, wave, lucky| raid_weapon(s, wave, lucky).and_then(|(_, c)| c);
    assert_eq!(raid_weapon(Pillager, 3, true), None);
    assert_eq!(
        charm(Pillager, 4, true),
        Some(("minecraft:quick_charge", 1))
    );
    assert_eq!(
        charm(Pillager, 6, true),
        Some(("minecraft:quick_charge", 2))
    );
    assert_eq!(charm(Vindicator, 5, true), Some(("minecraft:sharpness", 1)));
    assert_eq!(charm(Vindicator, 6, true), Some(("minecraft:sharpness", 2)));
    assert_eq!(
        raid_weapon(Vindicator, 1, false),
        Some(("minecraft:iron_axe", None))
    );
    assert_eq!(raid_weapon(Witch, 7, true), None);
}

#[test]
fn raids_survive_a_restart() {
    let mut r = raid();
    r.started = true;
    r.groups = 2;
    r.cooldown = 120;
    r.ticks = 777;
    r.omen_level = 3;
    r.total_health = 96.5;
    r.heroes
        .insert(Uuid::from_u128(0x0123_4567_89ab_cdef_0011_2233_4455_6677));
    let clock = RaidClock {
        next_id: 9,
        tick: 41,
    };
    let root = store::raids_nbt([&r].into_iter(), clock, chunkwake_protocol::DATA_VERSION);
    let (back, read) = store::parse_raids(&root, Dimension::Overworld, 1);
    assert_eq!(read, clock);
    let [b] = &back[..] else {
        panic!("рейд потерян");
    };
    assert_eq!(
        (b.id, b.center, b.groups, b.cooldown),
        (7, [0, 64, 0], 2, 120)
    );
    assert_eq!((b.ticks, b.omen_level, b.num_groups), (777, 3, 5));
    assert_eq!((b.total_health, b.started, b.active), (96.5, true, true));
    assert_eq!((&b.heroes, b.status), (&r.heroes, Status::Ongoing));
}

#[test]
fn patrol_offsets_and_sizes_match_vanilla() {
    assert_eq!(patrol::patrol_offset(0, false), 24);
    assert_eq!(patrol::patrol_offset(23, true), -47);
    assert_eq!(patrol::patrol_size(0.75), 2);
    assert_eq!(patrol::patrol_size(1.5), 3);
    assert_eq!(patrol::patrol_size(2.25), 4);
}

/// Что видит `SetRaidStatus`: поражение — не праздник.
#[test]
fn stages_of_a_raid() {
    let mut r = raid();
    assert_eq!(r.stage(), RaidStage::Between);
    r.started = true;
    r.groups = 1;
    r.cooldown = 0;
    r.add_member(1, 10, 1, 24.0, true);
    assert_eq!(r.stage(), RaidStage::Wave);
    r.raiders.clear();
    r.cooldown = 300;
    assert_eq!(r.stage(), RaidStage::Between);
    r.status = Status::Victory;
    assert_eq!(r.stage(), RaidStage::Won);
    r.status = Status::Loss;
    assert_eq!(r.stage(), RaidStage::Lost);
}
