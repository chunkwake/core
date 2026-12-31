//! Окраски, голоса и позы.

use super::*;

/// `Pose` ids (26.3): стоя, длинный прыжок, выстрел, вдох.
pub const POSE_STANDING: u8 = 0;

pub const POSE_LONG_JUMPING: u8 = 6;

/// `Pose.DYING`: ставит `LivingEntity.die`.
pub const POSE_DYING: u8 = 7;

/// `Pose.ROARING` (индекс 11): страж во время рыка.
pub const POSE_ROARING: u8 = 11;
/// `Pose.EMERGING` и `Pose.DIGGING`: страж выбирается из земли и уходит в неё.
pub const POSE_EMERGING: u8 = 13;
pub const POSE_DIGGING: u8 = 14;
/// `WardenAi`: через столько спокойных тиков страж закапывается, и сколько
/// это длится.
pub const WARDEN_DIG_COOLDOWN: u32 = 1200;
pub const WARDEN_DIG_TICKS: u32 = 100;
/// `Pose.CROAKING`: лягушка квакает.
pub const POSE_CROAKING: u8 = 8;
/// `Pose.USING_TONGUE`: лягушка ловит добычу языком.
pub const POSE_USING_TONGUE: u8 = 9;

pub const POSE_SLIDING: u8 = 15;

pub const POSE_SHOOTING: u8 = 16;

pub const POSE_INHALING: u8 = 17;

/// `Armadillo.ArmadilloState`: `idle`, `rolling`, `scared`, `unrolling`.
pub const ARMADILLO_IDLE: u8 = 0;

pub const ARMADILLO_ROLLING: u8 = 1;

pub const ARMADILLO_SCARED: u8 = 2;

pub const ARMADILLO_UNROLLING: u8 = 3;

pub fn armadillo_state_name(state: u8) -> &'static str {
    match state {
        ARMADILLO_ROLLING => "rolling",
        ARMADILLO_SCARED => "scared",
        ARMADILLO_UNROLLING => "unrolling",
        _ => "idle",
    }
}

pub fn armadillo_state_from_name(name: &str) -> u8 {
    match name {
        "rolling" => ARMADILLO_ROLLING,
        "scared" => ARMADILLO_SCARED,
        "unrolling" => ARMADILLO_UNROLLING,
        _ => ARMADILLO_IDLE,
    }
}

/// `Fox.Variant`: `red`/`snow`.
pub const FOX_RED: u8 = 0;

pub const FOX_SNOW: u8 = 1;

/// `Fox` flags (`DATA_FLAGS_ID`).
pub const FOX_SITTING: u8 = 1;

pub const FOX_CROUCHING: u8 = 4;

pub const FOX_INTERESTED: u8 = 8;

pub const FOX_POUNCING: u8 = 16;

pub const FOX_SLEEPING: u8 = 32;

pub const FOX_FACEPLANTED: u8 = 64;

pub const FOX_DEFENDING: u8 = 128;

pub fn fox_variant_name(variant: u8) -> &'static str {
    if variant == FOX_SNOW { "snow" } else { "red" }
}

pub fn fox_variant_from_name(name: &str) -> u8 {
    if name == "snow" { FOX_SNOW } else { FOX_RED }
}

/// Что делает лиса с едой в пасти за тик (`Fox.aiStep`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoxEat {
    None,
    /// `playEatingSound` + `broadcastEntityEvent(45)` на 560–600 тиках.
    Sound,
    /// `finishUsingItem` после 600 тиков: предмет расходуется.
    Finish,
}

/// `Sniffer.State`: `IDLING`..`RISING`.
/// `SnifferAi.SNIFFING_COOLDOWN_TICKS`: 8 минут между раскопками.
pub const SNIFFER_DIG_COOLDOWN: i32 = 9600;

pub const SNIFFER_IDLING: u8 = 0;

pub const SNIFFER_FEELING_HAPPY: u8 = 1;

pub const SNIFFER_SCENTING: u8 = 2;

pub const SNIFFER_SNIFFING: u8 = 3;

pub const SNIFFER_SEARCHING: u8 = 4;

pub const SNIFFER_DIGGING: u8 = 5;

pub const SNIFFER_RISING: u8 = 6;

/// `FrogVariant` в порядке реестра (по алфавиту): `cold`, `temperate`, `warm`.
pub const FROG_TEMPERATE: u8 = 1;

pub const FROG_WARM: u8 = 2;

pub const FROG_COLD: u8 = 0;

pub fn frog_variant_name(variant: u8) -> &'static str {
    match variant {
        FROG_WARM => "warm",
        FROG_COLD => "cold",
        _ => "temperate",
    }
}

