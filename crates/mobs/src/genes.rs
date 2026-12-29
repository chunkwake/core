//! Наследование: лягушки, панды, козы, ламы.

use super::*;

/// `FrogspawnBlock.DEFAULT_MIN/MAX_HATCH_TICK_DELAY`.
pub const FROGSPAWN_MIN_HATCH: u64 = 3600;

pub const FROGSPAWN_MAX_HATCH: u64 = 12000;

/// `FrogspawnBlock.getFrogspawnHatchDelay`: `nextInt(3600, 12000)`.
pub fn frogspawn_hatch_delay(roll: u64) -> u64 {
    FROGSPAWN_MIN_HATCH + roll % (FROGSPAWN_MAX_HATCH - FROGSPAWN_MIN_HATCH)
}

/// `FrogspawnBlock.spawnTadpoles`: `nextInt(2, 6)` — 2..=5 штук.
pub fn frogspawn_tadpole_count(roll: u32) -> i32 {
    2 + (roll % 4) as i32
}

/// `FrogspawnBlock.getRandomTadpolePositionOffset`: `clamp(nextDouble, 0.2, 0.8)`.
pub fn frogspawn_offset(next_double: f64) -> f64 {
    next_double.clamp(0.2, 0.8)
}

/// `Parrot.mobInteract`: приручение зёрнами с шансом `nextInt(10) == 0`.
pub fn parrot_tame_roll(roll: u32) -> bool {
    roll.is_multiple_of(10)
}

/// `IronGolem.doHurtTarget`: `attackDamage / 2 + nextInt((int)attackDamage)`.
pub fn iron_golem_attack_damage(base: f32, roll: u32) -> f32 {
    let n = base as i32;
    if n > 0 {
        base / 2.0 + (roll % n as u32) as f32
    } else {
        base
    }
}

/// `CreakingHeartBlockEntity.serverTick`: пауза между попытками сердца —
/// `ticker = 20 + nextInt(5)`.
pub fn creaking_heart_interval(roll: u32) -> i64 {
    20 + i64::from(roll % 5)
}

/// `Panda.Gene`: `normal`, `lazy`, `worried`, `playful`, `brown`, `weak`,
/// `aggressive`.
pub const PANDA_NORMAL: u8 = 0;

pub const PANDA_LAZY: u8 = 1;

pub const PANDA_WORRIED: u8 = 2;

pub const PANDA_PLAYFUL: u8 = 3;

pub const PANDA_BROWN: u8 = 4;

pub const PANDA_WEAK: u8 = 5;

pub const PANDA_AGGRESSIVE: u8 = 6;

/// `Panda.DATA_ID_FLAGS`.
pub const PANDA_SNEEZING: u8 = 2;

pub const PANDA_ROLLING: u8 = 4;

pub const PANDA_SITTING: u8 = 8;

pub const PANDA_ON_BACK: u8 = 16;

pub fn panda_gene_name(gene: u8) -> &'static str {
    match gene {
        PANDA_LAZY => "lazy",
        PANDA_WORRIED => "worried",
        PANDA_PLAYFUL => "playful",
        PANDA_BROWN => "brown",
        PANDA_WEAK => "weak",
        PANDA_AGGRESSIVE => "aggressive",
        _ => "normal",
    }
}

pub fn panda_gene_from_name(name: &str) -> u8 {
    match name {
        "lazy" => PANDA_LAZY,
        "worried" => PANDA_WORRIED,
        "playful" => PANDA_PLAYFUL,
        "brown" => PANDA_BROWN,
        "weak" => PANDA_WEAK,
        "aggressive" => PANDA_AGGRESSIVE,
        _ => PANDA_NORMAL,
    }
}

/// `InstrumentTags.REGULAR_GOAT_HORNS`.
pub const REGULAR_GOAT_HORNS: [&str; 4] = [
    "minecraft:ponder_goat_horn",
    "minecraft:sing_goat_horn",
    "minecraft:seek_goat_horn",
    "minecraft:feel_goat_horn",
];

