//! Лошади, верблюды и прочие скакуны.

use super::*;

/// Вид приманки: обычная еда вида или проглатываемый предмет серного куба.
pub const TEMPER_FOOD: u8 = 0;

pub const TEMPER_SWALLOW: u8 = 1;
/// Упряжь в руке (`#happy_ghast_tempt_items` без еды).
pub const TEMPER_HARNESS: u8 = 2;

/// Игрок с едой в руке: позиция и поворот (для `TemptGoal.canScare`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Temper {
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    /// 0 — еда (`#sulfur_cube_food`), 1 — проглатываемый предмет.
    pub kind: u8,
}

/// `AbstractChestedHorse`: сундук надевается приручённому взрослому ослу,
/// у которого его ещё нет.
pub fn accepts_donkey_chest(m: &Mob) -> bool {
    matches!(
        m.species,
        Species::Donkey | Species::Mule | Species::Llama | Species::TraderLlama
    ) && m.tamed
        && !m.is_baby()
        && !m.chested
        && m.alive()
}

/// `AbstractHorse.canUseSlot`/`isTamed`/`isSaddled`: верхом можно ехать на
/// взрослой прирученной лошади/осле/муле/верблюде с седлом.
/// `Variant.values().length` / `Markings.values().length`.
pub const HORSE_VARIANTS: u8 = 7;

pub const HORSE_MARKINGS: u8 = 5;

/// `Horse.getBreedOffspring`: вариант и отметины наследуются от матери с
/// шансом 4/9, от отца с 4/9 и случайные с 1/9 (отметины — 2/5, 2/5, 1/5).
pub fn horse_inherit(mother: (u8, u8), father: (u8, u8), rolls: [u32; 4]) -> (u8, u8) {
    let variant = match rolls[0] % 9 {
        0..=3 => mother.0 % HORSE_VARIANTS,
        4..=7 => father.0 % HORSE_VARIANTS,
        _ => (rolls[2] % u32::from(HORSE_VARIANTS)) as u8,
    };
    let markings = match rolls[1] % 5 {
        0..=1 => mother.1 % HORSE_MARKINGS,
        2..=3 => father.1 % HORSE_MARKINGS,
        _ => (rolls[3] % u32::from(HORSE_MARKINGS)) as u8,
    };
    (variant, markings)
}

/// `#minecraft:can_equip_saddle` для видов, у которых есть слот седла в
/// `HorseInventoryMenu` (`Pig` надевает седло без GUI и здесь не участвует).
pub fn mount_can_equip_saddle(species: Species) -> bool {
    matches!(
        species,
        Species::Horse
            | Species::Nautilus
            | Species::ZombieNautilus
            | Species::SkeletonHorse
            | Species::ZombieHorse
            | Species::Donkey
            | Species::Mule
            | Species::Strider
            | Species::Camel
            | Species::CamelHusk
    )
}

/// `HorseInventoryMenu$2.isActive`: слот брони тела активен у
/// `#minecraft:can_wear_horse_armor` и у лам (там ковёр).
pub fn mount_supports_body_armor(species: Species) -> bool {
    matches!(
        species,
        Species::Horse
            | Species::ZombieHorse
            | Species::Llama
            | Species::TraderLlama
            | Species::Nautilus
            | Species::ZombieNautilus
            | Species::HappyGhast
    )
}

/// `HorseInventoryMenu` слот 1: `HorseArmorSlot`/`LlamaArmorSlot.mayPlace`.
pub fn mount_armor_acceptable(species: Species, item: &str) -> bool {
    match species {
        Species::Nautilus | Species::ZombieNautilus => item.ends_with("_nautilus_armor"),
        Species::Horse | Species::ZombieHorse => item.ends_with("_horse_armor"),
        Species::Llama | Species::TraderLlama => item.ends_with("_carpet"),
        Species::HappyGhast => item.ends_with("_harness"),
        _ => false,
    }
}

pub fn horse_can_be_ridden(species: Species, tamed: bool, saddle: bool, baby: bool) -> bool {
    // `AbstractNautilus.doPlayerRide`: седло нужно для управления, не для посадки.
    if species.is_nautilus() {
        return tamed && !baby;
    }
    if species == Species::CamelHusk {
        return !baby;
    }
    !baby
        && (tamed
            || matches!(
                species,
                Species::Camel | Species::ZombieHorse | Species::Strider
            ))
        && saddle
        && matches!(
            species,
            Species::Horse
                | Species::Donkey
                | Species::Mule
                | Species::SkeletonHorse
                | Species::ZombieHorse
                | Species::Camel
                | Species::Strider
        )
}

/// `AbstractHorse.mobInteract`: дикую взрослую лошадь/осла/мула/ламу можно
/// посадить верхом для приручения даже без седла; верблюду и зомби-лошади
/// приручение не нужно, но нужны взрослость и седло.
pub fn horse_can_mount(species: Species, tamed: bool, saddle: bool, baby: bool) -> bool {
    (!baby && !tamed && horse_tameable(species))
        || horse_can_be_ridden(species, tamed, saddle, baby)
}

/// `Camel.getMaxPassengers`: у верблюда два места, у счастливого гаста
/// четыре, у остальных верховых мобов одно.
pub fn ride_seats(species: Species) -> usize {
    if species == Species::HappyGhast {
        ghast::SEATS
    } else {
        1 + usize::from(species.is_camel())
    }
}

/// `Camel` dash: в позе сидения и во время кулдауна рывок недоступен.
pub fn camel_dash_ready(sitting: bool, cooldown: i32) -> bool {
    !sitting && cooldown <= 0
}

/// `AbstractHorse.getMaxTemper`: 100 у лошадей, ослов и мулов, 30 у лам.
pub fn horse_max_temper(species: Species) -> i32 {
    if matches!(species, Species::Llama | Species::TraderLlama) {
        30
    } else {
        100
    }
}

/// Порог приручения: `nextInt(maxTemper)` при первом заходе верхом.
pub fn horse_tame_threshold(roll: u32, max_temper: i32) -> i32 {
    (roll % max_temper.max(1) as u32) as i32
}

/// `RunAroundLikeCrazyGoal`: лошадь приручена, когда `Temper` выше порога.
pub fn horse_tamed_by(temper: i32, threshold: i32) -> bool {
    temper > threshold
}

/// Сброс наездника при брыкании: `Temper += 5`, не выше максимума.
pub fn horse_buck_temper(temper: i32, max_temper: i32) -> i32 {
    (temper + 5).min(max_temper)
}

/// `AbstractHorse.isTameable`: кого приручают повторными заходами верхом.
pub fn horse_tameable(species: Species) -> bool {
    matches!(
        species,
        Species::Horse | Species::Donkey | Species::Mule | Species::Llama | Species::TraderLlama
    )
}