pub fn frog_variant_from_name(name: &str) -> u8 {
    match name.strip_prefix("minecraft:").unwrap_or(name) {
        "warm" => FROG_WARM,
        "cold" => FROG_COLD,
        _ => FROG_TEMPERATE,
    }
}

/// `VariantUtils.selectVariantToSpawn` для лягушки: холодный биом
/// (`#spawns_cold_variant_frogs`) важнее тёплого, иначе temperate.
pub fn frog_variant_for_biome(cold: bool, warm: bool) -> u8 {
    if cold {
        FROG_COLD
    } else if warm {
        FROG_WARM
    } else {
        FROG_TEMPERATE
    }
}

/// Модификатор `Mob.RANDOM_SPAWN_BONUS_ID`.
pub const SPAWN_BONUS: &str = "minecraft:random_spawn_bonus";

/// `Rabbit.Variant.EVIL`.
pub const RABBIT_EVIL: u8 = 99;

/// `Rabbit.getRandomRabbitVariant`: `roll` — `nextInt(100)`.
pub fn rabbit_variant_for_spawn(roll: u32, white: bool, gold: bool) -> u8 {
    match (white, gold) {
        (true, _) if roll < 80 => 1,
        (true, _) => 3,
        (_, true) => 4,
        _ if roll < 50 => 0,
        _ if roll < 90 => 5,
        _ => 2,
    }
}

/// `Rabbit.Variant.byId`: неизвестный номер — коричневый.
pub fn rabbit_variant_from_id(id: i32) -> u8 {
    match id {
        0..=5 | 99 => id as u8,
        _ => 0,
    }
}

/// `Salmon.Variant`: малый, средний, крупный.
pub const SALMON_SMALL: u8 = 0;
pub const SALMON_MEDIUM: u8 = 1;
pub const SALMON_LARGE: u8 = 2;

pub fn salmon_size_name(size: u8) -> &'static str {
    match size {
        SALMON_SMALL => "small",
        SALMON_LARGE => "large",
        _ => "medium",
    }
}

pub fn salmon_size_from_name(name: &str) -> u8 {
    match name {
        "small" => SALMON_SMALL,
        "large" => SALMON_LARGE,
        _ => SALMON_MEDIUM,
    }
}

/// `Salmon.Variant.boundingBoxScale`.
pub(super) fn salmon_scale(size: u8) -> f64 {
    [0.5, 1.0, 1.5][usize::from(size.min(SALMON_LARGE))]
}

/// `Salmon.finalizeSpawn`: веса 30, 50 и 15; `roll` — `nextInt(95)`.
pub fn salmon_size_for_spawn(roll: u32) -> u8 {
    match roll {
        0..30 => SALMON_SMALL,
        30..80 => SALMON_MEDIUM,
        _ => SALMON_LARGE,
    }
}

/// `TropicalFish.COMMON_VARIANTS`: узор, цвет тела, цвет узора.
const TROPICAL_COMMON: [(u8, u8, u8); 23] = [
    (0, 0, 0),
    (7, 1, 7),
    (6, 7, 7),
    (6, 7, 11),
    (11, 0, 7),
    (1, 11, 7),
    (0, 1, 0),
    (5, 6, 3),
    (9, 10, 4),
    (11, 0, 14),
    (5, 0, 4),
    (8, 0, 7),
    (11, 0, 1),
    (3, 9, 6),
    (4, 5, 3),
    (10, 14, 0),
    (2, 7, 14),
    (9, 14, 0),
    (6, 0, 4),
    (0, 14, 0),
    (1, 7, 0),
    (3, 9, 4),
    (6, 4, 4),
];

/// `TropicalFish.finalizeSpawn`: 90 % — обычная расцветка (вся стая такая
/// же), иначе случайные узор и цвета. Второе значение — «обычная».
pub fn tropical_for_spawn(chance: f32, roll: u32) -> (i32, bool) {
    if chance < 0.9 {
        let (p, a, b) = TROPICAL_COMMON[roll as usize % TROPICAL_COMMON.len()];
        return (tropical_variant(p, a, b), true);
    }
    let (p, a, b) = (roll % 12, (roll >> 8) & 15, (roll >> 16) & 15);
    (tropical_variant(p as u8, a as u8, b as u8), false)
}

/// Расцветка из `COMMON_VARIANTS`.
pub fn tropical_is_common(variant: i32) -> bool {
    TROPICAL_COMMON
        .iter()
        .any(|&(p, a, b)| tropical_variant(p, a, b) == variant)
}