/// `InstrumentTags.SCREAMING_GOAT_HORNS`.
pub const SCREAMING_GOAT_HORNS: [&str; 4] = [
    "minecraft:admire_goat_horn",
    "minecraft:call_goat_horn",
    "minecraft:yearn_goat_horn",
    "minecraft:dream_goat_horn",
];

/// `Goat.dropHorn`: убирает один рог; `false` — рогов нет.
pub fn goat_remove_horn(m: &mut Mob) -> bool {
    match (m.goat_left_horn, m.goat_right_horn) {
        (false, false) => false,
        (true, false) => {
            m.goat_left_horn = false;
            true
        }
        (false, true) => {
            m.goat_right_horn = false;
            true
        }
        (true, true) => {
            if rand::random::<bool>() {
                m.goat_left_horn = false;
            } else {
                m.goat_right_horn = false;
            }
            true
        }
    }
}

/// `Goat.getBreedOffspring`: крик от случайно выбранного родителя или 2 %.
pub fn goat_inherit_screaming(
    mother: bool,
    father: bool,
    mut next_bool: impl FnMut() -> bool,
    mut next_double: impl FnMut() -> f64,
) -> bool {
    let parent = if next_bool() { mother } else { father };
    parent || next_double() < 0.02
}

/// `Llama.getBreedOffspring`: сила — `nextInt(max(сил родителей)) + 1`,
/// плюс единица с шансом 3 %; вариант — случайно от одного из родителей.
pub fn llama_inherit_with(
    child: &mut Mob,
    mother: (u8, u8),
    father: (u8, u8),
    mut next_int: impl FnMut(u32) -> u32,
    mut next_float: impl FnMut() -> f32,
    mut next_bool: impl FnMut() -> bool,
) {
    let max = u32::from(mother.0.max(father.0)).max(1);
    let mut strength = next_int(max) as i32 + 1;
    if next_float() < 0.03 {
        strength += 1;
    }
    child.llama_strength = strength.clamp(1, 5) as u8;
    child.llama_variant = if next_bool() { mother.1 } else { father.1 }.min(3);
}

/// [`llama_inherit_with`] на `rand::random`.
pub fn llama_inherit(child: &mut Mob, mother: (u8, u8), father: (u8, u8)) {
    llama_inherit_with(
        child,
        mother,
        father,
        |n| rand::random::<u32>() % n,
        rand::random::<f32>,
        rand::random::<bool>,
    );
}

/// `Panda.setGeneFromParents`: 50/50 от каждого родителя, затем 1/32 на
/// случайную замену главного и скрытого гена. `next_int` — `RandomSource`.
pub fn panda_inherit_genes_with(
    child: &mut Mob,
    mother: (u8, u8),
    father: (u8, u8),
    mut next_bool: impl FnMut() -> bool,
    mut next_int: impl FnMut(u32) -> u32,
) {
    let (mut main, mut hidden) = if next_bool() {
        let m = if next_bool() { mother.0 } else { mother.1 };
        let f = if next_bool() { father.0 } else { father.1 };
        (m, f)
    } else {
        let f = if next_bool() { father.0 } else { father.1 };
        let m = if next_bool() { mother.0 } else { mother.1 };
        (f, m)
    };
    if next_int(32) == 0 {
        main = panda_random_gene(next_int(16) as u8);
    }
    if next_int(32) == 0 {
        hidden = panda_random_gene(next_int(16) as u8);
    }
    child.panda_main_gene = main;
    child.panda_hidden_gene = hidden;
}

/// [`panda_inherit_genes_with`] на `rand::random`.
pub fn panda_inherit_genes(child: &mut Mob, mother: (u8, u8), father: (u8, u8)) {
    panda_inherit_genes_with(child, mother, father, rand::random::<bool>, |n| {
        rand::random::<u32>() % n
    });
}

/// `Panda.Gene.getVariantFromGenes`: слабый и бурый гены рецессивны —
/// проявляются только парой, иначе панда обычная.
pub fn panda_variant(main: u8, hidden: u8) -> u8 {
    if matches!(main, PANDA_WEAK | PANDA_BROWN) && main != hidden {
        PANDA_NORMAL
    } else {
        main
    }
}

