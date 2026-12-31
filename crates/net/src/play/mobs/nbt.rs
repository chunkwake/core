//! Моб в NBT и обратно.

use super::*;

pub(in crate::play) fn list_f64(t: Option<&Tag>) -> Vec<f64> {
    match t {
        Some(Tag::List(l)) => l
            .iter()
            .filter_map(|v| match v {
                Tag::Double(d) => Some(*d),
                Tag::Float(f) => Some(*f as f64),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Моб в NBT сущности (`Entity.saveWithoutId` + `Animal`/`Sheep`/`Chicken`).
/// `equipment` (26.3): слот -> `ItemStack` только для непустых.
pub(in crate::play) fn equipment_to_nbt(m: &Mob, item_names: &[String]) -> Option<Tag> {
    let mut map = Compound::new();
    for (i, (slot, _)) in mb::EQUIPMENT_SLOTS.iter().enumerate() {
        let Some(s) = m.item(i) else { continue };
        let name = item_names
            .get(s.item as usize)
            .filter(|n| !n.is_empty())
            .map_or("minecraft:air", String::as_str);
        if let Some(c) = crate::stack_nbt::to_nbt(s, name) {
            map.insert((*slot).to_owned(), Tag::Compound(c));
        }
    }
    if let Some(s) = m.body_armor {
        let name = item_names
            .get(s.item as usize)
            .filter(|n| !n.is_empty())
            .map_or("minecraft:air", String::as_str);
        if let Some(c) = crate::stack_nbt::to_nbt(s, name) {
            map.insert("body".to_owned(), Tag::Compound(c));
        }
    }
    if m.horse_saddle
        && let Some(item) = item_names.iter().position(|n| n == "minecraft:saddle")
        && let Some(c) = crate::stack_nbt::to_nbt(Stack::new(item as i32, 1), "minecraft:saddle")
    {
        map.insert("saddle".to_owned(), Tag::Compound(c));
    }
    // Цветок на антенне медного голема лежит в слоте седла.
    if let Some(s) = m.antenna
        && let Some(name) = item_names.get(s.item as usize)
        && let Some(c) = crate::stack_nbt::to_nbt(s, name)
    {
        map.insert("saddle".to_owned(), Tag::Compound(c));
    }
    (!map.is_empty()).then_some(Tag::Compound(map))
}

/// `drop_chances`: только отличия от 0.085 (`DropChances.filterDefaultValues`).
pub(in crate::play) fn drop_chances_to_nbt(m: &Mob) -> Option<Tag> {
    let mut map = Compound::new();
    for (i, (slot, _)) in mb::EQUIPMENT_SLOTS.iter().enumerate() {
        let chance = m.drop_chance(i);
        if chance != mb::DEFAULT_DROP_CHANCE {
            map.insert((*slot).to_owned(), Tag::Float(chance));
        }
    }
    (!map.is_empty()).then_some(Tag::Compound(map))
}

/// Чтение `equipment`/`drop_chances` (26.3) с запасным старым
/// `HandItems`/`ArmorItems`/`DropChances`/`*DropChances`.
pub(in crate::play) fn equipment_from_nbt(
    m: &mut Mob,
    c: &Compound,
    items: &std::collections::HashMap<String, i32>,
) {
    let resolve = |n: &str| -> Option<i32> { items.get(n).copied() };
    let read_stack = |tag: Option<&Tag>| -> Option<Stack> {
        match tag {
            Some(Tag::Compound(item)) if item.contains_key("id") => {
                crate::stack_nbt::from_nbt(item, resolve)
            }
            _ => None,
        }
    };
    if let Some(Tag::Compound(eq)) = c.get("equipment") {
        for (i, (slot, _)) in mb::EQUIPMENT_SLOTS.iter().enumerate() {
            if let Some(tag) = eq.get(*slot) {
                m.set_item(i, read_stack(Some(tag)));
            }
        }
        if let Some(tag) = eq.get("body") {
            m.body_armor = read_stack(Some(tag));
        }
        if m.species == Species::CopperGolem {
            m.antenna = read_stack(eq.get("saddle"));
        } else if eq.get("saddle").is_some_and(|t| {
            t.as_compound()
                .and_then(|c| c.get("id"))
                .is_some_and(|id| id == &Tag::String("minecraft:saddle".into()))
        }) {
            m.horse_saddle = true;
        }
    } else {
        let mut legacy = |key: &str, order: &[usize]| {
            let Some(Tag::List(list)) = c.get(key) else {
                return;
            };
            for (n, &i) in order.iter().enumerate() {
                m.set_item(i, read_stack(list.get(n)));
            }
        };
        legacy("HandItems", &[0, 1]);
        legacy("ArmorItems", &[2, 3, 4, 5]);
    }
    if let Some(Tag::Compound(chances)) = c.get("drop_chances") {
        for (i, (slot, _)) in mb::EQUIPMENT_SLOTS.iter().enumerate() {
            match chances.get(*slot) {
                Some(Tag::Float(v)) => m.drop_chances[i] = (*v).max(0.0),
                Some(Tag::Double(v)) => m.drop_chances[i] = (*v as f32).max(0.0),
                _ => {}
            }
        }
    } else {
        let mut legacy = |key: &str, order: &[usize]| {
            let Some(Tag::List(list)) = c.get(key) else {
                return;
            };
            for (n, &i) in order.iter().enumerate() {
                match list.get(n) {
                    Some(Tag::Float(v)) => m.drop_chances[i] = (*v).max(0.0),
                    Some(Tag::Double(v)) => m.drop_chances[i] = (*v as f32).max(0.0),
                    _ => {}
                }
            }
        };
        legacy("HandDropChances", &[0, 1]);
        legacy("ArmorDropChances", &[2, 3, 4, 5]);
        legacy("DropChances", &[0, 1, 2, 3, 4, 5]);
    }
}

/// `CustomName` из NBT: строка — литерал, у компонента берём `text`.
pub(super) fn custom_name_text(tag: &Tag) -> String {
    match tag {
        Tag::String(s) => s.clone(),
        tag => signs::plain(tag),
    }
}

/// `UUIDUtil.CODEC`: UUID как массив из четырёх int.
pub(super) fn uuid_ints(u: u128) -> Vec<i32> {
    (0..4)
        .rev()
        .map(|i| (u >> (32 * i)) as u32 as i32)
        .collect()
}

pub(super) fn ints_uuid(a: &[i32]) -> Option<u128> {
    (a.len() == 4).then(|| a.iter().fold(0u128, |acc, &v| acc << 32 | v as u32 as u128))
}

/// `AngerManagement.codec`: `anger.suspects` — список `{uuid, anger}`.
pub(super) fn warden_anger_from_nbt(nbt: &Compound) -> Vec<(u128, u16)> {
    let Some(Tag::Compound(a)) = nbt.get("anger") else {
        return Vec::new();
    };
    let Some(Tag::List(list)) = a.get("suspects") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for tag in list {
        let Tag::Compound(c) = tag else { continue };
        let Some(uuid) = c.get("uuid").and_then(|t| match t {
            Tag::IntArray(a) => ints_uuid(a),
            _ => None,
        }) else {
            continue;
        };
        let Some(anger) = c.get("anger").and_then(crate::play::commands::snbt::number) else {
            continue;
        };
        let anger = anger.clamp(0.0, 150.0) as u16;
        if anger > 0 {
            match out.iter_mut().find(|(u, _): &&mut (u128, u16)| *u == uuid) {
                Some((_, v)) => *v = (*v).max(anger),
                None => out.push((uuid, anger)),
            }
        }
    }
    out
}

pub(super) fn warden_anger_to_nbt(m: &Mob) -> Tag {
    let suspects: Vec<Tag> = m
        .warden_anger
        .iter()
        .filter(|(_, anger)| *anger > 0)
        .map(|(uuid, anger)| {
            let mut c = Compound::new();
            c.insert("uuid".into(), Tag::IntArray(uuid_ints(*uuid)));
            c.insert("anger".into(), Tag::Int(i32::from(*anger)));
            Tag::Compound(c)
        })
        .collect();
    let mut c = Compound::new();
    c.insert("suspects".into(), Tag::List(suspects));
    Tag::Compound(c)
}

pub(in crate::play) fn mob_to_nbt(
    m: &Mob,
    effects: &std::collections::HashMap<String, i32>,
    item_names: &[String],
) -> Compound {
    mob_to_nbt_with_blocks(m, effects, item_names, &[])
}

pub(in crate::play) fn mob_to_nbt_with_blocks(
    m: &Mob,
    effects: &std::collections::HashMap<String, i32>,
    item_names: &[String],
    block_names: &[Arc<str>],
) -> Compound {
    let mut c = Compound::new();
    let u = m.uuid;
    c.insert("id".into(), Tag::String(m.species.name().to_owned()));
    c.insert(
        "Pos".into(),
        Tag::List(m.pos.iter().map(|v| Tag::Double(*v)).collect()),
    );
    c.insert(
        "Motion".into(),
        Tag::List(m.vel.iter().map(|v| Tag::Double(*v)).collect()),
    );
    c.insert(
        "Rotation".into(),
        Tag::List(vec![Tag::Float(m.yaw), Tag::Float(m.pitch)]),
    );
    c.insert(
        "UUID".into(),
        Tag::IntArray(
            (0..4)
                .rev()
                .map(|i| (u >> (32 * i)) as u32 as i32)
                .collect(),
        ),
    );
    if m.from_bucket {
        c.insert("FromBucket".into(), Tag::Byte(1));
    }
    if m.species == Species::EndCrystal {
        if let Some(beam) = m.crystal_beam {
            c.insert("beam_target".into(), Tag::IntArray(beam.to_vec()));
        }
        c.insert(
            "ShowBottom".into(),
            Tag::Byte(i8::from(!m.crystal_no_bottom)),
        );
    }
    if m.species == Species::Wither {
        c.insert("Invul".into(), Tag::Int(m.wither_invul));
    }
    // Без фазы дракон после перезапуска висел бы на месте посреди боя.
    if m.species == Species::EnderDragon {
        c.insert("DragonPhase".into(), Tag::Int(i32::from(m.dragon_phase)));
        c.insert("DragonDeathTime".into(), Tag::Int(m.death_time as i32));
        let sat = m.dragon.as_ref().map_or(0.0, |d| d.sat_through);
        c.insert("sitting_damage_received".into(), Tag::Float(sat));
    }
    // Кристалл — не живая сущность: здоровья в его записи нет.
    if m.species != Species::EndCrystal {
        c.insert("Health".into(), Tag::Float(m.health));
    }
    if m.absorption > 0.0 {
        c.insert("AbsorptionAmount".into(), Tag::Float(m.absorption));
    }
    c.insert("OnGround".into(), Tag::Byte(i8::from(m.on_ground)));
    // Возраст есть у `AgeableMob`; у зомби и пиглинов — флаг `IsBaby`.
    if m.species.has_baby_flag() {
        c.insert("IsBaby".into(), Tag::Byte(i8::from(m.is_baby())));
    } else if m.mannequin.is_none() {
        c.insert("Age".into(), Tag::Int(m.age));
        c.insert("AgeLocked".into(), Tag::Byte(i8::from(m.age_locked)));
        c.insert("InLove".into(), Tag::Int(m.love));
    }
    if let Some(name) = &m.custom_name {
        c.insert("CustomName".into(), Tag::String(name.clone()));
    }
    // Манекен — `LivingEntity`, а не `Mob`: ключей `Mob` в его записи нет.
    if m.mannequin.is_none() {
        c.insert(
            "PersistenceRequired".into(),
            Tag::Byte(i8::from(m.persistent)),
        );
        if let Some(table) = &m.loot_table {
            c.insert("DeathLootTable".into(), Tag::String(table.to_string()));
        }
    }
    mb::write_mannequin(m, &mut c);
    if m.can_pick_up_loot {
        c.insert("CanPickUpLoot".into(), Tag::Byte(1));
    }
    if m.left_handed {
        c.insert("LeftHanded".into(), Tag::Byte(1));
    }
    // `Mob.addAdditionalSaveData` пишет флаг только когда он включён.
    if m.no_ai && m.mannequin.is_none() {
        c.insert("NoAI".into(), Tag::Byte(1));
    }
    if m.no_gravity {
        c.insert("NoGravity".into(), Tag::Byte(1));
    }
    // `Mob.addAdditionalSaveData`: дом пишется, только когда он есть.
    if let Some((pos, radius)) = m.home {
        c.insert("home_radius".into(), Tag::Int(radius));
        c.insert("home_pos".into(), Tag::IntArray(pos.to_vec()));
    }
    if m.species == Species::HappyGhast {
        let still = m.ghast.as_ref().map_or(0, |g| g.still);
        c.insert("still_timeout".into(), Tag::Int(still));
    }
    if let Some(leash) = &m.leash {
        c.insert("leash".into(), crate::leash::to_nbt(leash));
    }
    // `PatrollingMonster.addAdditionalSaveData` + `Raider.addAdditionalSaveData`.
    if m.species.is_raider() {
        if let Some(t) = m.patrol_target {
            c.insert("patrol_target".into(), Tag::IntArray(t.to_vec()));
        }
        c.insert("PatrolLeader".into(), Tag::Byte(i8::from(m.patrol_leader)));
        c.insert("Patrolling".into(), Tag::Byte(i8::from(m.patrolling)));
        c.insert("Wave".into(), Tag::Int(m.raider_wave));
        c.insert("CanJoinRaid".into(), Tag::Byte(i8::from(m.raider_can_join)));
        if let Some(raid_id) = m.raider_raid_id.filter(|_| m.alive()) {
            c.insert("RaidId".into(), Tag::Int(raid_id));
        }
        if m.species == Species::Vindicator && m.vindicator_johnny {
            c.insert("Johnny".into(), Tag::Byte(1));
        }
    }
    // `SpellcasterIllager.addAdditionalSaveData`: `SpellTicks`.
    if matches!(m.species, Species::Evoker | Species::Illusioner) {
        c.insert(
            "SpellTicks".into(),
            Tag::Int(i32::try_from(m.spell_cast).unwrap_or(i32::MAX)),
        );
    }
    match m.species {
        Species::ZombieVillager => {
            c.insert("IsBaby".into(), Tag::Byte(i8::from(m.is_baby())));
            c.insert(
                "CanBreakDoors".into(),
                Tag::Byte(i8::from(m.can_break_doors)),
            );
            c.insert(
                "CanPickUpLoot".into(),
                Tag::Byte(i8::from(m.can_pick_up_loot)),
            );
            c.insert(
                "VillagerData".into(),
                Tag::Compound(Compound::from([
                    ("type".into(), Tag::String(m.villager_kind.clone())),
                    (
                        "profession".into(),
                        Tag::String(m.villager_profession.clone()),
                    ),
                    ("level".into(), Tag::Int(m.villager_level)),
                ])),
            );
            c.insert("Xp".into(), Tag::Int(m.villager_xp));
            if let Some(offers) = &m.villager_offers_nbt {
                c.insert("Offers".into(), offers.clone());
            }
            if let Some(gossips) = &m.villager_gossips_nbt {
                c.insert("Gossips".into(), gossips.clone());
            }
            c.insert("ConversionTime".into(), Tag::Int(m.conversion_time));
            if let Some(starter) = m.conversion_starter {
                c.insert(
                    "ConversionPlayer".into(),
                    Tag::IntArray(
                        (0..4)
                            .rev()
                            .map(|i| (starter >> (32 * i)) as u32 as i32)
                            .collect(),
                    ),
                );
            }
        }
        // `Zombie.addAdditionalSaveData` у всех подклассов зомби, кроме
        // зомби-жителя (у него своя ветка выше).
        Species::Zombie
        | Species::Husk
        | Species::Drowned
        | Species::Frostbite
        | Species::ZombifiedPiglin => {
            c.insert("IsBaby".into(), Tag::Byte(i8::from(m.is_baby())));
            c.insert(
                "CanBreakDoors".into(),
                Tag::Byte(i8::from(m.can_break_doors)),
            );
            c.insert(
                "CanPickUpLoot".into(),
                Tag::Byte(i8::from(m.can_pick_up_loot)),
            );
            // `convertsInWater`/`convertsWhenFreezing`: чужой трекер не пишется.
            if drowns(m.species) {
                let time = if m.eye_in_water {
                    m.husk_water_time
                } else {
                    -1
                };
                c.insert("InWaterTime".into(), Tag::Int(time));
                c.insert(
                    "DrownedConversionTime".into(),
                    Tag::Int(m.husk_conversion_time),
                );
            }
            if freezes_over(m.species) {
                let time = if m.in_powder_snow && !m.warm_clothes {
                    m.freezing_time
                } else {
                    -1
                };
                c.insert("FreezingTime".into(), Tag::Int(time));
                c.insert(
                    "FrostbiteConversionTime".into(),
                    Tag::Int(m.freezing_conversion),
                );
            }
        }
        Species::Skeleton => {
            let time = if m.in_powder_snow && !m.warm_clothes {
                m.husk_water_time
            } else {
                -1
            };
            c.insert("FreezingTime".into(), Tag::Int(time));
            c.insert(
                "StrayConversionTime".into(),
                Tag::Int(m.husk_conversion_time),
            );
        }
        Species::Sheep => {
            c.insert("Sheared".into(), Tag::Byte(i8::from(m.sheared)));
            c.insert("Color".into(), Tag::Byte(m.color as i8));
        }
        Species::Cow => {
            c.insert(
                "variant".into(),
                Tag::String(format!(
                    "minecraft:{}",
                    crate::mobs::cow_variant_name(m.cow_variant)
                )),
            );
            c.insert(
                "sound_variant".into(),
                Tag::String(format!(
                    "minecraft:{}",
                    crate::mobs::cow_sound_variant_name(m.cow_sound_variant)
                )),
            );
        }
        Species::Pig => {
            c.insert(
                "variant".into(),
                Tag::String(format!(
                    "minecraft:{}",
                    crate::mobs::pig_variant_name(m.pig_variant)
                )),
            );
            c.insert(
                "sound_variant".into(),
                Tag::String(format!(
                    "minecraft:{}",
                    crate::mobs::pig_sound_variant_name(m.pig_sound_variant)
                )),
            );
        }
        Species::Chicken => {
            c.insert(
                "IsChickenJockey".into(),
                Tag::Byte(i8::from(m.chicken_jockey)),
            );
            c.insert("EggLayTime".into(), Tag::Int(m.egg_time));
            c.insert(
                "variant".into(),
                Tag::String(format!(
                    "minecraft:{}",
                    crate::mobs::chicken_variant_name(m.chicken_variant)
                )),
            );
            c.insert(
                "sound_variant".into(),
                Tag::String(format!(
                    "minecraft:{}",
                    crate::mobs::chicken_sound_variant_name(m.chicken_sound_variant)
                )),
            );
        }
        Species::TropicalFish => {
            c.insert("Variant".into(), Tag::Int(m.tropical_variant));
        }
        Species::Warden => {
            c.insert("anger".into(), warden_anger_to_nbt(m));
        }
        Species::Horse
        | Species::Donkey
        | Species::Mule
        | Species::SkeletonHorse
        | Species::Llama
        | Species::TraderLlama => {
            if m.species == Species::Horse {
                c.insert(
                    "Variant".into(),
                    Tag::Int(i32::from(m.horse_variant) | (i32::from(m.horse_markings) << 8)),
                );
            } else if matches!(m.species, Species::Llama | Species::TraderLlama) {
                c.insert("Variant".into(), Tag::Int(i32::from(m.llama_variant)));
                c.insert("Strength".into(), Tag::Int(i32::from(m.llama_strength)));
            }
            c.insert("Temper".into(), Tag::Int(m.horse_temper));
            c.insert("Tame".into(), Tag::Byte(i8::from(m.tamed)));
            c.insert("Bred".into(), Tag::Byte(i8::from(m.horse_bred)));
            c.insert("EatingHaystack".into(), Tag::Byte(i8::from(m.horse_eating)));
            if let Some(owner) = m.owner {
                c.insert(
                    "Owner".into(),
                    Tag::IntArray(
                        (0..4)
                            .rev()
                            .map(|i| (owner >> (32 * i)) as u32 as i32)
                            .collect(),
                    ),
                );
            }
            let attr = |id: &str, base: f64| {
                let mut a = Compound::new();
                a.insert("id".into(), Tag::String(id.into()));
                a.insert("base".into(), Tag::Double(base));
                Tag::Compound(a)
            };
            // Ваниль пишет только тронутые атрибуты: у лошади это всегда скорость.
            let usual = m.species.horse_defaults();
            let mut list = vec![attr("minecraft:movement_speed", m.horse_speed)];
            if usual.is_none_or(|d| d.0 != m.horse_health) {
                list.push(attr("minecraft:max_health", f64::from(m.horse_health)));
            }
            if usual.is_none_or(|d| d.2 != m.horse_jump) {
                list.push(attr("minecraft:jump_strength", m.horse_jump));
            }
            c.insert("attributes".into(), Tag::List(list));
            if matches!(
                m.species,
                Species::Donkey | Species::Mule | Species::Llama | Species::TraderLlama
            ) {
                c.insert("ChestedHorse".into(), Tag::Byte(i8::from(m.chested)));
                if m.chested {
                    // `AbstractChestedHorse.addAdditionalSaveData`: `Items` —
                    // `ItemStackWithSlot` (Slot + обычный стек).
                    let items: Vec<Tag> = m
                        .chest_items
                        .iter()
                        .enumerate()
                        .filter_map(|(i, slot)| {
                            let s = (*slot)?;
                            let name = item_names.get(s.item as usize)?;
                            let mut c = crate::stack_nbt::to_nbt(s, name)?;
                            c.insert("Slot".into(), Tag::Byte(i as i8));
                            Some(Tag::Compound(c))
                        })
                        .collect();
                    c.insert("Items".into(), Tag::List(items));
                }
            }
            if m.species == Species::SkeletonHorse {
                c.insert("SkeletonTrap".into(), Tag::Byte(i8::from(m.skeleton_trap)));
                c.insert("SkeletonTrapTime".into(), Tag::Int(m.skeleton_trap_time));
            }
            if m.species == Species::TraderLlama {
                c.insert("DespawnDelay".into(), Tag::Int(m.trader_despawn_delay));
            }
        }
        Species::Bee => {
            c.insert("HasNectar".into(), Tag::Byte(i8::from(m.has_nectar)));
            c.insert("HasStung".into(), Tag::Byte(i8::from(m.has_stung)));
            if let Some(h) = m.hive_pos {
                c.insert("hive_pos".into(), Tag::IntArray(h.to_vec()));
            }
            if let Some(f) = m.bee.flower {
                c.insert("flower_pos".into(), Tag::IntArray(f.to_vec()));
            }
            c.insert("TicksSincePollination".into(), Tag::Int(m.bee.hungry));
            c.insert(
                "CannotEnterHiveTicks".into(),
                Tag::Int(m.hive_wait.min(i32::MAX as _) as i32),
            );
            c.insert(
                "CropsGrownSincePollination".into(),
                Tag::Int(i32::from(m.crops_grown)),
            );
        }
        // `AbstractCubeMob.addAdditionalSaveData`.
        Species::Slime | Species::MagmaCube => {
            c.insert("Size".into(), Tag::Int(m.cube_size - 1));
            c.insert("wasOnGround".into(), Tag::Byte(i8::from(m.was_on_ground)));
        }
        // `Creeper.addAdditionalSaveData`.
        // `TameableAnimal.addAdditionalSaveData`: `Tame`/`Owner`.
        Species::Wolf
        | Species::Cat
        | Species::Parrot
        | Species::Nautilus
        | Species::ZombieNautilus => {
            c.insert("Tame".into(), Tag::Byte(i8::from(m.tamed)));
            c.insert("Sitting".into(), Tag::Byte(i8::from(m.sitting)));
            if m.species == Species::Cat {
                c.insert(
                    "variant".into(),
                    Tag::String(format!(
                        "minecraft:{}",
                        crate::mobs::cat_variant_name(m.cat_variant)
                    )),
                );
                c.insert(
                    "sound_variant".into(),
                    Tag::String(format!(
                        "minecraft:{}",
                        crate::mobs::cat_sound_variant_name(m.cat_sound_variant)
                    )),
                );
                c.insert("CollarColor".into(), Tag::Byte(m.cat_collar as i8));
            } else if m.species == Species::Wolf {
                c.insert(
                    "variant".into(),
                    Tag::String(format!(
                        "minecraft:{}",
                        crate::mobs::wolf_variant_name(m.wolf_variant)
                    )),
                );
                c.insert(
                    "sound_variant".into(),
                    Tag::String(format!(
                        "minecraft:{}",
                        crate::mobs::wolf_sound_variant_name(m.wolf_sound_variant)
                    )),
                );
                c.insert("CollarColor".into(), Tag::Byte(m.wolf_collar as i8));
            } else if m.species == Species::ZombieNautilus {
                let name = if m.nautilus_warm {
                    "minecraft:warm"
                } else {
                    "minecraft:temperate"
                };
                c.insert("variant".into(), Tag::String(name.into()));
            } else if m.species == Species::Nautilus {
            } else {
                c.insert("Variant".into(), Tag::Int(i32::from(m.parrot_variant)));
            }
            if let Some(owner) = m.owner {
                c.insert(
                    "Owner".into(),
                    Tag::IntArray(
                        (0..4)
                            .rev()
                            .map(|i| (owner >> (32 * i)) as u32 as i32)
                            .collect(),
                    ),
                );
            }
        }
        Species::CopperGolem => {
            c.insert("next_weather_age".into(), Tag::Long(m.next_weather_age));
            c.insert(
                "weather_state".into(),
                Tag::String(m.weather_state.name().to_owned()),
            );
        }
        Species::Creeper => {
            c.insert("powered".into(), Tag::Byte(i8::from(m.powered)));
            c.insert("Fuse".into(), Tag::Short(m.max_swell as i16));
            c.insert(
                "ExplosionRadius".into(),
                Tag::Byte(m.explosion_radius as i8),
            );
            c.insert("ignited".into(), Tag::Byte(i8::from(m.ignited)));
        }
        Species::Vex => {
            if m.limited_life > 0 {
                c.insert("life_ticks".into(), Tag::Int(m.limited_life));
            }
            if let Some(at) = m.bound_origin {
                c.insert("bound_pos".into(), Tag::IntArray(at.to_vec()));
            }
            if let Some(owner) = m.owner {
                c.insert("owner".into(), Tag::IntArray(uuid_ints(owner)));
            }
        }
        Species::Dolphin => {
            c.insert("GotFish".into(), Tag::Byte(i8::from(m.got_fish)));
            c.insert("Moistness".into(), Tag::Int(m.moistness));
        }
        // `Bat.addAdditionalSaveData`.
        Species::Bat => {
            c.insert("BatFlags".into(), Tag::Byte(i8::from(m.bat_resting)));
        }
        // `Shulker.addAdditionalSaveData`: `AttachFace`, `Peek`, `Color`.
        Species::Shulker => {
            c.insert("AttachFace".into(), Tag::Byte(m.shulker_attach as i8));
            c.insert("Peek".into(), Tag::Byte(m.shulker_peek as i8));
            c.insert("Color".into(), Tag::Byte(m.shulker_color as i8));
        }
        // `Phantom.addAdditionalSaveData`: `anchor_pos` (BlockPos.CODEC —
        // IntArray), `size`, а также поля Paper `Paper.SpawningEntity`
        // (UUID.CODEC) и `Paper.ShouldBurnInDay`.
        Species::Phantom => {
            if let Some(anchor) = m.phantom_anchor {
                c.insert("anchor_pos".into(), Tag::IntArray(anchor.to_vec()));
            }
            c.insert("size".into(), Tag::Int(m.phantom_size));
            if let Some(spawning) = m.phantom_spawning_entity {
                c.insert(
                    "Paper.SpawningEntity".into(),
                    Tag::IntArray(
                        (0..4)
                            .rev()
                            .map(|i| (spawning >> (32 * i)) as u32 as i32)
                            .collect(),
                    ),
                );
            }
            c.insert(
                "Paper.ShouldBurnInDay".into(),
                Tag::Byte(i8::from(m.should_burn_in_day)),
            );
        }
        Species::Endermite => {
            c.insert("Lifetime".into(), Tag::Int(m.endermite_life));
        }
        Species::Hoglin | Species::Piglin | Species::PiglinBrute => {
            c.insert("TimeInOverworld".into(), Tag::Int(m.hoglin_overworld_time));
            if m.immune_to_zombification {
                c.insert("IsImmuneToZombification".into(), Tag::Byte(1));
            }
            if m.species == Species::Piglin && m.piglin_cannot_hunt {
                c.insert("CannotHunt".into(), Tag::Byte(1));
            }
            if m.species == Species::Piglin {
                // `InventoryCarrier.writeInventoryToTag`.
                let bag = m.chest_items.iter().flatten().filter_map(|&s| {
                    let name = item_names.get(s.item as usize)?;
                    crate::stack_nbt::to_nbt(s, name).map(Tag::Compound)
                });
                c.insert("Inventory".into(), Tag::List(bag.collect()));
            }
            if m.species == Species::Hoglin && m.hoglin_cannot_be_hunted {
                c.insert("CannotBeHunted".into(), Tag::Byte(1));
            }
        }
        Species::Bogged => {
            c.insert("sheared".into(), Tag::Byte(i8::from(m.sheared)));
        }
        Species::GlowSquid => {
            c.insert("DarkTicksRemaining".into(), Tag::Int(m.glow_dark));
        }
        Species::Creaking => {
            if let Some(home) = m.creaking_home {
                c.insert("home_pos".into(), Tag::IntArray(home.to_vec()));
            }
        }
        Species::Armadillo => {
            c.insert(
                "state".into(),
                Tag::String(crate::mobs::armadillo_state_name(m.armadillo_state).into()),
            );
            c.insert("scute_time".into(), Tag::Int(m.armadillo_scute_time));
        }
        // `Rabbit.addAdditionalSaveData`: `RabbitType`, `MoreCarrotTicks`.
        Species::Rabbit => {
            c.insert("RabbitType".into(), Tag::Int(m.rabbit_variant.into()));
            c.insert("MoreCarrotTicks".into(), Tag::Int(m.more_carrot_ticks));
        }
        // `MushroomCow.addAdditionalSaveData`: `Type`, `stew_effects`.
        Species::Mooshroom => {
            c.insert(
                "Type".into(),
                Tag::String(if m.mooshroom_brown { "brown" } else { "red" }.into()),
            );
            if let Some((id, duration)) = m.mooshroom_stew_effect
                && let Some((name, _)) = effects.iter().find(|&(_, &v)| v == id)
            {
                let mut e = Compound::new();
                e.insert("id".into(), Tag::String(name.clone()));
                e.insert("duration".into(), Tag::Int(duration));
                c.insert("stew_effects".into(), Tag::List(vec![Tag::Compound(e)]));
            }
        }
        // `Ocelot.addAdditionalSaveData`: `Trusting`.
        Species::Ocelot => {
            c.insert("Trusting".into(), Tag::Byte(i8::from(m.ocelot_trusting)));
        }
        // `SnowGolem.addAdditionalSaveData`: `Pumpkin`.
        Species::SnowGolem => {
            c.insert("Pumpkin".into(), Tag::Byte(i8::from(m.has_pumpkin)));
        }
        // `IronGolem.addAdditionalSaveData`: `PlayerCreated`.
        Species::IronGolem => {
            c.insert(
                "PlayerCreated".into(),
                Tag::Byte(i8::from(m.player_created)),
            );
        }
        // `Camel.addAdditionalSaveData`: `LastPoseTick`.
        Species::Camel | Species::CamelHusk => {
            c.insert("LastPoseTick".into(), Tag::Long(m.camel_last_pose_tick));
        }
        // `Allay.addAdditionalSaveData`: `DuplicationCooldown`.
        Species::Allay => {
            c.insert(
                "DuplicationCooldown".into(),
                Tag::Long(m.allay_duplication_cooldown),
            );
        }
        // `Turtle.addAdditionalSaveData`: `home_pos`, `has_egg`.
        Species::Turtle => {
            if let Some(home) = m.turtle_home {
                c.insert("home_pos".into(), Tag::IntArray(home.to_vec()));
            }
            c.insert("has_egg".into(), Tag::Byte(i8::from(m.turtle_has_egg)));
        }
        // `Frog.addAdditionalSaveData`: `variant`.
        Species::Frog => {
            c.insert(
                "variant".into(),
                Tag::String(crate::mobs::frog_variant_name(m.frog_variant).into()),
            );
        }
        // `Panda.addAdditionalSaveData`.
        Species::Panda => {
            c.insert(
                "MainGene".into(),
                Tag::String(crate::mobs::panda_gene_name(m.panda_main_gene).into()),
            );
            c.insert(
                "HiddenGene".into(),
                Tag::String(crate::mobs::panda_gene_name(m.panda_hidden_gene).into()),
            );
        }
        // `Goat.addAdditionalSaveData`.
        Species::Goat => {
            c.insert(
                "IsScreamingGoat".into(),
                Tag::Byte(i8::from(m.goat_screaming)),
            );
            c.insert("HasLeftHorn".into(), Tag::Byte(i8::from(m.goat_left_horn)));
            c.insert(
                "HasRightHorn".into(),
                Tag::Byte(i8::from(m.goat_right_horn)),
            );
        }
        // `Fox.addAdditionalSaveData`: `Trusted`, `Sleeping`, `Type`,
        // `Sitting`, `Crouching`.
        Species::Fox => {
            c.insert(
                "Trusted".into(),
                Tag::List(
                    m.fox_trusted
                        .iter()
                        .flatten()
                        .map(|u| Tag::IntArray(uuid_ints(*u)))
                        .collect(),
                ),
            );
            c.insert(
                "Sleeping".into(),
                Tag::Byte(i8::from(m.fox_flag(crate::mobs::FOX_SLEEPING))),
            );
            c.insert(
                "Type".into(),
                Tag::String(crate::mobs::fox_variant_name(m.fox_variant).into()),
            );
            c.insert(
                "Sitting".into(),
                Tag::Byte(i8::from(m.fox_flag(crate::mobs::FOX_SITTING))),
            );
            c.insert(
                "Crouching".into(),
                Tag::Byte(i8::from(m.fox_flag(crate::mobs::FOX_CROUCHING))),
            );
        }
        Species::Axolotl => {
            c.insert("Variant".into(), Tag::Int(m.axolotl_variant.into()));
        }
        Species::Salmon => {
            let size = crate::mobs::salmon_size_name(m.salmon_size);
            c.insert("type".into(), Tag::String(size.into()));
        }
        // `Ravager.addAdditionalSaveData`: таймеры атаки, стана и рёва.
        Species::Ravager => {
            c.insert("AttackTick".into(), Tag::Int(m.ravager_attack_tick));
            c.insert("StunTick".into(), Tag::Int(m.ravager_stun_tick));
            c.insert("RoarTick".into(), Tag::Int(m.ravager_roar_tick));
        }
        _ => {}
    }
    // `ItemBasedSteering.save`.
    if matches!(m.species, Species::Pig | Species::Strider) {
        let mut steer = Compound::new();
        steer.insert("boosting".into(), Tag::Byte(i8::from(m.strider_boosting)));
        steer.insert("boost_time".into(), Tag::Int(m.strider_boost_time));
        steer.insert("boost_time_total".into(), Tag::Int(m.strider_boost));
        c.insert("item_based_steering".into(), Tag::Compound(steer));
    }
    // `NeutralMob.addPersistentAngerSaveData`.
    if m.species.holds_anger() {
        c.insert("anger_end_time".into(), Tag::Long(m.anger_end));
        if let Some(who) = m.angry_at {
            c.insert("angry_at".into(), Tag::IntArray(uuid_ints(who)));
        }
    }
    // `LivingEntity.addAdditionalSaveData`: `Brain` (`Brain.Packed.CODEC`)
    // хранит `memories` с `ExpirableValue { value, ttl? }`.
    if m.species.is_nautilus() {
        let mut memories = Compound::new();
        if let Some(angry) = m.nautilus_angry_at {
            let mut v = Compound::new();
            v.insert("value".into(), Tag::IntArray(uuid_ints(angry)));
            v.insert("ttl".into(), Tag::Long(i64::from(m.nautilus_anger_ttl)));
            memories.insert("minecraft:angry_at".into(), Tag::Compound(v));
        }
        if let Some(v) = m.nautilus_hunt_cooldown {
            let mut mem = Compound::new();
            mem.insert("value".into(), Tag::Int(v));
            memories.insert(
                "minecraft:attack_target_cooldown".into(),
                Tag::Compound(mem),
            );
        }
        if let Some(v) = m.nautilus_charge_cooldown {
            let mut mem = Compound::new();
            mem.insert("value".into(), Tag::Int(v));
            memories.insert("minecraft:charge_cooldown_ticks".into(), Tag::Compound(mem));
        }
        let mut brain = Compound::new();
        brain.insert("memories".into(), Tag::Compound(memories));
        c.insert("Brain".into(), Tag::Compound(brain));
    }
    if !m.effects.is_empty() {
        c.insert("active_effects".into(), effects_to_nbt(&m.effects, effects));
    }
    if let Some(tag) = equipment_to_nbt(m, item_names) {
        c.insert("equipment".into(), tag);
    }
    save_mob_attributes(m, &mut c);
    if let Some(tag) = drop_chances_to_nbt(m).filter(|_| m.mannequin.is_none()) {
        c.insert("drop_chances".into(), tag);
    }
    // `Enderman.addAdditionalSaveData`: `carriedBlockState` как
    // строка; свойства не пишем — состояние берём
    // из палитры (у holdable-блоков нет значимых свойств).
    if m.species == Species::Enderman
        && let Some(state) = m.carried_block
    {
        let name = block_names
            .get(state as usize)
            .map_or("minecraft:air", |n| &**n);
        c.insert("carriedBlockState".into(), Tag::String(name.to_owned()));
    }
    c
}

/// Обратно из NBT; чужие виды — `None`.
/// `attributes` моба: правки поверх того, что уже записал вид (лошадь).
pub(super) fn save_mob_attributes(m: &Mob, c: &mut Compound) {
    let states = m.attr_states();
    if states.is_empty() {
        return;
    }
    let mut list = match c.remove("attributes") {
        Some(Tag::List(list)) => list,
        _ => Vec::new(),
    };
    list.retain(|tag| {
        let Tag::Compound(a) = tag else { return false };
        !matches!(a.get("id"), Some(Tag::String(id)) if states.iter().any(|(n, _)| n == id))
    });
    list.extend(crate::attributes::to_nbt(states.iter().map(
        |(name, state)| {
            let base = m
                .attr_base(name)
                .or_else(|| crate::attributes::bounds(name).map(|b| b.base));
            (name.as_str(), base.unwrap_or(0.0), state)
        },
    )));
    c.insert("attributes".into(), Tag::List(list));
}

pub(super) fn load_mob_attributes(m: &mut Mob, c: &Compound) {
    let mut states = crate::attributes::from_nbt(c, |name| {
        m.attr_base(name)
            .or_else(|| crate::attributes::bounds(name).map(|b| b.base))
    });
    for (_, state) in &mut states {
        // Ускорение детёныша уже в базе `Mob::speed`.
        state.modifiers.retain(|a| a.id != "minecraft:baby");
    }
    states.retain(|(_, s)| !s.is_empty());
    m.set_attr_states(states);
}

/// Память пчелы: улей (`HivePos` писали старые версии ядра), цветок и счётчики.
pub(super) fn read_bee_memory(m: &mut Mob, c: &Compound) {
    let at = |key: &str| match c.get(key) {
        Some(Tag::IntArray(a)) => <[i32; 3]>::try_from(&a[..]).ok(),
        _ => None,
    };
    let int = |key: &str| c.get(key).and_then(Tag::as_i64).map(|v| v.max(0) as i32);
    m.hive_pos = at("hive_pos").or_else(|| at("HivePos")).or(m.hive_pos);
    m.bee.flower = at("flower_pos").or(m.bee.flower);
    m.bee.hungry = int("TicksSincePollination").unwrap_or(m.bee.hungry);
    if let Some(wait) = int("CannotEnterHiveTicks") {
        m.hive_wait = wait as _;
    }
}

/// `ItemBasedSteering.load`.
pub(super) fn read_steering(m: &mut Mob, c: &Compound) {
    if let Some(Tag::Compound(steer)) = c.get("item_based_steering") {
        let num = |k: &str| {
            let v = steer.get(k).and_then(crate::play::commands::snbt::number);
            v.unwrap_or(0.0) as i32
        };
        m.strider_boosting = num("boosting") != 0;
        m.strider_boost_time = num("boost_time");
        m.strider_boost = if m.strider_boosting {
            num("boost_time_total")
        } else {
            0
        };
    }
}

/// `NeutralMob.readPersistentAngerSaveData`: конец злости или, в старых мирах,
/// остаток `AngerTime`.
pub(super) fn read_anger(m: &mut Mob, c: &Compound) {
    let num = |k: &str| c.get(k).and_then(crate::play::commands::snbt::number);
    if let Some(end) = num("anger_end_time") {
        m.anger_end = end as i64;
        m.anger_time = if m.anger_end > 0 {
            crate::mobs::ANGER_UNRESOLVED
        } else {
            0
        };
    } else if let Some(left) = num("AngerTime").or_else(|| num("anger_time")) {
        m.anger_time = left.max(0.0) as u32;
    } else {
        m.anger_end = -1;
    }
    if let Some(Tag::IntArray(a)) = c.get("angry_at") {
        m.angry_at = ints_uuid(a);
        m.target = m.angry_at;
    }
}

/// `DeathLootTable`: ключ с пространством имён.
pub(super) fn loot_table_key(c: &Compound) -> Option<std::sync::Arc<str>> {
    let Some(Tag::String(key)) = c.get("DeathLootTable") else {
        return None;
    };
    Some(match key.contains(':') {
        true => key.as_str().into(),
        false => format!("minecraft:{key}").into(),
    })
}

#[cfg(test)]
pub(in crate::play) fn mob_from_nbt(
    c: &Compound,
    effects: &std::collections::HashMap<String, i32>,
    items: &std::collections::HashMap<String, i32>,
) -> Option<Mob> {
    mob_from_nbt_with_blocks(c, effects, items, &std::collections::HashMap::new())
}

pub(in crate::play) fn mob_from_nbt_with_blocks(
    c: &Compound,
    effects: &std::collections::HashMap<String, i32>,
    items: &std::collections::HashMap<String, i32>,
    blocks: &std::collections::HashMap<String, u32>,
) -> Option<Mob> {
    let Some(Tag::String(id)) = c.get("id") else {
        return None;
    };
    let species = Species::from_name(id)?;
    let pos: [f64; 3] = list_f64(c.get("Pos")).try_into().ok()?;
    let uuid = match c.get("UUID") {
        Some(Tag::IntArray(a)) if a.len() == 4 => {
            a.iter().fold(0u128, |acc, &v| acc << 32 | v as u32 as u128)
        }
        _ => rand::random(),
    };
    let mut m = Mob::new(species, pos, uuid);
    if let Ok(v) = <[f64; 3]>::try_from(list_f64(c.get("Motion"))) {
        m.vel = v;
    }
    if let [yaw, pitch] = list_f64(c.get("Rotation"))[..] {
        (m.yaw, m.head_yaw, m.pitch) = (yaw as f32, yaw as f32, pitch as f32);
    }
    let int = |k: &str| match c.get(k) {
        Some(Tag::Int(v)) => Some(*v),
        _ => None,
    };
    let byte = |k: &str| match c.get(k) {
        Some(Tag::Byte(v)) => Some(*v),
        _ => None,
    };
    if species.is_cube() {
        // `readAdditionalSaveData`: `setSize(Size + 1, false)`.
        m.set_size(int("Size").unwrap_or(0) + 1, false);
        m.was_on_ground = byte("wasOnGround").is_some_and(|b| b != 0);
    }
    if matches!(
        species,
        Species::Horse
            | Species::Donkey
            | Species::Mule
            | Species::SkeletonHorse
            | Species::Llama
            | Species::TraderLlama
    ) {
        // Случайные значения раздаёт `finalizeSpawn`; без ключей — умолчания.
        let variant = int("Variant").unwrap_or(0);
        if species == Species::Horse {
            m.horse_variant = (variant & 0xFF) as u8;
            m.horse_markings = ((variant >> 8) & 0xFF) as u8;
        }
        if matches!(species, Species::Llama | Species::TraderLlama) {
            m.llama_variant = (variant as u8).min(3);
            m.llama_strength = int("Strength").unwrap_or(0).clamp(1, 5) as u8;
        }
        if let Some((health, speed, jump)) = species.horse_defaults() {
            (m.horse_health, m.horse_speed, m.horse_jump) = (health, speed, jump);
        }
        m.horse_temper = int("Temper").unwrap_or(0).clamp(0, 100);
        m.horse_bred = byte("Bred").is_some_and(|b| b != 0);
        m.horse_eating = byte("EatingHaystack").is_some_and(|b| b != 0);
        if let Some(Tag::List(list)) = c.get("attributes") {
            for tag in list {
                let Tag::Compound(a) = tag else { continue };
                let (Some(Tag::String(id)), Some(base)) = (
                    a.get("id"),
                    a.get("base").and_then(crate::play::commands::snbt::number),
                ) else {
                    continue;
                };
                match id.as_str() {
                    "minecraft:max_health" => m.horse_health = (base as f32).max(1.0),
                    "minecraft:movement_speed" => m.horse_speed = base.max(0.0),
                    "minecraft:jump_strength" => m.horse_jump = base.max(0.0),
                    _ => {}
                }
            }
        }
        if species == Species::SkeletonHorse {
            m.skeleton_trap = byte("SkeletonTrap").is_some_and(|b| b != 0);
            m.skeleton_trap_time = int("SkeletonTrapTime").unwrap_or(0).max(0);
        }
        if species == Species::TraderLlama {
            m.trader_despawn_delay = int("DespawnDelay").unwrap_or(47_999);
        }
    }
    load_mob_attributes(&mut m, c);
    if let Some(Tag::Byte(v)) = c.get("FromBucket") {
        m.from_bucket = *v != 0;
    }
    if let Some(Tag::IntArray(p)) = c.get("beam_target") {
        m.crystal_beam = <[i32; 3]>::try_from(p.as_slice()).ok();
    }
    if let Some(Tag::Byte(v)) = c.get("ShowBottom") {
        m.crystal_no_bottom = *v == 0;
    }
    if species == Species::EnderDragon {
        if let Some(phase) = dragon_phase_of(c) {
            m.dragon_phase = phase;
        }
        if let Some(Tag::Float(v)) = c.get("sitting_damage_received") {
            m.dragon.get_or_insert_default().sat_through = *v;
        }
        if let Some(Tag::Int(v)) = c.get("DragonDeathTime") {
            m.death_time = (*v).max(0) as _;
        }
    }
    if let Some(Tag::Int(v)) = c.get("Invul") {
        m.wither_invul = (*v).max(0);
    }
    if let Some(Tag::Float(a)) = c.get("AbsorptionAmount") {
        m.absorption = a.max(0.0);
    }
    if let Some(Tag::Float(h)) = c.get("Health") {
        m.health = h.clamp(0.0, m.max_health());
    } else if matches!(
        species,
        Species::Horse
            | Species::Donkey
            | Species::Mule
            | Species::SkeletonHorse
            | Species::Llama
            | Species::TraderLlama
    ) {
        m.health = m.max_health();
    }
    m.on_ground = byte("OnGround").is_some_and(|b| b != 0);
    m.no_gravity = byte("NoGravity").is_some_and(|b| b != 0);
    m.age = int("Age").unwrap_or(0);
    read_nautilus(&mut m, c);
    read_home(&mut m, c);
    m.age_locked = byte("AgeLocked").is_some_and(|b| b != 0);
    m.love = int("InLove").unwrap_or(0);
    m.sheared = byte("Sheared").is_some_and(|b| b != 0);
    m.color = byte("Color").unwrap_or(0) as u8 & 15;
    if species == Species::Bat {
        m.bat_resting = byte("BatFlags").unwrap_or(0) & 1 != 0;
    }
    if species == Species::Vex {
        m.limited_life = int("life_ticks").map_or(0, |v| v.max(1));
        m.bound_origin = match c.get("bound_pos") {
            Some(Tag::IntArray(at)) => at[..].try_into().ok(),
            _ => None,
        };
        m.owner = match c.get("owner") {
            Some(Tag::IntArray(u)) => ints_uuid(u),
            _ => None,
        };
    }
    m.moistness = int("Moistness").unwrap_or(2400);
    m.got_fish = int("GotFish").is_some_and(|v| v != 0);
    if species == Species::Shulker {
        // `Shulker.setPos`: всегда по середине клетки.
        let [x, y, z] = m.pos;
        m.pos = [x.floor() + 0.5, (y + 0.5).floor(), z.floor() + 0.5];
        m.shulker_attach = byte("AttachFace").unwrap_or(0).clamp(0, 5) as u8;
        m.shulker_peek = byte("Peek").unwrap_or(0).clamp(0, 100) as u8;
        m.shulker_color = byte("Color").unwrap_or(16) as u8;
    }
    if species == Species::Phantom {
        let anchor = match c.get("anchor_pos") {
            Some(Tag::IntArray(a)) if a.len() == 3 => Some([a[0], a[1], a[2]]),
            Some(Tag::Long(v)) => Some(block_pos_from_long(*v)),
            _ => None,
        };
        m.phantom_anchor = anchor;
        m.set_phantom_size(int("size").unwrap_or(0));
        m.phantom_spawning_entity = match c.get("Paper.SpawningEntity") {
            Some(Tag::IntArray(a)) if a.len() == 4 => {
                Some(a.iter().fold(0u128, |acc, &v| acc << 32 | v as u32 as u128))
            }
            _ => None,
        };
        m.should_burn_in_day = byte("Paper.ShouldBurnInDay").unwrap_or(1) != 0;
    }
    if species == Species::Endermite {
        m.endermite_life = int("Lifetime").unwrap_or(0).max(0);
    }
    if matches!(
        species,
        Species::Hoglin | Species::Piglin | Species::PiglinBrute
    ) {
        m.hoglin_overworld_time = int("TimeInOverworld").unwrap_or(0).max(0);
        m.immune_to_zombification = byte("IsImmuneToZombification").is_some_and(|b| b != 0);
        if species == Species::Piglin {
            m.piglin_cannot_hunt = byte("CannotHunt").is_some_and(|b| b != 0);
            if let Some(Tag::List(list)) = c.get("Inventory") {
                let stacks = list.iter().filter_map(|t| {
                    crate::stack_nbt::from_nbt(t.as_compound()?, |n| items.get(n).copied())
                });
                for (slot, stack) in m.chest_items[..8].iter_mut().zip(stacks) {
                    *slot = Some(stack);
                }
            }
        }
        if species == Species::Hoglin {
            m.hoglin_cannot_be_hunted = byte("CannotBeHunted").is_some_and(|b| b != 0);
        }
    }
    if species == Species::GlowSquid {
        m.glow_dark = int("DarkTicksRemaining").unwrap_or(0);
    }
    if species == Species::Creaking
        && let Some(Tag::IntArray(a)) = c.get("home_pos")
        && a.len() == 3
    {
        m.creaking_home = Some([a[0], a[1], a[2]]);
    }
    if species == Species::Armadillo {
        if let Some(Tag::String(state)) = c.get("state") {
            m.armadillo_state = crate::mobs::armadillo_state_from_name(state);
        }
        if let Some(time) = int("scute_time") {
            m.armadillo_scute_time = time;
        }
    }
    if species == Species::Ocelot {
        m.ocelot_trusting = byte("Trusting").is_some_and(|b| b != 0);
    }
    if species == Species::SnowGolem {
        m.has_pumpkin = byte("Pumpkin").unwrap_or(1) != 0;
    }
    if species == Species::IronGolem {
        m.player_created = byte("PlayerCreated").is_some_and(|b| b != 0);
    }
    if species == Species::Ravager {
        m.ravager_attack_tick = int("AttackTick").unwrap_or(0);
        m.ravager_stun_tick = int("StunTick").unwrap_or(0);
        m.ravager_roar_tick = int("RoarTick").unwrap_or(0);
    }
    if species.is_camel() {
        if species == Species::CamelHusk {
            m.age = 0;
            m.love = 0;
        }
        m.camel_last_pose_tick = match c.get("LastPoseTick") {
            Some(Tag::Long(v)) => *v,
            Some(Tag::Int(v)) => i64::from(*v),
            _ => 0,
        };
    }
    if species == Species::Allay {
        let cool = match c.get("DuplicationCooldown") {
            Some(Tag::Long(v)) => Some(*v),
            Some(Tag::Int(v)) => Some(i64::from(*v)),
            _ => None,
        };
        if let Some(cool) = cool {
            m.allay_duplication_cooldown = cool;
            m.allay_can_duplicate = cool <= 0;
        }
    }
    if species == Species::Turtle {
        m.turtle_home = match c.get("home_pos") {
            Some(Tag::IntArray(a)) if a.len() == 3 => Some([a[0], a[1], a[2]]),
            _ => Some(pos.map(|v| v.floor() as i32)),
        };
        m.turtle_has_egg = byte("has_egg").is_some_and(|b| b != 0);
    }
    if species == Species::Warden {
        m.warden_anger = warden_anger_from_nbt(c);
        m.warden_highest_anger = m.warden_anger.iter().map(|(_, a)| *a).max().unwrap_or(0);
    }
    if species == Species::Frog
        && let Some(Tag::String(variant)) = c.get("variant")
    {
        m.frog_variant = crate::mobs::frog_variant_from_name(variant);
    }
    if species == Species::Panda {
        if let Some(Tag::String(gene)) = c.get("MainGene") {
            m.panda_main_gene = crate::mobs::panda_gene_from_name(gene);
        }
        if let Some(Tag::String(gene)) = c.get("HiddenGene") {
            m.panda_hidden_gene = crate::mobs::panda_gene_from_name(gene);
        }
    }
    if species == Species::Mooshroom {
        if let Some(Tag::String(kind)) = c.get("Type") {
            m.mooshroom_brown = kind == "brown";
        }
        if let Some(Tag::List(list)) = c.get("stew_effects")
            && let Some(Tag::Compound(e)) = list.first()
            && let Some(Tag::String(name)) = e.get("id")
            && let Some(&id) = effects.get(name)
        {
            let duration = e
                .get("duration")
                .and_then(crate::play::commands::snbt::number)
                .unwrap_or(160.0) as i32;
            m.mooshroom_stew_effect = Some((id, duration));
        }
    }
    if species == Species::Goat {
        m.goat_screaming = byte("IsScreamingGoat").is_some_and(|b| b != 0);
        m.goat_left_horn = byte("HasLeftHorn").is_none_or(|b| b != 0);
        m.goat_right_horn = byte("HasRightHorn").is_none_or(|b| b != 0);
    }
    if species == Species::Fox {
        if let Some(Tag::String(kind)) = c.get("Type") {
            m.fox_variant = crate::mobs::fox_variant_from_name(kind);
        }
        m.set_fox_flag(
            crate::mobs::FOX_SLEEPING,
            byte("Sleeping").is_some_and(|b| b != 0),
        );
        m.set_fox_flag(
            crate::mobs::FOX_SITTING,
            byte("Sitting").is_some_and(|b| b != 0),
        );
        m.set_fox_flag(
            crate::mobs::FOX_CROUCHING,
            byte("Crouching").is_some_and(|b| b != 0),
        );
        if let Some(Tag::List(list)) = c.get("Trusted") {
            for tag in list {
                if let Tag::IntArray(a) = tag
                    && let Some(u) = ints_uuid(a)
                {
                    m.fox_trust(u);
                }
            }
        }
    }
    // `ConversionTracker.readAdditionalSaveData`: беда по умолчанию 0,
    // превращение — −1 (не идёт).
    let tracker = match species {
        _ if drowns(species) => Some(("InWaterTime", "DrownedConversionTime")),
        Species::Skeleton => Some(("FreezingTime", "StrayConversionTime")),
        _ => None,
    };
    if let Some((affliction, conversion)) = tracker {
        m.husk_water_time = int(affliction).unwrap_or(0);
        m.husk_conversion_time = int(conversion).unwrap_or(-1).max(-1);
    }
    if freezes_over(m.species) {
        m.freezing_time = int("FreezingTime").unwrap_or(0);
        m.freezing_conversion = int("FrostbiteConversionTime").unwrap_or(-1).max(-1);
    }
    if let Some(t) = int("EggLayTime") {
        m.egg_time = t;
    }
    if species == Species::Chicken {
        m.chicken_jockey = byte("IsChickenJockey").is_some_and(|b| b != 0);
    }
    m.persistent = byte("PersistenceRequired").is_some_and(|b| b != 0);
    m.loot_table = loot_table_key(c);
    m.no_ai = species != Species::Mannequin && byte("NoAI").is_some_and(|b| b != 0);
    if species.is_raider() {
        if let Some(Tag::IntArray(t)) = c.get("patrol_target")
            && let [x, y, z] = t[..]
        {
            m.patrol_target = Some([x, y, z]);
        }
        m.patrol_leader = byte("PatrolLeader").is_some_and(|b| b != 0);
        m.patrolling = byte("Patrolling").is_some_and(|b| b != 0);
        m.raider_wave = int("Wave").unwrap_or(0);
        m.raider_can_join = byte("CanJoinRaid").is_some_and(|b| b != 0);
        m.raider_raid_id = int("RaidId");
    }
    if matches!(species, Species::Evoker | Species::Illusioner) {
        m.spell_cast = int("SpellTicks").unwrap_or(0).max(0) as u32;
        m.evoker_spell = 0;
    }
    // `AbstractPiglin.readAdditionalSaveData`: пиглинам по умолчанию можно.
    let piglin = matches!(species, Species::Piglin | Species::PiglinBrute);
    m.can_pick_up_loot = byte("CanPickUpLoot").map_or(piglin, |b| b != 0);
    // Детёныш навсегда (`IsBaby`), возраста у него нет.
    if species.has_baby_flag() {
        m.age = if byte("IsBaby").is_some_and(|b| b != 0) {
            mb::BABY_AGE
        } else {
            0
        };
        m.love = 0;
        m.can_break_doors = byte("CanBreakDoors").is_some_and(|b| b != 0);
    }
    if species == Species::ZombieVillager {
        if let Some(Tag::Compound(data)) = c.get("VillagerData") {
            if let Some(Tag::String(kind)) = data.get("type") {
                m.villager_kind.clone_from(kind);
            }
            if let Some(Tag::String(profession)) = data.get("profession") {
                m.villager_profession.clone_from(profession);
            }
            if let Some(level) = data.get("level").and_then(Tag::as_i64) {
                m.villager_level = (level as i32).clamp(1, 5);
            }
        }
        m.villager_xp = int("Xp").unwrap_or(0).max(0);
        m.villager_offers_nbt = c.get("Offers").cloned();
        m.villager_gossips_nbt = c.get("Gossips").cloned();
        m.conversion_time = int("ConversionTime").unwrap_or(-1).max(-1);
        if let Some(Tag::IntArray(a)) = c.get("ConversionPlayer")
            && a.len() == 4
        {
            m.conversion_starter =
                Some(a.iter().fold(0u128, |acc, &v| acc << 32 | v as u32 as u128));
        }
    }
    if species == Species::CopperGolem {
        m.next_weather_age = match c.get("next_weather_age") {
            Some(Tag::Long(v)) => *v,
            _ => -1,
        };
        m.weather_state = c
            .get("weather_state")
            .and_then(Tag::as_str)
            .and_then(crate::mobs::WeatherState::from_name)
            .unwrap_or_default();
    }
    m.left_handed = byte("LeftHanded").is_some_and(|b| b != 0);
    match species {
        Species::Rabbit => {
            m.set_rabbit_variant(mb::rabbit_variant_from_id(int("RabbitType").unwrap_or(0)));
        }
        Species::Axolotl => {
            m.axolotl_variant = int("Variant").map_or(0, |v| v.clamp(0, 4) as u8);
        }
        Species::Salmon => {
            m.salmon_size = c
                .get("type")
                .and_then(Tag::as_str)
                .map_or(mb::SALMON_MEDIUM, mb::salmon_size_from_name);
        }
        _ => {}
    }
    if species == Species::TropicalFish {
        m.tropical_variant = int("Variant").unwrap_or(0);
    }
    read_steering(&mut m, c);
    if species.holds_anger() {
        read_anger(&mut m, c);
    }
    if species == Species::Bee {
        m.has_nectar = byte("HasNectar").is_some_and(|b| b != 0);
        m.has_stung = byte("HasStung").is_some_and(|b| b != 0);
        m.crops_grown = int("CropsGrownSincePollination").unwrap_or(0).clamp(0, 10) as u8;
        read_bee_memory(&mut m, c);
    }
    if matches!(
        species,
        Species::Donkey | Species::Mule | Species::Llama | Species::TraderLlama
    ) {
        m.chested = byte("ChestedHorse").is_some_and(|b| b != 0);
        if m.chested
            && let Some(Tag::List(list)) = c.get("Items")
        {
            for t in list {
                let Some(slot) = t.as_compound() else {
                    continue;
                };
                let index = slot.get("Slot").and_then(Tag::as_i64).unwrap_or(-1);
                if let Some(dst) = m
                    .chest_items
                    .get_mut(usize::try_from(index).unwrap_or(usize::MAX))
                {
                    *dst = crate::stack_nbt::from_nbt(slot, |n| items.get(n).copied());
                }
            }
        }
    }
    if species == Species::Creeper {
        PlayPlan::creeper_from_nbt(&mut m, c);
    }
    if matches!(
        species,
        Species::Wolf
            | Species::Cat
            | Species::Parrot
            | Species::Nautilus
            | Species::ZombieNautilus
            | Species::Horse
            | Species::Donkey
            | Species::Mule
            | Species::SkeletonHorse
            | Species::Llama
            | Species::TraderLlama
    ) {
        // `TamableAnimal`: приручён тот, у кого записан владелец; `Tame` есть
        // только у лошадей.
        m.tamed = match species {
            Species::Wolf
            | Species::Cat
            | Species::Parrot
            | Species::Nautilus
            | Species::ZombieNautilus => c.contains_key("Owner"),
            _ => byte("Tame").is_some_and(|b| b != 0),
        };
        m.sitting = byte("Sitting").is_some_and(|b| b != 0);
        if species == Species::Cat {
            if let Some(Tag::String(variant)) = c.get("variant")
                && let Some(id) = crate::mobs::cat_variant_from_name(variant)
            {
                m.cat_variant = id;
            }
            if let Some(Tag::String(variant)) = c.get("sound_variant")
                && let Some(id) = crate::mobs::cat_sound_variant_from_name(variant)
            {
                m.cat_sound_variant = id;
            }
            if let Some(collar) = c
                .get("CollarColor")
                .and_then(crate::play::commands::snbt::number)
            {
                m.cat_collar = collar.clamp(0.0, 15.0) as u8;
            }
        }
        if species == Species::Wolf {
            if let Some(Tag::String(variant)) = c.get("variant")
                && let Some(id) = crate::mobs::wolf_variant_from_name(variant)
            {
                m.wolf_variant = id;
            }
            if let Some(Tag::String(variant)) = c.get("sound_variant")
                && let Some(id) = crate::mobs::wolf_sound_variant_from_name(variant)
            {
                m.wolf_sound_variant = id;
            }
            if let Some(collar) = c
                .get("CollarColor")
                .and_then(crate::play::commands::snbt::number)
            {
                m.wolf_collar = collar.clamp(0.0, 15.0) as u8;
            }
        }
        if species == Species::Parrot
            && let Some(variant) = c
                .get("Variant")
                .and_then(crate::play::commands::snbt::number)
        {
            m.parrot_variant = crate::mobs::parrot_variant_by_id(variant as i32);
        }
        if let Some(Tag::IntArray(a)) = c.get("Owner")
            && a.len() == 4
        {
            m.owner = Some(a.iter().fold(0u128, |acc, &v| acc << 32 | v as u32 as u128));
        }
    }
    if matches!(species, Species::Cow | Species::Pig | Species::Chicken) {
        if let Some(Tag::String(variant)) = c.get("variant") {
            match species {
                Species::Cow => {
                    if let Some(id) = crate::mobs::cow_variant_from_name(variant) {
                        m.cow_variant = id;
                    }
                }
                Species::Pig => {
                    if let Some(id) = crate::mobs::pig_variant_from_name(variant) {
                        m.pig_variant = id;
                    }
                }
                _ => {
                    if let Some(id) = crate::mobs::chicken_variant_from_name(variant) {
                        m.chicken_variant = id;
                    }
                }
            }
        }
        if let Some(Tag::String(sound)) = c.get("sound_variant") {
            match species {
                Species::Cow => {
                    if let Some(id) = crate::mobs::cow_sound_variant_from_name(sound) {
                        m.cow_sound_variant = id;
                    }
                }
                Species::Pig => {
                    if let Some(id) = crate::mobs::pig_sound_variant_from_name(sound) {
                        m.pig_sound_variant = id;
                    }
                }
                _ => {
                    if let Some(id) = crate::mobs::chicken_sound_variant_from_name(sound) {
                        m.chicken_sound_variant = id;
                    }
                }
            }
        }
    }
    if let Some(name) = c.get("CustomName") {
        let n = custom_name_text(name);
        m.custom_name = Some(n.clone());
        if m.species == Species::Vindicator && n == "Johnny" {
            m.vindicator_johnny = true;
        }
    }
    if m.species == Species::Vindicator
        && let Some(Tag::Byte(johnny)) = c.get("Johnny")
    {
        m.vindicator_johnny = *johnny != 0;
    }
    for effect in effects_from_nbt(c, effects) {
        m.load_effect(effect);
    }
    // `Enderman.readAdditionalSaveData`.
    if species == Species::Enderman
        && let Some((name, _)) = c.get("carriedBlockState").and_then(falling::state_parts)
    {
        m.carried_block = blocks.get(name).map(|state| *state as i32);
    }
    equipment_from_nbt(&mut m, c, items);
    mb::read_mannequin(&mut m, c);
    resume_cure(&mut m, effects);
    // Умирающий тоже поднимается: он доигрывает `DeathTime` и исчезает сам.
    Some(m)
}

/// `Phantom.readAdditionalSaveData` для `/data merge entity`: отсутствующие
/// ключи не сбрасывают поля.
pub(super) fn phantom_merge_nbt(m: &mut Mob, nbt: &Compound) {
    if let Some(tag) = nbt.get("anchor_pos") {
        m.phantom_anchor = match tag {
            Tag::IntArray(a) if a.len() == 3 => Some([a[0], a[1], a[2]]),
            Tag::Long(v) => Some(block_pos_from_long(*v)),
            _ => None,
        };
    }
    if let Some(size) = nbt.get("size").and_then(Tag::as_i64) {
        m.set_phantom_size(size as i32);
    }
    if let Some(tag) = nbt.get("Paper.SpawningEntity") {
        m.phantom_spawning_entity = match tag {
            Tag::IntArray(a) if a.len() == 4 => {
                Some(a.iter().fold(0u128, |acc, &v| acc << 32 | v as u32 as u128))
            }
            _ => None,
        };
    }
    if let Some(Tag::Byte(b)) = nbt.get("Paper.ShouldBurnInDay") {
        m.should_burn_in_day = *b != 0;
    }
}

/// `BlockPos.asLong` → координаты (старый формат `anchor_pos` фантома).
pub(super) fn block_pos_from_long(l: i64) -> [i32; 3] {
    [
        (l >> 38) as i32,
        ((l << 26) >> 52) as i32,
        ((l << 38) >> 38) as i32,
    ]
}

pub(in crate::play) fn compound_uuid(c: &Compound) -> Option<u128> {
    match c.get("UUID") {
        Some(Tag::IntArray(a)) if a.len() == 4 => {
            Some(a.iter().fold(0u128, |acc, &v| acc << 32 | v as u32 as u128))
        }
        _ => None,
    }
}

/// `active_effects` сущности.
pub(in crate::play) fn effects_to_nbt(
    list: &[crate::survival::Effect],
    names: &std::collections::HashMap<String, i32>,
) -> Tag {
    let one = |e: &crate::survival::Effect| {
        let name = names.iter().find(|(_, id)| **id == e.id)?.0.clone();
        let mut c = Compound::new();
        c.insert("id".into(), Tag::String(name));
        c.insert("amplifier".into(), Tag::Byte(e.amplifier as i8));
        c.insert("duration".into(), Tag::Int(e.duration));
        c.insert("ambient".into(), Tag::Byte(i8::from(e.ambient)));
        c.insert("show_particles".into(), Tag::Byte(i8::from(e.particles)));
        c.insert("show_icon".into(), Tag::Byte(i8::from(e.show_icon)));
        Some(Tag::Compound(c))
    };
    Tag::List(list.iter().filter_map(one).collect())
}

/// Эффекты из `active_effects`; незнакомые и истёкшие пропускаются.
pub(in crate::play) fn effects_from_nbt(
    c: &Compound,
    names: &std::collections::HashMap<String, i32>,
) -> Vec<crate::survival::Effect> {
    let on = |e: &Compound, key: &str, plain: bool| {
        e.get(key).and_then(Tag::as_i64).map_or(plain, |v| v != 0)
    };
    let one = |tag: &Tag| {
        let e = tag.as_compound()?;
        let duration = e.get("duration").and_then(Tag::as_i64).unwrap_or(0) as i32;
        let effect = crate::survival::Effect {
            id: *names.get(e.get("id")?.as_str()?)?,
            amplifier: e.get("amplifier").and_then(Tag::as_i64).unwrap_or(0) as u8,
            duration,
            ambient: on(e, "ambient", false),
            particles: on(e, "show_particles", true),
            show_icon: on(e, "show_icon", true),
            age: 0,
        };
        (duration != 0).then_some(effect)
    };
    let list = c.get("active_effects").and_then(Tag::as_list);
    list.unwrap_or(&[]).iter().filter_map(one).collect()
}

/// `ZombieVillager.readAdditionalSaveData` зовёт `startConverting`: слабость
/// снимается, а сила держится до конца обращения.
pub(super) fn resume_cure(m: &mut Mob, effects: &std::collections::HashMap<String, i32>) {
    if m.species != Species::ZombieVillager || m.conversion_time <= 0 {
        return;
    }
    if let Some(weakness) = effects.get("minecraft:weakness") {
        m.effects.retain(|e| e.id != *weakness);
    }
    if let Some(&strength) = effects.get("minecraft:strength")
        && !m
            .effects
            .iter()
            .any(|e| e.id == strength && e.amplifier > 0)
    {
        m.load_effect(crate::survival::Effect::plain(
            strength,
            0,
            m.conversion_time,
        ));
    }
}

pub(super) fn note_uuids(c: &Compound, seen: &mut std::collections::HashSet<u128>) {
    if let Some(u) = compound_uuid(c) {
        seen.insert(u);
    }
    let Some(list) = c.get("Passengers").and_then(Tag::as_list) else {
        return;
    };
    for tag in list {
        if let Some(p) = tag.as_compound() {
            note_uuids(p, seen);
        }
    }
}

/// `EnderDragonPhase.getById`: неизвестный номер — круг ожидания.
pub(super) fn dragon_phase_of(c: &Compound) -> Option<u8> {
    let Some(Tag::Int(v)) = c.get("DragonPhase") else {
        return None;
    };
    Some(
        u8::try_from(*v)
            .ok()
            .filter(|p| *p <= crate::mobs::DRAGON_HOVERING)
            .unwrap_or(crate::mobs::DRAGON_HOLDING),
    )
}