/// Доля детёнышей у члена группы естественного спавна (`member` — номер с
/// нуля): `AgeableMobGroupData.babySpawnChance`, первый всегда взрослый.
/// Лиса и аксолотль: с третьего — все детёныши.
pub fn group_baby_chance(species: Species, member: u32) -> f32 {
    if member == 0 || !species.is_ageable() {
        return 0.0;
    }
    match species {
        Species::Rabbit | Species::Ocelot | Species::PolarBear => 1.0,
        Species::Fox | Species::Axolotl => f32::from(u8::from(member >= 2)),
        Species::Wolf | Species::Parrot | Species::TraderLlama | Species::SulfurCube => 0.0,
        Species::Donkey | Species::Mule | Species::SkeletonHorse | Species::Llama => 0.2,
        Species::Panda => 0.2,
        Species::Strider => 0.5,
        Species::Dolphin => 0.1,
        _ => 0.05,
    }
}

/// `CatVariant` (реестр `minecraft:cat_variant`, алфавитные сетевые ID).
pub const CAT_VARIANT_ALL_BLACK: u8 = 0;

pub const CAT_VARIANT_BLACK: u8 = 1;

pub const CAT_VARIANT_BRITISH_SHORTHAIR: u8 = 2;

pub const CAT_VARIANT_CALICO: u8 = 3;

pub const CAT_VARIANT_JELLIE: u8 = 4;

pub const CAT_VARIANT_PERSIAN: u8 = 5;

pub const CAT_VARIANT_RAGDOLL: u8 = 6;

pub const CAT_VARIANT_RED: u8 = 7;

pub const CAT_VARIANT_SIAMESE: u8 = 8;

pub const CAT_VARIANT_TABBY: u8 = 9;

pub const CAT_VARIANT_WHITE: u8 = 10;

pub fn cat_variant_name(variant: u8) -> &'static str {
    match variant {
        CAT_VARIANT_ALL_BLACK => "all_black",
        CAT_VARIANT_BLACK => "black",
        CAT_VARIANT_BRITISH_SHORTHAIR => "british_shorthair",
        CAT_VARIANT_CALICO => "calico",
        CAT_VARIANT_JELLIE => "jellie",
        CAT_VARIANT_PERSIAN => "persian",
        CAT_VARIANT_RAGDOLL => "ragdoll",
        CAT_VARIANT_RED => "red",
        CAT_VARIANT_SIAMESE => "siamese",
        CAT_VARIANT_TABBY => "tabby",
        CAT_VARIANT_WHITE => "white",
        _ => "tabby",
    }
}

pub fn cat_variant_from_name(name: &str) -> Option<u8> {
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "all_black" => CAT_VARIANT_ALL_BLACK,
        "black" => CAT_VARIANT_BLACK,
        "british_shorthair" => CAT_VARIANT_BRITISH_SHORTHAIR,
        "calico" => CAT_VARIANT_CALICO,
        "jellie" => CAT_VARIANT_JELLIE,
        "persian" => CAT_VARIANT_PERSIAN,
        "ragdoll" => CAT_VARIANT_RAGDOLL,
        "red" => CAT_VARIANT_RED,
        "siamese" => CAT_VARIANT_SIAMESE,
        "tabby" => CAT_VARIANT_TABBY,
        "white" => CAT_VARIANT_WHITE,
        _ => return None,
    })
}

/// `Level.getMoonBrightness() >= 0.9`: только фаза полной луны (0).
pub fn cat_moon_bright(day_time: i64) -> bool {
    day_time.div_euclid(24000).rem_euclid(8) == 0
}

/// `Cat.selectVariantToSpawn`: `all_black` в структуре `#cats_spawn_as_black`
/// (приоритет 1) или при яркой луне (приоритет 0, общий пул из 11 вариантов),
/// иначе равновероятный выбор из 10 обычных вариантов.
pub fn cat_variant_for_spawn(roll: u32, moon_bright: bool, black_structure: bool) -> u8 {
    if black_structure {
        return CAT_VARIANT_ALL_BLACK;
    }
    if moon_bright {
        (roll % 11) as u8
    } else {
        1 + (roll % 10) as u8
    }
}

/// `CatSoundVariant`: `classic`/`royal`.
pub const CAT_SOUND_CLASSIC: u8 = 0;

pub const CAT_SOUND_ROYAL: u8 = 1;

pub fn cat_sound_variant_name(variant: u8) -> &'static str {
    if variant == CAT_SOUND_ROYAL {
        "royal"
    } else {
        "classic"
    }
}

pub fn cat_sound_variant_from_name(name: &str) -> Option<u8> {
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "classic" => CAT_SOUND_CLASSIC,
        "royal" => CAT_SOUND_ROYAL,
        _ => return None,
    })
}

pub fn cat_random_sound_variant(roll: u32) -> u8 {
    (roll % 2) as u8
}

