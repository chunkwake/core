//! Тесты мобов.

use super::*;

#[test]
fn saved_jockey_restores_the_rider_only_once() {
    for (mount, kind) in [
        (Species::Chicken, Species::Husk),
        (Species::Chicken, Species::Drowned),
        (Species::ZombieNautilus, Species::Drowned),
    ] {
        let mut mob = Mob::new(kind, [0.5, 47.0, 0.5], 29);
        if mount == Species::Chicken {
            mob.age = crate::mobs::BABY_AGE;
        }
        let mut tag = mob_to_nbt(&mob, &HashMap::new(), &[]);
        tag.insert("Tags".into(), Tag::List(vec![Tag::String("rider".into())]));
        let nbt = Compound::from([("Passengers".into(), Tag::List(vec![Tag::Compound(tag)]))]);
        let decode = |tag: &Compound| mob_from_nbt(tag, &HashMap::new(), &HashMap::new());
        let mut seen = std::collections::HashSet::new();
        let rider = saved_jockeys(mount, &nbt, decode, |id| seen.insert(id))
            .pop()
            .unwrap();
        assert_eq!(rider.mob.uuid, mob.uuid);
        assert_eq!(rider.mob.species, kind);
        assert_eq!(rider.mob.is_baby(), mob.is_baby());
        assert!(rider.tags.iter().any(|t| t == "rider"));
        let vehicle = MobEntry::new(Mob::new(mount, mob.pos, 30));
        let mount_uuid = vehicle.mob.uuid;
        seen.clear();
        register_queued_mobs(&mut seen, &[(vehicle, vec![rider])]);
        assert!(seen.contains(&mount_uuid));
        assert!(saved_jockeys(mount, &nbt, decode, |id| seen.insert(id)).is_empty());
    }
}

#[test]
fn camel_husk_attempt_marks_only_clear_space() {
    let mut tried = false;
    let mut rolled = false;
    assert!(!camel_husk_attempt(
        &mut tried,
        || false,
        || {
            rolled = true;
            0.0
        }
    ));
    assert!(!tried && !rolled);
    assert!(!camel_husk_attempt(
        &mut tried,
        || true,
        || {
            rolled = true;
            0.5
        }
    ));
    assert!(tried && rolled);
    assert!(!camel_husk_attempt(
        &mut tried,
        || panic!("clear"),
        || panic!("roll")
    ));
}

#[test]
fn camel_husk_saved_jockeys_keep_two_valid_in_order() {
    let mob = |species, yaw| Mob::new(species, [0.5, 47.0, 0.5], yaw);
    let front = mob(Species::Husk, 2);
    let rear = mob(Species::Parched, 3);
    let spare = mob(Species::Husk, 4);
    let tag = |m: &Mob| Tag::Compound(mob_to_nbt(m, &HashMap::new(), &[]));
    let nbt = Compound::from([(
        "Passengers".into(),
        Tag::List(vec![tag(&front), tag(&rear), tag(&front), tag(&spare)]),
    )]);
    let decode = |tag: &Compound| mob_from_nbt(tag, &HashMap::new(), &HashMap::new());
    let mut seen = std::collections::HashSet::new();
    let riders = saved_jockeys(Species::CamelHusk, &nbt, decode, |id| seen.insert(id));
    assert_eq!(riders.len(), 2);
    assert_eq!(riders[0].mob.species, Species::Husk);
    assert_eq!(riders[1].mob.species, Species::Parched);
    assert_eq!(riders[0].mob.uuid, front.uuid);
    assert_eq!(riders[1].mob.uuid, rear.uuid);
}

#[test]
fn camel_husk_reseat_puts_players_before_mobs() {
    let mut mobs = FastMap::default();
    let mut mount = MobEntry::new(Mob::new(Species::CamelHusk, [0.5, 64.0, 0.5], 1));
    mount.rider = Some((Uuid::from_u128(90), 42));
    mobs.insert(7, mount);
    for (id, species, seat) in [(3, Species::Husk, 1), (5, Species::Parched, 0)] {
        let mut e = MobEntry::new(Mob::new(species, [0.5, 64.0, 0.5], 2));
        e.set_vehicle(Some(7));
        e.vehicle_seat = seat;
        mobs.insert(id, e);
    }
    assert_eq!(reseat(&mut mobs, 7), vec![42, 5, 3]);
    assert_eq!(mobs[&5].vehicle_seat, 1);
    assert_eq!(mobs[&3].vehicle_seat, 2);
    mobs.get_mut(&7).unwrap().rider = None;
    assert_eq!(reseat(&mut mobs, 7), vec![5, 3]);
    assert_eq!(mobs[&5].vehicle_seat, 0);
    assert_eq!(mobs[&3].vehicle_seat, 1);
}

#[test]
fn camel_husk_player_seat_respects_two_passengers() {
    let mut mount = MobEntry::new(Mob::new(Species::CamelHusk, [0.5, 64.0, 0.5], 1));
    let empty = FastMap::default();
    assert_eq!(mount.player_seat(&empty, 7), Some(0));
    mount.rider = Some((Uuid::from_u128(1), 10));
    assert_eq!(mount.player_seat(&empty, 7), Some(1));
    let mut one_mob = FastMap::default();
    let mut rider = MobEntry::new(Mob::new(Species::Husk, [0.5, 64.0, 0.5], 2));
    rider.set_vehicle(Some(7));
    one_mob.insert(3, rider);
    assert_eq!(mount.player_seat(&one_mob, 7), None);
    mount.rider = None;
    assert_eq!(mount.player_seat(&one_mob, 7), Some(0));
    mount.rider = Some((Uuid::from_u128(1), 10));
    mount.rear_riders = vec![(Uuid::from_u128(2), 11)];
    assert_eq!(mount.player_seat(&one_mob, 7), None);
}

#[test]
fn mob_attributes_survive_nbt() {
    use crate::attributes::{AttrMod, AttrState};
    let bonus = |id: &str, transient| AttrMod {
        id: id.into(),
        amount: 2.0,
        op: 0,
        transient,
    };
    for species in [Species::Zombie, Species::Horse] {
        let mut m = Mob::new(species, [0.5, 64.0, 0.5], 3);
        let speed = m.speed();
        m.edit_attr("minecraft:max_health", |s: &mut AttrState| {
            s.base = Some(70.0)
        });
        m.edit_attr("minecraft:armor", |s| {
            s.modifiers = vec![bonus("a:kept", false), bonus("a:lost", true)];
        });
        m.health = 65.0;
        let nbt = mob_to_nbt(&m, &HashMap::new(), &[]);
        let back = mob_from_nbt(&nbt, &HashMap::new(), &HashMap::new()).unwrap();
        assert_eq!(
            (back.max_health(), back.health),
            (70.0, 65.0),
            "{species:?}"
        );
        assert!((back.speed() - speed).abs() < 1e-6, "{species:?}");
        let armor = &back.attrs.as_ref().unwrap().states;
        let armor = &armor
            .iter()
            .find(|(n, _)| n == "minecraft:armor")
            .unwrap()
            .1;
        assert_eq!(armor.modifiers, [bonus("a:kept", false)]);
        // Повторная запись даёт те же атрибуты, без дублей.
        let again = mob_to_nbt(&back, &HashMap::new(), &[]);
        let sorted = |n: &Compound| {
            let mut all = n.get("attributes").and_then(Tag::as_list).unwrap().to_vec();
            all.sort_by_key(|t| format!("{t:?}"));
            all
        };
        assert_eq!(sorted(&again), sorted(&nbt));
    }
}

#[test]
fn camel_husk_nbt_keeps_last_pose_and_resets_age() {
    let mut m = Mob::new(Species::CamelHusk, [0.5, 47.0, 0.5], 3);
    m.age = crate::mobs::BABY_AGE;
    m.love = 600;
    m.camel_last_pose_tick = -12345;
    let nbt = mob_to_nbt(&m, &HashMap::new(), &[]);
    assert_eq!(nbt.get("LastPoseTick"), Some(&Tag::Long(-12345)));
    let back = mob_from_nbt(&nbt, &HashMap::new(), &HashMap::new()).unwrap();
    assert_eq!(back.camel_last_pose_tick, -12345);
    assert_eq!(back.age, 0);
    assert_eq!(back.love, 0);
    assert!(!back.is_baby());
    assert_eq!(
        MobMeta::of(&m).fields(Species::CamelHusk, Some(MobMeta::default())),
        vec![(20, play::Meta::VarLong(-12345))]
    );
}

#[test]
fn drowned_nautilus_roll_order_and_guaranteed_shell() {
    let items = HashMap::from([
        ("minecraft:trident".to_string(), 1),
        ("minecraft:nautilus_shell".to_string(), 2),
    ]);
    let item = |name: &str| items.get(name).copied();
    let mut m = Mob::new(Species::Drowned, [0.5, 45.0, 0.5], 3);
    m.set_item(0, Some(Stack::new(1, 1)));
    let mut rolls = [0.02999, 0.49999].into_iter();
    assert!(finalize_drowned(
        &mut m,
        Some("NATURAL"),
        item,
        || rolls.next().unwrap(),
        || false
    ));
    assert_eq!(m.item(1).unwrap().item, 2);
    assert_eq!(m.drop_chance(1), 2.0);
    let names = [
        "minecraft:air".into(),
        "minecraft:trident".into(),
        "minecraft:nautilus_shell".into(),
    ];
    let tag = mob_to_nbt(&m, &HashMap::new(), &names);
    let mut restored = mob_from_nbt(&tag, &HashMap::new(), &items).unwrap();
    assert_eq!(restored.drop_chance(1), 2.0);
    assert_eq!(restored.item(1).unwrap().item, 2);
    restored.set_item(1, Some(Stack::new(1, 1)));
    let mut rolls = [0.4].into_iter();
    assert!(finalize_drowned(
        &mut restored,
        Some("STRUCTURE"),
        item,
        || rolls.next().unwrap(),
        || false
    ));
    assert_eq!(restored.item(1).unwrap().item, 1);
    for reason in [
        "COMMAND",
        "SPAWNER",
        "JOCKEY",
        "CONVERSION",
        "REINFORCEMENT",
    ] {
        assert!(!finalize_drowned(
            &mut restored,
            Some(reason),
            item,
            || panic!(),
            || panic!()
        ));
    }
    assert!(!finalize_drowned(
        &mut m,
        Some("NATURAL"),
        item,
        || 0.5,
        || panic!()
    ));
    assert!(!finalize_drowned(
        &mut m,
        Some("NATURAL"),
        item,
        || 0.0,
        || true
    ));
    m.age = mb::BABY_AGE;
    assert!(!finalize_drowned(
        &mut m,
        Some("NATURAL"),
        item,
        || 0.0,
        || panic!()
    ));
    m.set_item(0, None);
    m.set_item(1, None);
    assert!(!finalize_drowned(
        &mut m,
        Some("CONVERSION"),
        item,
        || panic!(),
        || panic!()
    ));
    assert!(!finalize_drowned(
        &mut m,
        Some("COMMAND"),
        item,
        || 0.03,
        || panic!()
    ));
    assert!(m.item(1).is_none());
    assert!(!finalize_drowned(
        &mut m,
        Some("COMMAND"),
        item,
        || 0.0,
        || panic!()
    ));
    assert_eq!(m.item(1).unwrap().item, 2);
}

#[test]
fn nautilus_spawn_depth_and_river_exception() {
    assert!(!nautilus_spawn_height(37, 63));
    assert!(nautilus_spawn_height(38, 63));
    assert!(nautilus_spawn_height(58, 63));
    assert!(!nautilus_spawn_height(59, 63));
    assert!(drowned_spawn_roll(57, 63, false, |n| {
        assert_eq!(n, 40);
        0
    }));
    assert!(!drowned_spawn_roll(58, 63, false, |_| 0));
    assert!(drowned_spawn_roll(61, 63, true, |n| {
        assert_eq!(n, 15);
        0
    }));
    assert!(!drowned_spawn_roll(61, 63, true, |_| 1));
}

#[test]
fn nautilus_variant_age_air_and_armor() {
    let mut m = Mob::new(Species::ZombieNautilus, [0.5, 51.0, 0.5], 2);
    m.persistent = true;
    m.age = -1200;
    let before = MobMeta::of(&m);
    read_nautilus(
        &mut m,
        &Compound::from([("variant".into(), Tag::String("minecraft:warm".into()))]),
    );
    assert!(!m.is_baby());
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(before)),
        vec![(21, play::Meta::ZombieNautilusVariant(1))]
    );
    let tag = mob_to_nbt(&m, &HashMap::new(), &[]);
    assert_eq!(tag["variant"], Tag::String("minecraft:warm".into()));
    let mut back = mob_from_nbt(&tag, &HashMap::new(), &HashMap::new()).unwrap();
    assert!(back.nautilus_warm && back.persistent);
    back.body_armor = Some(Stack::new(1, 1));
    assert_eq!(wear_sun_helmet(&mut back, 1, 1), Some(true));
    assert!(back.body_armor.is_none());
}