/// `Panda.Gene.getRandom`.
pub fn panda_random_gene(roll: u8) -> u8 {
    match roll % 16 {
        0 => PANDA_LAZY,
        1 => PANDA_WORRIED,
        2 => PANDA_PLAYFUL,
        4 => PANDA_AGGRESSIVE,
        5..=8 => PANDA_WEAK,
        9 | 10 => PANDA_BROWN,
        _ => PANDA_NORMAL,
    }
}

/// Кого рожает пара: лошадь с ослом — мула (`Horse`/`Donkey.getBreedOffspring`),
/// остальные — вид матери.
pub fn offspring_species(mother: Species, father: Species) -> Species {
    match (mother, father) {
        (Species::Horse, Species::Donkey) | (Species::Donkey, Species::Horse) => Species::Mule,
        _ => mother,
    }
}

/// `canMate`: свой вид; лошадь ещё с ослом, лама — с ламой торговца.
pub fn can_mate(one: Species, other: Species) -> bool {
    let pair = |a, b| (one, other) == (a, b) || (one, other) == (b, a);
    one == other
        || pair(Species::Horse, Species::Donkey)
        || pair(Species::Llama, Species::TraderLlama)
}

/// `EntityType.canBeABaby` вместе с `setBaby`: кто родится от яйца призыва.
pub fn can_be_baby(species: Species) -> bool {
    let never = matches!(
        species,
        Species::Frog | Species::Parrot | Species::ZombieNautilus | Species::CamelHusk
    );
    !never
        && (species.is_ageable()
            || species.is_zombie_like()
            || matches!(
                species,
                Species::ZombieHorse | Species::Piglin | Species::Zoglin
            ))
}

/// `AbstractHorse.createOffspringAttribute`: среднее родителей с разбросом,
/// выход за границу отражается обратно. `rolls` — три `nextDouble`.
pub fn offspring_attribute(one: f64, other: f64, min: f64, max: f64, rolls: [f64; 3]) -> f64 {
    let (one, other) = (one.clamp(min, max), other.clamp(min, max));
    let range = (one - other).abs() + 0.15 * (max - min) * 2.0;
    let quality = rolls.iter().sum::<f64>() / 3.0 - 0.5;
    let value = (one + other) / 2.0 + range * quality;
    if value > max {
        max - (value - max)
    } else if value < min {
        min + (min - value)
    } else {
        value
    }
}

/// То из `getBreedOffspring`, что зависит от обоих родителей: атрибуты лошадей
/// и лам, цвет ягнёнка, вид лисёнка и грибной коровы.
pub fn inherit_from_parents(child: &mut Mob, mother: &Mob, father: &Mob) {
    let either = rand::random::<bool>();
    match child.species {
        Species::Horse
        | Species::Donkey
        | Species::Mule
        | Species::Llama
        | Species::TraderLlama => {
            let mix = |a: f64, b: f64, min: f32, max: f32| {
                offspring_attribute(a, b, f64::from(min), f64::from(max), rand::random())
            };
            let health = (
                f64::from(mother.horse_health),
                f64::from(father.horse_health),
            );
            child.horse_health = mix(health.0, health.1, 15.0, 30.0) as f32;
            child.health = child.horse_health;
            child.horse_jump = mix(mother.horse_jump, father.horse_jump, 0.4, 1.0);
            child.horse_speed = mix(mother.horse_speed, father.horse_speed, 0.1125, 0.3375);
        }
        Species::Sheep => {
            child.color = breed_collar_color(mother.color, father.color, rand::random());
        }
        Species::Fox => {
            child.fox_variant = if either { mother } else { father }.fox_variant;
        }
        Species::Mooshroom => {
            let (one, other) = (mother.mooshroom_brown, father.mooshroom_brown);
            child.mooshroom_brown = if one == other && rand::random::<u32>().is_multiple_of(1024) {
                !one
            } else if either {
                one
            } else {
                other
            };
        }
        _ => {}
    }
}