/// Имя звука кошки по `CatSoundVariant` и возрасту. У котят всегда
/// `entity.baby_cat.*`, у взрослого royal — `entity.cat_royal.*`.
pub fn cat_sound_name(sound_variant: u8, baby: bool, kind: &str) -> String {
    if baby {
        format!("minecraft:entity.baby_cat.{kind}")
    } else if sound_variant == CAT_SOUND_ROYAL {
        format!("minecraft:entity.cat_royal.{kind}")
    } else {
        format!("minecraft:entity.cat.{kind}")
    }
}

/// `Cat.getAmbientSound`: ручная — `stray_ambient`; приручённая в любви —
/// `purr`, иначе 1/4 `purreow`, остальное `ambient`.
pub fn cat_ambient_kind(tamed: bool, in_love: bool, roll: u32) -> &'static str {
    if !tamed {
        "stray_ambient"
    } else if in_love {
        "purr"
    } else if roll.is_multiple_of(4) {
        "purreow"
    } else {
        "ambient"
    }
}

/// `WolfVariant` (реестр `minecraft:wolf_variant`, алфавитные сетевые ID).
pub const WOLF_VARIANT_ASHEN: u8 = 0;

pub const WOLF_VARIANT_BLACK: u8 = 1;

pub const WOLF_VARIANT_CHESTNUT: u8 = 2;

pub const WOLF_VARIANT_PALE: u8 = 3;

pub const WOLF_VARIANT_RUSTY: u8 = 4;

pub const WOLF_VARIANT_SNOWY: u8 = 5;

pub const WOLF_VARIANT_SPOTTED: u8 = 6;

pub const WOLF_VARIANT_STRIPED: u8 = 7;

pub const WOLF_VARIANT_WOODS: u8 = 8;

pub fn wolf_variant_name(variant: u8) -> &'static str {
    match variant {
        WOLF_VARIANT_ASHEN => "ashen",
        WOLF_VARIANT_BLACK => "black",
        WOLF_VARIANT_CHESTNUT => "chestnut",
        WOLF_VARIANT_PALE => "pale",
        WOLF_VARIANT_RUSTY => "rusty",
        WOLF_VARIANT_SNOWY => "snowy",
        WOLF_VARIANT_SPOTTED => "spotted",
        WOLF_VARIANT_STRIPED => "striped",
        WOLF_VARIANT_WOODS => "woods",
        _ => "pale",
    }
}

pub fn wolf_variant_from_name(name: &str) -> Option<u8> {
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "ashen" => WOLF_VARIANT_ASHEN,
        "black" => WOLF_VARIANT_BLACK,
        "chestnut" => WOLF_VARIANT_CHESTNUT,
        "pale" => WOLF_VARIANT_PALE,
        "rusty" => WOLF_VARIANT_RUSTY,
        "snowy" => WOLF_VARIANT_SNOWY,
        "spotted" => WOLF_VARIANT_SPOTTED,
        "striped" => WOLF_VARIANT_STRIPED,
        "woods" => WOLF_VARIANT_WOODS,
        _ => return None,
    })
}

/// `Wolf.selectVariantToSpawn`: биомные теги с приоритетом 1, иначе `pale`.
pub fn wolf_variant_for_spawn(
    biome: Option<&str>,
    is_jungle: bool,
    is_savanna: bool,
    is_badlands: bool,
) -> u8 {
    let biome = biome.map(|b| b.strip_prefix("minecraft:").unwrap_or(b));
    match biome {
        Some("snowy_taiga") => WOLF_VARIANT_ASHEN,
        Some("old_growth_pine_taiga") => WOLF_VARIANT_BLACK,
        Some("old_growth_spruce_taiga") => WOLF_VARIANT_CHESTNUT,
        Some("grove") => WOLF_VARIANT_SNOWY,
        Some("forest") => WOLF_VARIANT_WOODS,
        _ if is_jungle => WOLF_VARIANT_RUSTY,
        _ if is_savanna => WOLF_VARIANT_SPOTTED,
        _ if is_badlands => WOLF_VARIANT_STRIPED,
        _ => WOLF_VARIANT_PALE,
    }
}

/// `WolfSoundVariant`: сетевые ID в алфавитном порядке реестра.
pub const WOLF_SOUND_ANGRY: u8 = 0;

pub const WOLF_SOUND_BIG: u8 = 1;

pub const WOLF_SOUND_CLASSIC: u8 = 2;

pub const WOLF_SOUND_CUTE: u8 = 3;

pub const WOLF_SOUND_GRUMPY: u8 = 4;

pub const WOLF_SOUND_PUGLIN: u8 = 5;

pub const WOLF_SOUND_SAD: u8 = 6;