#[test]
fn warden_anger_nbt_and_meta_match_vanilla() {
    let mut m = Mob::new(Species::Warden, [0.5, 64.0, 0.5], 1);
    m.warden_increase_anger(0x1234, 35);
    m.warden_increase_anger(0x5678, 105);
    let mut c = Compound::new();
    c.insert("anger".into(), warden_anger_to_nbt(&m));
    assert_eq!(warden_anger_from_nbt(&c), m.warden_anger);

    assert!(
        MobMeta::of(&m)
            .fields(Species::Warden, Some(MobMeta::default()))
            .is_empty()
    );
    m.warden_client_anger = 35;
    assert!(
        MobMeta::of(&m)
            .fields(Species::Warden, Some(MobMeta::default()))
            .contains(&(16, play::Meta::Int(35)))
    );
    m.pose = crate::mobs::POSE_ROARING;
    let fields = MobMeta::of(&m).fields(Species::Warden, Some(MobMeta::default()));
    assert!(fields.contains(&(6, play::Meta::Pose(crate::mobs::POSE_ROARING))));
}

#[test]
fn zombie_pickup_slots_and_comparison() {
    for (equip, slot) in [
        (Some("head"), Some(5)),
        (Some("chest"), Some(4)),
        (Some("legs"), Some(3)),
        (Some("feet"), Some(2)),
        (Some("offhand"), Some(1)),
        (Some("mainhand"), Some(0)),
        (None, Some(0)),
        (Some("body"), None),
    ] {
        assert_eq!(pickup_slot(equip), slot, "{equip:?}");
    }
    let sword = |attack| Gear {
        attack,
        ..Gear::default()
    };
    let plate = |armor, toughness| Gear {
        armor,
        toughness,
        ..Gear::default()
    };
    assert!(pickup_better(0, sword(0.0), None));
    assert!(!pickup_better(0, sword(4.0), Some(sword(5.0))));
    assert!(pickup_better(0, sword(6.0), Some(sword(5.0))));
    assert!(pickup_better(5, plate(2.0, 0.0), Some(plate(1.0, 0.0))));
    assert!(!pickup_better(5, plate(1.0, 3.0), Some(plate(2.0, 0.0))));
    assert!(pickup_better(4, plate(2.0, 1.0), Some(plate(2.0, 0.0))));
}

/// `Mob.canReplaceCurrentItem`: любимое оружие важнее урона, проклятие
/// несъёмности держит броню, при равенстве решают чары, износ и имя.
#[test]
fn pickup_prefers_own_weapon_and_respects_binding() {
    let base = Gear::default();
    let loved = Gear {
        preferred: true,
        ..base
    };
    let strong = Gear {
        attack: 9.0,
        ..base
    };
    assert!(pickup_better(0, loved, Some(strong)));
    assert!(!pickup_better(0, strong, Some(loved)));
    let armor = Gear { armor: 8.0, ..base };
    let cursed = Gear {
        bound: true,
        ..base
    };
    assert!(!pickup_better(4, armor, Some(cursed)));
    assert!(
        !pickup_better(1, strong, Some(base)),
        "левую руку не меняют"
    );
    let worn = Gear { damage: 5, ..base };
    assert!(pickup_better(0, base, Some(worn)));
    assert!(!pickup_better(0, worn, Some(base)));
    let enchanted = Gear {
        enchantments: 1,
        ..worn
    };
    assert!(pickup_better(0, enchanted, Some(base)));
    let named = Gear {
        named: true,
        ..base
    };
    assert!(pickup_better(0, named, Some(base)));
    assert!(!pickup_better(0, base, Some(base)));
}

#[test]
fn zombie_prey_includes_baby_turtles_on_land() {
    let mut turtle = crate::mobs::Mob::new(Species::Turtle, [0.5, 64.0, 0.5], 1);
    assert!(!turtle_baby_on_land(&turtle), "adults are ignored");
    turtle.age = crate::mobs::BABY_AGE;
    assert!(turtle_baby_on_land(&turtle));
    turtle.in_water = true;
    assert!(
        !turtle_baby_on_land(&turtle),
        "turtles in water are ignored"
    );
    let cow = crate::mobs::Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
    assert!(!turtle_baby_on_land(&cow));
}

#[test]
fn spider_effects_follow_next_int_five() {
    assert_eq!(spider_effect(0), "minecraft:speed");
    assert_eq!(spider_effect(1), "minecraft:speed");
    assert_eq!(spider_effect(2), "minecraft:strength");
    assert_eq!(spider_effect(3), "minecraft:regeneration");
    assert_eq!(spider_effect(4), "minecraft:invisibility");
}

#[test]
fn zombie_reinforcement_offsets_and_chance() {
    assert_eq!(reinforcement_offset(0, 0), -7);
    assert_eq!(reinforcement_offset(0, 1), 0);
    assert_eq!(reinforcement_offset(0, 2), 7);
    assert_eq!(reinforcement_offset(33, 2), 40);
    assert!((reinforcement_chance_after_spawn(0.07) - 0.02).abs() < 1e-9);
    assert_eq!(reinforcement_chance_after_spawn(0.0), 0.0);
}

#[test]
fn spider_jockey_rolls_one_in_a_hundred() {
    assert!(spider_jockey(0));
    assert!(spider_jockey(100));
    assert!(!spider_jockey(1));
    assert!(!spider_jockey(99));
}

#[test]
fn sun_helmet_wears_and_breaks() {
    let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
    assert_eq!(wear_sun_helmet(&mut m, 1, 10), None);
    m.equipment[5] = Some(Stack::new(1, 1));
    assert_eq!(wear_sun_helmet(&mut m, 0, 10), None);
    assert_eq!(wear_sun_helmet(&mut m, 1, 2), Some(false));
    assert_eq!(m.equipment[5].unwrap().damage, 1);
    assert_eq!(wear_sun_helmet(&mut m, 1, 2), Some(true));
    assert!(m.equipment[5].is_none());
}

#[test]
fn zombie_drowned_conversion_metadata_is_synced() {
    let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
    let idle = MobMeta::of(&m);
    assert!(!idle.drowned_converting);
    m.husk_conversion_time = 300;
    let converting = MobMeta::of(&m);
    assert!(converting.drowned_converting);
    assert!(
        converting
            .fields(Species::Zombie, Some(idle))
            .contains(&(18, play::Meta::Bool(true)))
    );
    m.husk_conversion_time = -1;
    let done = MobMeta::of(&m);
    assert!(
        done.fields(Species::Zombie, Some(converting))
            .contains(&(18, play::Meta::Bool(false)))
    );
}

/// Два счётчика зомби (`ConversionTracker`) — поля 18 и 19.
#[test]
fn zombie_frostbite_conversion_metadata_is_synced() {
    let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
    let idle = MobMeta::of(&m);
    m.freezing_conversion = 300;
    let cold = MobMeta::of(&m);
    let fields = cold.fields(Species::Zombie, Some(idle));
    assert!(fields.contains(&(19, play::Meta::Bool(true))), "{fields:?}");
    assert!(!fields.iter().any(|(n, _)| *n == 18));
}

/// `FreezingTime` пишется, пока моб мёрзнет, иначе −1; `InWaterTime` у
/// утопленника нет.
#[test]
fn freezing_trackers_round_trip_in_nbt() {
    let mut m = Mob::new(Species::Drowned, [0.5, 64.0, 0.5], 1);
    m.in_powder_snow = true;
    m.freezing_time = 77;
    m.freezing_conversion = 120;
    let nbt = mob_to_nbt(&m, &Default::default(), &[]);
    assert_eq!(nbt.get("FreezingTime"), Some(&Tag::Int(77)));
    assert_eq!(nbt.get("FrostbiteConversionTime"), Some(&Tag::Int(120)));
    assert_eq!(nbt.get("InWaterTime"), None);
    m.warm_clothes = true;
    let nbt = mob_to_nbt(&m, &Default::default(), &[]);
    assert_eq!(nbt.get("FreezingTime"), Some(&Tag::Int(-1)));
}

/// `/summon` и `/data merge`: ключи вида применяются, без ключа поле остаётся.
#[test]
fn merged_nbt_reaches_species_state() {
    let nbt = |pairs: &[(&str, Tag)]| -> Compound {
        pairs
            .iter()
            .map(|(k, v)| ((*k).into(), v.clone()))
            .collect()
    };
    let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
    m.husk_water_time = 5;
    nbt_merge::merge_species_state(
        &mut m,
        &nbt(&[
            ("FreezingTime", Tag::Int(9)),
            ("FrostbiteConversionTime", Tag::Int(20)),
            ("AbsorptionAmount", Tag::Float(4.0)),
        ]),
    );
    assert_eq!((m.freezing_time, m.freezing_conversion), (9, 20));
    assert_eq!((m.husk_water_time, m.absorption), (5, 4.0));
    let mut golem = Mob::new(Species::IronGolem, [0.5, 64.0, 0.5], 1);
    nbt_merge::merge_species_state(&mut golem, &nbt(&[("PlayerCreated", Tag::Byte(1))]));
    assert!(golem.player_created);
}

