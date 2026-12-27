//! Случайное снаряжение.

use super::*;

/// `EquipmentSlot` 26.3: имя в NBT и id в `set_equipment`.
/// Порядок — как `EntityEquipment`/`DropChances` в сохранении.
pub const EQUIPMENT_SLOTS: [(&str, u8); 6] = [
    ("mainhand", 0),
    ("offhand", 5),
    ("feet", 1),
    ("legs", 2),
    ("chest", 3),
    ("head", 4),
];

/// `DropChances.DEFAULT_EQUIPMENT_DROP_CHANCE`.
pub const DEFAULT_DROP_CHANCE: f32 = 0.085;

/// `Mob.getEquipmentForSlot`: материал брони 0..=5 по частям
/// (шлем, нагрудник, штаны, ботинки).
pub const ARMOR_NAMES: [[&str; 6]; 4] = [
    [
        "minecraft:leather_helmet",
        "minecraft:copper_helmet",
        "minecraft:golden_helmet",
        "minecraft:chainmail_helmet",
        "minecraft:iron_helmet",
        "minecraft:diamond_helmet",
    ],
    [
        "minecraft:leather_chestplate",
        "minecraft:copper_chestplate",
        "minecraft:golden_chestplate",
        "minecraft:chainmail_chestplate",
        "minecraft:iron_chestplate",
        "minecraft:diamond_chestplate",
    ],
    [
        "minecraft:leather_leggings",
        "minecraft:copper_leggings",
        "minecraft:golden_leggings",
        "minecraft:chainmail_leggings",
        "minecraft:iron_leggings",
        "minecraft:diamond_leggings",
    ],
    [
        "minecraft:leather_boots",
        "minecraft:copper_boots",
        "minecraft:golden_boots",
        "minecraft:chainmail_boots",
        "minecraft:iron_boots",
        "minecraft:diamond_boots",
    ],
];

/// `Mob.populateDefaultEquipmentSlots` + `Zombie`/`AbstractSkeleton`:
/// слот [`EQUIPMENT_SLOTS`] и имя предмета. `rng` — `nextFloat()`.
pub fn random_equipment(
    species: Species,
    difficulty: u8,
    special: f32,
    rng: &mut dyn FnMut() -> f32,
) -> Vec<(usize, &'static str)> {
    let mut out = Vec::new();
    // Броню катают только `Zombie` (с кадавром и зомби-жителем) и
    // `AbstractSkeleton` через `super.populateDefaultEquipmentSlots`;
    // утопленник, зомби-пиглин и визер-скелет её переопределяют.
    let armored = matches!(
        species,
        Species::Zombie
            | Species::ZombieVillager
            | Species::Husk
            | Species::Skeleton
            | Species::Stray
            | Species::Bogged
            | Species::Parched
    );
    if armored && rng() < 0.15 * special {
        let mut armor_type = (rng() * 3.0) as usize % 3;
        for _ in 0..3 {
            if rng() < 0.1087 {
                armor_type += 1;
            }
        }
        let partial = if difficulty == 3 { 0.1 } else { 0.25 };
        let mut first = true;
        // `EQUIPMENT_POPULATION_ORDER`: HEAD, CHEST, LEGS, FEET.
        for (n, slot) in [5usize, 4, 3, 2].into_iter().enumerate() {
            if !first && rng() < partial {
                break;
            }
            first = false;
            if let Some(name) = ARMOR_NAMES[n].get(armor_type) {
                out.push((slot, *name));
            }
        }
    }
    match species {
        Species::Zombie | Species::ZombieVillager | Species::Husk => {
            let chance = if difficulty == 3 { 0.05 } else { 0.01 };
            if rng() < chance {
                let name = match (rng() * 6.0) as u32 % 6 {
                    0 => "minecraft:iron_sword",
                    1 => "minecraft:iron_spear",
                    _ => "minecraft:iron_shovel",
                };
                out.push((0, name));
            }
        }
        Species::Skeleton | Species::Stray | Species::Bogged | Species::Parched => {
            out.push((0, "minecraft:bow"))
        }
        // `Frostbite`: каждый четвёртый со снарядом в руке, брони нет.
        Species::Frostbite => {
            if rng() > 0.75 {
                out.push((0, "minecraft:ice_ball"));
            }
        }
        // `Drowned.populateDefaultEquipmentSlots`: `nextFloat() > 0.9`, затем
        // `nextInt(16) < 10` — трезубец, иначе удочка.
        Species::Drowned => {
            if rng() > 0.9 {
                let name = if ((rng() * 16.0) as u32) < 10 {
                    "minecraft:trident"
                } else {
                    "minecraft:fishing_rod"
                };
                out.push((0, name));
            }
        }
        // `ZombifiedPiglin`: `nextInt(20) == 0` — золотое копьё, иначе меч.
        Species::ZombifiedPiglin => {
            let name = if ((rng() * 20.0) as u32) == 0 {
                "minecraft:golden_spear"
            } else {
                "minecraft:golden_sword"
            };
            out.push((0, name));
        }
        Species::PiglinBrute => out.push((0, "minecraft:golden_axe")),
        Species::Vex => out.push((0, "minecraft:iron_sword")),
        // `Fox.populateDefaultEquipmentSlots`: добыча во рту у каждой пятой.
        Species::Fox => {
            if rng() < 0.2 {
                let roll = rng();
                out.push((
                    0,
                    if roll < 0.05 {
                        "minecraft:emerald"
                    } else if roll < 0.2 {
                        "minecraft:egg"
                    } else if roll < 0.4 {
                        if rng() < 0.5 {
                            "minecraft:rabbit_foot"
                        } else {
                            "minecraft:rabbit_hide"
                        }
                    } else if roll < 0.6 {
                        "minecraft:wheat"
                    } else if roll < 0.8 {
                        "minecraft:leather"
                    } else {
                        "minecraft:feather"
                    },
                ));
            }
        }
        Species::WitherSkeleton => out.push((0, "minecraft:stone_sword")),
        _ => {}
    }
    out
}