pub fn wolf_sound_variant_name(variant: u8) -> &'static str {
    match variant {
        WOLF_SOUND_ANGRY => "angry",
        WOLF_SOUND_BIG => "big",
        WOLF_SOUND_CLASSIC => "classic",
        WOLF_SOUND_CUTE => "cute",
        WOLF_SOUND_GRUMPY => "grumpy",
        WOLF_SOUND_PUGLIN => "puglin",
        WOLF_SOUND_SAD => "sad",
        _ => "classic",
    }
}

pub fn wolf_sound_variant_from_name(name: &str) -> Option<u8> {
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "angry" => WOLF_SOUND_ANGRY,
        "big" => WOLF_SOUND_BIG,
        "classic" => WOLF_SOUND_CLASSIC,
        "cute" => WOLF_SOUND_CUTE,
        "grumpy" => WOLF_SOUND_GRUMPY,
        "puglin" => WOLF_SOUND_PUGLIN,
        "sad" => WOLF_SOUND_SAD,
        _ => return None,
    })
}

pub fn wolf_random_sound_variant(roll: u32) -> u8 {
    (roll % 7) as u8
}

/// Имя звука волка: у котят `entity.baby_wolf.*`, у взрослых `step` всегда
/// общий `entity.wolf.step`, остальные — по `WolfSoundVariant`.
pub fn wolf_sound_name(sound_variant: u8, baby: bool, kind: &str) -> String {
    if baby {
        return format!("minecraft:entity.baby_wolf.{kind}");
    }
    if kind == "step" {
        return "minecraft:entity.wolf.step".to_owned();
    }
    let variant = if sound_variant <= WOLF_SOUND_SAD {
        sound_variant
    } else {
        WOLF_SOUND_CLASSIC
    };
    if variant == WOLF_SOUND_CLASSIC {
        format!("minecraft:entity.wolf.{kind}")
    } else {
        format!(
            "minecraft:entity.wolf_{}.{kind}",
            wolf_sound_variant_name(variant)
        )
    }
}

/// `Parrot.Variant`: `red_blue`, `blue`, `green`, `yellow_blue`, `gray`.
pub const PARROT_VARIANT_RED_BLUE: u8 = 0;

pub const PARROT_VARIANT_BLUE: u8 = 1;

pub const PARROT_VARIANT_GREEN: u8 = 2;

pub const PARROT_VARIANT_YELLOW_BLUE: u8 = 3;

pub const PARROT_VARIANT_GRAY: u8 = 4;

pub fn parrot_variant_name(variant: u8) -> &'static str {
    match variant {
        PARROT_VARIANT_RED_BLUE => "red_blue",
        PARROT_VARIANT_BLUE => "blue",
        PARROT_VARIANT_GREEN => "green",
        PARROT_VARIANT_YELLOW_BLUE => "yellow_blue",
        PARROT_VARIANT_GRAY => "gray",
        _ => "red_blue",
    }
}

pub fn parrot_variant_from_name(name: &str) -> Option<u8> {
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "red_blue" => PARROT_VARIANT_RED_BLUE,
        "blue" => PARROT_VARIANT_BLUE,
        "green" => PARROT_VARIANT_GREEN,
        "yellow_blue" => PARROT_VARIANT_YELLOW_BLUE,
        "gray" => PARROT_VARIANT_GRAY,
        _ => return None,
    })
}

/// `Parrot.Variant.byId`: отрицательные → `red_blue`, больше 4 → `gray`.
pub fn parrot_variant_by_id(id: i32) -> u8 {
    if id < 0 {
        PARROT_VARIANT_RED_BLUE
    } else if id > 4 {
        PARROT_VARIANT_GRAY
    } else {
        id as u8
    }
}

pub fn parrot_random_variant(roll: u32) -> u8 {
    (roll % 5) as u8
}