/// Номер каждого поля и тип его значения — как у ванили: иначе клиент
/// отключается с «Invalid entity data item type».
#[test]
fn every_species_uses_vanilla_field_numbers() {
    let table: Vec<(String, Vec<u8>)> =
        serde_json::from_str(include_str!("../../../../bots/data/entity_fields.json")).unwrap();
    let mut wrong = Vec::new();
    for species in Species::ALL {
        let name = species.name();
        let Some((_, known)) = table.iter().find(|(n, _)| n == name) else {
            wrong.push(format!("{name}: нет такого типа"));
            continue;
        };
        let meta = MobMeta::of(&Mob::new(species, [0.5, 64.0, 0.5], 1));
        for (index, value) in meta.fields(species, None) {
            // id пакета, id сущности, индекс, сериализатор.
            let serializer = play::entity_meta(0, 0, &[(index, value.clone())])[3];
            if known.get(usize::from(index)) != Some(&serializer) {
                wrong.push(format!("{name}: поле {index} = {value:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// `Enderman.DATA_CARRY_STATE`: блок уходит в метаданные 16 как
/// `OptBlockState`, при сбросе — `None`.
#[test]
fn enderman_carry_state_metadata_is_synced() {
    let mut m = Mob::new(Species::Enderman, [0.5, 64.0, 0.5], 1);
    let idle = MobMeta::of(&m);
    m.carried_block = Some(7);
    let carrying = MobMeta::of(&m);
    assert_eq!(carrying.carried_block, Some(7));
    assert!(
        carrying
            .fields(Species::Enderman, Some(idle))
            .contains(&(16, play::Meta::OptBlockState(Some(7))))
    );
    m.carried_block = None;
    assert!(
        MobMeta::of(&m)
            .fields(Species::Enderman, Some(carrying))
            .contains(&(16, play::Meta::OptBlockState(None)))
    );
}

/// `Enderman.addAdditionalSaveData`: `carriedBlockState` переживает
/// сохранение и загрузку через палитру блоков.
#[test]
fn enderman_carried_block_round_trips_nbt() {
    let mut m = Mob::new(Species::Enderman, [0.5, 64.0, 0.5], 1);
    m.carried_block = Some(2);
    let names: Vec<Arc<str>> = ["minecraft:air", "minecraft:dirt", "minecraft:grass_block"]
        .into_iter()
        .map(Arc::from)
        .collect();
    let nbt = mob_to_nbt_with_blocks(&m, &std::collections::HashMap::new(), &[], &names);
    assert_eq!(
        nbt.get("carriedBlockState"),
        Some(&Tag::String("minecraft:grass_block".into()))
    );
    let blocks = std::collections::HashMap::from([("minecraft:grass_block".to_owned(), 2u32)]);
    let back = mob_from_nbt_with_blocks(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
        &blocks,
    )
    .unwrap();
    assert_eq!(back.carried_block, Some(2));
}

#[test]
fn iron_golem_player_created_metadata_and_nbt() {
    let mut m = Mob::new(Species::IronGolem, [0.5, 64.0, 0.5], 1);
    let normal = MobMeta::of(&m);
    assert!(!normal.iron_golem_created);
    m.player_created = true;
    let created = MobMeta::of(&m);
    assert!(
        created
            .fields(Species::IronGolem, Some(normal))
            .contains(&(16, play::Meta::Byte(1)))
    );
    m.player_created = false;
    assert!(
        MobMeta::of(&m)
            .fields(Species::IronGolem, Some(created))
            .contains(&(16, play::Meta::Byte(0)))
    );

    m.player_created = true;
    let nbt = mob_to_nbt_with_blocks(&m, &std::collections::HashMap::new(), &[], &[]);
    assert_eq!(nbt.get("PlayerCreated"), Some(&Tag::Byte(1)));
    let back = mob_from_nbt_with_blocks(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert!(back.player_created);
}

#[test]
fn dragon_phase_survives_a_restart() {
    use std::collections::HashMap;
    let mut m = Mob::new(Species::EnderDragon, [0.5, 80.0, 0.5], 1);
    m.dragon_phase = crate::mobs::DRAGON_HOLDING;
    let mut nbt = mob_to_nbt_with_blocks(&m, &HashMap::new(), &[], &[]);
    let read = |nbt: &Compound| {
        mob_from_nbt_with_blocks(nbt, &HashMap::new(), &HashMap::new(), &HashMap::new())
            .unwrap()
            .dragon_phase
    };
    assert_eq!(read(&nbt), crate::mobs::DRAGON_HOLDING);
    nbt.insert("DragonPhase".into(), Tag::Int(42));
    assert_eq!(read(&nbt), crate::mobs::DRAGON_HOLDING);
    nbt.remove("DragonPhase");
    assert_eq!(read(&nbt), crate::mobs::DRAGON_HOVERING);

    // Урон, полученный сидя, тоже переживает перезапуск.
    m.dragon.get_or_insert_default().sat_through = 12.5;
    let nbt = mob_to_nbt_with_blocks(&m, &HashMap::new(), &[], &[]);
    assert_eq!(nbt["sitting_damage_received"], Tag::Float(12.5));
    let back = mob_from_nbt_with_blocks(&nbt, &HashMap::new(), &HashMap::new(), &HashMap::new());
    assert_eq!(back.unwrap().dragon.unwrap().sat_through, 12.5);
}

/// `NeutralMob.addPersistentAngerSaveData`: злость голема и цель.
#[test]
fn golem_anger_survives_a_restart() {
    let mut m = Mob::new(Species::IronGolem, [0.5, 64.0, 0.5], 1);
    m.anger_end = 4321;
    let nbt = mob_to_nbt(&m, &HashMap::new(), &[]);
    assert_eq!(nbt["anger_end_time"], Tag::Long(4321));
    let back = mob_from_nbt(&nbt, &HashMap::new(), &HashMap::new()).unwrap();
    assert_eq!(back.anger_end, 4321);
}

#[test]
fn ravager_nbt_ticks_roundtrip() {
    let mut m = Mob::new(Species::Ravager, [0.5, 64.0, 0.5], 1);
    m.ravager_attack_tick = 7;
    m.ravager_stun_tick = 40;
    m.ravager_roar_tick = 20;
    let nbt = mob_to_nbt_with_blocks(&m, &std::collections::HashMap::new(), &[], &[]);
    assert_eq!(nbt.get("AttackTick"), Some(&Tag::Int(7)));
    assert_eq!(nbt.get("StunTick"), Some(&Tag::Int(40)));
    assert_eq!(nbt.get("RoarTick"), Some(&Tag::Int(20)));
    let back = mob_from_nbt_with_blocks(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.ravager_attack_tick, 7);
    assert_eq!(back.ravager_stun_tick, 40);
    assert_eq!(back.ravager_roar_tick, 20);
}

#[test]
fn witch_using_item_metadata_is_synced() {
    let mut m = Mob::new(Species::Witch, [0.5, 64.0, 0.5], 1);
    let idle = MobMeta::of(&m);
    assert!(!idle.witch_using_item);
    m.witch_drink_time = 32;
    let drinking = MobMeta::of(&m);
    assert!(drinking.witch_using_item);
    assert!(
        drinking
            .fields(Species::Witch, Some(idle))
            .contains(&(17, play::Meta::Bool(true)))
    );
    m.witch_drink_time = 0;
    assert!(
        MobMeta::of(&m)
            .fields(Species::Witch, Some(drinking))
            .contains(&(17, play::Meta::Bool(false)))
    );
}

#[test]
fn skeleton_stray_conversion_metadata_is_synced() {
    let mut m = Mob::new(Species::Skeleton, [0.5, 64.0, 0.5], 1);
    let idle = MobMeta::of(&m);
    assert!(!idle.stray_converting);
    m.husk_conversion_time = 300;
    let converting = MobMeta::of(&m);
    assert!(converting.stray_converting);
    assert!(
        converting
            .fields(Species::Skeleton, Some(idle))
            .contains(&(16, play::Meta::Bool(true)))
    );
    m.husk_conversion_time = -1;
    let done = MobMeta::of(&m);
    assert!(
        done.fields(Species::Skeleton, Some(converting))
            .contains(&(16, play::Meta::Bool(false)))
    );
}

#[test]
fn sniffer_diggable_tag_contains_dirt() {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/vanilla-cache/26.4.1");
    if !root
        .join("data/minecraft/tags/block/sniffer_diggable_block.json")
        .exists()
    {
        return;
    }
    let tags = crate::play::load_registry_tags(&root, "block");
    let set = tags
        .get("minecraft:sniffer_diggable_block")
        .expect("sniffer tag");
    assert!(set.contains("minecraft:dirt"), "{set:?}");
}

#[test]
fn statue_facing_follows_yaw() {
    assert_eq!(statue_facing(0.0), "south");
    assert_eq!(statue_facing(90.0), "west");
    assert_eq!(statue_facing(180.0), "north");
    assert_eq!(statue_facing(-90.0), "east");
    assert_eq!(statue_facing(359.0), "south");
}

#[test]
fn path_reply_lists_next_reach_and_nodes() {
    let path = crate::mobs::path::Path {
        nodes: vec![
            ([1, 64, 2], crate::mobs::path::PathType::Walkable),
            ([1, 65, 2], crate::mobs::path::PathType::Walkable),
        ],
        next: 1,
        target: [1, 65, 2],
        reached: true,
        dist_to_target: 0.0,
    };
    assert_eq!(mob_path_reply(&path), "1 1 2\n1 64 2\n1 65 2\n");
}

#[test]
fn axolotl_playing_dead_is_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Axolotl, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.axolotl_play_dead = 200;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(19, play::Meta::Bool(true))]
    );
}

#[test]
fn blaze_charge_is_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Blaze, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.blaze_charged = true;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(16, play::Meta::Byte(1))]
    );
}

#[test]
fn breeze_pose_is_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Breeze, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.pose = crate::mobs::POSE_INHALING;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(6, play::Meta::Pose(crate::mobs::POSE_INHALING))]
    );
    m.pose = crate::mobs::POSE_SLIDING;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(6, play::Meta::Pose(crate::mobs::POSE_SLIDING))]
    );
}

#[test]
fn polar_bear_standing_is_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::PolarBear, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.target = Some(7);
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(18, play::Meta::Bool(true))]
    );
}

#[test]
fn armadillo_state_is_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Armadillo, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.armadillo_state = crate::mobs::ARMADILLO_SCARED;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(
            18,
            play::Meta::ArmadilloState(crate::mobs::ARMADILLO_SCARED)
        )]
    );
}

#[test]
fn ocelot_trusting_is_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Ocelot, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.ocelot_trusting = true;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(18, play::Meta::Bool(true))]
    );
}

#[test]
fn fox_variant_flags_and_trust_are_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Fox, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.fox_variant = crate::mobs::FOX_SNOW;
    m.fox_flags = crate::mobs::FOX_SLEEPING | crate::mobs::FOX_CROUCHING;
    m.fox_trust(7);
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![
            (18, play::Meta::Int(1)),
            (19, play::Meta::Byte(18)),
            (20, play::Meta::OptUuid(Some(7))),
        ]
    );
}

#[test]
fn goat_screaming_and_horns_are_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Goat, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.goat_screaming = true;
    m.goat_left_horn = false;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(18, play::Meta::Bool(true)), (19, play::Meta::Bool(false)),]
    );
}

#[test]
fn panda_genes_and_flags_are_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Panda, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.panda_main_gene = crate::mobs::PANDA_BROWN;
    m.panda_hidden_gene = crate::mobs::PANDA_LAZY;
    m.panda_flags = crate::mobs::PANDA_SITTING | crate::mobs::PANDA_ROLLING;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![
            (21, play::Meta::Byte(crate::mobs::PANDA_BROWN)),
            (22, play::Meta::Byte(crate::mobs::PANDA_LAZY)),
            (23, play::Meta::Byte(12)),
        ]
    );
}

#[test]
fn frog_variant_and_tongue_are_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Frog, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.frog_variant = crate::mobs::FROG_WARM;
    m.frog_tongue_target = 42;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![
            (18, play::Meta::FrogVariant(crate::mobs::FROG_WARM)),
            (19, play::Meta::OptInt(Some(42))),
        ]
    );
}

/// `VariantUtils.selectVariantToSpawn`: холодный тег биома важнее тёплого.
#[test]
fn frog_variant_follows_biome_tags() {
    use crate::mobs::{FROG_COLD, FROG_TEMPERATE, FROG_WARM, frog_variant_for_biome};
    assert_eq!(frog_variant_for_biome(true, true), FROG_COLD);
    assert_eq!(frog_variant_for_biome(false, true), FROG_WARM);
    assert_eq!(frog_variant_for_biome(false, false), FROG_TEMPERATE);
}

#[test]
fn sniffer_state_and_seed_tick_are_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Sniffer, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.sniffer_state = crate::mobs::SNIFFER_DIGGING;
    m.sniffer_seed_tick = 321;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![
            (18, play::Meta::SnifferState(crate::mobs::SNIFFER_DIGGING)),
            (19, play::Meta::Int(321)),
        ]
    );
}

#[test]
fn strider_suffocating_is_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Strider, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.strider_suffocating = true;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(19, play::Meta::Bool(true))]
    );
}

#[test]
fn turtle_egg_flags_are_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Turtle, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.turtle_has_egg = true;
    m.turtle_laying = true;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(18, play::Meta::Bool(true)), (19, play::Meta::Bool(true)),]
    );
}

#[test]
fn allay_dancing_and_duplication_are_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Allay, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.allay_dancing = true;
    m.allay_can_duplicate = false;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(16, play::Meta::Bool(true)), (17, play::Meta::Bool(false)),]
    );
}

#[test]
fn ageable_age_locked_and_mooshroom_variant_metadata() {
    let mut cow = crate::mobs::Mob::new(crate::mobs::Species::Cow, [0.5, 64.0, 0.5], 1);
    let idle = MobMeta::of(&cow);
    cow.age_locked = true;
    assert_eq!(
        MobMeta::of(&cow).fields(crate::mobs::Species::Cow, Some(idle)),
        vec![(17, play::Meta::Bool(true))]
    );
    let mut moo = crate::mobs::Mob::new(crate::mobs::Species::Mooshroom, [0.5, 64.0, 0.5], 1);
    let idle_moo = MobMeta::of(&moo);
    moo.mooshroom_brown = true;
    let fields = MobMeta::of(&moo).fields(crate::mobs::Species::Mooshroom, Some(idle_moo));
    assert!(fields.contains(&(18, play::Meta::Int(1))));
    assert!(!fields.iter().any(|(i, _)| *i == 17));
}

#[test]
fn sulfur_cube_syncs_size_fuse_and_bucket() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::SulfurCube, [0.5, 64.0, 0.5], 1);
    let idle = MobMeta::of(&m);
    let spawn = idle.fields(m.species, Some(MobMeta::default()));
    assert!(spawn.contains(&(18, play::Meta::Int(2))));
    assert!(!spawn.iter().any(|(i, _)| *i == 19 || *i == 20));
    m.sulfur.max_fuse = 120;
    m.sulfur.from_bucket = true;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(idle)),
        vec![(19, play::Meta::Int(120)), (20, play::Meta::Bool(true)),]
    );
}

#[test]
fn tadpole_age_locked_is_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Tadpole, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.age_locked = true;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(16, play::Meta::Bool(true))]
    );
}

#[test]
fn camel_dash_and_pose_tick_are_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Camel, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.camel_dash = true;
    m.camel_last_pose_tick = -1;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(19, play::Meta::Bool(true)), (20, play::Meta::VarLong(-1)),]
    );
}

#[test]
fn horse_flags_and_variant_are_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Horse, [0.5, 64.0, 0.5], 1);
    m.horse_variant = 0;
    m.horse_markings = 0;
    m.tamed = false;
    m.horse_bred = false;
    m.horse_eating = false;
    m.horse_standing = false;
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.tamed = true;
    m.horse_bred = true;
    m.horse_eating = true;
    m.horse_standing = true;
    m.horse_variant = 3;
    m.horse_markings = 2;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![
            (18, play::Meta::Byte(2 | 8 | 16 | 32)),
            (19, play::Meta::Int(3 | (2 << 8)))
        ]
    );
}

#[test]
fn mule_flags_and_chest_are_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Mule, [0.5, 64.0, 0.5], 1);
    m.tamed = false;
    m.horse_bred = false;
    m.horse_eating = false;
    m.horse_standing = false;
    m.chested = false;
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.tamed = true;
    m.chested = true;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(18, play::Meta::Byte(2)), (19, play::Meta::Bool(true))]
    );
}

#[test]
fn skeleton_horse_flags_and_trap_nbt_roundtrip() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::SkeletonHorse, [0.5, 64.0, 0.5], 1);
    m.tamed = false;
    m.horse_bred = false;
    m.horse_eating = false;
    m.horse_standing = false;
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.tamed = true;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(18, play::Meta::Byte(2))]
    );
    m.health = 15.0;
    m.horse_health = 15.0;
    m.horse_speed = 0.2;
    m.horse_jump = 0.8;
    m.skeleton_trap = true;
    m.skeleton_trap_time = 123;
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
    assert_eq!(nbt.get("SkeletonTrap"), Some(&Tag::Byte(1)));
    assert_eq!(nbt.get("SkeletonTrapTime"), Some(&Tag::Int(123)));
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.species, Species::SkeletonHorse);
    assert!(back.tamed);
    assert!(back.skeleton_trap);
    assert_eq!(back.skeleton_trap_time, 123);
    assert_eq!(back.max_health(), 15.0);
    assert!((back.horse_jump - 0.8).abs() < 1e-9);
}