/// `Parrot.MOB_SOUND_MAP` 26.4.1: цель (`EntityType` short name) → звук
/// имитации, в порядке ванили.
pub(super) const PARROT_IMITATIONS: &[(&str, &str)] = &[
    ("blaze", "minecraft:entity.parrot.imitate.blaze"),
    ("bogged", "minecraft:entity.parrot.imitate.bogged"),
    ("breeze", "minecraft:entity.parrot.imitate.breeze"),
    ("camel_husk", "minecraft:entity.parrot.imitate.camel_husk"),
    ("cave_spider", "minecraft:entity.parrot.imitate.spider"),
    ("creaking", "minecraft:entity.parrot.imitate.creaking"),
    ("creeper", "minecraft:entity.parrot.imitate.creeper"),
    ("drowned", "minecraft:entity.parrot.imitate.drowned"),
    (
        "elder_guardian",
        "minecraft:entity.parrot.imitate.elder_guardian",
    ),
    (
        "ender_dragon",
        "minecraft:entity.parrot.imitate.ender_dragon",
    ),
    ("endermite", "minecraft:entity.parrot.imitate.endermite"),
    ("evoker", "minecraft:entity.parrot.imitate.evoker"),
    ("frostbite", "minecraft:entity.parrot.imitate.frostbite"),
    ("ghast", "minecraft:entity.parrot.imitate.ghast"),
    ("guardian", "minecraft:entity.parrot.imitate.guardian"),
    ("hoglin", "minecraft:entity.parrot.imitate.hoglin"),
    ("husk", "minecraft:entity.parrot.imitate.husk"),
    ("illusioner", "minecraft:entity.parrot.imitate.illusioner"),
    ("magma_cube", "minecraft:entity.parrot.imitate.magma_cube"),
    ("parched", "minecraft:entity.parrot.imitate.parched"),
    ("phantom", "minecraft:entity.parrot.imitate.phantom"),
    ("piglin", "minecraft:entity.parrot.imitate.piglin"),
    (
        "piglin_brute",
        "minecraft:entity.parrot.imitate.piglin_brute",
    ),
    ("pillager", "minecraft:entity.parrot.imitate.pillager"),
    ("ravager", "minecraft:entity.parrot.imitate.ravager"),
    ("shulker", "minecraft:entity.parrot.imitate.shulker"),
    ("silverfish", "minecraft:entity.parrot.imitate.silverfish"),
    ("skeleton", "minecraft:entity.parrot.imitate.skeleton"),
    ("slime", "minecraft:entity.parrot.imitate.slime"),
    ("spider", "minecraft:entity.parrot.imitate.spider"),
    ("stray", "minecraft:entity.parrot.imitate.stray"),
    ("vex", "minecraft:entity.parrot.imitate.vex"),
    ("vindicator", "minecraft:entity.parrot.imitate.vindicator"),
    ("warden", "minecraft:entity.parrot.imitate.warden"),
    ("witch", "minecraft:entity.parrot.imitate.witch"),
    ("wither", "minecraft:entity.parrot.imitate.wither"),
    (
        "wither_skeleton",
        "minecraft:entity.parrot.imitate.wither_skeleton",
    ),
    ("zoglin", "minecraft:entity.parrot.imitate.zoglin"),
    ("zombie", "minecraft:entity.parrot.imitate.zombie"),
    (
        "zombie_horse",
        "minecraft:entity.parrot.imitate.zombie_horse",
    ),
    (
        "zombie_nautilus",
        "minecraft:entity.parrot.imitate.zombie_nautilus",
    ),
    (
        "zombie_villager",
        "minecraft:entity.parrot.imitate.zombie_villager",
    ),
];

/// `Parrot.MOB_SOUND_MAP.get(target.getType())`; `None`, если вида нет в карте.
pub fn parrot_imitation_sound(target: Species) -> Option<&'static str> {
    let name = target.short();
    PARROT_IMITATIONS
        .iter()
        .find(|(kind, _)| *kind == name)
        .map(|(_, sound)| *sound)
        .filter(|sound| !sound.is_empty())
}

/// Случайная ambient-имитация: `MOB_SOUND_MAP.values()[nextInt(size)]`.
pub fn parrot_ambient_imitation(roll: u32) -> Option<&'static str> {
    let sound = PARROT_IMITATIONS[(roll as usize) % PARROT_IMITATIONS.len()].1;
    (!sound.is_empty()).then_some(sound)
}

/// `Parrot.getAmbientSound`: вне мирной сложности с шансом 1/1000 —
/// случайная имитация, иначе `entity.parrot.ambient`.
pub fn parrot_ambient_sound(
    peaceful: bool,
    chance_roll: u32,
    pick_roll: u32,
) -> Option<&'static str> {
    if !peaceful && chance_roll.is_multiple_of(1000) {
        parrot_ambient_imitation(pick_roll)
    } else {
        Some("minecraft:entity.parrot.ambient")
    }
}

/// `Parrot.aiStep`: раз в 400 тиков, затем ещё с шансом 1/2.
pub fn parrot_imitation_roll(interval_roll: u32, half_roll: u32) -> bool {
    interval_roll.is_multiple_of(400) && half_roll.is_multiple_of(2)
}

/// `Parrot.imitateNearby`: `AABB.inflate(20)` пересекает рамку цели.
pub fn parrot_target_in_range(
    parrot_pos: [f64; 3],
    parrot_size: (f64, f64),
    target_pos: [f64; 3],
    target_size: (f64, f64),
) -> bool {
    let (pw, ph) = parrot_size;
    let (tw, th) = target_size;
    parrot_pos[0] + pw / 2.0 + 20.0 >= target_pos[0] - tw / 2.0
        && target_pos[0] + tw / 2.0 + 20.0 >= parrot_pos[0] - pw / 2.0
        && parrot_pos[1] + ph + 20.0 >= target_pos[1]
        && target_pos[1] + th + 20.0 >= parrot_pos[1]
        && parrot_pos[2] + pw / 2.0 + 20.0 >= target_pos[2] - tw / 2.0
        && target_pos[2] + tw / 2.0 + 20.0 >= parrot_pos[2] - pw / 2.0
}

/// `Parrot.getImitatedSound` pitch: `(nextFloat() - nextFloat()) * 0.2 + 1.0`.
pub fn parrot_imitation_pitch(first: f32, second: f32) -> f32 {
    (first - second) * 0.2 + 1.0
}

/// `Cat.mobTick`: неприрученная кошка выпрашивает еду каждые 100 тиков,
/// пока активна `CatTemptGoal` (Tempt с `canScare`).
pub fn cat_begs_for_food(species: Species, tamed: bool, tick_count: u32, tempting: bool) -> bool {
    species == Species::Cat && !tamed && tick_count.is_multiple_of(100) && tempting
}

/// `Player.FULL_SLEEP_TICKS`: столько тиков во сне нужно владельцу, чтобы
/// кошка утром принесла подарок (`CatRelaxOnOwnerGoal.stop`).
pub const FULL_SLEEP_TICKS: i32 = 100;

/// `EnvironmentAttributes.GAMEPLAY_CAT_WAKING_UP_GIFT_CHANCE` из
/// `timeline/day.json`: 0.7 с 23667 тиков до 362 следующего дня, иначе 0.
pub fn cat_waking_up_gift_chance(day_time: i64) -> f32 {
    let t = day_time.rem_euclid(24_000);
    if (362..23_667).contains(&t) { 0.0 } else { 0.7 }
}

/// `CowVariant`, `PigVariant`, `ChickenVariant` (реестры `minecraft:*_variant`,
/// алфавитные ID: `cold` 0, `temperate` 1, `warm` 2).
pub const COW_VARIANT_COLD: u8 = 0;

pub const COW_VARIANT_TEMPERATE: u8 = 1;

pub const COW_VARIANT_WARM: u8 = 2;

pub const PIG_VARIANT_COLD: u8 = 0;

pub const PIG_VARIANT_TEMPERATE: u8 = 1;

pub const PIG_VARIANT_WARM: u8 = 2;

pub const CHICKEN_VARIANT_COLD: u8 = 0;

pub const CHICKEN_VARIANT_TEMPERATE: u8 = 1;

pub const CHICKEN_VARIANT_WARM: u8 = 2;

/// `VariantUtils.selectVariantToSpawn` для 26.3: холодный тег важнее
/// тёплого, иначе `temperate`.
pub fn farm_variant_for_biome(cold: bool, warm: bool) -> u8 {
    if cold {
        COW_VARIANT_COLD
    } else if warm {
        COW_VARIANT_WARM
    } else {
        COW_VARIANT_TEMPERATE
    }
}

pub(super) fn farm_variant_from_name(name: &str) -> Option<u8> {
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "cold" => COW_VARIANT_COLD,
        "temperate" => COW_VARIANT_TEMPERATE,
        "warm" => COW_VARIANT_WARM,
        _ => return None,
    })
}

pub(super) fn farm_variant_name(variant: u8) -> &'static str {
    match variant {
        COW_VARIANT_COLD => "cold",
        COW_VARIANT_TEMPERATE => "temperate",
        COW_VARIANT_WARM => "warm",
        _ => "temperate",
    }
}

pub fn cow_variant_name(variant: u8) -> &'static str {
    farm_variant_name(variant)
}

pub fn cow_variant_from_name(name: &str) -> Option<u8> {
    farm_variant_from_name(name)
}

pub fn pig_variant_name(variant: u8) -> &'static str {
    farm_variant_name(variant)
}

pub fn pig_variant_from_name(name: &str) -> Option<u8> {
    farm_variant_from_name(name)
}

pub fn chicken_variant_name(variant: u8) -> &'static str {
    farm_variant_name(variant)
}

pub fn chicken_variant_from_name(name: &str) -> Option<u8> {
    farm_variant_from_name(name)
}

/// `CowSoundVariant` (реестр `minecraft:cow_sound_variant`).
pub const COW_SOUND_CLASSIC: u8 = 0;

pub const COW_SOUND_MOODY: u8 = 1;

pub fn cow_sound_variant_name(variant: u8) -> &'static str {
    match variant {
        COW_SOUND_MOODY => "moody",
        _ => "classic",
    }
}

pub fn cow_sound_variant_from_name(name: &str) -> Option<u8> {
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "classic" => COW_SOUND_CLASSIC,
        "moody" => COW_SOUND_MOODY,
        _ => return None,
    })
}