#[test]
fn llama_strength_variant_and_chest_are_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Llama, [0.5, 64.0, 0.5], 1);
    m.tamed = false;
    m.horse_bred = false;
    m.horse_eating = false;
    m.horse_standing = false;
    m.chested = false;
    m.llama_strength = 0;
    m.llama_variant = 0;
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.tamed = true;
    m.chested = true;
    m.llama_strength = 4;
    m.llama_variant = 2;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![
            (18, play::Meta::Byte(2)),
            (19, play::Meta::Bool(true)),
            (20, play::Meta::Int(4)),
            (21, play::Meta::Int(2)),
        ]
    );
}

#[test]
fn llama_nbt_keeps_strength_variant_and_chest() {
    let mut names = vec!["minecraft:air".to_owned(); 8];
    names[7] = "minecraft:stone".to_owned();
    let mut items = std::collections::HashMap::new();
    items.insert("minecraft:stone".to_owned(), 7_i32);
    let mut m = Mob::new(Species::Llama, [0.5, 64.0, 0.5], 5);
    m.horse_health = 22.5;
    m.health = 22.5;
    m.horse_speed = 0.175;
    m.horse_jump = 0.5;
    m.llama_strength = 4;
    m.llama_variant = 2;
    m.tamed = true;
    m.chested = true;
    m.chest_items[0] = Some(Stack::new(7, 3));
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &names);
    assert_eq!(nbt.get("Variant"), Some(&Tag::Int(2)));
    assert_eq!(nbt.get("Strength"), Some(&Tag::Int(4)));
    assert_eq!(nbt.get("ChestedHorse"), Some(&Tag::Byte(1)));
    let back = mob_from_nbt(&nbt, &std::collections::HashMap::new(), &items).unwrap();
    assert_eq!(back.species, Species::Llama);
    assert!(back.tamed);
    assert!(back.chested);
    assert_eq!(back.llama_strength, 4);
    assert_eq!(back.llama_variant, 2);
    assert_eq!(back.chest_items[0], Some(Stack::new(7, 3)));
    assert_eq!(back.max_health(), 22.5);
    assert_eq!(back.health, 22.5);

    let mut t = Mob::new(Species::TraderLlama, [0.5, 64.0, 0.5], 6);
    t.trader_despawn_delay = 1234;
    let nbt = mob_to_nbt(&t, &std::collections::HashMap::new(), &[]);
    assert_eq!(nbt.get("DespawnDelay"), Some(&Tag::Int(1234)));
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.species, Species::TraderLlama);
    assert_eq!(back.trader_despawn_delay, 1234);
}

#[test]
fn cat_collar_is_synced_and_saved() {
    let mut m = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 1);
    m.tamed = false;
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.cat_collar = 5;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(23, play::Meta::Int(5))]
    );
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
    assert_eq!(nbt.get("CollarColor"), Some(&Tag::Byte(5)));
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.cat_collar, 5);
}

#[test]
fn cat_lying_and_relaxed_metadata_are_synced() {
    let mut m = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    let old = MobMeta::of(&m);
    m.cat_relaxed = true;
    let fields = MobMeta::of(&m).fields(m.species, Some(old));
    assert!(fields.contains(&(22, play::Meta::Bool(true))));
    let old = MobMeta::of(&m);
    m.cat_relaxed = false;
    m.cat_lying = true;
    let fields = MobMeta::of(&m).fields(m.species, Some(old));
    assert!(fields.contains(&(21, play::Meta::Bool(true))));
    assert!(fields.contains(&(22, play::Meta::Bool(false))));
}

#[test]
fn cat_variant_and_sound_metadata_and_nbt() {
    use crate::mobs::{CAT_SOUND_ROYAL, CAT_VARIANT_JELLIE};
    let mut m = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    let old = MobMeta::of(&m);
    m.cat_variant = CAT_VARIANT_JELLIE;
    m.cat_sound_variant = CAT_SOUND_ROYAL;
    m.cat_collar = 5;
    let fields = MobMeta::of(&m).fields(m.species, Some(old));
    assert!(fields.contains(&(20, play::Meta::CatVariant(CAT_VARIANT_JELLIE))));
    assert!(fields.contains(&(23, play::Meta::Int(5))));
    assert!(fields.contains(&(24, play::Meta::CatSoundVariant(CAT_SOUND_ROYAL))));
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
    assert_eq!(
        nbt.get("variant"),
        Some(&Tag::String("minecraft:jellie".into()))
    );
    assert_eq!(
        nbt.get("sound_variant"),
        Some(&Tag::String("minecraft:royal".into()))
    );
    assert_eq!(nbt.get("CollarColor"), Some(&Tag::Byte(5)));
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.cat_variant, CAT_VARIANT_JELLIE);
    assert_eq!(back.cat_sound_variant, CAT_SOUND_ROYAL);
    assert_eq!(back.cat_collar, 5);
}

#[test]
fn wolf_variant_sound_and_collar_metadata_and_nbt() {
    use crate::mobs::{WOLF_SOUND_PUGLIN, WOLF_VARIANT_STRIPED};
    let mut m = Mob::new(Species::Wolf, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    let old = MobMeta::of(&m);
    m.tamed = true;
    m.wolf_variant = WOLF_VARIANT_STRIPED;
    m.wolf_sound_variant = WOLF_SOUND_PUGLIN;
    m.wolf_collar = 3;
    let fields = MobMeta::of(&m).fields(m.species, Some(old));
    assert!(fields.contains(&(18, play::Meta::Byte(4))));
    assert!(fields.contains(&(21, play::Meta::Int(3))));
    assert!(fields.contains(&(23, play::Meta::WolfVariant(WOLF_VARIANT_STRIPED))));
    assert!(fields.contains(&(24, play::Meta::WolfSoundVariant(WOLF_SOUND_PUGLIN))));
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
    assert_eq!(
        nbt.get("variant"),
        Some(&Tag::String("minecraft:striped".into()))
    );
    assert_eq!(
        nbt.get("sound_variant"),
        Some(&Tag::String("minecraft:puglin".into()))
    );
    assert_eq!(nbt.get("CollarColor"), Some(&Tag::Byte(3)));
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.wolf_variant, WOLF_VARIANT_STRIPED);
    assert_eq!(back.wolf_sound_variant, WOLF_SOUND_PUGLIN);
    assert_eq!(back.wolf_collar, 3);
}

#[test]
fn parrot_variant_metadata_and_nbt() {
    use crate::mobs::PARROT_VARIANT_YELLOW_BLUE;
    let mut m = Mob::new(Species::Parrot, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    let old = MobMeta::of(&m);
    m.parrot_variant = PARROT_VARIANT_YELLOW_BLUE;
    let fields = MobMeta::of(&m).fields(m.species, Some(old));
    assert!(fields.contains(&(20, play::Meta::Int(3))));
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
    assert_eq!(nbt.get("Variant"), Some(&Tag::Int(3)));
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.parrot_variant, PARROT_VARIANT_YELLOW_BLUE);
}

#[test]
fn raider_nbt_keeps_wave_can_join_and_raid_id() {
    let mut m = Mob::new(Species::Pillager, [0.5, 64.0, 0.5], 7);
    m.patrol_leader = true;
    m.patrolling = true;
    m.patrol_target = Some([10, 64, -3]);
    m.raider_wave = 3;
    m.raider_can_join = true;
    m.raider_raid_id = Some(42);
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
    assert_eq!(nbt.get("Wave"), Some(&Tag::Int(3)));
    assert_eq!(nbt.get("CanJoinRaid"), Some(&Tag::Byte(1)));
    assert_eq!(nbt.get("RaidId"), Some(&Tag::Int(42)));
    assert_eq!(nbt.get("PatrolLeader"), Some(&Tag::Byte(1)));
    assert_eq!(nbt.get("Patrolling"), Some(&Tag::Byte(1)));
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.raider_wave, 3);
    assert!(back.raider_can_join);
    assert_eq!(back.raider_raid_id, Some(42));
    assert!(back.patrol_leader);
    assert!(back.patrolling);
    assert_eq!(back.patrol_target, Some([10, 64, -3]));

    let fresh = Mob::new(Species::Vindicator, [0.5, 64.0, 0.5], 8);
    let nbt = mob_to_nbt(&fresh, &std::collections::HashMap::new(), &[]);
    assert_eq!(nbt.get("Wave"), Some(&Tag::Int(0)));
    assert_eq!(nbt.get("CanJoinRaid"), Some(&Tag::Byte(0)));
    assert_eq!(nbt.get("RaidId"), None);
}

#[test]
fn spellcaster_metadata_is_index_17_byte() {
    for (species, spell) in [(Species::Evoker, 1u8), (Species::Illusioner, 4u8)] {
        let mut m = Mob::new(species, [0.5, 64.0, 0.5], 1);
        let idle = MobMeta::of(&m);
        m.spell_cast = 20;
        m.evoker_spell = spell;
        let fields = MobMeta::of(&m).fields(species, Some(idle));
        assert!(
            fields.contains(&(17, play::Meta::Byte(spell))),
            "{species:?}: {fields:?}"
        );
        let casting = MobMeta::of(&m);
        m.spell_cast = 0;
        let done = MobMeta::of(&m).fields(species, Some(casting));
        assert!(
            done.contains(&(17, play::Meta::Byte(0))),
            "{species:?}: {done:?}"
        );
    }
    let mut evoker = Mob::new(Species::Evoker, [0.5, 64.0, 0.5], 1);
    evoker.spell_cast = 20;
    evoker.evoker_spell = 0;
    assert_eq!(MobMeta::of(&evoker).spell_casting, 0);
}

#[test]
fn raider_celebrating_metadata_is_index_16_bool() {
    for species in [
        Species::Pillager,
        Species::Vindicator,
        Species::Evoker,
        Species::Illusioner,
        Species::Witch,
        Species::Ravager,
    ] {
        let mut m = Mob::new(species, [0.5, 64.0, 0.5], 1);
        let old = MobMeta::of(&m);
        assert!(
            MobMeta::of(&m)
                .fields(species, Some(MobMeta::default()))
                .is_empty()
        );
        m.raider_celebrating = true;
        let fields = MobMeta::of(&m).fields(species, Some(old));
        assert!(
            fields.contains(&(16, play::Meta::Bool(true))),
            "{species:?}: {fields:?}"
        );
    }
    let cat = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 1);
    assert!(
        !MobMeta::of(&cat)
            .fields(Species::Cat, Some(MobMeta::default()))
            .iter()
            .any(|(i, meta)| *i == 16 && matches!(meta, play::Meta::Bool(_)))
    );
}

#[test]
fn farm_animal_variant_and_sound_metadata_and_nbt() {
    use crate::mobs::{
        CHICKEN_SOUND_PICKY, CHICKEN_VARIANT_COLD, COW_SOUND_MOODY, COW_VARIANT_COLD,
        PIG_SOUND_MINI, PIG_VARIANT_WARM,
    };
    // `Cow`: индексы 18/19, сериализаторы 23/24.
    let mut cow = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&cow)
            .fields(cow.species, Some(MobMeta::default()))
            .is_empty()
    );
    let old = MobMeta::of(&cow);
    cow.cow_variant = COW_VARIANT_COLD;
    cow.cow_sound_variant = COW_SOUND_MOODY;
    let fields = MobMeta::of(&cow).fields(cow.species, Some(old));
    assert!(fields.contains(&(18, play::Meta::CowVariant(COW_VARIANT_COLD))));
    assert!(fields.contains(&(19, play::Meta::CowSoundVariant(COW_SOUND_MOODY))));
    let nbt = mob_to_nbt(&cow, &std::collections::HashMap::new(), &[]);
    assert_eq!(
        nbt.get("variant"),
        Some(&Tag::String("minecraft:cold".into()))
    );
    assert_eq!(
        nbt.get("sound_variant"),
        Some(&Tag::String("minecraft:moody".into()))
    );
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.cow_variant, COW_VARIANT_COLD);
    assert_eq!(back.cow_sound_variant, COW_SOUND_MOODY);

    // `Pig`: индексы 19/20, сериализаторы 28/29.
    let mut pig = Mob::new(Species::Pig, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&pig)
            .fields(pig.species, Some(MobMeta::default()))
            .is_empty()
    );
    let old = MobMeta::of(&pig);
    pig.pig_variant = PIG_VARIANT_WARM;
    pig.pig_sound_variant = PIG_SOUND_MINI;
    let fields = MobMeta::of(&pig).fields(pig.species, Some(old));
    assert!(fields.contains(&(19, play::Meta::PigVariant(PIG_VARIANT_WARM))));
    assert!(fields.contains(&(20, play::Meta::PigSoundVariant(PIG_SOUND_MINI))));
    let nbt = mob_to_nbt(&pig, &std::collections::HashMap::new(), &[]);
    assert_eq!(
        nbt.get("variant"),
        Some(&Tag::String("minecraft:warm".into()))
    );
    assert_eq!(
        nbt.get("sound_variant"),
        Some(&Tag::String("minecraft:mini".into()))
    );
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.pig_variant, PIG_VARIANT_WARM);
    assert_eq!(back.pig_sound_variant, PIG_SOUND_MINI);

    // `Chicken`: индексы 18/19, сериализаторы 30/31.
    let mut chicken = Mob::new(Species::Chicken, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&chicken)
            .fields(chicken.species, Some(MobMeta::default()))
            .is_empty()
    );
    let old = MobMeta::of(&chicken);
    chicken.chicken_variant = CHICKEN_VARIANT_COLD;
    chicken.chicken_sound_variant = CHICKEN_SOUND_PICKY;
    let fields = MobMeta::of(&chicken).fields(chicken.species, Some(old));
    assert!(fields.contains(&(18, play::Meta::ChickenVariant(CHICKEN_VARIANT_COLD))));
    assert!(fields.contains(&(19, play::Meta::ChickenSoundVariant(CHICKEN_SOUND_PICKY))));
    let nbt = mob_to_nbt(&chicken, &std::collections::HashMap::new(), &[]);
    assert_eq!(
        nbt.get("variant"),
        Some(&Tag::String("minecraft:cold".into()))
    );
    assert_eq!(
        nbt.get("sound_variant"),
        Some(&Tag::String("minecraft:picky".into()))
    );
    let eggs = match nbt.get("EggLayTime") {
        Some(Tag::Int(v)) => *v,
        other => panic!("EggLayTime: {other:?}"),
    };
    assert!((6000..12000).contains(&eggs));
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.chicken_variant, CHICKEN_VARIANT_COLD);
    assert_eq!(back.chicken_sound_variant, CHICKEN_SOUND_PICKY);
    assert_eq!(back.egg_time, eggs);
    assert!(!back.chicken_jockey);
    assert!(back.chicken_lays_egg());
}

#[test]
fn zombie_finalize_rolls_match_vanilla() {
    assert!(zombie_spawn_baby(0.049));
    assert!(!zombie_spawn_baby(0.05));
    assert!(zombie_spawn_can_pick_up_loot(0.549, 1.0));
    assert!(!zombie_spawn_can_pick_up_loot(0.55, 1.0));
    assert!(zombie_spawn_can_pick_up_loot(0.824, 1.5));
    assert!(!zombie_spawn_can_pick_up_loot(0.83, 1.5));
    assert!(zombie_spawn_can_break_doors(0.099, 1.0));
    assert!(!zombie_spawn_can_break_doors(0.1, 1.0));
    assert!(chicken_jockey_existing_roll(0.049));
    assert!(!chicken_jockey_existing_roll(0.05));
    assert!(chicken_jockey_new_roll(0.049));
    assert!(!chicken_jockey_new_roll(0.05));
}

#[test]
fn zombie_like_species_and_defaults() {
    for species in [
        Species::Zombie,
        Species::ZombieVillager,
        Species::Husk,
        Species::Drowned,
        Species::ZombifiedPiglin,
    ] {
        assert!(species.is_zombie_like(), "{species:?}");
        assert!(!species.is_ageable(), "{species:?}");
        assert!(!Mob::new(species, [0.5, 64.0, 0.5], 1).can_pick_up_loot);
        let mut m = Mob::new(species, [0.5, 64.0, 0.5], 1);
        m.age = crate::mobs::BABY_AGE;
        assert!(
            (m.speed() - species.speed() * 1.5).abs() < 1e-9,
            "{species:?}"
        );
    }
    for species in [Species::Cow, Species::Chicken, Species::Wolf] {
        assert!(!species.is_zombie_like(), "{species:?}");
        assert!(species.is_ageable(), "{species:?}");
    }
    assert!(Mob::new(Species::Piglin, [0.5, 64.0, 0.5], 1).can_pick_up_loot);
    assert!(Mob::new(Species::PiglinBrute, [0.5, 64.0, 0.5], 1).can_pick_up_loot);
}

#[test]
fn zombie_reaches_chicken_inflated_box() {
    let zombie_size = (0.6, 1.95);
    let chicken_size = (0.6, 0.7);
    assert!(zombie_reaches_chicken(
        [0.0, 64.0, 0.0],
        zombie_size,
        [5.0, 64.0, 0.0],
        chicken_size
    ));
    assert!(!zombie_reaches_chicken(
        [0.0, 64.0, 0.0],
        zombie_size,
        [5.7, 64.0, 0.0],
        chicken_size
    ));
    // Верхняя граница `inflate(5, 3, 5)`: строгое пересечение.
    assert!(zombie_reaches_chicken(
        [0.0, 64.0, 0.0],
        zombie_size,
        [0.0, 64.0 + 1.95 + 3.0 - 0.01, 0.0],
        chicken_size
    ));
    assert!(!zombie_reaches_chicken(
        [0.0, 64.0, 0.0],
        zombie_size,
        [0.0, 64.0 + 1.95 + 3.0, 0.0],
        chicken_size
    ));
    // Нижняя граница: курица должна заходить в зону сверху.
    assert!(zombie_reaches_chicken(
        [0.0, 64.0, 0.0],
        zombie_size,
        [0.0, 64.0 - 3.0, 0.0],
        chicken_size
    ));
    assert!(!zombie_reaches_chicken(
        [0.0, 64.0, 0.0],
        zombie_size,
        [0.0, 64.0 - 3.0 - 0.7, 0.0],
        chicken_size
    ));
}

#[test]
fn chicken_jockey_nbt_xp_and_eggs() {
    let mut chicken = Mob::new(Species::Chicken, [0.5, 64.0, 0.5], 1);
    chicken.egg_time = 1;
    chicken.chicken_jockey = true;
    assert!(!chicken.chicken_lays_egg());
    assert_eq!(chicken.xp(0.0), 10);
    let nbt = mob_to_nbt(&chicken, &std::collections::HashMap::new(), &[]);
    assert_eq!(nbt.get("IsChickenJockey"), Some(&Tag::Byte(1)));
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert!(back.chicken_jockey);
    assert_eq!(back.egg_time, 1);
    assert!(!back.chicken_lays_egg());
    assert_eq!(back.xp(0.0), 10);
    let mut plain = Mob::new(Species::Chicken, [0.5, 64.0, 0.5], 2);
    plain.chicken_jockey = false;
    plain.age = crate::mobs::BABY_AGE;
    assert!(!plain.chicken_lays_egg());
    assert!(plain.xp(0.0) < 10);
}

#[test]
fn pet_sounds_follow_variants_and_age() {
    use crate::mobs::{CAT_SOUND_ROYAL, WOLF_SOUND_CLASSIC, WOLF_SOUND_PUGLIN};
    let mut cat = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 1);
    cat.tamed = true;
    cat.love = 1;
    assert_eq!(cat.sound("ambient"), "minecraft:entity.cat.purr");
    assert_eq!(cat.sound("hurt"), "minecraft:entity.cat.hurt");
    cat.cat_sound_variant = CAT_SOUND_ROYAL;
    assert_eq!(cat.sound("hurt"), "minecraft:entity.cat_royal.hurt");
    assert_eq!(cat.sound("eat"), "minecraft:entity.cat_royal.eat");
    cat.age = crate::mobs::BABY_AGE;
    assert_eq!(cat.sound("hurt"), "minecraft:entity.baby_cat.hurt");
    let mut wolf = Mob::new(Species::Wolf, [0.5, 64.0, 0.5], 1);
    assert_eq!(wolf.sound("ambient"), "minecraft:entity.wolf.ambient");
    wolf.wolf_sound_variant = WOLF_SOUND_PUGLIN;
    assert_eq!(
        wolf.sound("ambient"),
        "minecraft:entity.wolf_puglin.ambient"
    );
    assert_eq!(wolf.sound("step"), "minecraft:entity.wolf.step");
    wolf.wolf_sound_variant = WOLF_SOUND_CLASSIC;
    assert_eq!(wolf.sound("hurt"), "minecraft:entity.wolf.hurt");
    wolf.age = crate::mobs::BABY_AGE;
    assert_eq!(wolf.sound("hurt"), "minecraft:entity.baby_wolf.hurt");
}

#[test]
fn horse_nbt_keeps_variant_attributes_and_saddle() {
    let mut m = Mob::new(Species::Horse, [0.5, 64.0, 0.5], 9);
    m.horse_variant = 3;
    m.horse_markings = 2;
    m.horse_temper = 42;
    m.tamed = true;
    m.owner = Some(7);
    m.horse_health = 27.5;
    m.health = 27.5;
    m.horse_speed = 0.2;
    m.horse_jump = 0.8;
    m.horse_saddle = true;
    let names = vec!["minecraft:saddle".to_owned()];
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &names);
    assert_eq!(nbt.get("Variant"), Some(&Tag::Int(3 | (2 << 8))));
    assert_eq!(nbt.get("Temper"), Some(&Tag::Int(42)));
    assert_eq!(nbt.get("Bred"), Some(&Tag::Byte(0)));
    let Some(Tag::List(attrs)) = nbt.get("attributes") else {
        panic!("нет attributes")
    };
    assert_eq!(attrs.len(), 3);
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.horse_variant, 3);
    assert_eq!(back.horse_markings, 2);
    assert_eq!(back.horse_temper, 42);
    assert!(back.tamed);
    assert_eq!(back.owner, Some(7));
    assert_eq!(back.max_health(), 27.5);
    assert_eq!(back.health, 27.5);
    assert!((back.horse_speed - 0.2).abs() < 1e-9);
    assert!((back.horse_jump - 0.8).abs() < 1e-9);
    assert!(back.horse_saddle);
}

#[test]
fn guardian_beam_target_is_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Guardian, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.guardian_target_id = 42;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(17, play::Meta::Int(42))]
    );
}

#[test]
fn donkey_chest_is_synced() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::Donkey, [0.5, 64.0, 0.5], 1);
    assert!(
        MobMeta::of(&m)
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    m.chested = true;
    assert_eq!(
        MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
        vec![(19, play::Meta::Bool(true))]
    );
}

#[test]
fn dragon_phase_is_synced_and_defaults_to_hovering() {
    let mut m = crate::mobs::Mob::new(crate::mobs::Species::EnderDragon, [0.5, 80.0, 0.5], 1);
    // Клиент ждёт `HOVERING`, поэтому тот же дефолт не шлётся.
    let hovering = MobMeta::of(&m);
    assert!(
        hovering
            .fields(m.species, Some(MobMeta::default()))
            .is_empty()
    );
    // Старт боя переводит в holding и уходит отдельным полем 16.
    m.dragon_phase = crate::mobs::DRAGON_HOLDING;
    let fields = MobMeta::of(&m).fields(m.species, Some(MobMeta::default()));
    assert_eq!(fields, vec![(16, play::Meta::Int(0))]);
    // Смерть — фаза `DYING` (9).
    m.dragon_phase = crate::mobs::DRAGON_DYING;
    let fields = MobMeta::of(&m).fields(m.species, Some(hovering));
    assert_eq!(fields, vec![(16, play::Meta::Int(9))]);
}

#[test]
fn mace_smash_bonus_matches_vanilla() {
    assert_eq!(PlayPlan::mace_smash_bonus(0.0), 0.0);
    assert_eq!(PlayPlan::mace_smash_bonus(2.0), 8.0);
    assert_eq!(PlayPlan::mace_smash_bonus(3.0), 12.0);
    assert_eq!(PlayPlan::mace_smash_bonus(5.0), 16.0);
    assert_eq!(PlayPlan::mace_smash_bonus(8.0), 22.0);
    assert_eq!(PlayPlan::mace_smash_bonus(10.0), 24.0);
    assert_eq!(PlayPlan::mace_smash_damage(5.0, 0), 16.0);
    assert_eq!(PlayPlan::mace_smash_damage(5.0, 3), 23.5);
}

#[test]
fn ray_hits_entity_box() {
    let eye = [0.0, 64.0, 0.0];
    let dir = crate::arrows::aim(0.0, 0.0, 0.0);
    assert_eq!(dir, [0.0, 0.0, 1.0]);
    // Корова шириной 0.9: луч входит в рамку на 3.0 − 0.45.
    let t = ray_aabb(eye, dir, [0.0, 64.0, 3.0], (0.9, 1.4), 0.0).unwrap();
    assert!((t - 2.55).abs() < 1e-9, "{t}");
    // В стороне от луча — промах.
    assert!(ray_aabb(eye, dir, [3.0, 64.0, 3.0], (0.9, 1.4), 0.0).is_none());
    // Запас `hitbox_margin` расширяет рамку.
    assert!(ray_aabb(eye, dir, [0.52, 64.0, 3.0], (0.9, 1.4), 0.0).is_none());
    assert!(ray_aabb(eye, dir, [0.52, 64.0, 3.0], (0.9, 1.4), 0.125).is_some());
}