pub fn cow_random_sound_variant(roll: u32) -> u8 {
    (roll % 2) as u8
}

/// Имя звука коровы: `entity.cow.*` или `entity.cow_moody.*`; детёныши
/// используют тот же звуковой вариант (в `cow_sound_variant` нет baby-ветки).
pub fn cow_sound_name(sound_variant: u8, _baby: bool, kind: &str) -> String {
    if sound_variant == COW_SOUND_MOODY {
        format!("minecraft:entity.cow_moody.{kind}")
    } else {
        format!("minecraft:entity.cow.{kind}")
    }
}

/// `PigSoundVariant` (реестр `minecraft:pig_sound_variant`).
pub const PIG_SOUND_BIG: u8 = 0;

pub const PIG_SOUND_CLASSIC: u8 = 1;

pub const PIG_SOUND_MINI: u8 = 2;

pub fn pig_sound_variant_name(variant: u8) -> &'static str {
    match variant {
        PIG_SOUND_BIG => "big",
        PIG_SOUND_CLASSIC => "classic",
        PIG_SOUND_MINI => "mini",
        _ => "classic",
    }
}

pub fn pig_sound_variant_from_name(name: &str) -> Option<u8> {
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "big" => PIG_SOUND_BIG,
        "classic" => PIG_SOUND_CLASSIC,
        "mini" => PIG_SOUND_MINI,
        _ => return None,
    })
}

pub fn pig_random_sound_variant(roll: u32) -> u8 {
    (roll % 3) as u8
}

/// Имя звука свиньи: у детёныша всегда `entity.baby_pig.*`, взрослый шаг
/// общий `entity.pig.step`, остальные звуки — по `PigSoundVariant`.
pub fn pig_sound_name(sound_variant: u8, baby: bool, kind: &str) -> String {
    if baby {
        return format!("minecraft:entity.baby_pig.{kind}");
    }
    if kind == "step" {
        return "minecraft:entity.pig.step".to_owned();
    }
    match sound_variant {
        PIG_SOUND_BIG => format!("minecraft:entity.pig_big.{kind}"),
        PIG_SOUND_MINI => format!("minecraft:entity.pig_mini.{kind}"),
        _ => format!("minecraft:entity.pig.{kind}"),
    }
}

/// `ChickenSoundVariant` (реестр `minecraft:chicken_sound_variant`).
pub const CHICKEN_SOUND_CLASSIC: u8 = 0;

pub const CHICKEN_SOUND_PICKY: u8 = 1;

pub fn chicken_sound_variant_name(variant: u8) -> &'static str {
    match variant {
        CHICKEN_SOUND_PICKY => "picky",
        _ => "classic",
    }
}

pub fn chicken_sound_variant_from_name(name: &str) -> Option<u8> {
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "classic" => CHICKEN_SOUND_CLASSIC,
        "picky" => CHICKEN_SOUND_PICKY,
        _ => return None,
    })
}

pub fn chicken_random_sound_variant(roll: u32) -> u8 {
    (roll % 2) as u8
}

/// Имя звука курицы: у детёныша `entity.baby_chicken.*`, взрослый шаг
/// общий `entity.chicken.step`, остальные звуки — по `ChickenSoundVariant`.
pub fn chicken_sound_name(sound_variant: u8, baby: bool, kind: &str) -> String {
    if baby {
        return format!("minecraft:entity.baby_chicken.{kind}");
    }
    if kind == "step" {
        return "minecraft:entity.chicken.step".to_owned();
    }
    if sound_variant == CHICKEN_SOUND_PICKY {
        format!("minecraft:entity.chicken_picky.{kind}")
    } else {
        format!("minecraft:entity.chicken.{kind}")
    }
}

/// `Animal.getMixedColor` для ошейников: рецепт двух красителей, иначе
/// 50/50 один из родителей. `roll` — `nextInt(2)` для случая без рецепта.
pub fn breed_collar_color(first: u8, second: u8, roll: u32) -> u8 {
    let pair = if first <= second {
        (first, second)
    } else {
        (second, first)
    };
    let mixed = match pair {
        (0, 7) => Some(8),    // white + gray -> light_gray
        (0, 11) => Some(3),   // white + blue -> light_blue
        (0, 13) => Some(5),   // white + green -> lime
        (0, 14) => Some(6),   // white + red -> pink
        (0, 15) => Some(7),   // white + black -> gray
        (4, 14) => Some(1),   // yellow + red -> orange
        (6, 10) => Some(2),   // pink + purple -> magenta
        (11, 13) => Some(9),  // blue + green -> cyan
        (11, 14) => Some(10), // blue + red -> purple
        _ => None,
    };
    mixed.unwrap_or(if roll.is_multiple_of(2) {
        first
    } else {
        second
    })
}