#[test]
fn mob_nbt_roundtrip() {
    let mut m = Mob::new(
        Species::Sheep,
        [1.5, 64.0, -3.25],
        0x0123_4567_89ab_cdef_0011_2233_4455_6677,
    );
    (m.yaw, m.pitch, m.health, m.age, m.sheared, m.color) = (90.0, 10.0, 5.0, -100, true, 14);
    let back = mob_from_nbt(
        &mob_to_nbt(&m, &std::collections::HashMap::new(), &[]),
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.species, Species::Sheep);
    assert_eq!(back.uuid, m.uuid);
    assert_eq!(back.pos, m.pos);
    assert_eq!((back.yaw, back.health, back.age), (90.0, 5.0, -100));
    assert!(back.sheared);
    assert_eq!(back.color, 14);
}

/// Случайное из `finalizeSpawn` переживает запись: варианты, левша, прибавки.
#[test]
fn spawn_randomness_survives_nbt() {
    let none = std::collections::HashMap::new();
    let again = |m: &Mob| {
        mob_from_nbt(
            &mob_to_nbt(m, &std::collections::HashMap::new(), &[]),
            &none,
            &std::collections::HashMap::new(),
        )
        .unwrap()
    };
    let mut rabbit = Mob::new(Species::Rabbit, [0.5, 64.0, 0.5], 1);
    (
        rabbit.rabbit_variant,
        rabbit.left_handed,
        rabbit.follow_bonus,
    ) = (4, true, 0.05);
    let back = again(&rabbit);
    assert_eq!((back.rabbit_variant, back.left_handed), (4, true));
    assert!((back.follow_range() - rabbit.follow_range()).abs() < 1e-9);
    let mut axolotl = Mob::new(Species::Axolotl, [0.5, 64.0, 0.5], 2);
    axolotl.axolotl_variant = 4;
    assert_eq!(again(&axolotl).axolotl_variant, 4);
    let mut salmon = Mob::new(Species::Salmon, [0.5, 64.0, 0.5], 3);
    salmon.salmon_size = crate::mobs::SALMON_LARGE;
    assert_eq!(again(&salmon).salmon_size, crate::mobs::SALMON_LARGE);
    let mut skeleton = Mob::new(Species::Skeleton, [0.5, 64.0, 0.5], 4);
    skeleton.can_pick_up_loot = true;
    assert!(again(&skeleton).can_pick_up_loot);
    let mut piglin = Mob::new(Species::Piglin, [0.5, 64.0, 0.5], 5);
    piglin.age = crate::mobs::BABY_AGE;
    assert!(again(&piglin).is_baby());
}

#[test]
fn cat_and_parrot_tame_sitting_owner_roundtrip() {
    let owner = 0x1111_2222_3333_4444_5555_6666_7777_8888u128;
    for species in [Species::Cat, Species::Parrot] {
        let mut m = Mob::new(species, [1.5, 64.0, -3.25], 1);
        m.tamed = true;
        m.sitting = true;
        m.owner = Some(owner);
        let back = mob_from_nbt(
            &mob_to_nbt(&m, &std::collections::HashMap::new(), &[]),
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.species, species);
        assert!(back.tamed);
        assert!(back.sitting);
        assert_eq!(back.owner, Some(owner));
    }
}

#[test]
fn zombie_villager_nbt_roundtrip() {
    assert_eq!(
        Species::from_name("minecraft:zombie_villager"),
        Some(Species::ZombieVillager)
    );
    let mut m = Mob::new(Species::ZombieVillager, [0.5, 64.0, 0.5], 77);
    m.villager_kind = "minecraft:desert".into();
    m.villager_profession = "minecraft:librarian".into();
    m.villager_level = 3;
    m.villager_xp = 120;
    m.conversion_time = 4321;
    m.conversion_starter = Some(0x1234_5678_9abc_def0_1122_3344_5566_7788);
    let offers = Tag::Compound(Compound::from([(
        "Recipes".into(),
        Tag::List(vec![Tag::Compound(Compound::from([(
            "uses".into(),
            Tag::Int(2),
        )]))]),
    )]));
    let gossips = Tag::List(vec![Tag::Compound(Compound::from([
        ("Type".into(), Tag::String("major_positive".into())),
        ("Value".into(), Tag::Int(25)),
    ]))]);
    m.villager_offers_nbt = Some(offers.clone());
    m.villager_gossips_nbt = Some(gossips.clone());
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.species, Species::ZombieVillager);
    assert_eq!(back.villager_kind, "minecraft:desert");
    assert_eq!(back.villager_profession, "minecraft:librarian");
    assert_eq!(back.villager_level, 3);
    assert_eq!(back.villager_xp, 120);
    assert_eq!(back.conversion_time, 4321);
    assert_eq!(back.conversion_starter, m.conversion_starter);
    assert_eq!(back.villager_offers_nbt, Some(offers));
    assert_eq!(back.villager_gossips_nbt, Some(gossips));
}

#[test]
fn zombie_villager_converting_flag_follows_zombie_fields() {
    let mut m = Mob::new(Species::ZombieVillager, [0.5, 64.0, 0.5], 78);
    let base = MobMeta::of(&m);
    assert!(!base.villager_converting);
    m.conversion_time = 100;
    // 16–19 — поля `Zombie`, включая превращение в обмороженного с 26.4.
    assert_eq!(
        MobMeta::of(&m).fields(Species::ZombieVillager, Some(base)),
        vec![(20, play::Meta::Bool(true))]
    );
}

#[test]
fn zombie_villager_conversion_time_is_vanilla_range() {
    assert!((3600..=6000).contains(&zombie_villager_conversion_time(i32::MIN)));
    assert_eq!(zombie_villager_conversion_time(0), 3600);
    assert_eq!(zombie_villager_conversion_time(1200), 4800);
    assert_eq!(zombie_villager_conversion_time(2400), 6000);
}

#[test]
fn donkey_chest_items_roundtrip_through_nbt() {
    let mut names = vec!["minecraft:air".to_owned(); 8];
    names[7] = "minecraft:stone".to_owned();
    let mut items = std::collections::HashMap::new();
    items.insert("minecraft:stone".to_owned(), 7_i32);
    let mut m = Mob::new(Species::Donkey, [0.5, 64.0, 0.5], 5);
    m.tamed = true;
    m.chested = true;
    m.chest_items[0] = Some(Stack::new(7, 3));
    m.chest_items[14] = Some(Stack::new(7, 1));
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &names);
    assert_eq!(
        nbt.get("ChestedHorse"),
        Some(&Tag::Byte(1)),
        "без сундука инвентарь не сохраняется"
    );
    let back = mob_from_nbt(&nbt, &std::collections::HashMap::new(), &items).unwrap();
    assert!(back.chested);
    assert_eq!(back.chest_items[0], Some(Stack::new(7, 3)));
    assert_eq!(back.chest_items[14], Some(Stack::new(7, 1)));
    assert_eq!(back.chest_items[1], None);
    // Без сундука `Items` не пишется вовсе.
    m.chested = false;
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &names);
    assert_eq!(nbt.get("Items"), None);
}

#[test]
fn mule_nbt_keeps_chest_attributes_and_temper() {
    let mut names = vec!["minecraft:air".to_owned(); 8];
    names[7] = "minecraft:stone".to_owned();
    let mut items = std::collections::HashMap::new();
    items.insert("minecraft:stone".to_owned(), 7_i32);
    let mut m = Mob::new(Species::Mule, [0.5, 64.0, 0.5], 5);
    m.horse_health = 22.5;
    m.health = 22.5;
    m.horse_speed = 0.175;
    m.horse_jump = 0.6;
    m.horse_temper = 10;
    m.tamed = true;
    m.chested = true;
    m.chest_items[0] = Some(Stack::new(7, 3));
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &names);
    assert_eq!(nbt.get("ChestedHorse"), Some(&Tag::Byte(1)));
    assert_eq!(nbt.get("Temper"), Some(&Tag::Int(10)));
    let Some(Tag::List(attrs)) = nbt.get("attributes") else {
        panic!("нет attributes")
    };
    assert_eq!(attrs.len(), 3);
    let back = mob_from_nbt(&nbt, &std::collections::HashMap::new(), &items).unwrap();
    assert_eq!(back.species, Species::Mule);
    assert!(back.tamed);
    assert!(back.chested);
    assert_eq!(back.chest_items[0], Some(Stack::new(7, 3)));
    assert_eq!(back.horse_temper, 10);
    assert_eq!(back.max_health(), 22.5);
    assert_eq!(back.health, 22.5);
    assert!((back.horse_jump - 0.6).abs() < 1e-9);
    // Прыжок вида по умолчанию ваниль не пишет, а читается он тем же.
    m.horse_jump = 0.5;
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &names);
    let Some(Tag::List(attrs)) = nbt.get("attributes") else {
        panic!("нет attributes")
    };
    assert_eq!(attrs.len(), 2);
    let back = mob_from_nbt(&nbt, &std::collections::HashMap::new(), &items).unwrap();
    assert_eq!(back.horse_jump, 0.5);
}

#[test]
fn copper_golem_weather_nbt_roundtrip() {
    let mut m = Mob::new(Species::CopperGolem, [0.5, 64.0, 0.5], 9);
    m.weather_state = crate::mobs::WeatherState::Weathered;
    m.next_weather_age = 123_456;
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
    assert_eq!(
        nbt.get("weather_state"),
        Some(&Tag::String("weathered".into()))
    );
    assert_eq!(nbt.get("next_weather_age"), Some(&Tag::Long(123_456)));
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.weather_state, crate::mobs::WeatherState::Weathered);
    assert_eq!(back.next_weather_age, 123_456);
}

#[test]
fn mob_nbt_keeps_active_effects() {
    let mut m = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 7);
    m.add_effect(crate::survival::Effect::plain(2, 1, 120));
    let names = std::collections::HashMap::from([("minecraft:poison".to_owned(), 2)]);
    let nbt = mob_to_nbt(&m, &names, &[]);
    let list = match nbt.get("active_effects") {
        Some(Tag::List(list)) => list,
        _ => panic!("нет active_effects"),
    };
    let Tag::Compound(e) = &list[0] else {
        panic!("элемент не compound")
    };
    assert_eq!(
        e.get("id"),
        Some(&Tag::String("minecraft:poison".to_owned()))
    );
    assert_eq!(e.get("duration"), Some(&Tag::Int(120)));
    let back = mob_from_nbt(&nbt, &names, &std::collections::HashMap::new()).unwrap();
    assert_eq!(back.effects.len(), 1);
    assert_eq!((back.effects[0].id, back.effects[0].amplifier), (2, 1));
    assert_eq!(back.effects[0].duration, 120);
}

#[test]
fn mob_nbt_keeps_can_break_doors() {
    let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 9);
    m.can_break_doors = true;
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert!(back.can_break_doors);
}

/// `Creeper.readAdditionalSaveData` для `/summon`/`/data merge`:
/// `powered`, `Fuse`, `ExplosionRadius`, `ignited`; отсутствующие ключи
/// не сбрасывают поля.
#[test]
fn creeper_nbt_applies_powered_fuse_and_ignition() {
    let mut m = Mob::new(Species::Creeper, [0.5, 64.0, 0.5], 3);
    let mut c = Compound::new();
    c.insert("powered".into(), Tag::Byte(1));
    c.insert("Fuse".into(), Tag::Short(80));
    c.insert("ExplosionRadius".into(), Tag::Byte(5));
    c.insert("ignited".into(), Tag::Byte(1));
    PlayPlan::creeper_from_nbt(&mut m, &c);
    assert!(m.powered);
    assert_eq!(m.max_swell, 80);
    assert_eq!(m.explosion_radius, 5);
    assert!(m.ignited);

    let mut merge = Compound::new();
    merge.insert("ignited".into(), Tag::Byte(0));
    PlayPlan::creeper_from_nbt(&mut m, &merge);
    assert!(!m.ignited);
    assert!(m.powered, "absent keys keep the current value");
    assert_eq!(m.max_swell, 80);
}

#[test]
fn mob_nbt_keeps_no_ai() {
    let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 9);
    m.no_ai = true;
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
    assert_eq!(nbt.get("NoAI"), Some(&Tag::Byte(1)));
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert!(back.no_ai);
    // Выключенный флаг в NBT не пишется (`addAdditionalSaveData`).
    let plain = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 9);
    let nbt = mob_to_nbt(&plain, &std::collections::HashMap::new(), &[]);
    assert!(!nbt.contains_key("NoAI"));
}

#[test]
fn mooshroom_nbt_keeps_variant_and_stew_effect() {
    let mut m = Mob::new(Species::Mooshroom, [0.5, 64.0, 0.5], 7);
    m.mooshroom_brown = true;
    m.mooshroom_stew_effect = Some((3, 160));
    let names = std::collections::HashMap::from([("minecraft:poison".to_owned(), 3)]);
    let nbt = mob_to_nbt(&m, &names, &[]);
    assert_eq!(nbt.get("Type"), Some(&Tag::String("brown".to_owned())));
    // `SuspiciousStewEffects.Entry` в NBT: `id` эффекта, не `effect`.
    let Some(Tag::List(list)) = nbt.get("stew_effects") else {
        panic!("нет stew_effects");
    };
    assert!(matches!(
        list.first(),
        Some(Tag::Compound(e)) if e.contains_key("id") && !e.contains_key("effect")
    ));
    let back = mob_from_nbt(&nbt, &names, &Default::default()).unwrap();
    assert!(back.mooshroom_brown);
    assert_eq!(back.mooshroom_stew_effect, Some((3, 160)));
}

#[test]
fn mob_nbt_keeps_equipment_and_drop_chances() {
    let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 9);
    m.set_item(0, Some(Stack::new(2, 1)));
    m.set_item(5, Some(Stack::new(1, 1)));
    m.drop_chances[5] = 2.0;
    m.drop_chances[0] = 0.0;
    let names = [
        "minecraft:air".to_owned(),
        "minecraft:iron_helmet".to_owned(),
        "minecraft:iron_sword".to_owned(),
    ];
    let items = std::collections::HashMap::from([
        ("minecraft:iron_helmet".to_owned(), 1),
        ("minecraft:iron_sword".to_owned(), 2),
    ]);
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &names);
    let Some(Tag::Compound(eq)) = nbt.get("equipment") else {
        panic!("нет equipment")
    };
    assert!(eq.contains_key("mainhand"));
    assert!(eq.contains_key("head"));
    let Some(Tag::Compound(chances)) = nbt.get("drop_chances") else {
        panic!("нет drop_chances")
    };
    assert_eq!(chances.get("head"), Some(&Tag::Float(2.0)));
    assert_eq!(chances.get("mainhand"), Some(&Tag::Float(0.0)));

    let back = mob_from_nbt(&nbt, &std::collections::HashMap::new(), &items).unwrap();
    assert_eq!(back.item(0).map(|s| s.item), Some(2));
    assert_eq!(back.item(5).map(|s| s.item), Some(1));
    assert_eq!(back.drop_chance(5), 2.0);
    assert_eq!(back.drop_chance(0), 0.0);
    // Незаданные слоты остаются пустыми, шанс — по умолчанию.
    assert_eq!(back.item(4), None);
    assert_eq!(back.drop_chance(4), crate::mobs::DEFAULT_DROP_CHANCE);
}

#[test]
fn mob_nbt_reads_legacy_hand_and_armor_items() {
    let mut root = Compound::new();
    root.insert("id".into(), Tag::String("minecraft:zombie".into()));
    root.insert(
        "Pos".into(),
        Tag::List(vec![Tag::Double(0.0), Tag::Double(64.0), Tag::Double(0.0)]),
    );
    let sword = Tag::Compound(Compound::from([
        ("id".into(), Tag::String("minecraft:iron_sword".into())),
        ("count".into(), Tag::Int(1)),
    ]));
    let helmet = Tag::Compound(Compound::from([
        ("id".into(), Tag::String("minecraft:iron_helmet".into())),
        ("count".into(), Tag::Int(1)),
    ]));
    root.insert(
        "HandItems".into(),
        Tag::List(vec![sword, Tag::Compound(Compound::new())]),
    );
    root.insert(
        "ArmorItems".into(),
        Tag::List(vec![
            Tag::Compound(Compound::new()),
            Tag::Compound(Compound::new()),
            Tag::Compound(Compound::new()),
            helmet,
        ]),
    );
    root.insert(
        "DropChances".into(),
        Tag::List(vec![
            Tag::Float(0.0),
            Tag::Float(0.0),
            Tag::Float(0.0),
            Tag::Float(0.0),
            Tag::Float(0.0),
            Tag::Float(2.0),
        ]),
    );
    let items = std::collections::HashMap::from([
        ("minecraft:iron_helmet".to_owned(), 1),
        ("minecraft:iron_sword".to_owned(), 2),
    ]);
    let back = mob_from_nbt(&root, &std::collections::HashMap::new(), &items).unwrap();
    assert_eq!(back.item(0).map(|s| s.item), Some(2));
    assert_eq!(back.item(5).map(|s| s.item), Some(1));
    assert_eq!(back.drop_chance(5), 2.0);
}

#[test]
fn slime_nbt_roundtrip_keeps_size_and_health() {
    let mut m = Mob::new(
        Species::Slime,
        [1.5, 64.0, -3.25],
        0x0123_4567_89ab_cdef_0011_2233_4455_6677,
    );
    m.set_size(4, true);
    m.was_on_ground = true;
    let back = mob_from_nbt(
        &mob_to_nbt(&m, &std::collections::HashMap::new(), &[]),
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.cube_size, 4);
    assert_eq!(back.max_health(), 16.0);
    assert_eq!(back.health, 16.0);
    assert!(back.was_on_ground);
}

#[test]
fn feeding_speeds_up_baby() {
    assert_eq!(feed_baby(mb::BABY_AGE), mb::BABY_AGE + 2400);
    assert_eq!(feed_baby(-10), -10);
}

#[test]
fn name_tag_text_is_extracted() {
    assert_eq!(tag_name("\"Бурёнка\"").as_deref(), Some("Бурёнка"));
    assert_eq!(
        tag_name(r#"{"text":"Бурёнка","color":"gold"}"#).as_deref(),
        Some("Бурёнка")
    );
    assert_eq!(tag_name("7"), None);
}

#[test]
fn melee_push_goes_away_from_the_attacker() {
    // Цель к югу (+Z), атакующий смотрит туда же (yaw 0).
    let hit = melee_push([0.0, 2.0], 0.0, 0.0, 1.0, true).unwrap();
    assert_eq!(hit, [0.0, 0.4, 0.4]);
    let sprint = melee_push([0.0, 2.0], 0.0, 0.5, 1.0, true).unwrap();
    assert!((sprint[2] - 0.7).abs() < 1e-9 && sprint[0].abs() < 1e-9);
    // Полная стойкость гасит толчок целиком.
    assert!(melee_push([0.0, 2.0], 0.0, 0.5, 0.0, true).is_none());
    // На восток (yaw −90): взгляд и направление совпадают.
    let east = melee_push([1.0, 0.0], -90.0, 1.0, 1.0, false).unwrap();
    assert!((east[0] - 1.2).abs() < 1e-9 && east[1] == 0.0);
}

#[test]
fn melee_damage_scales_with_charge_and_crit() {
    let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
    // Полный заряд: 6 урона железного меча без бонусов.
    assert!(near(PlayPlan::melee_damage(6.0, 0.0, 1.0, false), 6.0));
    // Пустой заряд: только 0.2 от базы.
    assert!(near(PlayPlan::melee_damage(6.0, 0.0, 0.0, false), 1.2));
    // Крит — до бонуса чар.
    assert!(near(PlayPlan::melee_damage(6.0, 0.0, 1.0, true), 9.0));
    // Острота при полном заряде прибавляется целиком.
    assert!(near(PlayPlan::melee_damage(6.0, 1.5, 1.0, false), 7.5));
    // При неполном — пропорционально заряду (`magicBoost`).
    let half = PlayPlan::melee_damage(6.0, 1.5, 0.5, false);
    assert!(near(half, 6.0 * 0.4 + 0.75));
}

#[test]
fn sweep_damage_uses_ratio_and_charge() {
    let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
    // Без Sweeping Edge: 1 × заряд, как раньше.
    assert!(near(PlayPlan::sweep_damage(6.0, 0.0, 0, 1.0), 1.0));
    assert!(near(PlayPlan::sweep_damage(6.0, 0.0, 0, 0.5), 0.5));
    // Уровень 3: ratio 3/4, железный меч — 1 + 4.5 = 5.5.
    assert!(near(PlayPlan::sweep_damage(6.0, 0.0, 3, 1.0), 5.5));
    // Острота прибавляется до умножения на заряд.
    assert!(near(PlayPlan::sweep_damage(6.0, 1.5, 3, 1.0), 7.0));
    assert!(near(PlayPlan::sweep_damage(6.0, 1.5, 3, 0.5), 3.5));
}

#[test]
fn tropical_variant_nbt_roundtrip() {
    let mut m = Mob::new(Species::TropicalFish, [0.5, 64.0, 0.5], 1);
    m.tropical_variant = mb::tropical_variant(7, 3, 11);
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
    assert_eq!(
        nbt.get("Variant"),
        Some(&Tag::Int(mb::tropical_variant(7, 3, 11)))
    );
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.tropical_variant, m.tropical_variant);
}

#[test]
fn sheep_colors_mostly_white() {
    assert_eq!(sheep_color(0.5), 0);
    assert_eq!(sheep_color(0.01), 15);
    assert_eq!(sheep_color(0.181), 6);
}

/// `BeeGrowCropGoal` поднимает возраст на 1 и не трогает максимум/не-культуру.
#[test]
fn bee_crop_grows_one_age() {
    assert_eq!(bee_crop_next_age("minecraft:wheat", 0), Some(1));
    assert_eq!(bee_crop_next_age("minecraft:wheat", 6), Some(7));
    assert_eq!(bee_crop_next_age("minecraft:wheat", 7), None);
    assert_eq!(bee_crop_next_age("minecraft:stone", 0), None);
}

/// Дельта считается от последней разосланной позиции: сумма дельт равна
/// смещению моба, а не удваивает его. Именно здесь была бы скорость «в 2-3 раза».
#[test]
fn move_deltas_sum_to_displacement() {
    let mut sent = play::quantize([0.5, 64.0, 0.5]);
    let mut pos = [0.5, 64.0, 0.5];
    let mut decoded = [0.5, 64.0, 0.5];
    // Шаг 0.44 блока за тик — установившаяся скорость коровы.
    for _ in 0..20 {
        pos[0] += 0.44;
        let q = play::quantize(pos);
        let delta = play::delta(sent, q).expect("короткий шаг помещается в short");
        sent = q;
        for i in 0..3 {
            decoded[i] += f64::from(delta[i]) / 4096.0;
        }
    }
    assert!(
        (decoded[0] - pos[0]).abs() < 1e-3,
        "клиент прошёл {:.4}, моб сместился {:.4}",
        decoded[0],
        pos[0]
    );
}

#[test]
fn copper_golem_golem_state_metadata_and_transport_nbt() {
    let mut m = Mob::new(Species::CopperGolem, [0.5, 64.0, 0.5], 21);
    assert_eq!(m.golem_state, mb::GOLEM_STATE_IDLE);
    let old = MobMeta::of(&m);
    m.golem_state = mb::GOLEM_STATE_GETTING_ITEM;
    let fields = MobMeta::of(&m).fields(Species::CopperGolem, Some(old));
    assert!(
        fields.contains(&(17, play::Meta::GolemState(1))),
        "нет golem_state: {fields:?}"
    );
    // Транспортное состояние — только runtime, в NBT не пишется.
    m.opened_chest_pos = Some([1, 2, 3]);
    m.transport_cooldown = Some(999);
    m.transport_visited = Some((vec![[4, 5, 6]], 6000));
    m.transport_unreachable = Some((vec![[7, 8, 9]], 6000));
    m.transport_target = Some(mb::TransportTarget {
        pos: [1, 2, 3],
        state: 4,
    });
    m.transport_state = mb::TRANSPORT_INTERACTING;
    m.transport_interaction = mb::TRANSPORT_INTERACT_PLACE_ITEM;
    m.transport_ticks = 9;
    m.transport_ops.push(mb::TransportOp::Open {
        uuid: m.uuid,
        pos: [1, 2, 3],
    });
    let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
    assert_eq!(nbt.get("golem_state"), None);
    assert_eq!(nbt.get("opened_chest_pos"), None);
    assert_eq!(nbt.get("transport_cooldown"), None);
    assert_eq!(nbt.get("transport_target"), None);
    let back = mob_from_nbt(
        &nbt,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(back.golem_state, mb::GOLEM_STATE_IDLE);
    assert_eq!(back.opened_chest_pos, None);
    assert_eq!(back.transport_visited, None);
    assert_eq!(back.transport_unreachable, None);
    assert_eq!(back.transport_target, None);
    assert_eq!(back.transport_state, mb::TRANSPORT_TRAVELLING);
    assert_eq!(back.transport_interaction, mb::TRANSPORT_INTERACT_NONE);
    assert_eq!(back.transport_ticks, 0);
    assert!(back.transport_ops.is_empty());
    assert!(matches!(back.transport_cooldown, Some(60..=99)));
}

#[test]
fn copper_golem_transport_requirements() {
    let sword = Stack::new(5, 1);
    let stone = Stack::new(6, 1);
    let empty: Vec<Slot> = vec![None; 27];
    let with_sword = vec![None, Some(sword)];
    assert_eq!(
        PlayPlan::transport_interaction_for(None, &empty),
        mb::TRANSPORT_INTERACT_PICKUP_NO_ITEM
    );
    assert_eq!(
        PlayPlan::transport_interaction_for(None, &with_sword),
        mb::TRANSPORT_INTERACT_PICKUP_ITEM
    );
    assert_eq!(
        PlayPlan::transport_interaction_for(Some(stone), &empty),
        mb::TRANSPORT_INTERACT_PLACE_ITEM
    );
    // Совпадение только по id предмета: износ и компоненты не важны.
    let damaged = Stack {
        damage: 7,
        extra: 3,
        ..sword
    };
    assert_eq!(
        PlayPlan::transport_interaction_for(Some(damaged), &with_sword),
        mb::TRANSPORT_INTERACT_PLACE_ITEM
    );
    let other = vec![Some(Stack::new(9, 1))];
    assert_eq!(
        PlayPlan::transport_interaction_for(Some(sword), &other),
        mb::TRANSPORT_INTERACT_PLACE_NO_ITEM
    );
}

#[test]
fn copper_golem_transport_pick_and_put_slots() {
    let mut slots = vec![
        None,
        Some(Stack {
            count: 20,
            ..Stack::new(5, 20)
        }),
        Some(Stack::new(6, 1)),
    ];
    let picked = PlayPlan::transport_pick_first(&mut slots).unwrap();
    assert_eq!((picked.item, picked.count), (5, 16));
    assert_eq!(slots[1].unwrap().count, 4);
    let picked = PlayPlan::transport_pick_first(&mut slots).unwrap();
    assert_eq!((picked.item, picked.count), (5, 4));
    assert_eq!(slots[1], None);
    assert_eq!(slots[2].unwrap().item, 6);

    let mut slots: Vec<Slot> = vec![None; 3];
    let rest = PlayPlan::transport_put_hand_in_slots(&mut slots, Stack::new(5, 10), |_| 64);
    assert_eq!(rest, None);
    assert_eq!(slots[0], Some(Stack::new(5, 10)));
    assert!(slots[1..].iter().all(Option::is_none));

    let mut slots: Vec<Slot> = vec![
        Some(Stack {
            count: 60,
            ..Stack::new(5, 60)
        }),
        None,
    ];
    let rest = PlayPlan::transport_put_hand_in_slots(&mut slots, Stack::new(5, 10), |_| 64);
    assert_eq!(rest, None);
    assert_eq!(slots[0].unwrap().count, 64);
    assert_eq!(slots[1].unwrap().count, 6);

    let mut slots: Vec<Slot> = vec![Some(Stack::new(6, 1)), None];
    let rest = PlayPlan::transport_put_hand_in_slots(&mut slots, Stack::new(5, 10), |item| {
        if item == 6 { 16 } else { 64 }
    });
    assert_eq!(rest, None);
    assert_eq!(slots[0].unwrap().item, 6);
    assert_eq!(slots[1], Some(Stack::new(5, 10)));

    let mut full: Vec<Slot> = vec![Some(Stack {
        count: 64,
        ..Stack::new(5, 64)
    })];
    let rest = PlayPlan::transport_put_hand_in_slots(&mut full, Stack::new(5, 5), |_| 64);
    assert_eq!(rest, Some(Stack::new(5, 5)));
    assert_eq!(full[0].unwrap().count, 64);

    let mut different: Vec<Slot> = vec![Some(Stack {
        damage: 1,
        ..Stack::new(5, 1)
    })];
    let rest = PlayPlan::transport_put_hand_in_slots(&mut different, Stack::new(5, 2), |_| 64);
    assert_eq!(rest, Some(Stack::new(5, 2)));
    assert_eq!(different[0].unwrap().count, 1);
}

#[test]
fn copper_golem_transport_memory_expiry() {
    let memory = Some((vec![[1, 2, 3]], 100u32.wrapping_add(6000)));
    assert_eq!(
        PlayPlan::transport_live_memory(&memory, 100),
        vec![[1, 2, 3]]
    );
    assert_eq!(
        PlayPlan::transport_live_memory(&memory, 6100),
        vec![[1, 2, 3]]
    );
    assert!(PlayPlan::transport_live_memory(&memory, 6101).is_empty());
    assert!(PlayPlan::transport_live_memory(&None, 0).is_empty());
}

#[test]
fn copper_golem_transport_cat_and_raycast() {
    let chest = [4, 64, -3];
    let sitting_on_chest = [([4.5, 65.0, -2.5], 0.6, 0.7)];
    assert!(PlayPlan::transport_cat_blocks(chest, &sitting_on_chest));
    let on_floor = [([4.5, 64.0, -2.5], 0.6, 0.7)];
    assert!(!PlayPlan::transport_cat_blocks(chest, &on_floor));
    let beside = [([5.1, 65.0, -2.5], 0.6, 0.7)];
    assert!(PlayPlan::transport_cat_blocks(chest, &beside));
    // Касание грани строго не пересекает.
    let touching = [([5.2, 65.0, -2.5], 0.4, 0.7)];
    assert!(!PlayPlan::transport_cat_blocks(chest, &touching));

    let dir = [2.0, 0.0, 0.0];
    let cube = ([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    assert!(PlayPlan::transport_ray_box(
        [-1.0, 0.5, 0.5],
        dir,
        cube.0,
        cube.1
    ));
    assert!(PlayPlan::transport_ray_box(
        [0.5, 0.5, 0.5],
        dir,
        cube.0,
        cube.1
    ));
    assert!(!PlayPlan::transport_ray_box(
        [-1.0, 1.5, 0.5],
        dir,
        cube.0,
        cube.1
    ));
    assert!(!PlayPlan::transport_ray_box(
        [2.0, 0.5, 0.5],
        dir,
        cube.0,
        cube.1
    ));
    // Конечная точка ровно на грани блока всё ещё попадает.
    assert!(PlayPlan::transport_ray_box(
        [3.0, 64.5, 0.5],
        [1.0, 0.0, 0.0],
        [4.0, 64.0, 0.0],
        [5.0, 65.0, 1.0]
    ));
}

#[test]
fn copper_golem_transport_geometry() {
    let m = Mob::new(Species::CopperGolem, [10.5, 64.0, -2.5], 3);
    let h = m.size().1;
    assert_eq!(
        PlayPlan::transport_center_pos(&m),
        [10.5, 64.0 + h / 2.0, -2.5]
    );
    assert_eq!(
        PlayPlan::transport_position_to_reach(&m, None),
        [10.5, 64.0 + h / 2.0, -2.5]
    );
    let path = crate::mobs::path::Path {
        nodes: vec![([1, 2, 3], crate::mobs::path::PathType::Walkable)],
        next: 0,
        target: [1, 2, 3],
        reached: false,
        dist_to_target: 0.0,
    };
    assert_eq!(
        PlayPlan::transport_position_to_reach(&m, Some(&path)),
        [1.5, 2.0 + h / 2.0, 3.5]
    );
    assert_eq!(PlayPlan::transport_interaction_range(&m), 0.5);
    let mut done = path.clone();
    done.next = 1;
    let mut with_path = m.clone();
    with_path.nav.path = Some(done);
    assert_eq!(PlayPlan::transport_interaction_range(&with_path), 1.0);

    let bounds = PlayPlan::transport_shape_bounds(&[
        [0.1, 0.0, 0.2, 0.9, 0.7, 0.8],
        [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    ]);
    assert_eq!(bounds, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    assert_eq!(PlayPlan::transport_shape_bounds(&[]), [0.0; 6]);

    let mut stopped = m.clone();
    stopped.nav.path = Some(path);
    stopped.xxa = 0.4;
    stopped.yya = 0.2;
    stopped.zza = 0.3;
    stopped.vel = [0.5, -0.1, 0.6];
    PlayPlan::transport_stop_in_place(&mut stopped);
    assert!(stopped.nav.path.is_none());
    assert_eq!((stopped.xxa, stopped.yya), (0.0, 0.0));
    assert_eq!((stopped.move_speed, stopped.zza), (0.0, 0.0));
    assert_eq!(stopped.vel, [0.0, -0.1, 0.0]);
}

/// `Phantom`: `ID_SIZE` в метаданных 16 (INT), NBT `anchor_pos`/`size`/
/// `Paper.SpawningEntity`/`Paper.ShouldBurnInDay`, значения по умолчанию
/// `readAdditionalSaveData` и слияние `/data merge` без сброса полей.
#[test]
fn phantom_size_metadata_nbt_and_merge() {
    let mut m = Mob::new(Species::Phantom, [0.5, 64.0, 0.5], 5);
    let old = MobMeta::of(&m);
    m.set_phantom_size(2);
    let fields = MobMeta::of(&m).fields(Species::Phantom, Some(old));
    assert!(
        fields.contains(&(16, play::Meta::Int(2))),
        "нет ID_SIZE: {fields:?}"
    );
    assert!((m.size().0 - 0.9 * 1.3).abs() < 1e-9);
    assert!((m.eye_height() - 0.175 * 1.3).abs() < 1e-9);
    assert!((m.attack_damage() - 8.0).abs() < 1e-6);

    m.phantom_anchor = Some([1, 70, -3]);
    m.phantom_spawning_entity = Some(0x0102_0304_0506_0708_090a_0b0c_0d0e_0f10);
    m.should_burn_in_day = false;
    let empty = std::collections::HashMap::new();
    let nbt = mob_to_nbt(&m, &empty, &[]);
    assert_eq!(nbt.get("anchor_pos"), Some(&Tag::IntArray(vec![1, 70, -3])));
    assert_eq!(nbt.get("size"), Some(&Tag::Int(2)));
    assert_eq!(nbt.get("Paper.ShouldBurnInDay"), Some(&Tag::Byte(0)));
    match nbt.get("Paper.SpawningEntity") {
        Some(Tag::IntArray(a)) if a.len() == 4 => assert_eq!(
            a.iter().fold(0u128, |acc, &v| acc << 32 | v as u32 as u128),
            m.phantom_spawning_entity.unwrap()
        ),
        other => panic!("Paper.SpawningEntity: {other:?}"),
    }
    let back = mob_from_nbt(&nbt, &empty, &empty).unwrap();
    assert_eq!(back.phantom_size, 2);
    assert_eq!(back.phantom_anchor, Some([1, 70, -3]));
    assert_eq!(back.phantom_spawning_entity, m.phantom_spawning_entity);
    assert!(!back.should_burn_in_day);

    // Значения по умолчанию `Phantom.readAdditionalSaveData`.
    let mut minimal = Compound::new();
    minimal.insert("id".into(), Tag::String("minecraft:phantom".into()));
    minimal.insert(
        "Pos".into(),
        Tag::List(m.pos.iter().map(|v| Tag::Double(*v)).collect()),
    );
    let loaded = mob_from_nbt(&minimal, &empty, &empty).unwrap();
    assert_eq!(loaded.phantom_size, 0);
    assert_eq!(loaded.phantom_anchor, None);
    assert_eq!(loaded.phantom_spawning_entity, None);
    assert!(loaded.should_burn_in_day);
    assert!((loaded.attack_damage() - 6.0).abs() < 1e-6);

    // `/data merge entity`: отсутствующие ключи не сбрасывают поля.
    let mut merge = Compound::new();
    merge.insert("size".into(), Tag::Int(7));
    phantom_merge_nbt(&mut m, &merge);
    assert_eq!(m.phantom_size, 7);
    assert_eq!(m.phantom_anchor, Some([1, 70, -3]));
    assert!(!m.should_burn_in_day);
    // Старый формат `anchor_pos` (long `BlockPos.asLong`) тоже читается.
    let packed = ((1i64 & 0x3ff_ffff) << 38) | ((70i64 & 0xfff) << 26) | (-3i64 & 0x3ff_ffff);
    let mut legacy = Compound::new();
    legacy.insert("anchor_pos".into(), Tag::Long(packed));
    legacy.insert("Paper.ShouldBurnInDay".into(), Tag::Byte(1));
    phantom_merge_nbt(&mut m, &legacy);
    assert_eq!(m.phantom_anchor, Some([1, 70, -3]));
    assert!(m.should_burn_in_day);
    assert!(m.phantom_spawning_entity.is_some());
}

/// Плагин получает только имена из `CreatureSpawnEvent.SpawnReason`.
#[test]
fn spawn_reasons_use_bukkit_names() {
    use super::spawn::bukkit_reason;
    for (species, ours, theirs) in [
        (Species::IronGolem, "TRIGGERED", Some("BUILD_IRONGOLEM")),
        (Species::Wither, "TRIGGERED", Some("BUILD_WITHER")),
        (Species::EnderDragon, "TRIGGERED", Some("DEFAULT")),
        (Species::IronGolem, "MOB_SUMMONED", Some("VILLAGE_DEFENSE")),
        (Species::Drowned, "CONVERSION", Some("DROWNED")),
        (Species::Zombie, "NATURAL", Some("NATURAL")),
        (Species::Zombie, "STRUCTURE", None),
    ] {
        assert_eq!(bukkit_reason(species, ours), theirs, "{species:?} {ours}");
    }
}

/// `Enderman.DATA_CREEPY` (17) и `DATA_STARED_AT` (18): крик — на смену 17,
/// поэтому 18 уходит раньше.
#[test]
fn enderman_mood_metadata_is_synced() {
    let mut m = Mob::new(Species::Enderman, [0.5, 64.0, 0.5], 1);
    let calm = MobMeta::of(&m);
    m.target = Some(7);
    m.enderman_stared = true;
    let angry = MobMeta::of(&m);
    assert_eq!(
        angry.fields(Species::Enderman, Some(calm)),
        [(18, play::Meta::Bool(true)), (17, play::Meta::Bool(true))]
    );
    assert_eq!(angry.fields(Species::Enderman, Some(angry)), []);
}
