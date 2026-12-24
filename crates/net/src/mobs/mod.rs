//! Мобы 26.3: мирные (`Cow`, `Pig`, `Sheep`, `Chicken`) и враждебные (`Zombie`).
//! Физика `LivingEntity.travel`, коллизия с блоками, `Mob.serverAiStep` с
//! селекторами целей ([`goals`]) и поиском пути ([`path`]), урон с
//! отбрасыванием и смерть.
//!
//! Здесь же правила естественного спавна (`NaturalSpawner`), света для
//! монстров, горения на солнце и исчезновения (`Mob.checkDespawn`): они не
//! трогают мир напрямую, а получают его через замыкания и проверяются тестами.

pub mod cube;
pub mod goals;
mod nautilus;
pub mod path;
pub mod sulfur;

use goals::{CellInfo, Kin, LookControl, Out, Selector};
use path::{MoveControl, Navigation};

use chunkwake_protocol::inventory::Stack;
use chunkwake_world::nbt::Tag;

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
        Species::Skeleton | Species::Stray | Species::Bogged => out.push((0, "minecraft:bow")),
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
        Species::WitherSkeleton => out.push((0, "minecraft:stone_sword")),
        _ => {}
    }
    out
}

/// Гравитация и сопротивление по вертикали (`LivingEntity.travel`).
pub const GRAVITY: f64 = 0.08;
pub const AIR_DRAG: f64 = 0.98;
/// Трение по горизонтали: блок 0.6 × 0.91 на земле, 0.91 в воздухе.
pub const GROUND_FRICTION: f64 = 0.6 * 0.91;
pub const AIR_FRICTION: f64 = 0.91;
/// Ускорение в воздухе (`getFlyingSpeed`).
pub const AIR_ACCEL: f64 = 0.02;
/// Прыжок (`getJumpPower`).
pub const JUMP: f64 = 0.42;

/// Ванильные цели движения и взгляда уступили целям плагина.
pub const REST_GOALS: u8 = 1;
/// То же с выбором цели атаки.
pub const REST_TARGETS: u8 = 2;

/// `LivingEntity.getJumpPower` без `blockJumpFactor`: `0.42` плюс
/// `getJumpBoostPower` = `0.1 × (уровень + 1)`.
pub fn jump_power(jump_boost: Option<u8>) -> f64 {
    JUMP + jump_boost.map_or(0.0, |a| 0.1 * (f64::from(a) + 1.0))
}

/// `SAFE_FALL_DISTANCE`: база плюс `+1` за уровень Прыгучести
/// (`MobEffects.JUMP_BOOST`).
pub fn safe_fall_distance(base: f32, jump_boost: Option<u8>) -> f32 {
    base + jump_boost.map_or(0.0, |a| f32::from(a) + 1.0)
}
/// Неуязвимость после удара (`invulnerableTime`); урон проходит при > 10, только больший.
pub const INVULNERABLE: u8 = 20;
/// Анимация смерти до исчезновения (`tickDeath`).
pub const DEATH_TICKS: u16 = 20;
/// `EnderDragon.DEATH_TICKS`: смерть длится 200 тиков, дракон поднимается.
pub const DRAGON_DEATH_TICKS: u16 = 200;
/// `Phantom.AttackPhase`: кружение вокруг якоря и пикирование на цель.
pub const PHANTOM_CIRCLE: u8 = 0;
pub const PHANTOM_SWOOP: u8 = 1;
/// `Phantom.DATA_SIZE` ограничен 0..=64.
pub const PHANTOM_MAX_SIZE: i32 = 64;
/// `Paper` `Behavior.playerInsomniaStartTicks` по умолчанию: час без сна.
pub const PHANTOM_INSOMNIA_TICKS: i32 = 72_000;
/// `Paper` defaults попыток `PhantomSpawner`: раз в 60..119 секунд.
pub const PHANTOM_SPAWN_MIN_SECONDS: i32 = 60;
pub const PHANTOM_SPAWN_MAX_SECONDS: i32 = 119;
/// `PiglinAi`: `ADMIRING_ITEM` ставится с истечением 119 тиков, затем бартер.
pub const PIGLIN_ADMIRE_TICKS: i32 = 119;
/// `PiglinAi.wasHurtBy`: `ADMIRING_DISABLED` после удара — 400 тиков.
pub const PIGLIN_ADMIRE_DISABLED_TICKS: i32 = 400;
/// Отбрасывание от удара игрока (`knockback`).
pub const KNOCKBACK: f64 = 0.4;
/// Детёныш растёт 20 минут (`AgeableMob.BABY_START_AGE`).
pub const BABY_AGE: i32 = -24000;
/// `Camel` DASH: флаг держится 10 тиков, следующий рывок через 55 тиков.
pub const CAMEL_DASH_TICKS: i32 = 10;
pub const CAMEL_DASH_COOLDOWN: i32 = 55;
/// Цель забывается, если её не видно столько тиков (`TargetGoal.unseenMemoryTicks`).
pub const UNSEEN_MEMORY: u32 = 60;
/// Пауза между ударами (`MeleeAttackGoal.resetAttackCooldown`: 20 тиков).
pub const ATTACK_INTERVAL: u32 = 20;
/// Досягаемость удара (`Mob.DEFAULT_ATTACK_REACH = sqrt(2.04) - 0.6`): на
/// столько раздувается рамка моба по горизонтали.
pub const ATTACK_REACH: f64 = 0.828_285_686_438_656_6;
/// Рост и ширина игрока и высота его глаз (`EntityType.PLAYER`).
pub const PLAYER_SIZE: (f64, f64) = (0.6, 1.8);
pub const PLAYER_EYE: f64 = 1.62;
/// `Pose` ids (26.3): стоя, длинный прыжок, выстрел, вдох.
pub const POSE_STANDING: u8 = 0;
pub const POSE_LONG_JUMPING: u8 = 6;
/// `Pose.ROARING` (индекс 11): страж во время рыка.
pub const POSE_ROARING: u8 = 11;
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
pub const FOX_CROUCHING: u8 = 2;
pub const FOX_INTERESTED: u8 = 4;
pub const FOX_POUNCING: u8 = 8;
pub const FOX_SLEEPING: u8 = 16;
pub const FOX_FACEPLANTED: u8 = 32;
pub const FOX_DEFENDING: u8 = 64;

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

/// `FrogVariant`: `temperate`, `warm`, `cold`.
pub const FROG_TEMPERATE: u8 = 0;
pub const FROG_WARM: u8 = 1;
pub const FROG_COLD: u8 = 2;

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

/// `Parrot.MOB_SOUND_MAP` для 26.3: цель (`EntityType` short name) → звук
/// имитации. `happy_ghast` намеренно пустой (`IntentionallyEmpty`), но входит
/// в таблицу, чтобы вероятность случайной ambient-имитации совпадала с ванилью.
const PARROT_IMITATIONS: &[(&str, &str)] = &[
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
    ("ghast", "minecraft:entity.parrot.imitate.ghast"),
    ("happy_ghast", ""),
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

fn farm_variant_from_name(name: &str) -> Option<u8> {
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "cold" => COW_VARIANT_COLD,
        "temperate" => COW_VARIANT_TEMPERATE,
        "warm" => COW_VARIANT_WARM,
        _ => return None,
    })
}

fn farm_variant_name(variant: u8) -> &'static str {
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
/// `MobCategory.despawnDistance` и `noDespawnDistance`.
pub const DESPAWN_DISTANCE: f64 = 128.0;
pub const NO_DESPAWN_DISTANCE: f64 = 32.0;
/// Ближе 24 блоков к игроку спавна нет (`NaturalSpawner.isRightDistanceToPlayerAndSpawnPoint`).
pub const MIN_SPAWN_DISTANCE: f64 = 24.0;
/// Делитель лимита (`NaturalSpawner.MAGIC_NUMBER` = 17²).
pub const MOB_CAP_CHUNKS: u32 = 289;
/// Существа (`creature`) спавнятся раз в 400 тиков (`spawnFriendlies`).
pub const CREATURE_SPAWN_PERIOD: u64 = 400;
/// Без дела монстр исчезает не раньше (`Mob.checkDespawn`: `noActionTime > 600`).
pub const IDLE_DESPAWN_TICKS: u32 = 600;

/// `MobCategory`: лимит на 289 чанков и исчезает ли моб вдали от игроков.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Monster,
    Creature,
    Ambient,
    Axolotls,
    UndergroundWaterCreature,
    WaterCreature,
    WaterAmbient,
}

impl Category {
    /// Порядок как у `NaturalSpawner.SPAWNING_CATEGORIES` (без `MISC`).
    pub const ALL: [Category; 7] = [
        Category::Monster,
        Category::Creature,
        Category::Ambient,
        Category::Axolotls,
        Category::UndergroundWaterCreature,
        Category::WaterCreature,
        Category::WaterAmbient,
    ];

    /// `MobCategory.getMaxInstancesPerChunk`.
    pub fn max(self) -> u32 {
        match self {
            Category::Monster => 70,
            Category::Creature => 10,
            Category::Ambient => 15,
            Category::Axolotls | Category::UndergroundWaterCreature | Category::WaterCreature => 5,
            Category::WaterAmbient => 20,
        }
    }

    /// `MobCategory.isPersistent` наоборот: только существа не исчезают.
    pub fn despawns(self) -> bool {
        self != Category::Creature
    }

    /// Ключ в `spawns_by_category` биома.
    pub fn key(self) -> &'static str {
        match self {
            Category::Monster => "monster",
            Category::Creature => "creature",
            Category::Ambient => "ambient",
            Category::Axolotls => "axolotls",
            Category::UndergroundWaterCreature => "underground_water_creature",
            Category::WaterCreature => "water_creature",
            Category::WaterAmbient => "water_ambient",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.key() == key)
    }

    /// `MobCategory.getDespawnDistance` (у `water_ambient` — 64).
    pub fn despawn_distance(self) -> f64 {
        if self == Category::WaterAmbient {
            64.0
        } else {
            DESPAWN_DISTANCE
        }
    }

    /// Категории с `SpawnPlacementTypes.IN_WATER` у всех ванильных видов.
    pub fn is_water(self) -> bool {
        matches!(
            self,
            Category::Axolotls
                | Category::UndergroundWaterCreature
                | Category::WaterCreature
                | Category::WaterAmbient
        )
    }
}

/// `World.getSpawnLimit` и `getTicksPerSpawns` категории.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpawnRule {
    pub limit: u32,
    /// Тики между попытками; 0 — категория не появляется.
    pub period: i64,
}

impl SpawnRule {
    pub fn vanilla(category: Category) -> Self {
        Self {
            limit: category.max(),
            // `MobCategory.isPersistent`: животные — раз в 400 тиков.
            period: if category == Category::Creature {
                CREATURE_SPAWN_PERIOD as i64
            } else {
                1
            },
        }
    }
}

/// Лимит категории (`NaturalSpawner.SpawnState.canSpawnForCategoryGlobal`):
/// `лимит × чанки / 289`.
pub fn mob_cap(limit: u32, spawnable_chunks: usize) -> usize {
    limit as usize * spawnable_chunks / MOB_CAP_CHUNKS as usize
}

/// Чанков для лимита (`DistanceManager.getNaturalSpawnChunkCount`): счётчик
/// `naturalSpawnChunkCounter` — `FixedPlayerDistanceChunkTracker` радиуса 8,
/// то есть квадрат 17×17 вокруг чанка каждого игрока, без повторов. От
/// дальности симуляции не зависит: один игрок всегда даёт 289 чанков и полный
/// лимит, хотя спавн идёт только в чанках симуляции.
pub fn spawn_cap_chunks(players: &[(i32, i32)]) -> usize {
    let mut chunks = std::collections::HashSet::new();
    for &(cx, cz) in players {
        for dx in -8..=8 {
            for dz in -8..=8 {
                chunks.insert((cx + dx, cz + dz));
            }
        }
    }
    chunks.len()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Species {
    Cow,
    Pig,
    Sheep,
    Chicken,
    Zombie,
    ZombieVillager,
    Creeper,
    Skeleton,
    Spider,
    Slime,
    Drowned,
    Piglin,
    Wolf,
    Cod,
    IronGolem,
    Phantom,
    Pillager,
    Vindicator,
    Evoker,
    Illusioner,
    Vex,
    Witch,
    Ravager,
    Wither,
    SnowGolem,
    CopperGolem,
    EnderDragon,
    EndCrystal,
    Parrot,
    Warden,
    Cat,
    Bat,
    Salmon,
    GlowSquid,
    Bee,
    Squid,
    Dolphin,
    TropicalFish,
    Pufferfish,
    Axolotl,
    Donkey,
    Blaze,
    WitherSkeleton,
    MagmaCube,
    Guardian,
    ZombifiedPiglin,
    Enderman,
    Ghast,
    Shulker,
    Husk,
    Stray,
    CaveSpider,
    Silverfish,
    Endermite,
    ElderGuardian,
    Hoglin,
    Zoglin,
    PiglinBrute,
    Bogged,
    Breeze,
    Creaking,
    Giant,
    ZombieHorse,
    Parched,
    Mooshroom,
    Rabbit,
    PolarBear,
    Armadillo,
    Ocelot,
    Fox,
    Goat,
    Panda,
    Frog,
    Sniffer,
    Strider,
    Turtle,
    Allay,
    Tadpole,
    Camel,
    CamelHusk,
    Horse,
    Mule,
    SkeletonHorse,
    Llama,
    TraderLlama,
    Nautilus,
    ZombieNautilus,
    SulfurCube,
}

/// Всё о виде в одном месте. Встроенные значения — запасные: при старте
/// сервер накрывает измеримые (размер, глаза, атрибуты, категорию) выгрузкой
/// `reports/entities.csv` ([`install_species_data`]). Поведенческие
/// константы целей (паника, приманка) в выгрузку не попадают и живут здесь.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeciesInfo {
    pub name: &'static str,
    pub category: Category,
    /// Ширина и высота взрослого (`EntityType.sized`).
    pub size: (f64, f64),
    /// `EntityDimensions.eyeHeight` взрослого.
    pub eye_height: f64,
    pub max_health: f32,
    /// Атрибут `movement_speed`.
    pub speed: f64,
    /// Атрибут `follow_range`: дальность поиска цели и узлов пути.
    pub follow_range: f64,
    /// Атрибут `attack_damage` (у животных его нет — 0).
    pub attack_damage: f32,
    pub armor: f64,
    pub knockback_resistance: f64,
    /// Атрибут `step_height`.
    pub step_height: f64,
    /// `safe_fall_distance`: с какой высоты урон ещё не начисляется.
    pub safe_fall: f32,
    pub fire_immune: bool,
    /// Множитель скорости `PanicGoal`.
    pub panic_speed: f64,
    /// Множитель скорости `TemptGoal`.
    pub tempt_speed: f64,
    /// Множитель скорости `FollowParentGoal`.
    pub follow_parent_speed: f64,
    /// Горит на солнце (`isSunSensitive`).
    pub burns_in_sun: bool,
    /// Громкость звуков (`getSoundVolume`).
    pub volume: f32,
    /// Префикс звуков: `.ambient`, `.hurt`, `.death`, `.step`.
    /// Подаёт голос (`getAmbientSound` не `null`): у крипера его нет.
    pub ambient: bool,
    pub sound: &'static str,
    /// Таблица лута (`entities/<вид>`).
    pub loot: &'static str,
}

const fn base(name: &'static str, sound: &'static str, loot: &'static str) -> SpeciesInfo {
    SpeciesInfo {
        name,
        category: Category::Creature,
        size: (0.6, 1.8),
        eye_height: 1.8 * 0.85,
        max_health: 20.0,
        speed: 0.25,
        follow_range: 16.0,
        attack_damage: 0.0,
        armor: 0.0,
        knockback_resistance: 0.0,
        step_height: 0.6,
        safe_fall: 3.0,
        fire_immune: false,
        panic_speed: 1.0,
        tempt_speed: 1.0,
        follow_parent_speed: 1.1,
        burns_in_sun: false,
        volume: 1.0,
        ambient: true,
        sound,
        loot,
    }
}

/// Встроенная таблица в порядке [`Species::ALL`]: числа из `createAttributes`
/// и `EntityType` 26.3.
const BUILTIN: [SpeciesInfo; 88] = [
    SpeciesInfo {
        size: (0.9, 1.4),
        eye_height: 1.3,
        max_health: 10.0,
        speed: 0.2,
        panic_speed: 2.0,
        tempt_speed: 1.25,
        follow_parent_speed: 1.25,
        volume: 0.4,
        ..base(
            "minecraft:cow",
            "minecraft:entity.cow",
            "minecraft:entities/cow",
        )
    },
    SpeciesInfo {
        size: (0.9, 0.9),
        eye_height: 0.765,
        max_health: 10.0,
        panic_speed: 1.25,
        tempt_speed: 1.2,
        ..base(
            "minecraft:pig",
            "minecraft:entity.pig",
            "minecraft:entities/pig",
        )
    },
    SpeciesInfo {
        size: (0.9, 1.3),
        eye_height: 1.235,
        max_health: 8.0,
        speed: 0.23,
        panic_speed: 1.25,
        tempt_speed: 1.1,
        ..base(
            "minecraft:sheep",
            "minecraft:entity.sheep",
            "minecraft:entities/sheep",
        )
    },
    SpeciesInfo {
        size: (0.4, 0.7),
        eye_height: 0.644,
        max_health: 4.0,
        panic_speed: 1.4,
        ..base(
            "minecraft:chicken",
            "minecraft:entity.chicken",
            "minecraft:entities/chicken",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.95),
        eye_height: 1.74,
        speed: 0.23,
        follow_range: 35.0,
        attack_damage: 3.0,
        armor: 2.0,
        burns_in_sun: true,
        ..base(
            "minecraft:zombie",
            "minecraft:entity.zombie",
            "minecraft:entities/zombie",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.95),
        eye_height: 1.74,
        speed: 0.23,
        follow_range: 35.0,
        attack_damage: 3.0,
        armor: 2.0,
        burns_in_sun: true,
        ..base(
            "minecraft:zombie_villager",
            "minecraft:entity.zombie_villager",
            "minecraft:entities/zombie_villager",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.7),
        eye_height: 1.7 * 0.85,
        attack_damage: 2.0,
        ambient: false,
        ..base(
            "minecraft:creeper",
            "minecraft:entity.creeper",
            "minecraft:entities/creeper",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.99),
        eye_height: 1.74,
        attack_damage: 2.0,
        burns_in_sun: true,
        ..base(
            "minecraft:skeleton",
            "minecraft:entity.skeleton",
            "minecraft:entities/skeleton",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (1.4, 0.9),
        eye_height: 0.65,
        max_health: 16.0,
        speed: 0.3,
        attack_damage: 2.0,
        ..base(
            "minecraft:spider",
            "minecraft:entity.spider",
            "minecraft:entities/spider",
        )
    },
    // `AbstractCubeMob`: числа размера 1; дальше всё множит `Mob::cube_size`.
    SpeciesInfo {
        category: Category::Monster,
        size: (0.52, 0.52),
        eye_height: 0.325,
        max_health: 1.0,
        speed: 0.3,
        attack_damage: 1.0,
        volume: 0.4,
        ambient: false,
        ..base(
            "minecraft:slime",
            "minecraft:entity.slime",
            "minecraft:entities/slime",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.95),
        eye_height: 1.74,
        speed: 0.23,
        follow_range: 35.0,
        attack_damage: 3.0,
        armor: 2.0,
        step_height: 1.0,
        burns_in_sun: false,
        ..base(
            "minecraft:drowned",
            "minecraft:entity.drowned",
            "minecraft:entities/drowned",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.95),
        eye_height: 1.79,
        max_health: 16.0,
        speed: 0.35,
        follow_range: 16.0,
        attack_damage: 0.0,
        ..base(
            "minecraft:piglin",
            "minecraft:entity.piglin",
            "minecraft:entities/piglin",
        )
    },
    SpeciesInfo {
        size: (0.6, 0.85),
        eye_height: 0.68,
        max_health: 8.0,
        speed: 0.3,
        follow_range: 16.0,
        attack_damage: 3.0,
        panic_speed: 1.5,
        ..base(
            "minecraft:wolf",
            "minecraft:entity.wolf",
            "minecraft:entities/wolf",
        )
    },
    SpeciesInfo {
        category: Category::WaterCreature,
        size: (0.5, 0.3),
        eye_height: 0.195,
        max_health: 3.0,
        // `Mob.createMobAttributes`: движение 0.7 и follow range 16 — значения
        // атрибутов по умолчанию, отдельных `add` у рыбы нет.
        speed: 0.7,
        follow_range: 16.0,
        ..base(
            "minecraft:cod",
            "minecraft:entity.cod",
            "minecraft:entities/cod",
        )
    },
    SpeciesInfo {
        size: (1.4, 2.7),
        eye_height: 2.295,
        max_health: 100.0,
        speed: 0.25,
        follow_range: 16.0,
        attack_damage: 15.0,
        step_height: 1.0,
        ..base(
            "minecraft:iron_golem",
            "minecraft:entity.iron_golem",
            "minecraft:entities/iron_golem",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.9, 0.5),
        eye_height: 0.175,
        max_health: 20.0,
        speed: 0.7,
        follow_range: 16.0,
        attack_damage: 2.0,
        // `Phantom.isSunBurnTick`: `shouldBurnInDay && super.isSunBurnTick()`.
        burns_in_sun: true,
        ..base(
            "minecraft:phantom",
            "minecraft:entity.phantom",
            "minecraft:entities/phantom",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.95),
        eye_height: 1.6575,
        max_health: 24.0,
        speed: 0.35,
        follow_range: 32.0,
        attack_damage: 5.0,
        ..base(
            "minecraft:pillager",
            "minecraft:entity.pillager",
            "minecraft:entities/pillager",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.95),
        eye_height: 1.6575,
        max_health: 24.0,
        speed: 0.35,
        follow_range: 32.0,
        attack_damage: 5.0,
        ..base(
            "minecraft:vindicator",
            "minecraft:entity.vindicator",
            "minecraft:entities/vindicator",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.95),
        eye_height: 1.6575,
        max_health: 24.0,
        speed: 0.5,
        follow_range: 32.0,
        attack_damage: 2.0,
        ..base(
            "minecraft:evoker",
            "minecraft:entity.evoker",
            "minecraft:entities/evoker",
        )
    },
    // `Illusioner`: 32 HP, скорость 0.5, follow_range 18, лук и заклинания.
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.95),
        eye_height: 1.6575,
        max_health: 32.0,
        speed: 0.5,
        follow_range: 18.0,
        attack_damage: 2.0,
        ..base(
            "minecraft:illusioner",
            "minecraft:entity.illusioner",
            "minecraft:entities/illusioner",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.4, 0.8),
        eye_height: 0.4,
        max_health: 14.0,
        speed: 0.7,
        follow_range: 16.0,
        attack_damage: 3.0,
        ambient: false,
        ..base(
            "minecraft:vex",
            "minecraft:entity.vex",
            "minecraft:entities/vex",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.95),
        eye_height: 1.6575,
        max_health: 26.0,
        speed: 0.25,
        follow_range: 32.0,
        attack_damage: 2.0,
        ..base(
            "minecraft:witch",
            "minecraft:entity.witch",
            "minecraft:entities/witch",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (1.95, 2.2),
        eye_height: 1.87,
        max_health: 100.0,
        speed: 0.3,
        follow_range: 32.0,
        attack_damage: 12.0,
        step_height: 1.0,
        ..base(
            "minecraft:ravager",
            "minecraft:entity.ravager",
            "minecraft:entities/ravager",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.9, 3.5),
        eye_height: 2.9750001,
        max_health: 300.0,
        speed: 0.6,
        follow_range: 40.0,
        attack_damage: 2.0,
        armor: 4.0,
        fire_immune: true,
        ..base(
            "minecraft:wither",
            "minecraft:entity.wither",
            "minecraft:entities/wither",
        )
    },
    SpeciesInfo {
        size: (0.7, 1.9),
        eye_height: 1.7,
        max_health: 4.0,
        speed: 0.2,
        follow_range: 16.0,
        ..base(
            "minecraft:snow_golem",
            "minecraft:entity.snow_golem",
            "minecraft:entities/snow_golem",
        )
    },
    SpeciesInfo {
        size: (0.49, 0.98),
        eye_height: 0.8125,
        max_health: 12.0,
        speed: 0.2,
        follow_range: 16.0,
        step_height: 1.0,
        ..base(
            "minecraft:copper_golem",
            "minecraft:entity.copper_golem",
            "minecraft:entities/copper_golem",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (16.0, 8.0),
        eye_height: 6.8,
        max_health: 200.0,
        speed: 0.7,
        follow_range: 16.0,
        fire_immune: true,
        ..base(
            "minecraft:ender_dragon",
            "minecraft:entity.ender_dragon",
            "minecraft:entities/ender_dragon",
        )
    },
    SpeciesInfo {
        size: (2.0, 2.0),
        eye_height: 1.7,
        max_health: 5.0,
        fire_immune: true,
        ..base(
            "minecraft:end_crystal",
            "minecraft:entity.end_crystal",
            "minecraft:entities/end_crystal",
        )
    },
    SpeciesInfo {
        size: (0.5, 0.9),
        eye_height: 0.54,
        max_health: 6.0,
        speed: 0.2,
        follow_range: 16.0,
        attack_damage: 3.0,
        ..base(
            "minecraft:parrot",
            "minecraft:entity.parrot",
            "minecraft:entities/parrot",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.9, 2.9),
        eye_height: 2.7,
        max_health: 500.0,
        speed: 0.3,
        follow_range: 24.0,
        attack_damage: 30.0,
        volume: 4.0,
        ..base(
            "minecraft:warden",
            "minecraft:entity.warden",
            "minecraft:entities/warden",
        )
    },
    SpeciesInfo {
        size: (0.6, 0.7),
        eye_height: 0.5,
        max_health: 10.0,
        speed: 0.3,
        panic_speed: 1.25,
        tempt_speed: 1.0,
        ..base(
            "minecraft:cat",
            "minecraft:entity.cat",
            "minecraft:entities/cat",
        )
    },
    SpeciesInfo {
        category: Category::Ambient,
        size: (0.5, 0.9),
        eye_height: 0.45,
        max_health: 6.0,
        speed: 0.7,
        follow_range: 16.0,
        ..base(
            "minecraft:bat",
            "minecraft:entity.bat",
            "minecraft:entities/bat",
        )
    },
    SpeciesInfo {
        category: Category::WaterAmbient,
        size: (0.7, 0.4),
        eye_height: 0.26,
        max_health: 3.0,
        speed: 0.7,
        follow_range: 16.0,
        ..base(
            "minecraft:salmon",
            "minecraft:entity.salmon",
            "minecraft:entities/salmon",
        )
    },
    SpeciesInfo {
        category: Category::UndergroundWaterCreature,
        size: (0.8, 0.8),
        eye_height: 0.4,
        max_health: 10.0,
        speed: 0.7,
        follow_range: 16.0,
        ..base(
            "minecraft:glow_squid",
            "minecraft:entity.glow_squid",
            "minecraft:entities/glow_squid",
        )
    },
    SpeciesInfo {
        category: Category::Creature,
        size: (0.7, 0.6),
        eye_height: 0.3,
        max_health: 10.0,
        speed: 0.3,
        follow_range: 16.0,
        attack_damage: 2.0,
        ..base(
            "minecraft:bee",
            "minecraft:entity.bee",
            "minecraft:entities/bee",
        )
    },
    SpeciesInfo {
        category: Category::WaterCreature,
        size: (0.8, 0.8),
        eye_height: 0.4,
        max_health: 10.0,
        speed: 0.7,
        follow_range: 16.0,
        ..base(
            "minecraft:squid",
            "minecraft:entity.squid",
            "minecraft:entities/squid",
        )
    },
    SpeciesInfo {
        category: Category::WaterCreature,
        size: (0.9, 0.6),
        eye_height: 0.3,
        max_health: 10.0,
        speed: 1.2,
        follow_range: 16.0,
        attack_damage: 3.0,
        ..base(
            "minecraft:dolphin",
            "minecraft:entity.dolphin",
            "minecraft:entities/dolphin",
        )
    },
    SpeciesInfo {
        category: Category::WaterAmbient,
        size: (0.5, 0.4),
        eye_height: 0.26,
        max_health: 3.0,
        speed: 0.7,
        follow_range: 16.0,
        ..base(
            "minecraft:tropical_fish",
            "minecraft:entity.tropical_fish",
            "minecraft:entities/tropical_fish",
        )
    },
    SpeciesInfo {
        category: Category::WaterAmbient,
        size: (0.7, 0.7),
        eye_height: 0.455,
        max_health: 3.0,
        speed: 0.7,
        follow_range: 16.0,
        ..base(
            "minecraft:pufferfish",
            "minecraft:entity.pufferfish",
            "minecraft:entities/pufferfish",
        )
    },
    SpeciesInfo {
        category: Category::Axolotls,
        size: (0.75, 0.42),
        eye_height: 0.2751,
        max_health: 14.0,
        speed: 1.0,
        follow_range: 16.0,
        attack_damage: 2.0,
        ..base(
            "minecraft:axolotl",
            "minecraft:entity.axolotl",
            "minecraft:entities/axolotl",
        )
    },
    SpeciesInfo {
        size: (1.396_484_4, 1.5),
        eye_height: 1.425,
        max_health: 53.0,
        speed: 0.175,
        panic_speed: 1.2,
        tempt_speed: 1.25,
        follow_parent_speed: 1.25,
        volume: 0.8,
        ..base(
            "minecraft:donkey",
            "minecraft:entity.donkey",
            "minecraft:entities/donkey",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.8),
        eye_height: 1.53,
        max_health: 20.0,
        speed: 0.23,
        follow_range: 48.0,
        attack_damage: 6.0,
        fire_immune: true,
        ambient: true,
        volume: 1.0,
        ..base(
            "minecraft:blaze",
            "minecraft:entity.blaze",
            "minecraft:entities/blaze",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.7, 2.4),
        eye_height: 2.1,
        max_health: 20.0,
        speed: 0.25,
        follow_range: 16.0,
        attack_damage: 2.0,
        fire_immune: true,
        ..base(
            "minecraft:wither_skeleton",
            "minecraft:entity.wither_skeleton",
            "minecraft:entities/wither_skeleton",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.52, 0.52),
        eye_height: 0.325,
        max_health: 1.0,
        speed: 0.2,
        attack_damage: 1.0,
        volume: 0.4,
        fire_immune: true,
        ambient: false,
        ..base(
            "minecraft:magma_cube",
            "minecraft:entity.magma_cube",
            "minecraft:entities/magma_cube",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.85, 0.85),
        eye_height: 0.425,
        max_health: 30.0,
        speed: 0.5,
        follow_range: 16.0,
        attack_damage: 6.0,
        ..base(
            "minecraft:guardian",
            "minecraft:entity.guardian",
            "minecraft:entities/guardian",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.95),
        eye_height: 1.79,
        max_health: 20.0,
        speed: 0.23,
        follow_range: 35.0,
        attack_damage: 5.0,
        armor: 2.0,
        fire_immune: true,
        ..base(
            "minecraft:zombified_piglin",
            "minecraft:entity.zombified_piglin",
            "minecraft:entities/zombified_piglin",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 2.9),
        eye_height: 2.55,
        max_health: 40.0,
        speed: 0.3,
        follow_range: 64.0,
        attack_damage: 7.0,
        step_height: 1.0,
        ..base(
            "minecraft:enderman",
            "minecraft:entity.enderman",
            "minecraft:entities/enderman",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (4.0, 4.0),
        eye_height: 2.5,
        max_health: 10.0,
        speed: 0.2,
        follow_range: 100.0,
        fire_immune: true,
        volume: 5.0,
        ..base(
            "minecraft:ghast",
            "minecraft:entity.ghast",
            "minecraft:entities/ghast",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (1.0, 1.0),
        eye_height: 0.5,
        max_health: 30.0,
        speed: 0.0,
        follow_range: 16.0,
        fire_immune: true,
        ..base(
            "minecraft:shulker",
            "minecraft:entity.shulker",
            "minecraft:entities/shulker",
        )
    },
    // `Husk`: зомби без солнечного ожога, удар накладывает голод.
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.95),
        eye_height: 1.74,
        speed: 0.23,
        follow_range: 35.0,
        attack_damage: 3.0,
        armor: 2.0,
        ..base(
            "minecraft:husk",
            "minecraft:entity.husk",
            "minecraft:entities/husk",
        )
    },
    // `Stray`: скелет, стреляющий стрелами замедления.
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.99),
        eye_height: 1.74,
        attack_damage: 2.0,
        burns_in_sun: true,
        ..base(
            "minecraft:stray",
            "minecraft:entity.stray",
            "minecraft:entities/stray",
        )
    },
    // `CaveSpider`: ядовитый паук, лазает по стенам.
    SpeciesInfo {
        category: Category::Monster,
        size: (0.7, 0.5),
        eye_height: 0.45,
        max_health: 12.0,
        speed: 0.3,
        attack_damage: 2.0,
        ..base(
            "minecraft:cave_spider",
            "minecraft:entity.spider",
            "minecraft:entities/cave_spider",
        )
    },
    // `Silverfish`: маленький монстр, будит сородичей в заражённых блоках.
    SpeciesInfo {
        category: Category::Monster,
        size: (0.4, 0.3),
        eye_height: 0.13,
        max_health: 8.0,
        speed: 0.25,
        follow_range: 16.0,
        attack_damage: 1.0,
        ..base(
            "minecraft:silverfish",
            "minecraft:entity.silverfish",
            "minecraft:entities/silverfish",
        )
    },
    // `Endermite`: 8 HP, живёт 2400 тиков и исчезает.
    SpeciesInfo {
        category: Category::Monster,
        size: (0.4, 0.3),
        eye_height: 0.13,
        max_health: 8.0,
        speed: 0.25,
        follow_range: 16.0,
        attack_damage: 2.0,
        ..base(
            "minecraft:endermite",
            "minecraft:entity.endermite",
            "minecraft:entities/endermite",
        )
    },
    // `ElderGuardian`: 80 HP, луч 60 тиков и проклятие усталости.
    SpeciesInfo {
        category: Category::Monster,
        size: (1.9975, 1.9975),
        eye_height: 0.99875,
        max_health: 80.0,
        speed: 0.3,
        follow_range: 16.0,
        attack_damage: 8.0,
        ..base(
            "minecraft:elder_guardian",
            "minecraft:entity.elder_guardian",
            "minecraft:entities/elder_guardian",
        )
    },
    // `Hoglin`: 40 HP, атакует игроков; в Верхнем мире через 5 минут
    // превращается в зоглина.
    SpeciesInfo {
        category: Category::Monster,
        size: (1.3964844, 1.4),
        eye_height: 1.19,
        max_health: 40.0,
        speed: 0.3,
        follow_range: 16.0,
        attack_damage: 6.0,
        ..base(
            "minecraft:hoglin",
            "minecraft:entity.hoglin",
            "minecraft:entities/hoglin",
        )
    },
    // `Zoglin`: 40 HP, огнеупорный, атакует игроков.
    SpeciesInfo {
        category: Category::Monster,
        size: (1.3964844, 1.4),
        eye_height: 1.19,
        max_health: 40.0,
        speed: 0.3,
        follow_range: 16.0,
        attack_damage: 6.0,
        fire_immune: true,
        ..base(
            "minecraft:zoglin",
            "minecraft:entity.zoglin",
            "minecraft:entities/zoglin",
        )
    },
    // `PiglinBrute`: 50 HP, 0.35, урон 7, дальность 12.
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.95),
        eye_height: 1.79,
        max_health: 50.0,
        speed: 0.35,
        follow_range: 12.0,
        attack_damage: 7.0,
        ..base(
            "minecraft:piglin_brute",
            "minecraft:entity.piglin_brute",
            "minecraft:entities/piglin_brute",
        )
    },
    // `Bogged`: 16 HP, скелет с отравленными стрелами.
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.99),
        eye_height: 1.74,
        max_health: 16.0,
        attack_damage: 2.0,
        burns_in_sun: true,
        ..base(
            "minecraft:bogged",
            "minecraft:entity.bogged",
            "minecraft:entities/bogged",
        )
    },
    // `Breeze`: 30 HP, 0.63, ветряные заряды, не получает урон от падения.
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.77),
        eye_height: 1.3452,
        max_health: 30.0,
        speed: 0.63,
        follow_range: 24.0,
        attack_damage: 3.0,
        safe_fall: 1024.0,
        ..base(
            "minecraft:breeze",
            "minecraft:entity.breeze",
            "minecraft:entities/breeze",
        )
    },
    // `Creaking`: 1 HP, 0.4, замирает и неуязвим, пока на него смотрят.
    SpeciesInfo {
        category: Category::Monster,
        size: (0.9, 2.7),
        eye_height: 2.3,
        max_health: 1.0,
        speed: 0.4,
        follow_range: 32.0,
        attack_damage: 3.0,
        step_height: 1.0625,
        ..base(
            "minecraft:creaking",
            "minecraft:entity.creaking",
            "minecraft:entities/creaking",
        )
    },
    // `Giant`: 100 HP, 3.6×12, без целей и ИИ — только стоит и получает урон.
    SpeciesInfo {
        category: Category::Monster,
        size: (3.6, 12.0),
        eye_height: 10.44,
        max_health: 100.0,
        speed: 0.5,
        follow_range: 16.0,
        attack_damage: 50.0,
        ambient: false,
        ..base(
            "minecraft:giant",
            "minecraft:entity.zombie",
            "minecraft:entities/giant",
        )
    },
    // `ZombieHorse`: 25 HP, 1.396×1.6, мирная лошадь-зомби.
    SpeciesInfo {
        category: Category::Monster,
        size: (1.396_484_4, 1.6),
        eye_height: 1.52,
        max_health: 25.0,
        speed: 0.175,
        follow_range: 16.0,
        panic_speed: 1.2,
        ..base(
            "minecraft:zombie_horse",
            "minecraft:entity.zombie_horse",
            "minecraft:entities/zombie_horse",
        )
    },
    // `Parched`: 16 HP, скелет со стрелами слабости, не горит на солнце.
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.99),
        eye_height: 1.74,
        max_health: 16.0,
        attack_damage: 2.0,
        ..base(
            "minecraft:parched",
            "minecraft:entity.parched",
            "minecraft:entities/parched",
        )
    },
    // `MushroomCow`: звуки и размеры наследует от коровы.
    SpeciesInfo {
        size: (0.9, 1.4),
        eye_height: 1.3,
        max_health: 10.0,
        speed: 0.2,
        panic_speed: 2.0,
        tempt_speed: 1.25,
        follow_parent_speed: 1.25,
        volume: 0.4,
        ..base(
            "minecraft:mooshroom",
            "minecraft:entity.cow",
            "minecraft:entities/mooshroom",
        )
    },
    // `Rabbit`: 3 HP, 0.49×0.6, прыжки и паника.
    SpeciesInfo {
        size: (0.49, 0.6),
        eye_height: 0.59,
        max_health: 3.0,
        speed: 0.3,
        attack_damage: 3.0,
        panic_speed: 2.2,
        tempt_speed: 1.0,
        volume: 0.4,
        ..base(
            "minecraft:rabbit",
            "minecraft:entity.rabbit",
            "minecraft:entities/rabbit",
        )
    },
    // `PolarBear`: 30 HP, 1.4×1.4, спокойный, пока не тронут или рядом детёныш.
    SpeciesInfo {
        size: (1.4, 1.4),
        eye_height: 1.19,
        max_health: 30.0,
        speed: 0.25,
        follow_range: 20.0,
        attack_damage: 6.0,
        panic_speed: 1.25,
        ..base(
            "minecraft:polar_bear",
            "minecraft:entity.polar_bear",
            "minecraft:entities/polar_bear",
        )
    },
    // `Armadillo`: 12 HP, 0.7×0.65, сворачивается в шар; scute сбрасывается
    // раз в 5–10 минут, детёныш — 0.6 масштаба.
    SpeciesInfo {
        size: (0.7, 0.65),
        eye_height: 0.26,
        max_health: 12.0,
        speed: 0.14,
        panic_speed: 1.25,
        tempt_speed: 1.0,
        ..base(
            "minecraft:armadillo",
            "minecraft:entity.armadillo",
            "minecraft:entities/armadillo",
        )
    },
    // `Ocelot`: 10 HP, 0.6×0.7, доверяет рыбе (1/3), иначе убегает.
    SpeciesInfo {
        size: (0.6, 0.7),
        eye_height: 0.595,
        max_health: 10.0,
        speed: 0.3,
        follow_range: 16.0,
        attack_damage: 3.0,
        panic_speed: 1.33,
        tempt_speed: 0.6,
        ..base(
            "minecraft:ocelot",
            "minecraft:entity.ocelot",
            "minecraft:entities/ocelot",
        )
    },
    // `Fox`: 10 HP, 0.6x0.7, eats sweet and glow berries.
    SpeciesInfo {
        size: (0.6, 0.7),
        eye_height: 0.4,
        max_health: 10.0,
        speed: 0.3,
        follow_range: 32.0,
        attack_damage: 2.0,
        safe_fall: 5.0,
        panic_speed: 2.2,
        ..base(
            "minecraft:fox",
            "minecraft:entity.fox",
            "minecraft:entities/fox",
        )
    },
    // `Goat`: 10 HP, 0.9x1.3, eats wheat, rams nearby living entities.
    SpeciesInfo {
        size: (0.9, 1.3),
        eye_height: 1.105,
        max_health: 10.0,
        speed: 0.2,
        follow_range: 16.0,
        attack_damage: 2.0,
        safe_fall: 10.0,
        panic_speed: 2.0,
        tempt_speed: 1.25,
        follow_parent_speed: 1.25,
        ..base(
            "minecraft:goat",
            "minecraft:entity.goat",
            "minecraft:entities/goat",
        )
    },
    // `Panda`: 20 HP, 1.3x1.25, eats bamboo, genes and lazy poses.
    SpeciesInfo {
        size: (1.3, 1.25),
        eye_height: 1.0625,
        max_health: 20.0,
        speed: 0.15,
        follow_range: 16.0,
        attack_damage: 6.0,
        safe_fall: 3.0,
        panic_speed: 2.0,
        tempt_speed: 1.0,
        follow_parent_speed: 1.25,
        ..base(
            "minecraft:panda",
            "minecraft:entity.panda",
            "minecraft:entities/panda",
        )
    },
    // `Frog`: 10 HP, 0.5x0.5, eats slime balls, tongue eats small cubes.
    SpeciesInfo {
        size: (0.5, 0.5),
        eye_height: 0.425,
        max_health: 10.0,
        speed: 1.0,
        follow_range: 16.0,
        attack_damage: 10.0,
        step_height: 1.0,
        safe_fall: 8.0,
        panic_speed: 1.3,
        tempt_speed: 1.0,
        follow_parent_speed: 1.25,
        ..base(
            "minecraft:frog",
            "minecraft:entity.frog",
            "minecraft:entities/frog",
        )
    },
    // `Sniffer`: 14 HP, 1.9x1.75, digs ancient seeds.
    SpeciesInfo {
        size: (1.9, 1.75),
        eye_height: 1.05,
        max_health: 14.0,
        speed: 0.1,
        follow_range: 16.0,
        safe_fall: 3.0,
        panic_speed: 1.0,
        tempt_speed: 1.0,
        follow_parent_speed: 1.25,
        ..base(
            "minecraft:sniffer",
            "minecraft:entity.sniffer",
            "minecraft:entities/sniffer",
        )
    },
    // `Strider`: 20 HP, 0.9x1.7, immune to fire, walks on lava.
    SpeciesInfo {
        size: (0.9, 1.7),
        eye_height: 1.445,
        max_health: 20.0,
        speed: 0.175,
        follow_range: 16.0,
        fire_immune: true,
        panic_speed: 1.65,
        tempt_speed: 1.4,
        follow_parent_speed: 1.0,
        ..base(
            "minecraft:strider",
            "minecraft:entity.strider",
            "minecraft:entities/strider",
        )
    },
    // `Turtle`: 30 HP, 1.2x0.4, eats seagrass, lays turtle eggs.
    SpeciesInfo {
        size: (1.2, 0.4),
        eye_height: 0.34,
        max_health: 30.0,
        speed: 0.25,
        follow_range: 16.0,
        step_height: 1.0,
        panic_speed: 1.2,
        tempt_speed: 1.1,
        follow_parent_speed: 1.0,
        ..base(
            "minecraft:turtle",
            "minecraft:entity.turtle",
            "minecraft:entities/turtle",
        )
    },
    // `Allay`: 20 HP, 0.35x0.6, flies and carries one item.
    SpeciesInfo {
        size: (0.35, 0.6),
        eye_height: 0.36,
        max_health: 20.0,
        speed: 0.1,
        follow_range: 16.0,
        attack_damage: 2.0,
        ..base(
            "minecraft:allay",
            "minecraft:entity.allay",
            "minecraft:entities/allay",
        )
    },
    // `Tadpole`: 6 HP, 0.4x0.3, grows into a frog after 24000 ticks.
    SpeciesInfo {
        size: (0.4, 0.3),
        eye_height: 0.195,
        max_health: 6.0,
        speed: 1.0,
        follow_range: 16.0,
        panic_speed: 1.25,
        tempt_speed: 1.0,
        ..base(
            "minecraft:tadpole",
            "minecraft:entity.tadpole",
            "minecraft:entities/tadpole",
        )
    },
    // `Camel`: 32 HP, 1.7x2.375, eats cactus, has dash and sit poses.
    SpeciesInfo {
        size: (1.7, 2.375),
        eye_height: 2.275,
        max_health: 32.0,
        speed: 0.09,
        follow_range: 16.0,
        step_height: 1.5,
        safe_fall: 6.0,
        panic_speed: 1.6,
        tempt_speed: 1.25,
        follow_parent_speed: 1.0,
        ..base(
            "minecraft:camel",
            "minecraft:entity.camel",
            "minecraft:entities/camel",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (1.7, 2.375),
        eye_height: 2.275,
        max_health: 32.0,
        speed: 0.09,
        follow_range: 16.0,
        step_height: 1.5,
        safe_fall: 6.0,
        panic_speed: 1.6,
        tempt_speed: 1.25,
        ..base(
            "minecraft:camel_husk",
            "minecraft:entity.camel_husk",
            "minecraft:entities/camel_husk",
        )
    },
    // `Horse`: 53 базовых HP (на спавне 15..30), 1.396x1.6,
    // speed 0.1125..0.3375, jump 0.4..1.0.
    SpeciesInfo {
        size: (1.396_484_4, 1.6),
        eye_height: 1.52,
        max_health: 53.0,
        speed: 0.225,
        follow_range: 16.0,
        step_height: 1.0,
        safe_fall: 6.0,
        panic_speed: 1.2,
        tempt_speed: 1.25,
        follow_parent_speed: 1.0,
        volume: 0.8,
        ..base(
            "minecraft:horse",
            "minecraft:entity.horse",
            "minecraft:entities/horse",
        )
    },
    // `Mule`: 53 базовых HP (на спавне 15..30), 1.396x1.6,
    // speed 0.175, jump 0.5; грузовой вид без размножения.
    SpeciesInfo {
        size: (1.396_484_4, 1.6),
        eye_height: 1.52,
        max_health: 53.0,
        speed: 0.175,
        follow_range: 16.0,
        step_height: 1.0,
        safe_fall: 6.0,
        panic_speed: 1.2,
        tempt_speed: 1.25,
        follow_parent_speed: 1.0,
        volume: 0.8,
        ..base(
            "minecraft:mule",
            "minecraft:entity.mule",
            "minecraft:entities/mule",
        )
    },
    // `SkeletonHorse`: 15 HP, 1.396x1.6, speed 0.2, прыжок 0.4..1.0.
    SpeciesInfo {
        size: (1.396_484_4, 1.6),
        eye_height: 1.52,
        max_health: 15.0,
        speed: 0.2,
        follow_range: 16.0,
        step_height: 1.0,
        safe_fall: 6.0,
        panic_speed: 1.2,
        tempt_speed: 1.25,
        follow_parent_speed: 1.0,
        volume: 0.8,
        ..base(
            "minecraft:skeleton_horse",
            "minecraft:entity.skeleton_horse",
            "minecraft:entities/skeleton_horse",
        )
    },
    // `Llama`: 53 базовых HP (15..30), 0.9x1.87, speed 0.175, jump 0.5.
    SpeciesInfo {
        size: (0.9, 1.87),
        eye_height: 1.7765,
        max_health: 53.0,
        speed: 0.175,
        follow_range: 16.0,
        step_height: 1.0,
        safe_fall: 6.0,
        panic_speed: 1.2,
        tempt_speed: 1.25,
        follow_parent_speed: 1.0,
        volume: 0.8,
        ..base(
            "minecraft:llama",
            "minecraft:entity.llama",
            "minecraft:entities/llama",
        )
    },
    // `TraderLlama`: те же атрибуты, плюс `DespawnDelay`.
    SpeciesInfo {
        size: (0.9, 1.87),
        eye_height: 1.7765,
        max_health: 53.0,
        speed: 0.175,
        follow_range: 16.0,
        step_height: 1.0,
        safe_fall: 6.0,
        panic_speed: 2.0,
        tempt_speed: 1.25,
        follow_parent_speed: 1.0,
        volume: 0.8,
        ..base(
            "minecraft:trader_llama",
            "minecraft:entity.trader_llama",
            "minecraft:entities/trader_llama",
        )
    },
    SpeciesInfo {
        category: Category::WaterCreature,
        size: (0.875, 0.95),
        eye_height: 0.2751,
        max_health: 15.0,
        speed: 1.0,
        attack_damage: 3.0,
        knockback_resistance: 0.3_f32 as f64,
        ..base(
            "minecraft:nautilus",
            "minecraft:entity.nautilus",
            "minecraft:entities/nautilus",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.875, 0.95),
        eye_height: 0.2751,
        max_health: 15.0,
        speed: 1.1_f32 as f64,
        attack_damage: 3.0,
        knockback_resistance: 0.3_f32 as f64,
        burns_in_sun: true,
        ..base(
            "minecraft:zombie_nautilus",
            "minecraft:entity.zombie_nautilus",
            "minecraft:entities/zombie_nautilus",
        )
    },
    SpeciesInfo {
        category: Category::Monster,
        size: (0.49, 0.49),
        eye_height: 0.175,
        max_health: 8.0,
        speed: 0.4,
        volume: 0.4,
        ambient: false,
        ..base(
            "minecraft:sulfur_cube",
            "minecraft:entity.sulfur_cube",
            "minecraft:entities/sulfur_cube",
        )
    },
];

static INSTALLED: std::sync::OnceLock<Vec<SpeciesInfo>> = std::sync::OnceLock::new();
/// Размеры всех типов сущностей из выгрузки, не только мобов.
static TYPE_SIZES: std::sync::OnceLock<std::collections::HashMap<String, (f32, f32)>> =
    std::sync::OnceLock::new();

/// Ширина и высота типа сущности; `None` без выгрузки или для чужого типа.
pub fn type_size(name: &str) -> Option<(f32, f32)> {
    TYPE_SIZES.get()?.get(name).copied()
}

/// Накрыть встроенную таблицу выгрузкой `server.jar`. Вызывается один раз
/// при старте; без выгрузки (тесты) действуют встроенные значения.
pub fn install_species_data(types: &[chunkwake_data::world::EntityTypeInfo]) {
    let _ = TYPE_SIZES.set(
        types
            .iter()
            .map(|t| (t.name.clone(), (t.width, t.height)))
            .collect(),
    );
    let _ = INSTALLED.set(BUILTIN.iter().map(|b| merge(b, types)).collect());
}

/// Встроенные данные вида, накрытые строкой выгрузки с тем же именем.
fn merge(b: &SpeciesInfo, types: &[chunkwake_data::world::EntityTypeInfo]) -> SpeciesInfo {
    let Some(t) = types.iter().find(|t| t.name == b.name) else {
        return *b;
    };
    let mut s = *b;
    s.size = (f64::from(t.width), f64::from(t.height));
    s.eye_height = f64::from(t.eye_height);
    s.fire_immune = t.fire_immune;
    s.category = Category::from_key(&t.category).unwrap_or(Category::Creature);
    if let Some(a) = t.attributes {
        s.max_health = a.max_health as f32;
        // Ноль означает «атрибут не задан»: у рыбы нет своего `add`, а
        // значения по умолчанию — 0.7 и 16. Оставляем встроенные.
        if a.movement_speed > 0.0 {
            s.speed = a.movement_speed;
        }
        if a.follow_range > 0.0 {
            s.follow_range = a.follow_range;
        }
        s.attack_damage = a.attack_damage.unwrap_or(0.0) as f32;
        s.armor = a.armor;
        s.knockback_resistance = a.knockback_resistance;
        s.step_height = a.step_height;
        s.safe_fall = a.safe_fall_distance as f32;
    }
    s
}

impl Species {
    pub const ALL: [Species; 88] = [
        Species::Cow,
        Species::Pig,
        Species::Sheep,
        Species::Chicken,
        Species::Zombie,
        Species::ZombieVillager,
        Species::Creeper,
        Species::Skeleton,
        Species::Spider,
        Species::Slime,
        Species::Drowned,
        Species::Piglin,
        Species::Wolf,
        Species::Cod,
        Species::IronGolem,
        Species::Phantom,
        Species::Pillager,
        Species::Vindicator,
        Species::Evoker,
        Species::Illusioner,
        Species::Vex,
        Species::Witch,
        Species::Ravager,
        Species::Wither,
        Species::SnowGolem,
        Species::CopperGolem,
        Species::EnderDragon,
        Species::EndCrystal,
        Species::Parrot,
        Species::Warden,
        Species::Cat,
        Species::Bat,
        Species::Salmon,
        Species::GlowSquid,
        Species::Bee,
        Species::Squid,
        Species::Dolphin,
        Species::TropicalFish,
        Species::Pufferfish,
        Species::Axolotl,
        Species::Donkey,
        Species::Blaze,
        Species::WitherSkeleton,
        Species::MagmaCube,
        Species::Guardian,
        Species::ZombifiedPiglin,
        Species::Enderman,
        Species::Ghast,
        Species::Shulker,
        Species::Husk,
        Species::Stray,
        Species::CaveSpider,
        Species::Silverfish,
        Species::Endermite,
        Species::ElderGuardian,
        Species::Hoglin,
        Species::Zoglin,
        Species::PiglinBrute,
        Species::Bogged,
        Species::Breeze,
        Species::Creaking,
        Species::Giant,
        Species::ZombieHorse,
        Species::Parched,
        Species::Mooshroom,
        Species::Rabbit,
        Species::PolarBear,
        Species::Armadillo,
        Species::Ocelot,
        Species::Fox,
        Species::Goat,
        Species::Panda,
        Species::Frog,
        Species::Sniffer,
        Species::Strider,
        Species::Turtle,
        Species::Allay,
        Species::Tadpole,
        Species::Camel,
        Species::CamelHusk,
        Species::Horse,
        Species::Mule,
        Species::SkeletonHorse,
        Species::Llama,
        Species::TraderLlama,
        Species::Nautilus,
        Species::ZombieNautilus,
        Species::SulfurCube,
    ];

    pub fn is_nautilus(self) -> bool {
        matches!(self, Self::Nautilus | Self::ZombieNautilus)
    }

    /// Данные вида: выгрузка, если она установлена, иначе встроенные.
    pub fn info(self) -> &'static SpeciesInfo {
        let i = self as usize;
        INSTALLED.get().map_or(&BUILTIN[i], |t| &t[i])
    }

    /// Разбойник (`#minecraft:raiders`).
    pub fn is_raider(self) -> bool {
        matches!(
            self,
            Species::Pillager
                | Species::Vindicator
                | Species::Evoker
                | Species::Illusioner
                | Species::Witch
                | Species::Ravager
        )
    }

    pub fn name(self) -> &'static str {
        BUILTIN[self as usize].name
    }

    /// Категория спавна (`EntityType.getCategory`).
    pub fn category(self) -> Category {
        self.info().category
    }

    pub fn is_camel(self) -> bool {
        matches!(self, Self::Camel | Self::CamelHusk)
    }

    pub fn is_monster(self) -> bool {
        self.category() == Category::Monster
    }

    /// `Mob.canBeLeashed` (`!(this instanceof Enemy)`) и переопределения:
    /// панду и черепаху привязать нельзя.
    pub fn can_be_leashed(self) -> bool {
        self.is_nautilus()
            || self == Self::CamelHusk
            || (!self.is_monster() && !matches!(self, Species::Panda | Species::Turtle))
    }

    /// `MobCategory.MISC`: големы и кристалл Края. Такой категории нет среди
    /// спавнящихся (`Category` берёт `Creature` по умолчанию), поэтому в
    /// лимит мобов (`NaturalSpawner.createState`) они не идут.
    pub fn is_misc(self) -> bool {
        matches!(
            self,
            Species::IronGolem | Species::SnowGolem | Species::CopperGolem | Species::EndCrystal
        )
    }

    /// `AbstractCubeMob`: слизь, магмовый куб и серный куб.
    pub fn is_cube(self) -> bool {
        matches!(
            self,
            Species::Slime | Species::MagmaCube | Species::SulfurCube
        )
    }

    /// `AbstractCubeMob.getDefaultDimensions` с `cube_size`: у серного куба
    /// взрослый размер задаётся `Size = 2`, остальные (слизь, магма) — 1.
    pub fn spawn_size(self) -> (f64, f64) {
        let (w, h) = self.size();
        if self == Species::SulfurCube {
            (w * 2.0, h * 2.0)
        } else {
            (w, h)
        }
    }

    /// Животное: растёт, любит, плодится (`Animal`). Детёныш зомби не растёт.
    pub fn is_animal(self) -> bool {
        // `Animal` с категорией `MONSTER`: в том числе тикает `InLove`.
        !self.is_monster()
            || matches!(
                self,
                Species::Hoglin | Species::ZombieNautilus | Species::CamelHusk
            )
    }

    /// `Animal` и `AbstractGolem` без своего `removeWhenFarAway`: вдали от
    /// игроков не исчезают.
    pub fn stays_far(self) -> bool {
        matches!(
            self,
            Species::Cow
                | Species::Mooshroom
                | Species::Pig
                | Species::Sheep
                | Species::Chicken
                | Species::Wolf
                | Species::Parrot
                | Species::Bee
                | Species::Horse
                | Species::Donkey
                | Species::Mule
                | Species::SkeletonHorse
                | Species::Llama
                | Species::TraderLlama
                | Species::Camel
                | Species::Rabbit
                | Species::PolarBear
                | Species::Armadillo
                | Species::Fox
                | Species::Goat
                | Species::Panda
                | Species::Frog
                | Species::Sniffer
                | Species::Strider
                | Species::Turtle
                | Species::IronGolem
                | Species::SnowGolem
                | Species::CopperGolem
        )
    }

    /// `EntityTypeTags.UNDEAD`: лечение вредит, урон лечит.
    /// `AgeableMob`: детёныш и возраст синхронизируются отдельным полем.
    pub fn is_ageable(self) -> bool {
        matches!(
            self,
            Species::Cow
                | Species::SulfurCube
                | Species::Nautilus
                | Species::ZombieNautilus
                | Species::Pig
                | Species::Sheep
                | Species::Chicken
                | Species::Wolf
                | Species::Cat
                | Species::Parrot
                | Species::GlowSquid
                | Species::Squid
                | Species::Dolphin
                | Species::Axolotl
                | Species::Bee
                | Species::Hoglin
                | Species::Mooshroom
                | Species::Rabbit
                | Species::PolarBear
                | Species::Armadillo
                | Species::Ocelot
                | Species::Fox
                | Species::Goat
                | Species::Panda
                | Species::Frog
                | Species::Sniffer
                | Species::Strider
                | Species::Turtle
                | Species::Horse
                | Species::Donkey
                | Species::Mule
                | Species::SkeletonHorse
                | Species::Llama
                | Species::TraderLlama
                | Species::Camel
                | Species::CamelHusk
        )
    }

    /// `Zombie` и наследники: общий `DATA_BABY_ID` (16), детёныш, курица-наездник.
    pub fn is_zombie_like(self) -> bool {
        matches!(
            self,
            Species::Zombie
                | Species::ZombieVillager
                | Species::Husk
                | Species::Drowned
                | Species::ZombifiedPiglin
        )
    }

    /// `AgeableMob.canAgeUp`: золотой одуванчик замораживает только тех, кто
    /// взрослеет; скелетные и зомби-лошади не взрослеют.
    pub fn can_age_lock(self) -> bool {
        (self.is_ageable() || self == Species::Tadpole)
            && !matches!(
                self,
                Species::SkeletonHorse
                    | Species::ZombieHorse
                    | Species::ZombieNautilus
                    | Species::CamelHusk
            )
    }

    /// `Turtle.ageBoundaryReached`: момент перехода детёныша (`age < 0`) во взрослого.
    pub fn age_crossed_adult(species: Species, old_age: i32, new_age: i32) -> bool {
        species == Species::Turtle && old_age < 0 && new_age >= 0
    }

    /// `AgeableMob.getBabyStartAge`: у сниффлета 40 минут, у остальных 20.
    pub fn baby_start_age(self) -> i32 {
        if self == Species::Sniffer {
            -48000
        } else {
            BABY_AGE
        }
    }

    pub fn is_undead(self) -> bool {
        // `EntityTypeTags.UNDEAD` = `#skeletons` + `#zombies` + wither + phantom.
        matches!(
            self,
            Species::Zombie
                | Species::ZombieNautilus
                | Species::CamelHusk
                | Species::ZombieVillager
                | Species::Drowned
                | Species::Husk
                | Species::Skeleton
                | Species::Stray
                | Species::Bogged
                | Species::Parched
                | Species::WitherSkeleton
                | Species::SkeletonHorse
                | Species::ZombieHorse
                | Species::ZombifiedPiglin
                | Species::Zoglin
                | Species::Wither
                | Species::Phantom
        )
    }

    pub fn attack_damage(self) -> f32 {
        self.info().attack_damage
    }

    pub fn follow_range(self) -> f64 {
        self.info().follow_range
    }

    /// `FloatGoal` ставит `PathNavigation.setCanFloat(true)`; его нет у
    /// зомби, скелета, летучей мыши и фантома.
    pub fn can_float(self) -> bool {
        !matches!(
            self,
            Species::Zombie
                | Species::ZombieVillager
                | Species::Skeleton
                | Species::Bat
                | Species::Phantom
                | Species::Bee
        )
    }

    pub fn burns_in_sun(self) -> bool {
        self.info().burns_in_sun
    }

    pub fn eye_height(self) -> f64 {
        self.info().eye_height
    }

    /// Опыт за убийство игроком: у животных 1–3 (`Animal.getBaseExperienceReward`),
    /// у монстров 5 (`Monster.xpReward`), у детёныша зомби ×2.5
    /// (`Zombie.getBaseExperienceReward`).
    pub fn xp(self, baby: bool, r: f64) -> i32 {
        if self == Species::ElderGuardian {
            return 10;
        }
        if !self.is_monster() || matches!(self, Species::ZombieNautilus | Species::CamelHusk) {
            1 + (r * 3.0).floor().min(2.0) as i32
        } else if baby {
            (5.0 * 2.5) as i32
        } else {
            5
        }
    }

    /// Имя без пространства (`cow`) — для плагинов.
    pub fn short(self) -> &'static str {
        &self.name()[10..]
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        Self::ALL.into_iter().find(|s| s.short() == name)
    }

    pub fn size(self) -> (f64, f64) {
        self.info().size
    }

    pub fn max_health(self) -> f32 {
        self.info().max_health
    }

    pub fn speed(self) -> f64 {
        self.info().speed
    }

    pub fn safe_fall(self) -> f32 {
        self.info().safe_fall
    }

    pub fn panic_speed(self) -> f64 {
        self.info().panic_speed
    }

    pub fn tempt_speed(self) -> f64 {
        self.info().tempt_speed
    }

    /// `Mob.getAmbientSoundInterval` и переопределения `AbstractHorse` (400),
    /// `Cat` (120), `Ocelot` (900), `Turtle` (200).
    pub fn ambient_interval(self) -> i32 {
        match self {
            Species::Horse
            | Species::Donkey
            | Species::Mule
            | Species::SkeletonHorse
            | Species::ZombieHorse
            | Species::Llama
            | Species::TraderLlama => 400,
            Species::Cat => 120,
            Species::Ocelot => 900,
            Species::Turtle => 200,
            _ => 80,
        }
    }

    /// Еда (`isFood`: теги `cow_food`, `pig_food`, `sheep_food`, `chicken_food`).
    pub fn is_food(self, item: &str) -> bool {
        let item = item.strip_prefix("minecraft:").unwrap_or(item);
        match self {
            Species::Cow | Species::Sheep | Species::Mooshroom => item == "wheat",
            Species::Pig => matches!(item, "carrot" | "potato" | "beetroot"),
            Species::Hoglin => item == "crimson_fungus",
            Species::Rabbit => matches!(item, "carrot" | "golden_carrot" | "dandelion"),
            Species::PolarBear => matches!(item, "cod" | "salmon"),
            Species::Armadillo => item == "spider_eye",
            Species::Ocelot => matches!(item, "cod" | "salmon"),
            Species::Wolf => matches!(
                item,
                "beef"
                    | "chicken"
                    | "cooked_beef"
                    | "cooked_chicken"
                    | "cooked_mutton"
                    | "cooked_porkchop"
                    | "cooked_rabbit"
                    | "mutton"
                    | "porkchop"
                    | "rabbit"
                    | "rotten_flesh"
                    | "cod"
                    | "cooked_cod"
                    | "salmon"
                    | "cooked_salmon"
                    | "tropical_fish"
                    | "pufferfish"
                    | "rabbit_stew"
            ),
            Species::Fox => matches!(item, "sweet_berries" | "glow_berries"),
            Species::Goat => item == "wheat",
            Species::Panda => item == "bamboo",
            Species::Frog | Species::SulfurCube => item == "slime_ball",
            Species::Sniffer => item == "torchflower_seeds",
            Species::Strider => item == "warped_fungus",
            Species::Turtle => item == "seagrass",
            Species::Tadpole => item == "slime_ball",
            Species::Camel => item == "cactus",
            Species::CamelHusk => item == "rabbit_foot",
            Species::Horse | Species::Donkey | Species::Mule | Species::SkeletonHorse => matches!(
                item,
                "wheat"
                    | "sugar"
                    | "hay_block"
                    | "apple"
                    | "carrot"
                    | "golden_carrot"
                    | "golden_apple"
                    | "enchanted_golden_apple"
            ),
            Species::Llama | Species::TraderLlama => matches!(item, "wheat" | "hay_block"),
            Species::Chicken => matches!(
                item,
                "wheat_seeds"
                    | "melon_seeds"
                    | "pumpkin_seeds"
                    | "beetroot_seeds"
                    | "torchflower_seeds"
                    | "pitcher_pod"
            ),
            _ => false,
        }
    }

    /// `TemptGoal`-приманка: у лошади отдельный тег `horse_tempt_items`.
    pub fn is_tempted(self, item: &str) -> bool {
        let item = item.strip_prefix("minecraft:").unwrap_or(item);
        if matches!(self, Species::Llama | Species::TraderLlama) {
            item == "hay_block"
        } else if matches!(self, Species::Horse | Species::Donkey | Species::Mule) {
            matches!(
                item,
                "golden_carrot" | "golden_apple" | "enchanted_golden_apple"
            )
        } else if self == Species::Cat {
            // `CatTemptGoal`: тег `#minecraft:cat_food`.
            matches!(item, "cod" | "salmon")
        } else {
            self.is_food(item)
        }
    }

    pub fn sound(self) -> &'static str {
        self.info().sound
    }

    pub fn volume(self) -> f32 {
        self.info().volume
    }

    pub fn loot(self) -> &'static str {
        self.info().loot
    }
}

/// `WeatheringCopper.WeatherState`: стадии окисления медного голема.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WeatherState {
    #[default]
    Unaffected,
    Exposed,
    Weathered,
    Oxidized,
}

impl WeatherState {
    pub fn name(self) -> &'static str {
        match self {
            WeatherState::Unaffected => "unaffected",
            WeatherState::Exposed => "exposed",
            WeatherState::Weathered => "weathered",
            WeatherState::Oxidized => "oxidized",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "unaffected" => WeatherState::Unaffected,
            "exposed" => WeatherState::Exposed,
            "weathered" => WeatherState::Weathered,
            "oxidized" => WeatherState::Oxidized,
            _ => return None,
        })
    }

    /// `WeatheringCopper.WeatherState` id для `set_entity_data`.
    pub fn id(self) -> i32 {
        match self {
            WeatherState::Unaffected => 0,
            WeatherState::Exposed => 1,
            WeatherState::Weathered => 2,
            WeatherState::Oxidized => 3,
        }
    }

    pub fn next(self) -> Self {
        match self {
            WeatherState::Unaffected => WeatherState::Exposed,
            WeatherState::Exposed => WeatherState::Weathered,
            WeatherState::Weathered | WeatherState::Oxidized => WeatherState::Oxidized,
        }
    }

    /// `WeatheringCopper.WeatherState.previous`: молния откатывает стадию.
    pub fn previous(self) -> Self {
        match self {
            WeatherState::Unaffected => WeatherState::Unaffected,
            WeatherState::Exposed => WeatherState::Unaffected,
            WeatherState::Weathered => WeatherState::Exposed,
            WeatherState::Oxidized => WeatherState::Weathered,
        }
    }
}

/// `CopperGolemState`: задача голема в `DATA_COPPER_GOLEM_STATE` (17).
pub const GOLEM_STATE_IDLE: u8 = 0;
pub const GOLEM_STATE_GETTING_ITEM: u8 = 1;
pub const GOLEM_STATE_GETTING_NO_ITEM: u8 = 2;
pub const GOLEM_STATE_DROPPING_ITEM: u8 = 3;
pub const GOLEM_STATE_DROPPING_NO_ITEM: u8 = 4;

/// `TransportItemsBetweenContainers.TransportItemState`.
pub const TRANSPORT_TRAVELLING: u8 = 0;
pub const TRANSPORT_QUEUING: u8 = 1;
pub const TRANSPORT_INTERACTING: u8 = 2;

/// `TransportItemsBetweenContainers.ContainerInteractionState` (0 — нет).
pub const TRANSPORT_INTERACT_NONE: u8 = 0;
pub const TRANSPORT_INTERACT_PICKUP_ITEM: u8 = 1;
pub const TRANSPORT_INTERACT_PICKUP_NO_ITEM: u8 = 2;
pub const TRANSPORT_INTERACT_PLACE_ITEM: u8 = 3;
pub const TRANSPORT_INTERACT_PLACE_NO_ITEM: u8 = 4;

/// `TransportItemsBetweenContainers.TransportItemTarget`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransportTarget {
    pub pos: [i32; 3],
    /// Снимок состояния блока (`BlockState`) на момент выбора цели.
    pub state: u32,
}

/// Отложенные операции транспорта: выполняются вне `with_world`, где
/// разрешена запись в контейнеры и блок-сущности.
#[derive(Clone, Debug, PartialEq)]
pub enum TransportOp {
    Open {
        uuid: u128,
        pos: [i32; 3],
    },
    Close {
        uuid: u128,
        pos: [i32; 3],
    },
    Save {
        pos: [i32; 3],
        slots: Vec<Option<Stack>>,
    },
    Sound {
        sound: &'static str,
        pos: [f64; 3],
    },
}

/// `AgeableMob.getAgeScale`/`AbstractHorse.BABY_SCALE`.
fn baby_scale(species: Species) -> f64 {
    match species {
        Species::Armadillo => 0.6,
        Species::Horse | Species::ZombieHorse | Species::SkeletonHorse => 0.7,
        _ => 0.5,
    }
}

/// `NautilusAi.ATTACK_TARGET_COOLDOWN`/`CHARGE_COOLDOWN_TICKS`/`ANGRY_AT`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NautilusCharge {
    pub start: [f64; 3],
    pub velocity: [f64; 3],
    pub end_tick: i64,
}

/// Снимок живой сущности для `ChargeAttack` и выбора цели наутилуса.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NautilusTarget {
    pub uuid: u128,
    pub pos: [f64; 3],
    pub width: f64,
    pub height: f64,
    pub eye_height: f64,
    /// Настоящая вода в ногах (`Entity.isInWater`), не флаг плавания игрока.
    pub water: bool,
    /// Вид входит в `#minecraft:nautilus_hostiles`.
    pub hostile: bool,
    /// `EntityTypes.GHAST`: `Mob.canAttack` их не выбирает.
    pub ghast: bool,
    pub player: bool,
    pub game_mode: u8,
    pub tamed: bool,
    pub owner: Option<u128>,
    /// Прямой транспорт цели: свои пассажиры не получают удар.
    pub vehicle: Option<u128>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mob {
    pub species: Species,
    pub uuid: u128,
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub yaw: f32,
    pub head_yaw: f32,
    pub pitch: f32,
    pub health: f32,
    pub on_ground: bool,
    /// Остаток неуязвимости и последний прошедший урон.
    pub invulnerable: u8,
    pub last_damage: f32,
    /// > 0 — умирает (тики анимации).
    pub death_time: u16,
    /// Возраст: < 0 — детёныш; > 0 — пауза после размножения.
    pub age: i32,
    /// Режим любви (`inLove`), тики.
    pub love: i32,
    pub sheared: bool,
    /// Цвет шерсти (`DyeColor` id).
    pub color: u8,
    /// `goalSelector` и `targetSelector`.
    pub goals: Selector,
    pub targets: Selector,
    /// `tickCount`.
    pub tick_count: u32,
    /// `LookControl`.
    pub look_ctl: LookControl,
    /// `Mob.isAggressive` (зомби поднимает руки).
    pub aggressive: bool,
    /// `lastHurtByMob` и его `tickCount` (держится 100 тиков).
    pub last_hurt_by: Option<(u128, u32)>,
    /// `lastDamageSource`: `tickCount` удара и входит ли он в `panic_causes`.
    pub last_damage_source: Option<(u32, bool)>,
    /// События тика для сервера ([`Out`]). Сбрасываются в начале тика.
    pub out: Vec<Out>,
    /// `Chicken.isChickenJockey`: сидит на курице, не несёт яйца, опыт 10.
    pub chicken_jockey: bool,
    /// Курица: тиков до яйца.
    pub egg_time: i32,
    /// Правки атрибутов и модификаторы снаряжения; пусто — всё как у вида.
    pub attrs: Option<Box<crate::attributes::MobAttrs>>,
    /// Пользовательское имя (JSON) от плагинов.
    pub custom_name: Option<String>,
    /// Цель монстра — UUID игрока (`Mob.getTarget`).
    pub target: Option<u128>,
    /// Удар этого тика: кого бить. Забирает и сбрасывает сервер.
    pub strike: Option<u128>,
    /// Слизень: все игроки, которых он коснулся за тик (`playerTouch`).
    pub touch_strikes: Vec<u128>,
    /// Тики без дела (`noActionTime`) — для исчезновения.
    pub no_action: u32,
    /// Не исчезает (`persistenceRequired`): с яйца, из команды, от плагина.
    pub persistent: bool,
    /// `Zombie.canBreakDoors`: ломает деревянные двери (`BreakDoorGoal`).
    pub can_break_doors: bool,
    /// `Mob.canPickUpLoot`: зомби подбирает и надевает снаряжение.
    pub can_pick_up_loot: bool,
    /// Пауза между проверками подбора предметов.
    pub pickup_cooldown: u8,
    /// `Mob.isNoAi`: без целей, навигации и управления движением, но с
    /// физикой, гравитацией и получением урона.
    pub no_ai: bool,
    /// `MobGoals`/`Mob.setAware` плагинов: [`REST_GOALS`], [`REST_TARGETS`].
    pub resting: u8,
    /// Тик сервера, в который моба создал плагин: до следующего он не тикает.
    pub born_tick: u64,
    /// Задача потока плагинов, создавшая моба ([`PluginHooks::job`]): пока она
    /// идёт, моб не тикает, даже если тик не дождался её конца.
    ///
    /// [`PluginHooks::job`]: crate::play::PluginHooks::job
    pub born_job: u64,
    /// `Entity.isSilent`: звуков не издаёт.
    pub silent: bool,
    /// `Entity.isInvulnerable`: ранят только пустота и `/kill`.
    pub immune: bool,
    /// На мобе едет игрок: ИИ не управляет движением.
    pub ridden: bool,
    /// Поводок (`Leashable`): держатель-сущность или узел на заборе.
    pub leash: Option<crate::leash::Leash>,
    /// `Llama.caravanHead`: id сущности впереди (караван `LlamaFollowCaravanGoal`).
    pub caravan_head: Option<i32>,
    /// `Llama.caravanTail`: id сущности сзади.
    pub caravan_tail: Option<i32>,
    /// `Entity.horizontalCollision` прошлого хода: условие `DoorInteractGoal`.
    pub horizontal_collision: bool,
    /// `TameableAnimal.isTame` (`Tame` в NBT); владелец - UUID игрока.
    pub tamed: bool,
    pub owner: Option<u128>,
    /// `FollowOwnerGoal.tryTeleportToOwner`: владелец, к которому надо прыгнуть.
    pub wolf_teleport_to: Option<u128>,
    /// Навигация по пути (`GroundPathNavigation`).
    pub nav: Navigation,
    /// `MoveControl`.
    pub move_ctl: MoveControl,
    /// `LivingEntity.speed` (ставит `MoveControl`) и ход вперёд `zza`.
    pub move_speed: f64,
    pub zza: f64,
    /// Вертикальный ход `yya` (`FlyingMoveControl`).
    pub yya: f64,
    /// `JumpControl.jump` этого тика и `noJumpDelay`.
    pub jump: bool,
    pub no_jump_delay: u8,
    /// Ход вбок `xxa` (`MoveControl.strafe`).
    pub xxa: f64,
    /// Паук лезет по стене (`Spider.isClimbing`, бит 1 `DATA_FLAGS_ID`).
    pub climbing: bool,
    /// Горит (`isOnFire`): ставит сервер.
    pub on_fire: bool,
    /// `active_effects`: зелья и эффекты на мобе.
    pub effects: Vec<crate::survival::Effect>,
    /// `ZombieVillager`: данные жителя и обращение золотым яблоком.
    pub villager_kind: String,
    pub villager_profession: String,
    pub villager_level: i32,
    pub villager_xp: i32,
    /// Сырые `Offers`/`Gossips` для переноса в обращённого жителя.
    pub villager_offers_nbt: Option<Tag>,
    pub villager_gossips_nbt: Option<Tag>,
    /// `villagerConversionTime`, `conversionStarter`.
    pub conversion_time: i32,
    pub conversion_starter: Option<u128>,
    /// `EntityEquipment`: mainhand, offhand, feet, legs, chest, head.
    pub equipment: [Option<Stack>; 6],
    /// `EquipmentSlot.BODY` (`DataComponents.BODY_ARMOR`): волчья броня.
    pub body_armor: Option<Stack>,
    /// `Wolf.isInSittingPose` (`DATA_FLAGS_ID`, бит 0x01).
    pub sitting: bool,
    /// `AbstractChestedHorse.hasChest` (`DATA_ID_CHEST`): осёл с сундуком.
    pub chested: bool,
    /// `AbstractHorse.inventory`: 15 слотов сундука осла (5×3).
    pub chest_items: [Option<Stack>; 15],
    /// `Entity.isNoGravity` (`NoGravity`): кристаллы/визер/дракон не падают.
    pub no_gravity: bool,
    /// `CopperGolem.getWeatherState` (`weather_state`): стадия окисления.
    pub weather_state: WeatherState,
    /// `CopperGolem.nextWeatheringTick` (`next_weather_age`): -1 - не задан,
    /// -2 - воск (не окисляется), иначе тик следующей стадии.
    pub next_weather_age: i64,
    /// Счётчик тиков жизни (для `next_weather_age`, в NBT не пишется).
    pub ticks: u64,
    /// `CopperGolem`: на этом тике голем стал статуей (удаляется из мира).
    pub statue: bool,
    /// `CopperGolem.lastLightningBoltUUID`: не откатывать окисление дважды
    /// одной и той же молнией (id сущности молнии).
    pub golem_last_lightning: Option<i32>,
    /// `CopperGolem.DATA_COPPER_GOLEM_STATE` (`CopperGolemState`, 0..4).
    pub golem_state: u8,
    /// `CopperGolem.openedChestPos`: открытый големом сундук.
    pub opened_chest_pos: Option<[i32; 3]>,
    /// `TRANSPORT_ITEMS_COOLDOWN_TICKS`: `None` — памяти нет.
    pub transport_cooldown: Option<i32>,
    /// `VISITED_BLOCK_POSITIONS` (`6000` тиков жизни памяти): позиции и тик,
    /// до которого память жива.
    pub transport_visited: Option<(Vec<[i32; 3]>, u32)>,
    /// `UNREACHABLE_TRANSPORT_BLOCK_POSITIONS`.
    pub transport_unreachable: Option<(Vec<[i32; 3]>, u32)>,
    /// Текущая цель `TransportItemsBetweenContainers`.
    pub transport_target: Option<TransportTarget>,
    /// `TransportItemState` (`TRANSPORT_*`).
    pub transport_state: u8,
    /// `ContainerInteractionState` (`TRANSPORT_INTERACT_*`).
    pub transport_interaction: u8,
    /// `ticksSinceReachingTarget`.
    pub transport_ticks: i32,
    /// Операции транспорта, ждущие применения вне `with_world`.
    pub transport_ops: Vec<TransportOp>,
    /// `EnderDragon`: кулдаун контактного урона (тиков).
    pub dragon_cooldown: u8,
    /// `Mob.ambientSoundTime`: таймер случайного ambient-звука.
    pub ambient: i32,
    /// `BlazeAttackGoal`: шаг залпа, задержка, потеря цели и флаг заряда.
    pub blaze_step: u8,
    pub blaze_time: i32,
    pub blaze_last_seen: i32,
    pub blaze_charged: bool,
    /// `Enderman`: после урона нужно телепортироваться.
    pub enderman_teleport: bool,
    /// Сколько раз пытаться (`repeatedlyTryToTeleport` для снаряда — 64).
    pub enderman_teleport_attempts: u8,
    /// `Enderman.DATA_CARRY_STATE`: ID состояния несомого блока.
    pub carried_block: Option<i32>,
    /// `Ghast.GhastShootFireballGoal.chargeTime`: −40 после выстрела,
    /// 0..20 — заряд.
    pub ghast_charge: i32,
    /// `Ghast.DATA_IS_CHARGING`: `chargeTime > 10`.
    pub ghast_charging: bool,
    /// `Shulker.DATA_ATTACH_FACE_ID`: 3D data value стороны крепления.
    pub shulker_attach: u8,
    /// `Shulker.DATA_PEEK_ID`: 0..100, клиент плавно открывает крышку.
    pub shulker_peek: u8,
    /// `Shulker.currentPeekAmount`: сглаженное значение 0..1 для рамки.
    pub shulker_peek_amount: f32,
    /// `Shulker.DATA_COLOR_ID`: 0..15 или 16 (без цвета).
    pub shulker_color: u8,
    /// `ShulkerShootBulletGoal`: оставшиеся тики до залпа.
    pub shulker_attack_time: i32,
    /// `ShulkerPeekGoal.peekTime`: сколько ещё держать крышку.
    pub shulker_peek_time: i32,
    /// `Shulker.teleportSomewhere` отложен до тика с миром.
    pub shulker_teleport: bool,
    /// `Phantom.ID_SIZE` (`DATA_SIZE`): размер 0..64, рамка ×(1 + 0.15·size),
    /// урон `6 + size`.
    pub phantom_size: i32,
    /// `Phantom.anchorPoint`: точка кружения (`None` — ещё не выбрана).
    pub phantom_anchor: Option<[i32; 3]>,
    /// `Phantom.moveTargetPoint`: цель `PhantomMoveControl`.
    pub phantom_move_target: [f64; 3],
    /// `Phantom.AttackPhase`: 0 — CIRCLE, 1 — SWOOP.
    pub phantom_phase: u8,
    /// `PhantomMoveControl.speed`.
    pub phantom_speed: f32,
    /// `Phantom.spawningEntity` (Paper): кто призвал фантома.
    pub phantom_spawning_entity: Option<u128>,
    /// `Phantom.shouldBurnInDay` (Paper): горит ли на солнце.
    pub should_burn_in_day: bool,
    /// `Endermite.life`: тики жизни (2400 — исчезнуть).
    pub endermite_life: i32,
    /// `Hoglin`/`AbstractPiglin.timeInOverworld`: тики вне Ада до превращения.
    pub hoglin_overworld_time: i32,
    /// `IsImmuneToZombification`: хоглин или пиглин не превращается вне Ада.
    pub immune_to_zombification: bool,
    /// `IronGolem.DATA_FLAGS_ID` (16, бит 0) — создан игроком.
    pub player_created: bool,
    /// `SnowGolem.DATA_PUMPKIN_ID`: тыква на голове (по умолчанию есть).
    pub has_pumpkin: bool,
    /// `RangedAttackGoal` снежного голема: задержка и тики видимости.
    pub snowball_time: i32,
    pub snowball_seen: i32,
    /// `PiglinAi`: оставшиеся тики любования золотом (`ADMIRING_ITEM`);
    /// по истечении — бартер (`Out::PiglinBarter`).
    pub piglin_admiring: i32,
    /// `ADMIRING_DISABLED`: после удара игроком любование недоступно.
    pub piglin_admiring_disabled: i32,
    /// `Piglin.cannotHunt` (NBT `CannotHunt`).
    pub piglin_cannot_hunt: bool,
    /// `PiglinAi.HUNTED_RECENTLY`: тики до следующей охоты на хоглина.
    pub piglin_hunted_recently: u32,
    /// `Hoglin.cannotBeHunted` (NBT `CannotBeHunted`).
    pub hoglin_cannot_be_hunted: bool,
    /// `Vindicator.isJohnny` (имя `Johnny` или NBT `Johnny`): бьёт всех живых.
    pub vindicator_johnny: bool,
    /// `SilverfishWakeUpFriendsGoal`: задержка перед поиском заражённых блоков.
    pub silverfish_wake: i32,
    /// Пора разбудить сородичей (обрабатывает слой мира).
    pub silverfish_wake_ready: bool,
    /// `ConversionTracker` зомби и кадавра: `InWaterTime` (−1 — не в воде) и
    /// `DrownedConversionTime` (−1 — не превращается); у скелета — те же
    /// счётчики под именами `FreezingTime`/`StrayConversionTime`.
    pub husk_water_time: i32,
    pub husk_conversion_time: i32,
    /// `Attributes.SPAWN_REINFORCEMENTS_CHANCE` зомби (0..0.1 на спавне).
    pub reinforcement_chance: f64,
    /// `isEyeInFluid(WATER)` и `isInPowderSnow` этого тика (беда для трекера).
    pub eye_in_water: bool,
    pub in_powder_snow: bool,
    /// `Creaking`: на моба смотрит игрок — замер и неуязвимость.
    pub creaking_observed: bool,
    /// `Hoglin`: ближайший блок `#minecraft:hoglin_repellents`.
    pub flee_from: Option<[f64; 3]>,
    /// `Creaking`: блок `creaking_heart`, к которому привязан крикун.
    pub creaking_home: Option<[i32; 3]>,
    /// `Creaking`: тики «разрушения» после поломки сердца (100 → исчез).
    pub creaking_tearing: i32,
    /// `Entity.Pose` для метаданных (Breeze: INHALING/LONG_JUMPING/SHOOTING/SLIDING).
    pub pose: u8,
    /// `Breeze.Shoot`: тики вдоха, перезарядка и длительность позы выстрела.
    pub breeze_charge: i32,
    pub breeze_cooldown: i32,
    pub breeze_pose_time: i32,
    /// `Breeze.jumpTrailStartedTick`: первые 5 тиков длинного прыжка — след.
    pub breeze_jump_trail: i32,
    /// `Breeze.soundTick`: тики до следующего `entity.breeze.whirl`.
    pub breeze_sound_tick: i32,
    /// `Rabbit.jumpDelayTicks`: пауза между прыжками кролика.
    pub rabbit_jump_delay: i32,
    /// `PolarBear`: цель взята защитой детёныша, а не за обиду.
    pub polar_bear_guard: bool,
    /// `Armadillo`: состояние шара, тики в нём и таймер сброса scute.
    pub armadillo_state: u8,
    pub armadillo_state_time: i32,
    pub armadillo_scute_time: i32,
    /// `ArmadilloAi.ArmadilloBallUp.nextPeekTimer`: тики до события 64.
    pub armadillo_next_peek: i32,
    /// `ArmadilloBallUp.dangerWasAround`: сброс таймера при смене угрозы.
    pub armadillo_danger_was_around: bool,
    /// `Ocelot.DATA_TRUSTING`: доверяет игроку после кормления.
    pub ocelot_trusting: bool,
    /// `Fox.DATA_TYPE_ID`: 0 — рыжая, 1 — снежная.
    pub fox_variant: u8,
    /// `Fox.DATA_FLAGS_ID`.
    pub fox_flags: u8,
    /// `Fox.DATA_TRUSTED_ID_0/1`: игроки, которых лиса не боится.
    pub fox_trusted: [Option<u128>; 2],
    /// `Goat.DATA_IS_SCREAMING_GOAT`/`DATA_HAS_LEFT_HORN`/`DATA_HAS_RIGHT_HORN`.
    pub goat_screaming: bool,
    pub goat_left_horn: bool,
    pub goat_right_horn: bool,
    /// `Panda`: гены, флаги и счётчики.
    pub panda_main_gene: u8,
    pub panda_hidden_gene: u8,
    pub panda_flags: u8,
    pub panda_unhappy: i32,
    pub panda_sneeze: i32,
    pub panda_eat: i32,
    /// `Frog.DATA_VARIANT_ID` и `DATA_TONGUE_TARGET_ID` (-1 — нет цели).
    pub frog_variant: u8,
    pub frog_tongue_target: i32,
    /// `Frog`: `MemoryModuleType.IS_PREGNANT` после размножения.
    pub frog_pregnant: bool,
    /// `Sniffer.DATA_STATE`/`DATA_DROP_SEED_AT_TICK`.
    pub sniffer_state: u8,
    pub sniffer_seed_tick: i32,
    /// `MemoryModuleType.SNIFFER_EXPLORED_POSITIONS`: до 20 последних точек.
    pub sniffer_explored: Vec<[i32; 3]>,
    /// `Strider.DATA_BOOST_TIME`/`DATA_SUFFOCATING`.
    pub strider_boost: i32,
    pub strider_suffocating: bool,
    /// `ItemBasedSteering`: локальный отсчёт бума и признак активного бума.
    pub strider_boost_time: i32,
    pub strider_boosting: bool,
    /// `Strider`: тики под водой/дождём до следующего урона (1 HP / 10 тиков).
    pub strider_wet_ticks: i32,
    /// `Turtle.HAS_EGG`/`LAYING_EGG`, дом и счётчик кладки.
    pub turtle_has_egg: bool,
    pub turtle_laying: bool,
    pub turtle_home: Option<[i32; 3]>,
    /// `Turtle.layEggCounter` до следующего яйца.
    pub turtle_egg_counter: i32,
    /// `Allay.DATA_DANCING`/`DATA_CAN_DUPLICATE` и кулдаун дублирования.
    pub allay_dancing: bool,
    pub allay_can_duplicate: bool,
    pub allay_duplication_cooldown: i64,
    /// `Allay` `LIKED_PLAYER`: игрок, давший предмет; цель доставки.
    pub allay_liked: Option<u128>,
    /// `Allay.VibrationUser`: блок нот, услышанный в радиусе
    /// `MAX_NOTEBLOCK_DISTANCE`; цель доставки на 30 секунд.
    pub allay_note_block: Option<[i32; 3]>,
    pub allay_note_block_until: u32,
    /// `AllayAi.GoAndGiveItemsToTarget`: 3 секунды до следующего подбора.
    pub allay_throw_cooldown: i32,
    /// `AgeableMob`/`Tadpole`: `AgeLocked` — золотой одуванчик остановил рост.
    pub age_locked: bool,
    /// `AgeableMob.ageLockParticleTimer`: анимация и кулдаун одуванчика (40 тиков).
    pub age_lock_particle_timer: i32,
    /// `Camel.DASH`/`LAST_POSE_CHANGE_TICK`.
    pub camel_dash: bool,
    pub camel_last_pose_tick: i64,
    /// `Camel` DASH: сколько тиков ещё горит флаг и кулдаун до следующего.
    pub camel_dash_ticks: i32,
    pub camel_dash_cooldown: i32,
    /// `Horse`: `Temper`/`Bred`/`EatingHaystack`, флаги и `Variant`.
    pub horse_temper: i32,
    /// `RunAroundLikeCrazyGoal`: порог приручения 0..max-1, выбранный при
    /// первом заходе верхом; -1 — ещё не выбирался.
    pub horse_tame_threshold: i32,
    /// Счётчик проверок приручения (раз в два тика).
    pub horse_tame_check: i32,
    pub horse_bred: bool,
    pub horse_eating: bool,
    pub horse_standing: bool,
    pub horse_variant: u8,
    pub horse_markings: u8,
    /// `Horse.randomizeAttributes`: база `max_health`/`movement_speed`/`jump_strength`.
    pub horse_health: f32,
    pub horse_speed: f64,
    pub horse_jump: f64,
    /// `AbstractHorse`: седло (`EquipmentSlot.SADDLE`) и броня (`BODY`).
    pub horse_saddle: bool,
    /// `Cat`: вариант (`cat_variant`), звуковой вариант и ошейник.
    pub cat_variant: u8,
    pub cat_sound_variant: u8,
    pub cat_collar: u8,
    /// `Cat.IS_LYING`/`RELAX_STATE_ONE` (21/22) и `CatRelaxOnOwnerGoal`.
    pub cat_lying: bool,
    pub cat_relaxed: bool,
    pub cat_relax_ticks: i32,
    pub cat_relax_target: Option<[i32; 3]>,
    pub cat_relax_owner_pos: Option<[f64; 3]>,
    /// Владелец проспал `FULL_SLEEP_TICKS` — на остановке `CatRelax` подарок.
    pub cat_relax_owner_slept: bool,
    /// `CatSitOnBlockGoal` и `CatLieOnBlockGoal`: цель и пауза до поиска.
    pub cat_sit_target: Option<[i32; 3]>,
    pub cat_sit_next: u32,
    pub cat_lie_target: Option<[i32; 3]>,
    pub cat_lie_next: u32,
    /// `Wolf`: вариант (`wolf_variant`), звуковой вариант и ошейник.
    pub wolf_variant: u8,
    /// `ZombieNautilusVariant`: temperate (0) / warm (1).
    pub nautilus_warm: bool,
    pub nautilus_air: i32,
    pub nautilus_dash_cooldown: u8,
    pub nautilus_input: u8,
    /// `minecraft:angry_at`: UUID обидчика и оставшийся TTL памяти (400).
    pub nautilus_angry_at: Option<u128>,
    pub nautilus_anger_ttl: u32,
    /// `minecraft:attack_target_cooldown`: 2400..=3600, затем уменьшение.
    pub nautilus_hunt_cooldown: Option<i32>,
    /// `minecraft:charge_cooldown_ticks`: 80 после боевого рывка.
    pub nautilus_charge_cooldown: Option<i32>,
    pub nautilus_charge: Option<NautilusCharge>,
    /// Активность FIGHT выбрана на предыдущем шаге Brain.
    pub nautilus_fight: bool,
    pub wolf_sound_variant: u8,
    pub wolf_collar: u8,
    /// `Parrot.Variant` (0..=4).
    pub parrot_variant: u8,
    /// `Cow`/`Pig`/`Chicken`: биомный вариант и звуковой вариант.
    pub cow_variant: u8,
    pub cow_sound_variant: u8,
    pub pig_variant: u8,
    pub pig_sound_variant: u8,
    pub chicken_variant: u8,
    pub chicken_sound_variant: u8,
    /// `Fox.SleepGoal` countdown.
    pub fox_sleep_countdown: i32,
    /// `Fox.ticksSinceEaten`: еда в пасти съедается на 560/600 тиках.
    pub fox_ticks_since_eaten: i32,
    /// `Rabbit.moreCarrotTicks`: пауза перед следующим набегом на грядки.
    pub more_carrot_ticks: i32,
    /// `MushroomCow.Variant.BROWN`.
    pub mooshroom_brown: bool,
    /// `MushroomCow.stewEffects`: `(id эффекта, тики)`.
    pub mooshroom_stew_effect: Option<(i32, i32)>,
    /// `MushroomCow.lastLightningBoltUUID`: не переключать дважды одну молнию.
    pub mooshroom_last_lightning: Option<i32>,
    /// `SkeletonHorse.SkeletonTrap`/`SkeletonTrapTime`.
    pub skeleton_trap: bool,
    pub skeleton_trap_time: i32,
    /// `Llama.DATA_STRENGTH_ID`/`DATA_VARIANT_ID` и `TraderLlama.DespawnDelay`.
    pub llama_strength: u8,
    pub llama_variant: u8,
    pub trader_despawn_delay: i32,
    /// `Guardian.GuardianAttackGoal`: тики луча и синхронизированная цель.
    pub guardian_attack_time: i32,
    pub guardian_beam: bool,
    pub guardian_target_id: i32,
    pub guardian_last_target: Option<u128>,
    /// `Bee`: оставшиеся тики злости (`AngerTime`).
    pub anger_time: u32,
    /// `Axolotl`: оставшиеся тики притворной смерти (`PLAY_DEAD_TICKS`).
    pub axolotl_play_dead: u16,
    /// `Axolotl`: запас воздуха до высыхания (`getAirSupply`, максимум 6000).
    pub axolotl_air: i32,
    /// `Entity.isInWater` на прошлом тике (нужен урону аксолотля).
    pub in_water: bool,
    /// `Bee`: есть нектар, счётчик выращенных культур и цель-цветок.
    pub has_nectar: bool,
    pub crops_grown: u8,
    pub flower_target: Option<[i32; 3]>,
    /// `Bee`: улей, куда возвращаться, и точка входа в текущем тике.
    pub hive_pos: Option<[i32; 3]>,
    pub enter_hive: Option<[i32; 3]>,
    /// `TropicalFish`: упакованный вариант (`Pattern | base << 16 | pattern << 24`).
    pub tropical_variant: i32,
    /// `Dolphin`: предмет в пасти и цель подбора.
    pub carried_item: Option<chunkwake_protocol::inventory::Stack>,
    pub item_target: Option<[f64; 3]>,
    pub item_target_id: Option<i32>,
    pub play_ticks: u32,
    pub has_stung: bool,
    pub time_since_sting: u32,
    /// `Pufferfish`: стадия раздувания 0..2 и счётчики `inflate/deflate`.
    pub puff_state: u8,
    pub inflate: u32,
    pub deflate: u32,
    /// `Warden`: задержка до следующего sonic boom (`SONIC_BOOM_COOLDOWN`).
    pub sonic_cooldown: u32,
    /// `Warden`: оставшиеся тики зарядки sonic boom (34 до выстрела).
    pub sonic_charge: u32,
    /// `Warden`: цель, по которой заряжен sonic boom.
    pub sonic_target: Option<u128>,
    /// `Warden.AngerManagement`: подозреваемые (UUID) и их злость (0..150).
    pub warden_anger: Vec<(u128, u16)>,
    /// Прибавка к скорости от отбрасываний, ещё не показанная плагинам.
    pub knock: Option<[f64; 3]>,
    /// Урон, о котором ещё не знают плагины.
    pub wounds: Vec<Wound>,
    /// Удары, после которых сработают чары (`doPostAttackEffects`): чей и рукой ли.
    pub strikes: Vec<(u128, bool)>,
    /// `Warden.AngerManagement.highestAnger`.
    pub warden_highest_anger: u16,
    /// Синхронизируемый `Warden.CLIENT_ANGER_LEVEL` (16, INT).
    pub warden_client_anger: i32,
    /// `VIBRATION_COOLDOWN_TICKS` слушателя вибраций стража.
    pub warden_vibration_cooldown: u32,
    /// `MemoryModuleType.RECENT_PROJECTILE`: оставшиеся тики.
    pub warden_recent_projectile: u32,
    /// `ROAR_TARGET` и оставшиеся тики рыка (`ROAR_DURATION = 84`).
    pub warden_roar_target: Option<u128>,
    pub warden_roar_remaining: u32,
    /// `SpellcasterIllager`: оставшиеся тики каста (Evoker/Illusioner).
    pub spell_cast: u32,
    /// `Evoker`: кулдаун призыва vexes (340 тиков).
    pub spell_cooldown: u32,
    /// `SpellcasterIllager`: текущее заклинание (Evoker: 1 vexes, 2 fangs,
    /// 3 wololo; Illusioner: 4 зеркало, 5 слепота).
    pub evoker_spell: u8,
    /// `Evoker`: кулдаун атаки клыками (60 тиков).
    pub evoker_fang_cooldown: u32,
    /// `Evoker`: кулдаун wololo (140 тиков).
    pub evoker_wololo_cooldown: u32,
    /// `Illusioner`: кулдаун зеркала (340 тиков).
    pub illusioner_mirror_cooldown: u32,
    /// `Illusioner`: кулдаун слепоты (180 тиков).
    pub illusioner_blindness_cooldown: u32,
    /// `Illusioner.BlindnessSpellGoal.lastTargetId`: цель последней слепоты.
    pub illusioner_blind_target: Option<u128>,
    /// `Ravager.AttackTick`/`StunTick`/`RoarTick` (NBT и анимации).
    pub ravager_attack_tick: i32,
    pub ravager_stun_tick: i32,
    pub ravager_roar_tick: i32,
    /// `Vex.setLimitedLife`: оставшиеся тики жизни, 0 — без ограничения.
    pub limited_life: i32,
    /// `Vex`: срок жизни истёк — удалить без лута (`discard`).
    pub discard: bool,
    /// `IronGolem.offerFlowerTick`: 400 тиков показа цветка.
    pub offer_flower: i32,
    /// `OfferFlowerGoal.entity`: UUID кандидата (житель или медный голем).
    pub offer_target: Option<u128>,
    /// `CopperGolem.EQUIPMENT_SLOT_ANTENNA` (`EquipmentSlot.SADDLE`).
    pub antenna: Option<Stack>,
    /// Текущая фаза `EnderDragonPhase`.
    pub dragon_phase: u8,
    /// Тики в текущей фазе.
    pub dragon_phase_time: u32,
    /// Цель фазы (точка полёта/рывка).
    pub dragon_target: Option<[f64; 3]>,
    /// `DragonSittingFlamingPhase.flameCount`: 0..=4.
    pub dragon_flame_count: u32,
    /// Счётчик циклов holding pattern.
    pub dragon_cycle: u32,
    /// `DragonHoldingPatternPhase`: узел кольца (0..12) и направление облёта.
    pub dragon_node: i32,
    pub dragon_clockwise: bool,
    /// Живых кристаллов Края: шанс посадки `1/(кристаллы + 3)`.
    pub dragon_crystals: i32,
    /// `Raider.isCaptain`: лидер волны со знаменем.
    pub raid_leader: bool,
    /// `PatrollingMonster.patrolling`: идёт в патруле (спавн `PATROL`).
    pub patrolling: bool,
    /// `PatrollingMonster.patrolLeader`: ведёт патруль.
    pub patrol_leader: bool,
    /// `PatrollingMonster.patrolTarget`.
    pub patrol_target: Option<[i32; 3]>,
    /// `Raider`: `Wave`, `CanJoinRaid`, `RaidId` (NBT).
    pub raider_wave: i32,
    pub raider_can_join: bool,
    pub raider_raid_id: Option<i32>,
    /// Снимок рейда для целей разбойника: рейд активен и не окончен,
    /// окончен поражением, центр волны, зов извне деревни, живой капитан.
    pub raider_raid_ongoing: bool,
    pub raider_raid_lost: bool,
    pub raider_raid_calling: bool,
    pub raider_raid_center: Option<[f64; 3]>,
    pub raider_raid_has_leader: bool,
    /// `Raider.IS_CELEBRATING` (метаданные 16, bool).
    pub raider_celebrating: bool,
    /// Домашние POI деревни для `RaiderMoveThroughVillageGoal`.
    pub raid_homes: Vec<[i32; 3]>,
    /// `Entity.isPassenger`: едет на транспорте (праздник не прыгает).
    pub passenger: bool,
    /// `Witch`: кулдаун лечения союзников (`RangedAttackGoal`, 60 тиков).
    pub witch_heal_cooldown: u32,
    /// `Witch.RangedAttackGoal(1.0, 60, 10.0)`: задержка броска.
    pub witch_attack_time: i32,
    /// `Witch.usingTime`: тики питья зелья (0 — не пьёт).
    pub witch_drink_time: i32,
    /// Какое зелье пьёт: 1 лечение, 2 огнестойкость, 3 скорость, 4 подводное дыхание.
    pub witch_drink_kind: u8,
    /// `DropChances` по тем же слотам; > 1 — предмет сохраняется всегда.
    pub drop_chances: [f32; 6],
    /// Множитель скорости от `Speed`/`Slowness` (пересчитывается в тике).
    pub effect_speed: f64,
    /// Штраф урона от `Weakness`.
    pub effect_weakness: f32,
    /// Крипер: `swell`, `swellDir`, `maxSwell`, `explosionRadius`, заряжен, подожжён.
    pub swell: i32,
    pub swell_dir: i32,
    pub max_swell: i32,
    pub explosion_radius: i32,
    pub powered: bool,
    pub ignited: bool,
    /// Скелет: тики натяжения лука (`getTicksUsingItem`); `None` — не тянет.
    pub using_item: Option<i32>,
    /// Слизень: размер (`AbstractCubeMob.ID_SIZE`, 1..127), прошлое
    /// касание земли (`wasOnGround`) и `CubeMobMoveControl`.
    pub cube_size: i32,
    /// Серный куб: состояние архетипа, фитиль и таймеры.
    pub sulfur: sulfur::State,
    pub was_on_ground: bool,
    pub cube: cube::CubeMove,
}

impl Mob {
    pub fn new(species: Species, pos: [f64; 3], uuid: u128) -> Self {
        let (goals, targets) = goals::for_species(species);
        // `Horse.randomizeAttributes`: три броска на скорость и прыжок.
        // `AbstractChestedHorse.randomizeAttributes` катает только здоровье.
        let horse = species == Species::Horse;
        let chested = matches!(
            species,
            Species::Donkey | Species::Mule | Species::Llama | Species::TraderLlama
        );
        let equine = chested || horse || species == Species::SkeletonHorse;
        let roll = |n: u32| rand::random::<u32>() % n;
        let horse_health = if chested || horse {
            15.0 + roll(8) as f32 + roll(9) as f32
        } else {
            species.max_health()
        };
        let horse_speed = if horse {
            (0.45
                + rand::random::<f64>() * 0.3
                + rand::random::<f64>() * 0.3
                + rand::random::<f64>() * 0.3)
                * 0.25
        } else {
            species.speed()
        };
        let horse_jump = if horse || species == Species::SkeletonHorse {
            0.4 + (rand::random::<f64>() + rand::random::<f64>() + rand::random::<f64>()) * 0.2
        } else if chested {
            0.5
        } else {
            0.7
        };
        let horse_variant = if horse { roll(7) as u8 } else { 0 };
        let horse_markings = if horse { roll(5) as u8 } else { 0 };
        // `Llama.setRandomStrength`: 1..5, в 4% случаев верхняя граница 5.
        let llama = matches!(species, Species::Llama | Species::TraderLlama);
        let llama_strength = if llama {
            1 + roll(if rand::random::<f32>() < 0.04 { 5 } else { 3 }) as u8
        } else {
            0
        };
        let llama_variant = if llama { roll(4) as u8 } else { 0 };
        let health = if species == Species::SulfurCube {
            8.0
        } else if equine {
            horse_health
        } else {
            species.max_health()
        };
        Self {
            species,
            uuid,
            pos,
            vel: [0.0; 3],
            yaw: 0.0,
            head_yaw: 0.0,
            pitch: 0.0,
            health,
            on_ground: false,
            invulnerable: 0,
            last_damage: 0.0,
            death_time: 0,
            age: if species == Species::Tadpole {
                -24000
            } else {
                0
            },
            love: 0,
            sheared: false,
            color: 0,
            goals,
            targets,
            tick_count: 0,
            look_ctl: LookControl::default(),
            aggressive: false,
            last_hurt_by: None,
            last_damage_source: None,
            out: Vec::new(),
            chicken_jockey: false,
            egg_time: if species == Species::Chicken {
                Self::next_egg_time()
            } else {
                6000
            },
            custom_name: None,
            target: None,
            strike: None,
            touch_strikes: Vec::new(),
            no_action: 0,
            persistent: false,
            can_break_doors: false,
            can_pick_up_loot: matches!(species, Species::Piglin | Species::PiglinBrute),
            pickup_cooldown: 0,
            no_ai: false,
            resting: 0,
            born_tick: 0,
            born_job: 0,
            silent: false,
            immune: false,
            ridden: false,
            leash: None,
            caravan_head: None,
            caravan_tail: None,
            horizontal_collision: false,
            tamed: false,
            owner: None,
            wolf_teleport_to: None,
            // `Ghast` — `FlyingMob`, `Shulker` висит на блоке: не падают.
            no_gravity: matches!(species, Species::Ghast | Species::Shulker),
            weather_state: WeatherState::Unaffected,
            next_weather_age: -1,
            ticks: 0,
            statue: false,
            golem_last_lightning: None,
            golem_state: GOLEM_STATE_IDLE,
            opened_chest_pos: None,
            transport_cooldown: if species == Species::CopperGolem {
                Some(60 + (rand::random::<u32>() % 40) as i32)
            } else {
                None
            },
            transport_visited: None,
            transport_unreachable: None,
            transport_target: None,
            transport_state: TRANSPORT_TRAVELLING,
            transport_interaction: TRANSPORT_INTERACT_NONE,
            transport_ticks: 0,
            transport_ops: Vec::new(),
            dragon_cooldown: 0,
            ambient: 0,
            blaze_step: 0,
            blaze_time: 0,
            blaze_last_seen: 0,
            blaze_charged: false,
            enderman_teleport: false,
            enderman_teleport_attempts: 0,
            carried_block: None,
            ghast_charge: 0,
            ghast_charging: false,
            shulker_attach: 0,
            shulker_peek: 0,
            shulker_peek_amount: 0.0,
            shulker_color: 16,
            shulker_attack_time: 20,
            shulker_peek_time: 0,
            shulker_teleport: false,
            phantom_size: 0,
            phantom_anchor: None,
            phantom_move_target: [0.0; 3],
            phantom_phase: PHANTOM_CIRCLE,
            phantom_speed: 0.1,
            phantom_spawning_entity: None,
            should_burn_in_day: true,
            endermite_life: 0,
            hoglin_overworld_time: 0,
            immune_to_zombification: false,
            player_created: false,
            has_pumpkin: true,
            snowball_time: -1,
            snowball_seen: 0,
            piglin_admiring: 0,
            piglin_admiring_disabled: 0,
            piglin_cannot_hunt: false,
            piglin_hunted_recently: 0,
            hoglin_cannot_be_hunted: false,
            vindicator_johnny: false,
            silverfish_wake: 0,
            silverfish_wake_ready: false,
            husk_water_time: 0,
            husk_conversion_time: -1,
            // `Zombie.randomizeReinforcementsChance`: `nextDouble() * 0.1`.
            reinforcement_chance: if matches!(
                species,
                Species::Zombie | Species::Husk | Species::Drowned | Species::ZombieVillager
            ) {
                rand::random::<f64>() * 0.1
            } else {
                0.0
            },
            eye_in_water: false,
            in_powder_snow: false,
            creaking_observed: false,
            flee_from: None,
            creaking_home: None,
            creaking_tearing: 0,
            pose: 0,
            breeze_charge: 0,
            breeze_cooldown: 0,
            breeze_pose_time: 0,
            breeze_jump_trail: 0,
            breeze_sound_tick: 0,
            rabbit_jump_delay: 0,
            polar_bear_guard: false,
            armadillo_state: ARMADILLO_IDLE,
            armadillo_state_time: 0,
            armadillo_scute_time: 6000 + (rand::random::<u32>() % 6000) as i32,
            armadillo_next_peek: 0,
            armadillo_danger_was_around: false,
            ocelot_trusting: false,
            fox_variant: FOX_RED,
            fox_flags: 0,
            fox_trusted: [None, None],
            goat_screaming: false,
            goat_left_horn: true,
            goat_right_horn: true,
            panda_main_gene: PANDA_NORMAL,
            panda_hidden_gene: PANDA_NORMAL,
            panda_flags: 0,
            panda_unhappy: 0,
            panda_sneeze: 0,
            panda_eat: 0,
            frog_variant: FROG_TEMPERATE,
            frog_tongue_target: -1,
            frog_pregnant: false,
            sniffer_state: SNIFFER_IDLING,
            sniffer_seed_tick: 0,
            sniffer_explored: Vec::new(),
            strider_boost: 0,
            strider_suffocating: false,
            strider_boost_time: 0,
            strider_boosting: false,
            strider_wet_ticks: 0,
            turtle_has_egg: false,
            turtle_laying: false,
            turtle_home: None,
            turtle_egg_counter: 0,
            allay_dancing: false,
            allay_can_duplicate: true,
            allay_duplication_cooldown: 0,
            allay_liked: None,
            allay_note_block: None,
            allay_note_block_until: 0,
            allay_throw_cooldown: 0,
            age_locked: false,
            age_lock_particle_timer: 0,
            camel_dash: false,
            camel_last_pose_tick: 0,
            camel_dash_ticks: 0,
            camel_dash_cooldown: 0,
            horse_temper: 0,
            horse_tame_threshold: -1,
            horse_tame_check: 0,
            horse_bred: false,
            horse_eating: false,
            horse_standing: false,
            horse_variant,
            horse_markings,
            horse_health,
            horse_speed,
            horse_jump,
            horse_saddle: false,
            cat_variant: CAT_VARIANT_BLACK,
            cat_sound_variant: CAT_SOUND_CLASSIC,
            cat_collar: 14,
            cat_lying: false,
            cat_relaxed: false,
            cat_relax_ticks: 0,
            cat_relax_target: None,
            cat_relax_owner_pos: None,
            cat_relax_owner_slept: false,
            cat_sit_target: None,
            cat_sit_next: 0,
            cat_lie_target: None,
            cat_lie_next: 0,
            wolf_variant: WOLF_VARIANT_PALE,
            nautilus_warm: false,
            nautilus_air: crate::environment::MAX_AIR,
            nautilus_dash_cooldown: 0,
            nautilus_input: 0,
            nautilus_angry_at: None,
            nautilus_anger_ttl: 0,
            nautilus_hunt_cooldown: None,
            nautilus_charge_cooldown: None,
            nautilus_charge: None,
            nautilus_fight: false,
            wolf_sound_variant: WOLF_SOUND_CLASSIC,
            wolf_collar: 14,
            parrot_variant: PARROT_VARIANT_RED_BLUE,
            cow_variant: COW_VARIANT_TEMPERATE,
            cow_sound_variant: COW_SOUND_CLASSIC,
            pig_variant: PIG_VARIANT_TEMPERATE,
            pig_sound_variant: PIG_SOUND_CLASSIC,
            chicken_variant: CHICKEN_VARIANT_TEMPERATE,
            chicken_sound_variant: CHICKEN_SOUND_CLASSIC,
            fox_sleep_countdown: rand::random::<u32>() as i32 % 140,
            fox_ticks_since_eaten: 0,
            more_carrot_ticks: 0,
            mooshroom_brown: false,
            mooshroom_stew_effect: None,
            mooshroom_last_lightning: None,
            skeleton_trap: false,
            skeleton_trap_time: 0,
            llama_strength,
            llama_variant,
            trader_despawn_delay: if species == Species::TraderLlama {
                47_999
            } else {
                0
            },
            guardian_attack_time: -10,
            guardian_beam: false,
            guardian_target_id: 0,
            guardian_last_target: None,
            anger_time: 0,
            axolotl_play_dead: 0,
            axolotl_air: 6000,
            in_water: false,
            has_nectar: false,
            crops_grown: 0,
            flower_target: None,
            hive_pos: None,
            enter_hive: None,
            has_stung: false,
            time_since_sting: 0,
            tropical_variant: 0,
            carried_item: None,
            item_target: None,
            item_target_id: None,
            play_ticks: 0,
            puff_state: 0,
            inflate: 0,
            deflate: 0,
            sonic_cooldown: 0,
            sonic_charge: 0,
            sonic_target: None,
            warden_anger: Vec::new(),
            knock: None,
            wounds: Vec::new(),
            strikes: Vec::new(),
            warden_highest_anger: 0,
            warden_client_anger: 0,
            warden_vibration_cooldown: 0,
            warden_recent_projectile: 0,
            warden_roar_target: None,
            warden_roar_remaining: 0,
            spell_cast: 0,
            spell_cooldown: 0,
            evoker_spell: 0,
            evoker_fang_cooldown: 0,
            evoker_wololo_cooldown: 0,
            illusioner_mirror_cooldown: 0,
            illusioner_blindness_cooldown: 0,
            illusioner_blind_target: None,
            ravager_attack_tick: 0,
            ravager_stun_tick: 0,
            ravager_roar_tick: 0,
            limited_life: 0,
            discard: false,
            offer_flower: 0,
            offer_target: None,
            antenna: None,
            dragon_phase: DRAGON_HOVERING,
            dragon_phase_time: 0,
            dragon_target: None,
            dragon_flame_count: 0,
            dragon_cycle: 0,
            dragon_node: 0,
            dragon_clockwise: true,
            dragon_crystals: 0,
            raid_leader: false,
            patrolling: false,
            patrol_leader: false,
            patrol_target: None,
            raider_wave: 0,
            raider_can_join: false,
            raider_raid_id: None,
            raider_raid_ongoing: false,
            raider_raid_lost: false,
            raider_raid_calling: false,
            raider_raid_center: None,
            raider_raid_has_leader: false,
            raider_celebrating: false,
            raid_homes: Vec::new(),
            passenger: false,
            witch_heal_cooldown: 0,
            witch_attack_time: -1,
            witch_drink_time: 0,
            witch_drink_kind: 0,
            nav: navigation_for(species),
            move_ctl: MoveControl::default(),
            move_speed: 0.0,
            zza: 0.0,
            yya: 0.0,
            jump: false,
            no_jump_delay: 0,
            xxa: 0.0,
            climbing: false,
            on_fire: false,
            effects: Vec::new(),
            villager_kind: "minecraft:plains".into(),
            villager_profession: "minecraft:none".into(),
            villager_level: 1,
            villager_xp: 0,
            villager_offers_nbt: None,
            villager_gossips_nbt: None,
            conversion_time: 0,
            conversion_starter: None,
            equipment: [None; 6],
            attrs: None,
            body_armor: None,
            sitting: false,
            chested: false,
            chest_items: [None; 15],
            drop_chances: [DEFAULT_DROP_CHANCE; 6],
            effect_speed: 1.0,
            effect_weakness: 0.0,
            swell: 0,
            swell_dir: -1,
            max_swell: 30,
            explosion_radius: 3,
            powered: false,
            ignited: false,
            using_item: None,
            cube_size: if species == Species::SulfurCube { 2 } else { 1 },
            sulfur: sulfur::State::default(),
            was_on_ground: false,
            cube: cube::CubeMove::default(),
        }
    }

    /// Скорость с поправкой детёныша зомби (`Zombie.SPEED_MODIFIER_BABY`: +50 % базы).
    pub fn speed(&self) -> f64 {
        self.attr("minecraft:movement_speed", self.base_speed()) * self.effect_speed
    }

    fn base_speed(&self) -> f64 {
        if self.species.is_cube() {
            cube::speed(self.cube_size)
        } else if self.species == Species::Horse {
            self.horse_speed
        } else if self.species == Species::Panda && self.panda_main_gene == PANDA_LAZY {
            // `Panda.setAttributes`: ленивая панда медленнее (0.07).
            0.07
        } else if self.species.is_zombie_like() && self.is_baby() {
            self.species.speed() * 1.5
        } else {
            self.species.speed()
        }
    }

    /// Значение атрибута: база вида с правками и снаряжением.
    #[inline]
    pub fn attr(&self, name: &str, base: f64) -> f64 {
        match &self.attrs {
            None => base,
            Some(a) => a.value(name, base),
        }
    }

    /// База атрибута до правок; `None` — как в реестре.
    pub fn attr_base(&self, name: &str) -> Option<f64> {
        let info = self.species.info();
        Some(match name {
            "minecraft:max_health" => f64::from(self.base_max_health()),
            "minecraft:movement_speed" => self.base_speed(),
            "minecraft:attack_damage" => f64::from(self.base_attack_damage()),
            "minecraft:follow_range" => self.species.follow_range(),
            "minecraft:armor" => info.armor,
            "minecraft:knockback_resistance" => info.knockback_resistance,
            "minecraft:step_height" => info.step_height,
            "minecraft:safe_fall_distance" => f64::from(self.species.safe_fall()),
            "minecraft:jump_strength" if self.is_equine() => self.horse_jump,
            _ => return None,
        })
    }

    pub fn is_equine(&self) -> bool {
        matches!(
            self.species,
            Species::Horse
                | Species::Donkey
                | Species::Mule
                | Species::SkeletonHorse
                | Species::Llama
                | Species::TraderLlama
        )
    }

    /// Правит атрибут (`/attribute`, плагины). Здоровье выше нового
    /// максимума срезается, как в `LivingEntity.onAttributeUpdated`.
    pub fn edit_attr(
        &mut self,
        name: &str,
        change: impl FnOnce(&mut crate::attributes::AttrState),
    ) {
        self.attrs.get_or_insert_default().edit(name, change);
        if name == "minecraft:max_health" {
            self.health = self.health.min(self.max_health());
        }
    }

    pub fn follow_range(&self) -> f64 {
        self.attr("minecraft:follow_range", self.species.follow_range())
    }

    pub fn step_height(&self) -> f64 {
        self.attr("minecraft:step_height", self.species.info().step_height)
    }

    pub fn safe_fall(&self) -> f32 {
        self.attr(
            "minecraft:safe_fall_distance",
            f64::from(self.species.safe_fall()),
        ) as f32
    }

    /// Атрибут `scale`: рамка, глаза и рост.
    fn scale(&self) -> f64 {
        self.attr("minecraft:scale", 1.0)
    }

    /// Снаряжение в порядке [`crate::attributes`]: шесть слотов и броня скакуна.
    pub fn worn(&self) -> [Option<Stack>; 7] {
        let e = &self.equipment;
        [e[0], e[1], e[2], e[3], e[4], e[5], self.body_armor]
    }

    /// `LivingEntity.actuallyHurt` до поглощения: броня, Сопротивление, чары.
    fn absorb(&self, amount: f32, src: &Source) -> f32 {
        let mut left = amount;
        if !crate::attributes::bypasses_armor(src.kind) {
            let armor = self.attr("minecraft:armor", self.species.info().armor) as f32;
            if armor > 0.0 {
                left = crate::survival::after_armor_effective(
                    left,
                    armor,
                    self.attr("minecraft:armor_toughness", 0.0) as f32,
                    crate::survival::breach_effectiveness(src.breach),
                );
            }
        }
        let id = RESISTANCE_EFFECT.load(std::sync::atomic::Ordering::Relaxed);
        if id >= 0
            && !matches!(
                src.kind,
                "minecraft:out_of_world" | "minecraft:generic_kill" | "minecraft:starve"
            )
            && let Some(level) = effect_amplifier(self, id)
        {
            left = crate::survival::resisted(left, Some(level), false);
        }
        if let Some(a) = &self.attrs
            && !matches!(src.kind, "minecraft:sonic_boom" | "minecraft:starve")
        {
            let kind = match src.kind {
                "" => "minecraft:generic",
                "poison" => "minecraft:magic",
                "melting" => "minecraft:on_fire",
                "sweep" => "minecraft:player_attack",
                kind => kind,
            };
            left = crate::enchanting::after_protection(left, a.protection(&self.worn(), kind));
        }
        left
    }

    /// `Phantom.setPhantomSize`: `Mth.clamp(size, 0, 64)`; рамка и урон
    /// пересчитываются из поля (`refreshDimensions`/`ATTACK_DAMAGE`).
    pub fn set_phantom_size(&mut self, size: i32) {
        self.phantom_size = size.clamp(0, PHANTOM_MAX_SIZE);
    }

    /// `Phantom.getDefaultDimensions`: `EntityDimensions.scale(1 + 0.15 × size)`.
    fn phantom_scale(&self) -> f64 {
        1.0 + 0.15 * f64::from(self.phantom_size)
    }

    /// Высота глаз над ногами с учётом детёныша.
    pub fn eye_height(&self) -> f64 {
        let eye = self.unscaled_eye_height();
        if self.attrs.is_none() {
            return eye;
        }
        eye * self.scale()
    }

    fn unscaled_eye_height(&self) -> f64 {
        let eye = self.species.eye_height();
        if self.species == Species::Phantom {
            return eye * self.phantom_scale();
        }
        if self.species.is_cube() {
            return eye * f64::from(self.cube_size);
        }
        if self.species == Species::Pufferfish {
            let k = match self.puff_state {
                0 => 0.5,
                1 => 0.7,
                _ => 1.0,
            };
            return eye * k;
        }
        if self.species.is_camel() {
            if self.is_baby() {
                return if self.camel_last_pose_tick < 0 {
                    0.41
                } else {
                    1.38
                };
            }
            if self.camel_last_pose_tick < 0 {
                return 0.845;
            }
        }
        if self.is_baby() && self.species != Species::Tadpole {
            eye * baby_scale(self.species)
        } else {
            eye
        }
    }

    pub fn eye(&self) -> [f64; 3] {
        [self.pos[0], self.pos[1] + self.eye_height(), self.pos[2]]
    }

    pub fn is_baby(&self) -> bool {
        self.age < 0 && self.species != Species::CamelHusk
    }

    /// `Warden.VibrationUser.getListenableEvents` (`#minecraft:warden_can_listen`):
    /// все события с ненулевой частотой, кроме взмаха крыльев (`flap`).
    pub fn warden_can_listen(event: &str) -> bool {
        crate::redstone::vibration_frequency(event) > 0 && event != "minecraft:flap"
    }

    /// `Turtle.canFallInLove`: черепаха с яйцом (`has_egg`) больше не идёт в любовь.
    pub fn can_fall_in_love(&self) -> bool {
        self.species != Species::CamelHusk
            && self.age == 0
            && self.love == 0
            && !(self.species == Species::Turtle && self.turtle_has_egg)
    }

    /// `AngerLevel.byAnger`: 0 — CALM (<40), 1 — AGITATED (40..79),
    /// 2 — ANGRY (>=80). `MAX_ANGER` = 150.
    pub fn warden_anger_level(anger: u32) -> u8 {
        if anger >= 80 {
            2
        } else if anger >= 40 {
            1
        } else {
            0
        }
    }

    pub fn warden_anger_for(&self, uuid: u128) -> u32 {
        self.warden_anger
            .iter()
            .find(|(u, _)| *u == uuid)
            .map_or(0, |(_, a)| u32::from(*a))
    }

    /// `Warden.getActiveAnger`: злость цели, а без цели — наибольшая.
    pub fn warden_active_anger(&self) -> u32 {
        match self.target {
            Some(t) => self.warden_anger_for(t),
            None => u32::from(self.warden_highest_anger),
        }
    }

    pub fn warden_anger_level_now(&self) -> u8 {
        Self::warden_anger_level(self.warden_active_anger())
    }

    /// `AngerManagement.increaseAnger`: новый уровень, не выше 150.
    pub fn warden_increase_anger(&mut self, uuid: u128, amount: u32) -> u32 {
        let amount = amount.min(150);
        let now = match self.warden_anger.iter_mut().find(|(u, _)| *u == uuid) {
            Some((_, a)) => {
                *a = (u32::from(*a) + amount).min(150) as u16;
                u32::from(*a)
            }
            None => {
                self.warden_anger.push((uuid, amount as u16));
                amount
            }
        };
        self.warden_highest_anger = self.warden_anger.iter().map(|(_, a)| *a).max().unwrap_or(0);
        now
    }

    pub fn warden_clear_anger(&mut self, uuid: u128) {
        self.warden_anger.retain(|(u, _)| *u != uuid);
        self.warden_highest_anger = self.warden_anger.iter().map(|(_, a)| *a).max().unwrap_or(0);
    }

    /// `AngerManagement.tick`: злость каждого подозреваемого падает на 1,
    /// записи с 0..=1 удаляются.
    pub fn warden_decay_anger(&mut self) {
        self.warden_anger.retain_mut(|(_, a)| {
            if *a <= 1 {
                false
            } else {
                *a -= 1;
                true
            }
        });
        self.warden_highest_anger = self.warden_anger.iter().map(|(_, a)| *a).max().unwrap_or(0);
    }

    /// `AngerManagement.Sorter`: сначала ANGRY, затем игроки, затем по убыванию.
    pub fn warden_sort_anger(&mut self, is_player: impl Fn(u128) -> bool) {
        self.warden_anger.sort_by(|(ua, aa), (ub, ab)| {
            use std::cmp::Ordering;
            let ag_a = Self::warden_anger_level(u32::from(*aa)) == 2;
            let ag_b = Self::warden_anger_level(u32::from(*ab)) == 2;
            if ag_a != ag_b {
                return if ag_a {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            let pl_a = is_player(*ua);
            let pl_b = is_player(*ub);
            if pl_a != pl_b {
                return if pl_a {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            ab.cmp(aa)
        });
        self.warden_highest_anger = self.warden_anger.iter().map(|(_, a)| *a).max().unwrap_or(0);
    }

    /// Первый подозреваемый из отсортированного списка, которого ещё можно
    /// выбрать целью (`Warden.canTargetEntity`).
    pub fn warden_top_target(&self, targetable: impl Fn(u128) -> bool) -> Option<(u128, u32)> {
        self.warden_anger
            .iter()
            .find(|(u, _)| targetable(*u))
            .map(|(u, a)| (*u, u32::from(*a)))
    }

    /// `Fox.getFlag`.
    pub fn fox_flag(&self, flag: u8) -> bool {
        self.fox_flags & flag != 0
    }

    /// `Fox.setFlag`.
    pub fn set_fox_flag(&mut self, flag: u8, on: bool) {
        if on {
            self.fox_flags |= flag;
        } else {
            self.fox_flags &= !flag;
        }
    }

    /// `Fox.aiStep`: раз в тик считает `ticksSinceEaten`, на 560–600 тиках
    /// жуёт еду в пасти, после 600 — съедает.
    pub fn fox_eat_tick(&mut self, food: bool, rnd: f64) -> FoxEat {
        if self.species != Species::Fox || self.no_ai || !self.alive() {
            return FoxEat::None;
        }
        self.fox_ticks_since_eaten = self.fox_ticks_since_eaten.saturating_add(1);
        if !food || self.target.is_some() || !self.on_ground || self.fox_flag(FOX_SLEEPING) {
            return FoxEat::None;
        }
        if self.fox_ticks_since_eaten > 600 {
            self.fox_ticks_since_eaten = 0;
            return FoxEat::Finish;
        }
        if self.fox_ticks_since_eaten > 560 && rnd < 0.1 {
            return FoxEat::Sound;
        }
        FoxEat::None
    }

    /// `Fox.trusts`.
    pub fn fox_trusts(&self, uuid: u128) -> bool {
        self.species == Species::Fox && self.fox_trusted.contains(&Some(uuid))
    }

    /// Кого защищает питомец: лиса — доверенных игроков, волк — владельца.
    pub fn protects_trusted(&self, uuid: u128) -> bool {
        match self.species {
            Species::Fox => self.fox_trusts(uuid),
            Species::Wolf => self.tamed && self.owner == Some(uuid),
            _ => false,
        }
    }

    /// `PiglinAi.wantsToPickup`: золотой слиток подбирается только взрослым
    /// пиглином с пустой левой рукой, не во время любования и не при
    /// заблокированном любовании с активной целью боя.
    pub fn piglin_wants_item(&self, item: &str) -> bool {
        self.species == Species::Piglin
            && self.alive()
            && !self.is_baby()
            && item == "minecraft:gold_ingot"
            && self.item(1).is_none()
            && self.piglin_admiring == 0
            && !(self.piglin_admiring_disabled > 0 && self.target.is_some())
    }

    /// `Fox.addTrustedEntity`: не больше двух, старые вытесняются.
    pub fn fox_trust(&mut self, uuid: u128) {
        if self.species != Species::Fox || self.fox_trusted.contains(&Some(uuid)) {
            return;
        }
        self.fox_trusted = [Some(uuid), self.fox_trusted[0]];
    }

    /// `Panda.getFlag`.
    pub fn panda_flag(&self, flag: u8) -> bool {
        self.panda_flags & flag != 0
    }

    /// `Panda.setFlag`.
    pub fn set_panda_flag(&mut self, flag: u8, on: bool) {
        if on {
            self.panda_flags |= flag;
        } else {
            self.panda_flags &= !flag;
        }
    }

    /// `Panda.canPerformAction`: сидеть/лежать/кататься/есть нельзя.
    pub fn panda_can_act(&self) -> bool {
        !self.panda_flag(PANDA_SITTING)
            && !self.panda_flag(PANDA_ON_BACK)
            && !self.panda_flag(PANDA_ROLLING)
            && self.panda_eat <= 0
    }

    /// `Mob.setSpeed`: скорость и ход вперёд.
    pub fn set_speed(&mut self, s: f32) {
        self.move_speed = f64::from(s);
        self.zza = f64::from(s);
    }

    /// Бежит ли в панике (`PanicGoal.isRunning`, `Mob.isPanicking`).
    pub fn panicking(&self) -> bool {
        self.goals
            .running(|g| matches!(g, goals::Goal::Panic { .. }))
    }

    /// `TransportItemsBetweenContainers.canStillUse`: поведение транспорта
    /// голема активно, когда нет памяти кулдауна, моб не паникует и не на
    /// поводке.
    pub fn transport_active(&self) -> bool {
        self.transport_cooldown.is_none() && !self.panicking() && self.leash.is_none()
    }

    /// Сородич для соседей по тику ([`goals::Kin`]).
    pub fn kin(&self, id: i32) -> Kin {
        Kin {
            id,
            species: self.species,
            pos: self.pos,
            age: self.age,
            in_love: self.love > 0,
            panicking: self.panicking(),
            tamed: self.tamed,
            leashed: self.leash.is_some(),
            caravan_head: self.caravan_head,
            caravan_tail: self.caravan_tail.is_some(),
            armadillo_scared: self.species == Species::Armadillo
                && self.armadillo_state == ARMADILLO_SCARED,
            hunted_recently: self.piglin_hunted_recently > 0,
        }
    }

    /// `LivingEntity.DATA_HEALTH_ID`: у кристалла Края на этом месте другое
    /// поле, и клиент от чужого типа отключился бы.
    pub fn synced_health(&self) -> Option<f32> {
        (self.species != Species::EndCrystal).then_some(self.health)
    }

    pub fn alive(&self) -> bool {
        self.death_time == 0 && self.health > 0.0
    }

    /// Ширина и высота с учётом детёныша (`getScale` 0.5).
    pub fn size(&self) -> (f64, f64) {
        let (w, h) = self.unscaled_size();
        if self.attrs.is_none() {
            return (w, h);
        }
        let k = self.scale();
        (w * k, h * k)
    }

    fn unscaled_size(&self) -> (f64, f64) {
        let (w, h) = self.species.size();
        if self.species == Species::Phantom {
            let k = self.phantom_scale();
            return (w * k, h * k);
        }
        if self.species.is_cube() {
            let k = f64::from(self.cube_size);
            return (w * k, h * k);
        }
        if self.species == Species::Pufferfish {
            // `Pufferfish.getDefaultDimensions`: масштаб 0.5/0.7/1.0 по `puffState`.
            let k = match self.puff_state {
                0 => 0.5,
                1 => 0.7,
                _ => 1.0,
            };
            return (w * k, h * k);
        }
        if self.species.is_camel() {
            // `Camel.getDefaultDimensions`: детёныш 0.95×1.4, сидящий
            // взрослый ниже на 1.43 блока.
            if self.is_baby() {
                return if self.camel_last_pose_tick < 0 {
                    (0.95, 0.425)
                } else {
                    (0.95, 1.4)
                };
            }
            if self.camel_last_pose_tick < 0 {
                return (w, h - 1.43);
            }
        }
        if self.is_baby() && self.species != Species::Tadpole {
            let k = baby_scale(self.species);
            (w * k, h * k)
        } else if self.species == Species::Shulker && self.shulker_attach == 0 {
            // `Shulker.getDefaultDimensions`: у крепления DOWN рамка растёт
            // вверх на `1 + currentPeekAmount`.
            (w, h * (1.0 + f64::from(self.shulker_peek_amount)))
        } else {
            (w, h)
        }
    }

    /// Атрибут `max_health`: у слизня — квадрат размера (`setSize`), у
    /// серного куба — `4 × размер`.
    pub fn max_health(&self) -> f32 {
        let base = self.base_max_health();
        match &self.attrs {
            None => base,
            Some(a) => a.value("minecraft:max_health", f64::from(base)) as f32,
        }
    }

    fn base_max_health(&self) -> f32 {
        if self.species == Species::SulfurCube {
            (4 * self.cube_size) as f32
        } else if self.species.is_cube() {
            (self.cube_size * self.cube_size) as f32
        } else if matches!(
            self.species,
            Species::Horse
                | Species::Donkey
                | Species::Mule
                | Species::SkeletonHorse
                | Species::Llama
                | Species::TraderLlama
        ) {
            self.horse_health
        } else if self.species == Species::Panda && self.panda_main_gene == PANDA_WEAK {
            // `Panda.setAttributes`: слабая панда — 10 HP вместо 20.
            10.0
        } else {
            self.species.max_health()
        }
    }

    /// Атрибут `attack_damage`: у слизня — размер, у серного куба — 0
    /// (`canDealDamage` false).
    pub fn attack_damage(&self) -> f32 {
        if self.species == Species::SulfurCube {
            return 0.0;
        }
        let base = self.base_attack_damage();
        let value = match &self.attrs {
            None => base,
            Some(a) => a.value("minecraft:attack_damage", f64::from(base)) as f32,
        };
        (value - self.effect_weakness).max(0.0)
    }

    pub fn base_attack_damage(&self) -> f32 {
        if self.species == Species::Phantom {
            // `Phantom.updatePhantomSizeInfo`: `ATTACK_DAMAGE = 6 + size`.
            6.0 + self.phantom_size as f32
        } else if self.species.is_cube() {
            self.cube_size as f32
        } else {
            self.species.attack_damage()
        }
    }

    /// `LivingEntity.setItemSlot` по индексу [`EQUIPMENT_SLOTS`].
    pub fn set_item(&mut self, slot: usize, item: Option<Stack>) {
        if let Some(s) = self.equipment.get_mut(slot) {
            *s = item.filter(|s| s.count > 0);
        }
    }

    pub fn item(&self, slot: usize) -> Option<Stack> {
        self.equipment.get(slot).copied().flatten()
    }

    /// `DropChances.byEquipment`.
    pub fn drop_chance(&self, slot: usize) -> f32 {
        self.drop_chances
            .get(slot)
            .copied()
            .unwrap_or(DEFAULT_DROP_CHANCE)
    }

    /// `LivingEntity.addEffect`: сильнее — заменяет, равный — продлевает.
    pub fn add_effect(&mut self, effect: crate::survival::Effect) {
        // `AbstractNautilus.canBeAffected`: иммунитет к яду у обоих видов.
        if self.species.is_nautilus()
            && POISON_EFFECT.load(std::sync::atomic::Ordering::Relaxed) == effect.id
        {
            return;
        }
        if let Some(old) = self.effects.iter_mut().find(|e| e.id == effect.id) {
            if effect.amplifier > old.amplifier
                || (effect.amplifier == old.amplifier && effect.duration > old.duration)
            {
                *old = effect;
            }
        } else {
            self.effects.push(effect);
        }
    }

    pub fn has_effect(&self, id: i32) -> bool {
        self.effects.iter().any(|e| e.id == id)
    }

    /// `LivingEntity.tickEffects`: лечение, яд, иссушение и истечение срока.
    pub fn tick_effects(
        &mut self,
        kinds: crate::survival::EffectKinds,
    ) -> crate::survival::EffectTick {
        use crate::survival::effect_due;
        let mut out = crate::survival::EffectTick::default();
        let mut gone = Vec::new();
        for e in &mut self.effects {
            if kinds.regeneration == Some(e.id) && effect_due(e.duration, e.age, 50, e.amplifier) {
                out.heal += 1.0;
            }
            if kinds.poison == Some(e.id) && effect_due(e.duration, e.age, 25, e.amplifier) {
                out.poison = true;
            }
            if kinds.wither == Some(e.id) && effect_due(e.duration, e.age, 40, e.amplifier) {
                out.wither = true;
            }
            if e.duration < 0 {
                e.age = e.age.wrapping_add(1);
            } else if e.duration > 0 {
                if e.duration == 1 {
                    gone.push(*e);
                }
                e.duration -= 1;
            }
        }
        if !gone.is_empty() {
            self.effects.retain(|e| e.duration != 0);
        }
        // Атрибуты движения и урона: `add_multiplied_total` +20%/−15%,
        // `Weakness` — `add_value` −4 за уровень, `Strength` — +3.
        let mut factor = 1.0;
        let mut weak = 0.0f32;
        for e in &self.effects {
            let level = f64::from(e.amplifier) + 1.0;
            if kinds.speed == Some(e.id) {
                factor += 0.2 * level;
            }
            if kinds.slowness == Some(e.id) {
                factor -= 0.15 * level;
            }
            if kinds.weakness == Some(e.id) {
                weak += 4.0 * level as f32;
            }
            if kinds.strength == Some(e.id) {
                weak -= 3.0 * level as f32;
            }
        }
        self.effect_speed = factor.max(0.0);
        self.effect_weakness = weak;
        out.expired = gone;
        out
    }

    /// Опыт за убийство игроком: у слизня `xpReward` = размер, у серного
    /// куба 0 у детёныша и `1 + nextInt(2)` у взрослого.
    pub fn xp(&self, r: f64) -> i32 {
        if self.species == Species::SulfurCube {
            if self.is_baby() {
                0
            } else {
                1 + i32::from(r >= 0.5)
            }
        } else if self.species.is_cube() {
            self.cube_size
        } else if self.species == Species::Chicken && self.chicken_jockey {
            // `Chicken.getBaseExperienceReward`: курица-наездник даёт 10.
            10
        } else {
            self.species.xp(self.is_baby(), r)
        }
    }

    /// `Chicken.aiStep`: взрослая курица несёт яйцо, если не наездник.
    pub fn chicken_lays_egg(&self) -> bool {
        self.species == Species::Chicken && !self.is_baby() && !self.chicken_jockey
    }

    fn next_egg_time() -> i32 {
        rand::Rng::gen_range(&mut rand::thread_rng(), 6000..12000)
    }

    pub(crate) fn tick_chicken_egg(&mut self) -> Option<&'static str> {
        if !self.chicken_lays_egg() {
            return None;
        }
        self.egg_time = self.egg_time.wrapping_sub(1);
        if self.egg_time > 0 {
            return None;
        }
        self.egg_time = Self::next_egg_time();
        // `gameplay/chicken_lay`: три альтернативы по `minecraft:chicken/variant`.
        Some(match self.chicken_variant {
            CHICKEN_VARIANT_COLD => "minecraft:blue_egg",
            CHICKEN_VARIANT_WARM => "minecraft:brown_egg",
            CHICKEN_VARIANT_TEMPERATE => "minecraft:egg",
            _ => return None,
        })
    }

    /// `Mob.getSoundVolume`: у слизня 0.4 × размер.
    pub fn volume(&self) -> f32 {
        if self.species.is_cube() {
            0.4 * self.cube_size as f32
        } else {
            self.species.volume()
        }
    }

    /// Звук `kind` (`hurt`, `death`): у маленького слизня — `<kind>_small`.
    pub fn sound(&self, kind: &str) -> String {
        if self.silent {
            // Пустое имя звука не найдётся в реестре: пакета не будет.
            return String::new();
        }
        if self.species.is_nautilus() {
            let prefix = if self.is_baby() {
                "minecraft:entity.baby_nautilus"
            } else {
                self.species.sound()
            };
            let land = !self.eye_in_water
                && matches!(kind, "ambient" | "hurt" | "death" | "dash" | "dash_ready");
            return format!("{prefix}.{kind}{}", if land { "_land" } else { "" });
        }
        // `Cat`: звуковой вариант (`classic`/`royal`), у котят `baby_cat`.
        // `Cat.getAmbientSound` выбирает purr/purreow/ambient/stray_ambient.
        if self.species == Species::Cat {
            let kind = if kind == "ambient" {
                cat_ambient_kind(self.tamed, self.love > 0, rand::random::<u32>())
            } else {
                kind
            };
            return cat_sound_name(self.cat_sound_variant, self.is_baby(), kind);
        }
        // `Wolf`: звуковой вариант; у котят `baby_wolf`, взрослый шаг общий.
        if self.species == Species::Wolf {
            return wolf_sound_name(self.wolf_sound_variant, self.is_baby(), kind);
        }
        // `Cow`/`Pig`/`Chicken`: звук зависит от звукового варианта и возраста.
        if self.species == Species::Cow {
            return cow_sound_name(self.cow_sound_variant, self.is_baby(), kind);
        }
        if self.species == Species::Pig {
            return pig_sound_name(self.pig_sound_variant, self.is_baby(), kind);
        }
        if self.species == Species::Chicken {
            return chicken_sound_name(self.chicken_sound_variant, self.is_baby(), kind);
        }
        if self.species == Species::Turtle {
            return match kind {
                "hurt" if self.is_baby() => "minecraft:entity.turtle.hurt_baby".to_owned(),
                "death" if self.is_baby() => "minecraft:entity.turtle.death_baby".to_owned(),
                "step" if self.is_baby() => "minecraft:entity.turtle.shamble_baby".to_owned(),
                "step" => "minecraft:entity.turtle.shamble".to_owned(),
                "swim" => "minecraft:entity.turtle.swim".to_owned(),
                "ambient" => "minecraft:entity.turtle.ambient_land".to_owned(),
                _ => format!("{}.{kind}", self.species.sound()),
            };
        }
        // `Warden.getAmbientSound`: звук зависит от `AngerLevel`; в рыке
        // ambient не подаётся (`getAmbientSound() == null`).
        if self.species == Species::Warden && kind == "ambient" {
            return match Self::warden_anger_level(self.warden_active_anger()) {
                0 => "minecraft:entity.warden.ambient".to_owned(),
                1 => "minecraft:entity.warden.agitated".to_owned(),
                _ => "minecraft:entity.warden.angry".to_owned(),
            };
        }
        // `Panda.getAmbientSound`: у aggressive/worried свои ambient-звуки.
        // `Illusioner.getCelebrateSound`: праздник звучит как ambient.
        if self.species == Species::Illusioner && kind == "celebrate" {
            return "minecraft:entity.illusioner.ambient".to_owned();
        }
        if self.species == Species::Panda && kind == "ambient" {
            return match self.panda_main_gene {
                PANDA_AGGRESSIVE => "minecraft:entity.panda.aggressive_ambient".to_owned(),
                PANDA_WORRIED => "minecraft:entity.panda.worried_ambient".to_owned(),
                _ => "minecraft:entity.panda.ambient".to_owned(),
            };
        }
        // `Goat.getAmbientSound`/`getHurtSound`/`getDeathSound`/`getEatingSound`:
        // у крикуна своя ветка `entity.goat.screaming.*`.
        if self.species == Species::Goat && self.goat_screaming {
            return format!("minecraft:entity.goat.screaming.{kind}");
        }
        if self.species == Species::CopperGolem {
            // `CopperGolemOxidationLevels`: у weathered/oxidized свои звуки.
            let base = match self.weather_state {
                WeatherState::Weathered => "minecraft:entity.copper_golem_weathered",
                WeatherState::Oxidized => "minecraft:entity.copper_golem_oxidized",
                _ => "minecraft:entity.copper_golem",
            };
            return format!("{base}.{kind}");
        }
        if self.species == Species::SulfurCube {
            if self.cube_size <= 1 {
                return format!("minecraft:entity.small_sulfur_cube.{kind}");
            }
            if kind == "squish" && self.body_armor.is_some() {
                return "minecraft:entity.sulfur_cube.bounce".into();
            }
        }
        if self.species.is_cube() && self.cube_size <= 1 {
            format!("{}.{kind}_small", self.species.sound())
        } else {
            format!("{}.{kind}", self.species.sound())
        }
    }

    /// Звук поедания (`playEatingSound`): у части видов свой звук/громкость/pitch.
    pub fn eat_sound(&self) -> (String, f32, f32) {
        match self.species {
            Species::Pig => (self.sound("eat"), 1.0, 1.0),
            Species::Frog => ("minecraft:entity.frog.eat".to_owned(), 2.0, 1.0),
            Species::Fox => ("minecraft:entity.fox.eat".to_owned(), 1.0, 1.0),
            Species::Armadillo => ("minecraft:entity.armadillo.eat".to_owned(), 1.0, 1.0),
            Species::Goat => (
                if self.goat_screaming {
                    "minecraft:entity.goat.screaming.eat".to_owned()
                } else {
                    "minecraft:entity.goat.eat".to_owned()
                },
                1.0,
                0.8 + rand::random::<f32>() * 0.4,
            ),
            Species::Sniffer => (
                "minecraft:entity.sniffer.eat".to_owned(),
                1.0,
                0.8 + rand::random::<f32>() * 0.4,
            ),
            _ => ("minecraft:entity.generic.eat".to_owned(), 1.0, 1.0),
        }
    }

    /// Серный куб с предметом в теле (`hasBodyItem`).
    pub fn sulfur_filled(&self) -> bool {
        self.species == Species::SulfurCube && self.body_armor.is_some()
    }

    /// `SulfurCube.canPickUpLoot` + `canHoldItem`: взрослый без тела.
    pub fn sulfur_can_pick_up(&self) -> bool {
        self.species == Species::SulfurCube && self.body_armor.is_none() && !self.is_baby()
    }

    /// `SulfurCubeMobMoveControl` при занятом теле и `setSpeed(0)`.
    pub fn sulfur_stop(&mut self) {
        self.zza = 0.0;
        self.xxa = 0.0;
        self.nav.stop();
        self.move_ctl.op = path::MoveOp::Wait;
        self.move_ctl.speed = 0.0;
        self.move_speed = 0.0;
    }

    /// `SulfurCube.knockback` с учётом архетипа; сейчас базовая версия.
    pub fn sulfur_hit(
        &mut self,
        from: [f64; 3],
        _attacker: Option<u128>,
        amount: f32,
        knockback_power: f64,
    ) {
        let _ = amount;
        if self.sulfur_filled() {
            let xd = from[0] - self.pos[0];
            let zd = from[2] - self.pos[2];
            sulfur::knockback_with_body(
                self,
                0.4,
                xd,
                zd,
                None,
                None,
                Some(from),
                knockback_power,
                false,
            );
        }
    }

    /// `AbstractCubeMob.setSize`: размер 1..127, здоровье не выше нового
    /// максимума, `heal` — полное. Серный куб при `heal` и размере 1
    /// становится детёнышем.
    pub fn set_size(&mut self, size: i32, heal: bool) {
        self.cube_size = size.clamp(1, 127);
        if self.species == Species::SulfurCube && heal && size == 1 && !self.is_baby() {
            self.age = BABY_AGE;
        }
        let max = self.max_health();
        self.health = if heal { max } else { self.health.min(max) };
    }

    /// Попадает ли луч в рамку моба (для подбора цели по ближайшему).
    pub fn contains(&self, p: [f64; 3]) -> bool {
        let (w, h) = self.size();
        (p[0] - self.pos[0]).abs() <= w / 2.0
            && (p[2] - self.pos[2]).abs() <= w / 2.0
            && p[1] >= self.pos[1]
            && p[1] <= self.pos[1] + h
    }
}

/// Мир для моба: коробки коллизии блока (`getCollisionShape`, в долях блока
/// `x0 y0 z0 x1 y1 z1`) и вода ли в нём.
///
/// У замыкания формы два независимых времени жизни: `'s` — сама ссылка на
/// замыкание, `'r` — возвращаемый срез. Слить их в одно нельзя: замыкание
/// обычно возвращает `&'static` (готовые константы форм), и тогда требование
/// «ссылка живёт столько же» запрещало бы брать замыкание из локальной
/// переменной.
pub struct World<'a, 's, 'r> {
    pub shape: &'s dyn Fn([i32; 3]) -> &'r [[f64; 6]],
    pub water: &'a dyn Fn([i32; 3]) -> bool,
    /// Клетки для поиска пути; `None` — по форме и воде ([`path::cell`]).
    pub cell: Option<&'a dyn Fn([i32; 3]) -> path::Cell>,
    /// Трава и яркость клетки для прогулок и еды овцы; `None` — яркость 0.5
    /// и травы нет.
    pub info: Option<&'a dyn Fn([i32; 3]) -> CellInfo>,
    /// Нижняя граница мира.
    pub min_y: i32,
}

/// Полный куб.
pub const FULL: &[[f64; 6]] = &[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];

/// `maxUpStep` сухопутных мобов.
const STEP: f64 = 0.6;

/// Окружение для ИИ.
///
/// `players` — все игроки мира (на них смотрят), `prey` — те, кого можно
/// атаковать (не в творческом и не наблюдатели), `tempters` — ноги игроков с
/// едой этого вида в руке (отфильтрованы сервером раз на вид за тик, а не на
/// моба), `kin` — животные рядом для пар и детёнышей, `sight` — прямая
/// видимость между двумя точками (`Sensing.hasLineOfSight`, луч `COLLIDER`).
/// Предмет-сущность на земле для целей моба (`FoxSearchForItemsGoal`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundItem {
    pub id: i32,
    pub pos: [f64; 3],
    pub item: i32,
    pub count: i32,
    pub pickup_delay: u32,
    /// Белое знамя с именем `block.minecraft.ominous_banner` (капитан рейда).
    pub ominous_banner: bool,
    /// `SulfurCube.isSwallowableItem`: предмет входит в
    /// `#minecraft:sulfur_cube_swallowable`.
    pub swallowable: bool,
}

/// `Fox.DefendTrustedTargetGoal`: доверенный игрок и его недавний обидчик.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrustedHurt {
    pub trusted: u128,
    pub attacker: Prey,
    pub at: i64,
}

pub struct Senses<'a> {
    pub players: &'a [Prey],
    pub rand: &'a mut dyn FnMut() -> f64,
    pub prey: &'a [Prey],
    /// `ActiveEffects`: эффект действия зелья на мобе.
    pub tempters: &'a [Temper],
    pub kin: &'a [Kin],
    /// Предметы на земле рядом с мобом (`Fox.FoxSearchForItemsGoal`).
    pub items: &'a [GroundItem],
    /// Недавние обидчики доверенных игроков (`Fox.DefendTrustedTargetGoal`).
    pub trusted_hurts: &'a [TrustedHurt],
    pub sight: &'a dyn Fn([f64; 3], [f64; 3]) -> bool,
    /// Сложность (`Difficulty.getId`): глубина падения с целью.
    pub difficulty: u8,
    /// Id сущности: чётность полного прохода селекторов.
    pub entity_id: i32,
    /// `Level.isBrightOutside`: день без грозы (`skyDarken < 4`).
    pub bright_outside: bool,
    /// `GameRules.MOB_GRIEFING`: ломание дверей.
    pub mob_griefing: bool,
    /// Уровень `minecraft:jump_boost` из `LivingEntity.getJumpBoostPower`.
    pub jump_boost: Option<u8>,
    /// Живые сущности для `NautilusAi.findNearestValidAttackTarget` и `ChargeAttack`.
    pub nautilus_targets: &'a [NautilusTarget],
    /// Команда моба (`Mob.getTeam()` / `isAlliedTo`) для защитной цели шалкера.
    pub team: Option<TeamView<'a>>,
}

/// Снимок команды для `ShulkerDefenseAttackGoal`: имя моба в таблице команд —
/// его UUID строкой (`Entity.getScoreboardName`).
#[derive(Clone, Copy, Debug)]
pub struct TeamView<'a> {
    pub board: &'a crate::play::commands::team::Board,
    pub member: &'a str,
}

impl TeamView<'_> {
    pub fn has_team(&self) -> bool {
        self.board.team_of(self.member).is_some()
    }

    pub fn allied(&self, uuid: u128) -> bool {
        self.board
            .allied(self.member, &uuid::Uuid::from_u128(uuid).to_string())
    }
}

/// Вид приманки: обычная еда вида или проглатываемый предмет серного куба.
pub const TEMPER_FOOD: u8 = 0;
pub const TEMPER_SWALLOW: u8 = 1;

/// Игрок с едой в руке: позиция и поворот (для `TemptGoal.canScare`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Temper {
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    /// 0 — еда (`#sulfur_cube_food`), 1 — проглатываемый предмет.
    pub kind: u8,
}

/// Вид цели в списке `Senses::prey`: `NearestOfKind` фильтрует по нему.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreyKind {
    Player,
    Villager,
    IronGolem,
    Hoglin,
    Other,
    /// `Vindicator` Johnnny: любая живая цель.
    Any,
    /// `ShulkerDefenseAttackGoal`: враждебный моб (`Enemy`), не из своей команды.
    Enemy,
}

/// Игрок, которого монстр может выбрать целью.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prey {
    pub uuid: u128,
    /// Ноги.
    pub pos: [f64; 3],
    /// `Player.isSwimming`: плывёт (для Dolphin's Grace).
    pub swimming: bool,
    /// `PiglinAi.isWearingSafeArmor`: на игроке есть золотая броня.
    pub gold: bool,
    /// `Player.isSprinting`: спринт (броненосец пугается).
    pub sprinting: bool,
    /// Кто это: игрок, житель, железный голем или прочий моб.
    pub kind: PreyKind,
}

/// Номер предмета `minecraft:crossbow` в реестре сервера (`-1` — неизвестен):
/// целям нужно отличать арбалет в руке от другого оружия.
static CROSSBOW_ITEM: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

pub fn set_crossbow_item(id: Option<i32>) {
    CROSSBOW_ITEM.store(id.unwrap_or(-1), std::sync::atomic::Ordering::Relaxed);
}

/// `Mob.isHolding(Items.CROSSBOW)` (главная рука).
pub fn holds_crossbow(m: &Mob) -> bool {
    let id = CROSSBOW_ITEM.load(std::sync::atomic::Ordering::Relaxed);
    id >= 0 && m.equipment[0].is_some_and(|s| s.item == id)
}

impl Prey {
    pub fn eye(&self) -> [f64; 3] {
        [self.pos[0], self.pos[1] + PLAYER_EYE, self.pos[2]]
    }
}

/// Видно всё: мирным мобам луч не нужен.
pub fn always_visible(_: [f64; 3], _: [f64; 3]) -> bool {
    true
}

/// Рамка моба, раздутая на досягаемость, задевает рамку игрока
/// (`Mob.isWithinMeleeAttackRange`: `getAttackBoundingBox().intersects(getHitbox())`).
pub fn in_reach(m: &Mob, p: &Prey) -> bool {
    let (w, h) = m.size();
    let half = w / 2.0 + ATTACK_REACH;
    let ph = PLAYER_SIZE.0 / 2.0;
    (m.pos[0] - p.pos[0]).abs() < half + ph
        && (m.pos[2] - p.pos[2]).abs() < half + ph
        && m.pos[1] < p.pos[1] + PLAYER_SIZE.1
        && p.pos[1] < m.pos[1] + h
}

const EPS: f64 = 1e-7;

/// Есть ли хоть одна коробка в области `lo..hi` — [`colliders_into`] без
/// списка: выход на первой (поиск пути спрашивает только «пусто ли»).
fn any_collider(lo: [f64; 3], hi: [f64; 3], w: &World) -> bool {
    let r = |v: f64| (v - EPS).floor() as i32;
    for x in r(lo[0])..=r(hi[0] + 2.0 * EPS) {
        for y in r(lo[1]) - 1..=r(hi[1] + 2.0 * EPS) {
            for z in r(lo[2])..=r(hi[2] + 2.0 * EPS) {
                for b in (w.shape)([x, y, z]) {
                    if b[3] + x as f64 > lo[0]
                        && b[0] + (x as f64) < hi[0]
                        && b[4] + y as f64 > lo[1]
                        && b[1] + (y as f64) < hi[1]
                        && b[5] + z as f64 > lo[2]
                        && b[2] + (z as f64) < hi[2]
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Коробки блоков, задевающих область `lo..hi`, в мировых координатах, в
/// готовый буфер (он очищается): без аллокации на каждый шаг моба. Снизу
/// берётся лишний слой: забор и стена выше своего блока.
fn colliders_into(lo: [f64; 3], hi: [f64; 3], w: &World, out: &mut Vec<[f64; 6]>) {
    out.clear();
    let r = |v: f64| (v - EPS).floor() as i32;
    for x in r(lo[0])..=r(hi[0] + 2.0 * EPS) {
        for y in r(lo[1]) - 1..=r(hi[1] + 2.0 * EPS) {
            for z in r(lo[2])..=r(hi[2] + 2.0 * EPS) {
                for b in (w.shape)([x, y, z]) {
                    let a = [
                        b[0] + x as f64,
                        b[1] + y as f64,
                        b[2] + z as f64,
                        b[3] + x as f64,
                        b[4] + y as f64,
                        b[5] + z as f64,
                    ];
                    if a[3] > lo[0]
                        && a[0] < hi[0]
                        && a[4] > lo[1]
                        && a[1] < hi[1]
                        && a[5] > lo[2]
                        && a[2] < hi[2]
                    {
                        out.push(a);
                    }
                }
            }
        }
    }
}

/// Буферы `collide_move` (thread-local, переиспользуются).
type CollideScratch = (Vec<[f64; 6]>, Vec<[f64; 6]>, Vec<f32>);

thread_local! {
    static COLLIDE_SCRATCH: std::cell::RefCell<CollideScratch> =
        const { std::cell::RefCell::new((Vec::new(), Vec::new(), Vec::new())) };
}

/// `Shapes.collide`: сколько коробка `lo..hi` пройдёт по оси `axis` на `d`.
fn collide(lo: [f64; 3], hi: [f64; 3], axis: usize, mut d: f64, boxes: &[[f64; 6]]) -> f64 {
    if d == 0.0 {
        return 0.0;
    }
    let (o1, o2) = ((axis + 1) % 3, (axis + 2) % 3);
    for b in boxes {
        let overlaps = |o: usize| b[o + 3] - EPS > lo[o] && b[o] + EPS < hi[o];
        if !overlaps(o1) || !overlaps(o2) {
            continue;
        }
        if d > 0.0 && b[axis] >= hi[axis] - EPS {
            d = d.min(b[axis] - hi[axis]);
        } else if d < 0.0 && b[axis + 3] <= lo[axis] + EPS {
            d = d.max(b[axis + 3] - lo[axis]);
        }
    }
    d
}

/// `Entity.collideWithShapes`: оси по `Direction.axisStepOrder` — Y, затем
/// большая из X и Z.
fn collide_all(lo: [f64; 3], hi: [f64; 3], mv: [f64; 3], boxes: &[[f64; 6]]) -> [f64; 3] {
    let order = if mv[0].abs() < mv[2].abs() {
        [1, 2, 0]
    } else {
        [1, 0, 2]
    };
    let mut done = [0.0; 3];
    for axis in order {
        let l = [lo[0] + done[0], lo[1] + done[1], lo[2] + done[2]];
        let h = [hi[0] + done[0], hi[1] + done[1], hi[2] + done[2]];
        done[axis] = collide(l, h, axis, mv[axis], boxes);
    }
    done
}

/// `Entity.collide` с подъёмом на ступень `step`.
fn collide_move(
    pos: [f64; 3],
    half: f64,
    h: f64,
    mv: [f64; 3],
    on_ground: bool,
    step: f64,
    w: &World,
) -> [f64; 3] {
    COLLIDE_SCRATCH.with(|scratch| {
        let mut scratch = scratch.borrow_mut();
        let (first, boxes, heights) = &mut *scratch;
        collide_move_in(pos, half, h, mv, on_ground, step, w, first, boxes, heights)
    })
}

/// Тело [`collide_move`] с буферами вызывающего.
#[allow(clippy::too_many_arguments)]
fn collide_move_in(
    pos: [f64; 3],
    half: f64,
    h: f64,
    mv: [f64; 3],
    on_ground: bool,
    step: f64,
    w: &World,
    first: &mut Vec<[f64; 6]>,
    boxes: &mut Vec<[f64; 6]>,
    heights: &mut Vec<f32>,
) -> [f64; 3] {
    let lo = [pos[0] - half, pos[1], pos[2] - half];
    let hi = [pos[0] + half, pos[1] + h, pos[2] + half];
    let span = |a: [f64; 3], b: [f64; 3], m: [f64; 3]| {
        let l = [
            a[0] + m[0].min(0.0),
            a[1] + m[1].min(0.0),
            a[2] + m[2].min(0.0),
        ];
        let u = [
            b[0] + m[0].max(0.0),
            b[1] + m[1].max(0.0),
            b[2] + m[2].max(0.0),
        ];
        (l, u)
    };
    let (l, u) = span(lo, hi, mv);
    colliders_into(l, u, w, first);
    let got = collide_all(lo, hi, mv, first);
    let landed = got[1] != mv[1] && mv[1] < 0.0;
    if step <= 0.0 || !(landed || on_ground) || (got[0] == mv[0] && got[2] == mv[2]) {
        return got;
    }
    let shift = if landed { got[1] } else { 0.0 };
    let glo = [lo[0], lo[1] + shift, lo[2]];
    let ghi = [hi[0], hi[1] + shift, hi[2]];
    let (mut l, u) = span(glo, ghi, [mv[0], step, mv[2]]);
    if !landed {
        l[1] -= 1.0e-5f32 as f64;
    }
    colliders_into(l, u, w, boxes);
    // `collectCandidateStepUpHeights`: верхние и нижние грани коробок от пола.
    let skip = got[1] as f32;
    heights.clear();
    for b in boxes.iter() {
        for y in [b[1], b[4]] {
            let rel = (y - glo[1]) as f32;
            if rel >= 0.0 && rel != skip && rel as f64 <= step && !heights.contains(&rel) {
                heights.push(rel);
            }
        }
    }
    heights.sort_by(f32::total_cmp);
    let flat = got[0] * got[0] + got[2] * got[2];
    for &h in heights.iter() {
        let up = collide_all(glo, ghi, [mv[0], h as f64, mv[2]], boxes);
        if up[0] * up[0] + up[2] * up[2] > flat {
            return [up[0], up[1] + shift, up[2]];
        }
    }
    got
}

/// `LivingEntity.getFrictionInfluencedSpeed`: на обычном блоке (`friction` 0.6,
/// `friction_modifier` 1.0 → `f = 0.6`) это `speed * 0.216 / f³`, то есть `speed`.
/// На скользком блоке (лёд, `f` больше 0.6) скорость выше.
fn friction_speed(speed: f64, friction: f64) -> f64 {
    if friction > 0.6 {
        speed * 0.21600002 / (friction * friction * friction)
    } else {
        speed
    }
}

/// Поза бриза вне стрельбы: `BreezeAi.SlideToTargetSink` скользит, пока у
/// навигации есть путь (`Slide.checkExtraStartConditions`: на земле и не в
/// воде), в воздухе — `LONG_JUMPING`, иначе `STANDING`.
pub fn breeze_pose(on_ground: bool, in_water: bool, path_done: bool) -> u8 {
    if !on_ground {
        POSE_LONG_JUMPING
    } else if !in_water && !path_done {
        POSE_SLIDING
    } else {
        POSE_STANDING
    }
}

fn in_water(m: &Mob, w: &World) -> bool {
    (w.water)([
        m.pos[0].floor() as i32,
        (m.pos[1] + 0.1).floor() as i32,
        m.pos[2].floor() as i32,
    ])
}

/// `AbstractNautilus.canBeAffected` → `MobEffects.POISON`: эффект задаётся при
/// загрузке реестра, чтобы не сравнивать имя при каждом `add_effect`.
static POISON_EFFECT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
static SPEED_EFFECT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
static RESISTANCE_EFFECT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
static SLOWNESS_EFFECT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

pub fn set_poison_effect(id: Option<i32>) {
    POISON_EFFECT.store(id.unwrap_or(-1), std::sync::atomic::Ordering::Relaxed);
}

/// Id `resistance`: сопротивление мобов урону.
pub fn set_resistance_effect(id: Option<i32>) {
    RESISTANCE_EFFECT.store(id.unwrap_or(-1), std::sync::atomic::Ordering::Relaxed);
}

/// Ids `speed`/`slowness` для `ChargeAttack.dealKnockBack`.
pub fn set_movement_effects(speed: Option<i32>, slowness: Option<i32>) {
    SPEED_EFFECT.store(speed.unwrap_or(-1), std::sync::atomic::Ordering::Relaxed);
    SLOWNESS_EFFECT.store(slowness.unwrap_or(-1), std::sync::atomic::Ordering::Relaxed);
}

pub(super) fn effect_amplifier(m: &Mob, id: i32) -> Option<u8> {
    m.effects.iter().find(|e| e.id == id).map(|e| e.amplifier)
}

pub(super) fn speed_effect_id() -> i32 {
    SPEED_EFFECT.load(std::sync::atomic::Ordering::Relaxed)
}

pub(super) fn slowness_effect_id() -> i32 {
    SLOWNESS_EFFECT.load(std::sync::atomic::Ordering::Relaxed)
}

/// `AbstractNautilus.finalizeSpawn` → `NautilusAi.initMemories`.
pub fn nautilus_init_memories(m: &mut Mob) {
    nautilus::init_memories(m);
}

/// `Entity.isInLiquid`: вода или лава в клетке ног. Для `CubeMobFloatGoal` и
/// `CubeMobRandomDirectionGoal` ваниль проверяет именно жидкость, а не только воду.
fn in_liquid(m: &Mob, w: &World) -> bool {
    if in_water(m, w) {
        return true;
    }
    let p = [
        m.pos[0].floor() as i32,
        (m.pos[1] + 0.1).floor() as i32,
        m.pos[2].floor() as i32,
    ];
    w.cell.is_some_and(|f| f(p).kind == path::PathType::Lava)
}

/// Один тик движения (`LivingEntity.travel` + `Entity.move`): `forward` — ускорение вдоль `yaw`.
/// Возвращает, упёрся ли моб по горизонтали.
pub fn travel(m: &mut Mob, forward: f64, w: &World) -> bool {
    if m.sulfur_filled() {
        return sulfur::travel_filled(m, forward, w);
    }
    let water = in_water(m, w);
    let lava = !water
        && w.cell.is_some_and(|f| {
            f([
                m.pos[0].floor() as i32,
                (m.pos[1] + 0.1).floor() as i32,
                m.pos[2].floor() as i32,
            ])
            .kind
                == path::PathType::Lava
        });
    // `moveRelative(amount, (xxa, 0, zza))`: в воде 0.02; на земле
    // `getFrictionInfluencedSpeed` — скорость моба (`Mob.setSpeed` ставит и
    // `zza`, поэтому на земле ускорение — скорость в квадрате: корова с
    // `movement_speed` 0.2 разгоняется на 0.04 за тик); в воздухе 0.02.
    // `Phantom.travel` → `travelFlying(input, 0.2f)`: в воздухе 0.2,
    // в воде и лаве 0.02.
    let amount = if m.species == Species::Phantom {
        if water || lava { 0.02 } else { 0.2 }
    } else if water && m.species.is_nautilus() {
        m.move_speed
    } else if water {
        0.02
    } else if m.on_ground {
        friction_speed(m.move_speed, GROUND_FRICTION)
    } else {
        AIR_ACCEL
    };
    let (mut ix, mut iy, mut iz) = (m.xxa, m.yya, forward);
    let l2 = ix * ix + iy * iy + iz * iz;
    if l2 >= 1.0e-7 {
        if l2 > 1.0 {
            let l = l2.sqrt();
            ix /= l;
            iy /= l;
            iz /= l;
        }
        ix *= amount;
        iy *= amount;
        iz *= amount;
        // `Entity.getInputVector`: угол во float и табличные `Mth.sin`/`Mth.cos`.
        let yaw = f64::from(m.yaw * 0.017453292f32);
        let (sin, cos) = (
            f64::from(chunkwake_worldgen::carver::sin(yaw)),
            f64::from(chunkwake_worldgen::carver::cos(yaw)),
        );
        m.vel[0] += ix * cos - iz * sin;
        m.vel[1] += iy;
        m.vel[2] += iz * cos + ix * sin;
    }
    // `handleOnClimbable`: паук на стене не разгоняется и не падает быстро.
    let climb = m.species == Species::Spider && m.climbing;
    if climb && !water {
        m.vel[0] = m.vel[0].clamp(-0.15, 0.15);
        m.vel[2] = m.vel[2].clamp(-0.15, 0.15);
        m.vel[1] = m.vel[1].max(-0.15);
    }

    let (wd, h) = m.size();
    let half = wd / 2.0;
    let want = m.vel;
    let [dx, dy, dz] = collide_move(m.pos, half, h, want, m.on_ground, STEP, w);
    m.pos = [m.pos[0] + dx, m.pos[1] + dy, m.pos[2] + dz];
    m.on_ground = want[1] < 0.0 && dy != want[1];
    let blocked = (dx - want[0]).abs() > EPS || (dz - want[2]).abs() > EPS;
    if (dy - want[1]).abs() > EPS {
        m.vel[1] = 0.0;
    }
    if (dx - want[0]).abs() > EPS {
        m.vel[0] = 0.0;
    }
    if (dz - want[2]).abs() > EPS {
        m.vel[2] = 0.0;
    }
    // Лезет вверх, пока упирается (или прыгает).
    if climb && (blocked || (m.jump && !water)) {
        m.vel[1] = 0.2;
    }
    if m.species == Species::Phantom {
        // `LivingEntity.travelFlying`: гравитации нет, сопротивление 0.91
        // в воздухе, 0.8 в воде и 0.5 в лаве.
        let drag = if water {
            0.8
        } else if lava {
            0.5
        } else {
            0.91
        };
        m.vel = m.vel.map(|v| v * drag);
    } else if water && m.species.is_nautilus() {
        // `AbstractNautilus.travelInWater`: нейтральная плавучесть и сопротивление 0.9.
        m.vel = m.vel.map(|v| v * 0.9);
    } else if water {
        // Всплывают сами только с `FloatGoal` (прыжок в жидкости, `tick`).
        m.vel = [m.vel[0] * 0.8, m.vel[1] * 0.8 - 0.02, m.vel[2] * 0.8];
    } else {
        let f = if m.on_ground {
            GROUND_FRICTION
        } else {
            AIR_FRICTION
        };
        // `Allay.travel` -> `LivingEntity.travelFlying`: gravity is never
        // applied, even when the allay has no active MoveTo control.
        if m.species != Species::Allay {
            // `getEffectiveGravity`: без гравитации сопротивление остаётся.
            let pull = if m.no_gravity {
                0.0
            } else {
                m.attr("minecraft:gravity", GRAVITY)
            };
            m.vel[1] = (m.vel[1] - pull) * AIR_DRAG;
        }
        // Курица планирует (`Chicken.aiStep`).
        if m.species == Species::Chicken && !m.on_ground && m.vel[1] < 0.0 {
            m.vel[1] *= 0.6;
        }
        m.vel[0] *= f;
        m.vel[2] *= f;
    }
    blocked
}

fn wrap(a: f32) -> f32 {
    let mut a = a % 360.0;
    if a >= 180.0 {
        a -= 360.0;
    }
    if a < -180.0 {
        a += 360.0;
    }
    a
}

pub fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// `TropicalFish.packVariant`: `Pattern | baseColor << 16 | patternColor << 24`.
pub fn tropical_variant(pattern: u8, base_color: u8, pattern_color: u8) -> i32 {
    i32::from(pattern) | (i32::from(base_color) << 16) | (i32::from(pattern_color) << 24)
}

/// `Mob.createNavigation`: рыбы и светящийся спрут ходят
/// `WaterBoundPathNavigation`, паук — `WallClimberNavigation`, остальные —
/// `GroundPathNavigation`.
fn navigation_for(species: Species) -> Navigation {
    match species {
        Species::Cod
        | Species::Nautilus
        | Species::ZombieNautilus
        | Species::Salmon
        | Species::GlowSquid
        | Species::Squid
        | Species::TropicalFish
        | Species::Pufferfish
        | Species::Guardian
        | Species::ElderGuardian
        | Species::Tadpole => Navigation::water(false),
        Species::Dolphin => Navigation::water(true),
        Species::Bat | Species::Phantom | Species::Ghast | Species::Allay => Navigation::flying(),
        Species::Bee => Navigation::flying(),
        Species::Drowned => Navigation::amphibious(),
        Species::Axolotl => Navigation::amphibious(),
        _ => Navigation::new(matches!(species, Species::Spider | Species::CaveSpider)),
    }
}

/// Моб для поиска пути.
pub fn walker(m: &Mob, w: &World, difficulty: u8, in_water: bool) -> path::Walker {
    let (width, height) = m.size();
    let animal = m.species.is_animal();
    let aquatic = matches!(
        m.species,
        Species::Cod
            | Species::Nautilus
            | Species::ZombieNautilus
            | Species::Salmon
            | Species::GlowSquid
            | Species::Squid
            | Species::Dolphin
            | Species::TropicalFish
            | Species::Pufferfish
            | Species::Guardian
            | Species::ElderGuardian
    );
    path::Walker {
        pos: m.pos,
        width,
        height,
        on_ground: m.on_ground,
        in_water,
        step: m.step_height() as f32,
        max_fall: path::max_fall_distance(m.target.is_some(), m.health, m.max_health(), difficulty),
        speed: m.move_speed as f32,
        can_float: m.species.can_float(),
        can_open_doors: m.can_break_doors,
        can_pass_doors: true,
        can_walk_over_fences: false,
        malus: if aquatic {
            path::WATER_MALUS
        } else if matches!(m.species, Species::Drowned | Species::Axolotl) {
            path::AMPHIBIOUS_MALUS
        } else if m.species == Species::Strider {
            path::STRIDER_MALUS
        } else if animal {
            path::ANIMAL_MALUS
        } else {
            &[]
        },
        min_y: w.min_y,
    }
}

/// `Mob.serverAiStep`: селекторы → навигация → `MoveControl` → `LookControl`.
/// `WitherBoss.customServerAiStep`: полёт на высоте ~5 над целью и черепа
/// раз в 40 тиков (раз в 20 во второй половине здоровья).
/// Период стрельбы визера: 40 тиков, 20 во второй половине здоровья.
fn wither_period(health: f32, max: f32) -> u32 {
    if health * 2.0 <= max { 20 } else { 40 }
}

/// `EnderDragon.customServerAiStep`: полёт по кругу вокруг портала
/// (`[0.5, 80, 0.5]`, радиус 24) с рывками к ближайшему игроку.
// `EnderDragonPhase` (подмножество, используемое сервером).
pub const DRAGON_HOLDING: u8 = 0;
const DRAGON_STRAFE: u8 = 1;
const DRAGON_LANDING_APPROACH: u8 = 2;
const DRAGON_LANDING: u8 = 3;
const DRAGON_TAKEOFF: u8 = 4;
const DRAGON_SITTING_FLAMING: u8 = 5;
const DRAGON_SITTING_SCANNING: u8 = 6;
const DRAGON_SITTING_ATTACKING: u8 = 7;
pub const DRAGON_DYING: u8 = 9;
/// `EnderDragonPhase.HOVERING`: стартовая фаза и состояние дракона без боя
/// (`EnderDragonPhaseManager` в конструкторе): висит на месте.
pub const DRAGON_HOVERING: u8 = 10;

fn dragon_begin(m: &mut Mob, phase: u8, target: Option<[f64; 3]>) {
    m.dragon_phase = phase;
    m.dragon_phase_time = 0;
    m.dragon_target = target;
}

/// `EnderDragon.customServerAiStep`: фазы holding/strafe/charge/landing и
/// дыхание только в `SITTING_FLAMING` (`DragonSittingFlamingPhase`).
fn dragon_ai_step(m: &mut Mob, s: &mut Senses) {
    m.no_gravity = true;
    if m.dragon_cooldown > 0 {
        m.dragon_cooldown -= 1;
    }
    m.dragon_phase_time += 1;
    const CENTER: [f64; 3] = [0.5, 80.0, 0.5];
    const LAND: [f64; 3] = [0.5, 70.0, 0.5];
    const RADIUS: f64 = 24.0;

    let target = m
        .target
        .and_then(|t| s.players.iter().find(|p| p.uuid == t).copied())
        .or_else(|| {
            s.players
                .iter()
                .copied()
                .filter(|p| dist2(p.pos, m.pos) <= 150.0 * 150.0)
                .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
        });
    if let Some(p) = target {
        m.target = Some(p.uuid);
    }

    let mut goal: Option<[f64; 3]> = None;
    let mut speed = 0.3f64;
    match m.dragon_phase {
        DRAGON_HOLDING => {
            // `DragonHoldingPatternPhase.doServerTick`: новая цель, когда
            // долетели (100), ушли слишком далеко (22500) или цели нет.
            let arrived = m
                .dragon_target
                .is_none_or(|t| !(100.0..=22500.0).contains(&dist2(t, m.pos)));
            if arrived {
                // `findNewTarget`: посадка с шансом `1/(кристаллы + 3)`.
                let crystals = m.dragon_crystals.max(0);
                if ((s.rand)() * f64::from(crystals + 3)) as i32 == 0 {
                    dragon_begin(m, DRAGON_LANDING_APPROACH, Some(LAND));
                    return dragon_ai_step(m, s);
                }
                if let Some(p) = target {
                    // `podium.distToCenterSqr(player) / 512`, затем атака с
                    // шансом `1/(i + 2)` или `1/(кристаллы + 2)`.
                    let i = (dist2(CENTER, p.pos) / 512.0) as i32;
                    if ((s.rand)() * f64::from(i + 2)) as i32 == 0
                        || ((s.rand)() * f64::from(crystals + 2)) as i32 == 0
                    {
                        dragon_begin(m, DRAGON_STRAFE, Some(p.pos));
                        return dragon_ai_step(m, s);
                    }
                }
                // Соседний узел кольца; раз в 8 — разворот и +6 узлов.
                if ((s.rand)() * 8.0) as i32 == 0 {
                    m.dragon_clockwise = !m.dragon_clockwise;
                    m.dragon_node += 6;
                }
                m.dragon_node += if m.dragon_clockwise { 1 } else { -1 };
                m.dragon_node = m.dragon_node.rem_euclid(12);
                m.dragon_cycle = m.dragon_cycle.wrapping_add(1);
                let angle = f64::from(m.dragon_node) * std::f64::consts::TAU / 12.0;
                m.dragon_target = Some([
                    CENTER[0] + angle.cos() * RADIUS,
                    CENTER[1],
                    CENTER[2] + angle.sin() * RADIUS,
                ]);
            }
            goal = m.dragon_target;
        }
        DRAGON_STRAFE => {
            if let Some(p) = target {
                m.dragon_target = Some(p.pos);
                goal = Some([p.pos[0], p.pos[1] + 5.0, p.pos[2]]);
                speed = 0.4;
            }
            if m.dragon_phase_time >= 80 {
                dragon_begin(m, DRAGON_HOLDING, None);
            }
        }
        DRAGON_LANDING_APPROACH => {
            goal = Some([LAND[0], LAND[1] + 4.0, LAND[2]]);
            speed = 0.35;
            if m.dragon_phase_time >= 100 {
                dragon_begin(m, DRAGON_LANDING, Some(LAND));
            }
        }
        DRAGON_LANDING => {
            goal = m.dragon_target;
            speed = 0.35;
            let close = m.dragon_target.is_some_and(|g| dist2(g, m.pos) < 4.0);
            if close || m.dragon_phase_time > 100 {
                m.dragon_flame_count = 0;
                dragon_begin(m, DRAGON_SITTING_SCANNING, None);
            }
        }
        DRAGON_SITTING_SCANNING => {
            if m.dragon_phase_time >= 100 {
                let near = s.players.iter().any(|p| {
                    dist2(p.pos, m.pos) <= 20.0 * 20.0 && (p.pos[1] - m.pos[1]).abs() <= 10.0
                });
                if near {
                    dragon_begin(m, DRAGON_SITTING_ATTACKING, None);
                } else {
                    dragon_begin(m, DRAGON_TAKEOFF, None);
                }
            }
        }
        DRAGON_SITTING_ATTACKING => {
            if m.dragon_phase_time >= 40 {
                dragon_begin(m, DRAGON_SITTING_FLAMING, None);
            }
        }
        DRAGON_SITTING_FLAMING => {
            if m.dragon_phase_time == 10 {
                let at = target.map_or_else(
                    || {
                        let angle = f64::from(m.yaw + 90.0).to_radians();
                        [
                            m.pos[0] + angle.cos() * 2.5,
                            m.pos[1],
                            m.pos[2] + angle.sin() * 2.5,
                        ]
                    },
                    |p| {
                        let dx = p.pos[0] - m.pos[0];
                        let dz = p.pos[2] - m.pos[2];
                        let len = (dx * dx + dz * dz).sqrt().max(1e-4);
                        [
                            m.pos[0] + dx / len * 2.5,
                            m.pos[1],
                            m.pos[2] + dz / len * 2.5,
                        ]
                    },
                );
                m.out.push(Out::DragonBreathAt(at));
            }
            if m.dragon_phase_time >= 200 {
                m.dragon_flame_count += 1;
                if m.dragon_flame_count >= 4 {
                    dragon_begin(m, DRAGON_TAKEOFF, None);
                } else {
                    dragon_begin(m, DRAGON_SITTING_SCANNING, None);
                }
            }
        }
        DRAGON_TAKEOFF => {
            goal = Some([CENTER[0], 90.0, CENTER[2]]);
            speed = 0.4;
            if m.dragon_phase_time >= 60 || m.pos[1] > 85.0 {
                dragon_begin(m, DRAGON_HOLDING, None);
            }
        }
        // `DragonHoverPhase`: дракон без боя висит на месте.
        DRAGON_HOVERING => {
            goal = None;
        }
        // `DragonDeathPhase`: летит к высоте подиума (0, 0), пока не погибнет.
        DRAGON_DYING => {
            goal = m.dragon_target;
        }
        _ => dragon_begin(m, DRAGON_HOLDING, None),
    }

    if let Some(goal) = goal {
        let dx = goal[0] - m.pos[0];
        let dy = goal[1] - m.pos[1];
        let dz = goal[2] - m.pos[2];
        let horizontal = (dx * dx + dz * dz).sqrt();
        m.yaw = (path::atan2(dz, dx) * 57.295_776) as f32 - 90.0;
        m.head_yaw = m.yaw;
        m.pitch = -(path::atan2(dy, horizontal.max(1e-4)) * 57.295_776) as f32;
        if horizontal > 1.0 {
            m.vel[0] = dx / horizontal * speed;
            m.vel[2] = dz / horizontal * speed;
        } else {
            m.vel[0] = 0.0;
            m.vel[2] = 0.0;
        }
        m.vel[1] = (dy * 0.1).clamp(-0.3, 0.3);
    } else {
        m.vel = [0.0; 3];
    }
    m.zza = 0.0;
    m.xxa = 0.0;
}

/// `DragonDeathPhase.doServerTick`: цель — верх блоков на подиуме `(0, 0)`;
/// в 10..150 блоках от неё дракон держит 1 HP, иначе погибает.
fn dragon_death_tick(m: &mut Mob, w: &World) {
    let target = match m.dragon_target {
        Some(t) => t,
        None => {
            // `getHeightmapPos(MOTION_BLOCKING, podium)`: первый воздух над
            // верхним блоком колонны.
            let mut y = 319;
            while y > w.min_y && (w.shape)([0, y, 0]).is_empty() {
                y -= 1;
            }
            let t = [0.5, f64::from(y + 1), 0.5];
            m.dragon_target = Some(t);
            t
        }
    };
    if (100.0..=22500.0).contains(&dist2(target, m.pos)) {
        m.health = 1.0;
    } else {
        m.health = 0.0;
        m.death_time = 1;
    }
}

/// `Vex`: полёт к цели, удар раз в 20 тиков и срок жизни
/// (`setLimitedLife`, затем `discard` без лута).
/// `Pufferfish`: раздувание при игроке в раздутой на 2 рамке и контактный
/// урон/яд (`playerTouch`, `touch` для мобов не дублируем).
fn pufferfish_tick(m: &mut Mob, s: &mut Senses) {
    if !m.alive() {
        return;
    }
    let (w, h) = m.size();
    let near = s.players.iter().any(|p| {
        (p.pos[0] - m.pos[0]).abs() <= w / 2.0 + 2.3
            && (p.pos[2] - m.pos[2]).abs() <= w / 2.0 + 2.3
            && p.pos[1] + 0.9 >= m.pos[1] - 2.0
            && p.pos[1] + 0.9 <= m.pos[1] + h + 2.0
    });
    if near {
        if m.inflate == 0 {
            m.inflate = 1;
        }
        m.deflate = 0;
    } else {
        m.inflate = 0;
    }
    if m.inflate > 0 {
        if m.puff_state == 0 {
            m.out.push(goals::Out::PufferSound { blow_up: true });
            m.puff_state = 1;
        } else if m.inflate > 40 && m.puff_state == 1 {
            m.out.push(goals::Out::PufferSound { blow_up: true });
            m.puff_state = 2;
        }
        m.inflate += 1;
    } else if m.puff_state != 0 {
        if m.deflate > 60 && m.puff_state == 2 {
            m.out.push(goals::Out::PufferSound { blow_up: false });
            m.puff_state = 1;
        } else if m.deflate > 100 && m.puff_state == 1 {
            m.out.push(goals::Out::PufferSound { blow_up: false });
            m.puff_state = 0;
        }
        m.deflate += 1;
    }
    if m.puff_state == 0 {
        return;
    }
    for p in s.players {
        let hit = (p.pos[0] - m.pos[0]).abs() <= w / 2.0 + 0.6
            && (p.pos[2] - m.pos[2]).abs() <= w / 2.0 + 0.6
            && p.pos[1] < m.pos[1] + h + 0.3
            && p.pos[1] + PLAYER_SIZE.1 > m.pos[1] - 0.3;
        if hit {
            m.out.push(goals::Out::PufferSting {
                target: p.uuid,
                damage: 1.0 + f32::from(m.puff_state),
                poison: 60 * i32::from(m.puff_state),
            });
        }
    }
}

/// `Dolphin`: плыть к предмету в воде, пока `ItemGoal` его не подберёт.
/// `Blaze.BlazeAttackGoal`: заряд 60 тиков, затем три залпа по одному
/// `SmallFireball` с шагом 6, после — 100 тиков покоя. Ближний бой
/// (`d² < 4`) ведёт `blaze_ai_step` без `MeleeAttackGoal`.
fn blaze_attack_tick(m: &mut Mob, seen: bool, d2: f64) -> bool {
    m.blaze_time -= 1;
    if d2 < 4.0 {
        return false;
    }
    let follow = m.follow_range();
    if d2 < follow * follow && seen && m.blaze_time <= 0 {
        m.blaze_step = m.blaze_step.saturating_add(1);
        if m.blaze_step == 1 {
            m.blaze_time = 60;
            m.blaze_charged = true;
        } else if m.blaze_step <= 4 {
            m.blaze_time = 6;
        } else {
            m.blaze_time = 100;
            m.blaze_step = 0;
            m.blaze_charged = false;
        }
        return (2..=4).contains(&m.blaze_step);
    }
    false
}

fn blaze_ai_step(m: &mut Mob, s: &Senses) {
    if !m.alive() {
        return;
    }
    let Some(target) = m.target else {
        m.blaze_time -= 1;
        m.blaze_charged = false;
        m.blaze_last_seen = 0;
        return;
    };
    let Some(p) = s.prey.iter().find(|p| p.uuid == target).copied() else {
        return;
    };
    let seen = (s.sight)(m.eye(), p.eye());
    if seen {
        m.blaze_last_seen = 0;
    } else {
        m.blaze_last_seen += 1;
    }
    let d2 = dist2(m.pos, p.pos);
    if blaze_attack_tick(m, seen, d2) {
        m.out.push(goals::Out::BlazeFireball { target });
    }
    // `BlazeAttackGoal.tick`: в двух блоках (`d² < 4`) бьёт в упор раз в
    // 20 тиков и подлетает к цели; вне этой дистанции не идёт за ней.
    if d2 < 4.0 && seen {
        if m.blaze_time <= 0 {
            m.blaze_time = 20;
            m.strike = Some(target);
        }
        m.move_ctl.set_wanted([p.pos[0], p.pos[1], p.pos[2]], 1.0);
    }
}

/// `Ghast.faceMovementDirection` (`GhastLookGoal`): с целью ближе 64 блоков
/// смотрит на неё, иначе — по вектору движения; при цели дальше 64 блоков
/// направление не меняет. Вызывается после `move_control`, чтобы поворот
/// `FlyingMoveControl` не затирал взгляд.
fn ghast_face_movement_direction(m: &mut Mob, s: &Senses) {
    let (dx, dz) = if let Some(target) = m.target {
        let Some(p) = s.prey.iter().find(|p| p.uuid == target) else {
            return;
        };
        let dx = p.pos[0] - m.pos[0];
        let dz = p.pos[2] - m.pos[2];
        if dx * dx + dz * dz >= 4096.0 {
            return;
        }
        (dx, dz)
    } else {
        let (dx, dz) = (m.vel[0], m.vel[2]);
        if dx * dx + dz * dz < 1.0e-7 {
            return;
        }
        (dx, dz)
    };
    if dx * dx + dz * dz < 1.0e-7 {
        return;
    }
    let yaw = (path::atan2(dz, dx) * 57.295_776 - 90.0) as f32;
    m.yaw = yaw;
    m.head_yaw = yaw;
}

/// `SnowGolem.aiStep`: четыре позиции снежного следа —
/// `floor(x + (±1)·0.25)`, `floor(y)`, `floor(z + (±1)·0.25)`.
pub fn snow_golem_trail_positions(pos: [f64; 3]) -> [[i32; 3]; 4] {
    let y = pos[1].floor() as i32;
    let mut out = [[0; 3]; 4];
    for (i, slot) in out.iter_mut().enumerate() {
        let dx = ((i % 2 * 2) as i32 - 1) as f64 * 0.25;
        let dz = ((i / 2 % 2 * 2) as i32 - 1) as f64 * 0.25;
        *slot = [
            (pos[0] + dx).floor() as i32,
            y,
            (pos[2] + dz).floor() as i32,
        ];
    }
    out
}

/// `SnowGolem.aiStep`: тает при базовой температуре биома > 1.0 или в воде/дожде.
pub fn snow_golem_melts(temperature: f64, wet: bool) -> bool {
    temperature > 1.0 || wet
}

/// `Evoker.EvokerAttackSpellGoal.conjureFangs`: при цели ближе 3 блоков —
/// 5 клыков внутренним кольцом (r=1.5) и 8 внешним (r=2.5), иначе 5 клыков
/// линией к цели с шагом 1.25. Возвращает позиции и задержки появления.
pub fn evoker_fang_layout(caster: [f64; 3], target: [f64; 3]) -> Vec<([f64; 3], u16)> {
    let dx = target[0] - caster[0];
    let dz = target[2] - caster[2];
    let angle = dz.atan2(dx);
    let y = caster[1].floor();
    let mut out = Vec::new();
    if dx * dx + dz * dz < 9.0 {
        for i in 0..5 {
            let a = angle + i as f64 * std::f64::consts::PI * 0.4;
            out.push((
                [caster[0] + a.cos() * 1.5, y, caster[2] + a.sin() * 1.5],
                20,
            ));
        }
        for i in 0..8 {
            let a = angle + i as f64 * std::f64::consts::PI + std::f64::consts::FRAC_PI_4;
            out.push((
                [caster[0] + a.cos() * 2.5, y, caster[2] + a.sin() * 2.5],
                30,
            ));
        }
    } else {
        for i in 0..5 {
            let d = 1.25 * (i as f64 + 1.0);
            out.push((
                [caster[0] + angle.cos() * d, y, caster[2] + angle.sin() * d],
                20 + i as u16 * 2,
            ));
        }
    }
    out
}

/// `Witch.performRangedAttack`: выбор атакующего splash-зелья.
/// `distance` — горизонтальная дистанция до цели; `roll` — `nextFloat()`.
pub fn witch_attack_potion(
    distance: f64,
    target_health: f32,
    poisoned: bool,
    slowed: bool,
    weakened: bool,
    roll: f64,
) -> &'static str {
    if distance >= 8.0 && !slowed {
        "minecraft:slowness"
    } else if target_health >= 8.0 && !poisoned {
        "minecraft:poison"
    } else if distance <= 3.0 && !weakened && roll < 0.25 {
        "minecraft:weakness"
    } else {
        "minecraft:harming"
    }
}

/// `Ravager.strongKnockback`: импульс от разорвагера к цели
/// `(dx / d · 4, 0.2, dz / d · 4)`, где `d = max(dx² + dz², 0.001)`.
pub fn ravager_strong_knockback(rav_pos: [f64; 3], target_pos: [f64; 3]) -> [f64; 3] {
    let dx = target_pos[0] - rav_pos[0];
    let dz = target_pos[2] - rav_pos[2];
    let d = (dx * dx + dz * dz).max(0.001);
    [dx / d * 4.0, 0.2, dz / d * 4.0]
}

/// `Ravager.roar`: пересечение рамки цели с AABB разорвагера, раздутым на 4.
pub fn ravager_roar_hits(
    rav_pos: [f64; 3],
    rav_size: (f64, f64),
    pos: [f64; 3],
    size: (f64, f64),
) -> bool {
    let (rw, rh) = rav_size;
    let (w, h) = size;
    let min_x = rav_pos[0] - rw / 2.0 - 4.0;
    let max_x = rav_pos[0] + rw / 2.0 + 4.0;
    let min_z = rav_pos[2] - rw / 2.0 - 4.0;
    let max_z = rav_pos[2] + rw / 2.0 + 4.0;
    let min_y = rav_pos[1] - 4.0;
    let max_y = rav_pos[1] + rh + 4.0;
    pos[0] + w / 2.0 >= min_x
        && pos[0] - w / 2.0 <= max_x
        && pos[2] + w / 2.0 >= min_z
        && pos[2] - w / 2.0 <= max_z
        && pos[1] + h >= min_y
        && pos[1] <= max_y
}

/// `#minecraft:illager`: `AbstractIllager` не получает урон от рёва раввагера
/// (нормально отбрасывается). Ведьма — `Raider`, не `AbstractIllager`.
pub fn ravager_is_illager(species: Species) -> bool {
    matches!(
        species,
        Species::Vindicator | Species::Pillager | Species::Evoker | Species::Illusioner
    )
}

/// `Ravager.post_tick`: таймеры `AttackTick`/`StunTick`/`RoarTick`,
/// рёв на 10-м тике `RoarTick` и звук окончания стана.
fn ravager_tick(m: &mut Mob) {
    if m.species != Species::Ravager || !m.alive() {
        return;
    }
    if m.ravager_roar_tick > 0 {
        m.ravager_roar_tick -= 1;
        if m.ravager_roar_tick == 10 {
            m.out.push(Out::RavagerRoar);
        }
    }
    if m.ravager_attack_tick > 0 {
        m.ravager_attack_tick -= 1;
    }
    if m.ravager_stun_tick > 0 {
        m.ravager_stun_tick -= 1;
        // `Ravager.stunEffect`: частица `ENTITY_EFFECT` раз в 6 тиков.
        if rand::random::<u32>().is_multiple_of(6) {
            m.out.push(Out::RavagerStunParticle);
        }
        if m.ravager_stun_tick == 0 {
            m.out.push(Out::RavagerRoarStart);
            m.ravager_roar_tick = 20;
        }
    }
}

/// `SnowGolem`: `RangedAttackGoal` — снежок раз в 20 тиков, дистанция 10,
/// скорость 1.25; `seeTime < 5` или дальше 10 блоков — идти к цели.
fn snow_golem_ai_step(m: &mut Mob, s: &Senses) {
    let Some(p) = m
        .target
        .and_then(|t| s.prey.iter().find(|p| p.uuid == t).copied())
    else {
        m.snowball_time = -1;
        m.snowball_seen = 0;
        return;
    };
    let see = (s.sight)(m.eye(), p.eye());
    if see {
        m.snowball_seen += 1;
    } else {
        m.snowball_seen = 0;
    }
    let d2 = dist2(m.pos, p.pos);
    m.look_ctl.set(p.eye(), 30.0, 30.0);
    m.snowball_time -= 1;
    if m.snowball_time == 0 {
        if see {
            m.out.push(Out::Snowball { target: p.uuid });
            m.snowball_time = 20;
        }
    } else if m.snowball_time < 0 {
        let f = (d2.sqrt() / 10.0).clamp(0.1, 1.0);
        m.snowball_time = (f * 20.0) as i32;
    }
}

/// `Guardian.GuardianAttackGoal`: луч заряжается 80 тиков, затем 1 урон
/// (3 на сложной) и цель сбрасывается; вне `d² > 9` или без видимости цель
/// теряется. Ближнего боя у стража нет.
/// Возвращает `(включить луч, урон луча, выключить луч)`.
fn guardian_attack_tick(m: &mut Mob, seen: bool, d2: f64, target: u128) -> (bool, bool, bool) {
    if !seen || d2 <= 9.0 {
        let stop = m.guardian_beam;
        m.guardian_beam = false;
        m.guardian_attack_time = -10;
        m.guardian_last_target = None;
        return (false, false, stop);
    }
    if m.guardian_last_target != Some(target) {
        m.guardian_last_target = Some(target);
        m.guardian_attack_time = -10;
    }
    m.guardian_attack_time += 1;
    let start = m.guardian_attack_time == 0;
    if start {
        m.guardian_beam = true;
    }
    // `ElderGuardian.getAttackDuration` — 60, у стража 80.
    let duration = if m.species == Species::ElderGuardian {
        60
    } else {
        80
    };
    let hit = m.guardian_attack_time >= duration;
    if hit {
        m.guardian_beam = false;
        m.guardian_attack_time = -10;
        m.guardian_last_target = None;
    }
    (start, hit, false)
}

fn guardian_ai_step(m: &mut Mob, s: &Senses) {
    if !m.alive() {
        return;
    }
    let Some(target) = m.target else {
        if m.guardian_beam {
            m.guardian_beam = false;
            m.out.push(goals::Out::GuardianTarget { target: None });
        }
        m.guardian_attack_time = -10;
        m.guardian_last_target = None;
        return;
    };
    let Some(p) = s.prey.iter().find(|p| p.uuid == target).copied() else {
        return;
    };
    let seen = (s.sight)(m.eye(), p.eye());
    let (start, hit, stop) = guardian_attack_tick(m, seen, dist2(m.pos, p.pos), target);
    if start {
        m.out.push(goals::Out::GuardianTarget {
            target: Some(target),
        });
    }
    if hit {
        m.out.push(goals::Out::GuardianBeam { target });
        m.out.push(goals::Out::GuardianTarget { target: None });
        m.target = None;
    }
    if stop {
        m.out.push(goals::Out::GuardianTarget { target: None });
    }
    if !seen {
        m.target = None;
    }
}

/// `Shulker`: стоит на месте, открывает крышку и стреляет снарядами.
/// `ShulkerAttackGoal` — залп при цели ближе 20 блоков, `ShulkerPeekGoal` —
/// случайный подъём крышки без цели.
fn shulker_ai_step(m: &mut Mob, s: &mut Senses) {
    m.vel = [0.0; 3];
    m.zza = 0.0;
    m.xxa = 0.0;
    // На мирной сложности ShulkerAttackGoal и ShulkerNearestAttackGoal не
    // работают; остаётся только случайный подъём крышки.
    if s.difficulty == 0 {
        m.target = None;
    }
    let target = m
        .target
        .and_then(|t| s.prey.iter().find(|p| p.uuid == t))
        .copied();
    let Some(p) = target else {
        if m.shulker_peek == 100 {
            m.shulker_peek = 0;
        }
        if m.shulker_peek_time > 0 {
            m.shulker_peek_time -= 1;
            if m.shulker_peek_time == 0 {
                m.shulker_peek = 0;
            }
        } else if (s.rand)() < 1.0 / 40.0 {
            m.shulker_peek = 30;
            m.shulker_peek_time = 20 * (1 + ((s.rand)() * 3.0) as i32);
        }
        // ShulkerAttackGoal.start ставит 20; без цели тика нет, но при
        // следующей цели отсчёт снова начинается с 20.
        m.shulker_attack_time = 20;
        return;
    };
    m.shulker_peek = 100;
    m.shulker_peek_time = 0;
    let dx = p.pos[0] - m.pos[0];
    let dz = p.pos[2] - m.pos[2];
    let dy = p.pos[1] + 0.9 - (m.pos[1] + 0.5);
    let horizontal = (dx * dx + dz * dz).sqrt();
    m.yaw = (path::atan2(dz, dx) * 57.295_776) as f32 - 90.0;
    m.head_yaw = m.yaw;
    m.pitch = -(path::atan2(dy, horizontal.max(1e-4)) * 57.295_776) as f32;
    if m.shulker_attack_time > 0 {
        m.shulker_attack_time -= 1;
    }
    let d2 = dist2(p.pos, m.pos);
    if d2 >= 400.0 {
        // `ShulkerAttackGoal.tick`: цель дальше 20 блоков сбрасывается.
        m.target = None;
        return;
    }
    if m.shulker_attack_time <= 0 {
        m.shulker_attack_time = 20 + ((s.rand)() * 10.0) as i32 * 10;
        m.out.push(goals::Out::ShulkerBullet { target: p.uuid });
    }
}

fn dolphin_ai_step(m: &mut Mob) {
    m.no_gravity = true;
    let Some(p) = m.item_target else {
        return;
    };
    if dist2(p, m.pos) < 4.0 {
        m.yya = 0.0;
        m.zza = 0.0;
    } else {
        m.move_ctl.set_wanted(p, 1.0);
    }
}

fn bee_ai_step(m: &mut Mob, s: &mut Senses) {
    m.no_gravity = true;
    if m.anger_time > 0 {
        m.anger_time -= 1;
    }
    if m.has_stung {
        m.time_since_sting = m.time_since_sting.saturating_add(1);
        if m.time_since_sting.is_multiple_of(5) {
            let bound = (1200i32 - m.time_since_sting as i32).clamp(1, 1200);
            if ((s.rand)() * f64::from(bound)) as i32 == 0 {
                hurt(m, m.health, Source::default(), 0.0);
            }
        }
    }
    // `BeeHurtByOtherGoal`: удар делает игрока целью и злит.
    if m.target.is_none()
        && let Some((who, at)) = m.last_hurt_by
        && m.tick_count.wrapping_sub(at) <= 100
    {
        m.target = Some(who);
        m.anger_time = 400;
    }
    if m.target.is_none() && m.anger_time > 0 {
        m.target = s
            .players
            .iter()
            .filter(|p| dist2(p.pos, m.pos) <= 32.0 * 32.0)
            .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
            .map(|p| p.uuid);
    }
    if m.anger_time == 0 && m.target.is_some() {
        m.target = None;
    }
    if m.anger_time == 0
        && m.target.is_none()
        && let Some(h) = m.hive_pos
        && (m.has_nectar || !s.bright_outside)
    {
        let at = [h[0] as f64 + 0.5, h[1] as f64 + 0.5, h[2] as f64 + 0.5];
        if dist2(at, m.pos) < 4.0 {
            m.enter_hive = Some(h);
            m.yya = 0.0;
            m.zza = 0.0;
        } else {
            m.move_ctl.set_wanted(at, 1.0);
        }
        return;
    }
    if m.anger_time == 0
        && m.target.is_none()
        && !m.has_nectar
        && let Some(f) = m.flower_target
    {
        let at = [f[0] as f64 + 0.5, f[1] as f64 + 0.5, f[2] as f64 + 0.5];
        if dist2(at, m.pos) < 4.0 {
            m.has_nectar = true;
            m.crops_grown = 0;
            m.flower_target = None;
            m.yya = 0.0;
            m.zza = 0.0;
        } else {
            m.move_ctl.set_wanted(at, 1.0);
        }
        return;
    }
    let Some(p) = m
        .target
        .and_then(|u| s.players.iter().find(|p| p.uuid == u))
        .copied()
    else {
        m.yya = 0.0;
        m.zza = 0.0;
        return;
    };
    let dx = p.pos[0] - m.pos[0];
    let dy = p.pos[1] + 0.5 - m.pos[1];
    let dz = p.pos[2] - m.pos[2];
    if dx * dx + dy * dy + dz * dz < 4.0 {
        m.yya = 0.0;
        m.zza = 0.0;
        // `Bee.doHurtTarget`: жало, 2 урона (`ATTACK_DAMAGE`); после укуса
        // цель сбрасывается. Жало не восстанавливается, но смерть от него
        // отдельной механикой пока не ведём.
        if m.tick_count.is_multiple_of(20) {
            m.strike = Some(p.uuid);
            m.anger_time = 0;
            m.target = None;
            m.has_stung = true;
            m.time_since_sting = 0;
        }
        return;
    }
    m.move_ctl
        .set_wanted([p.pos[0], p.pos[1] + 1.0, p.pos[2]], 1.0);
}

/// `Vex`: летит к цели, машет мечом раз в 20 тиков и исчезает по
/// `setLimitedLife` (умирает как `discard` без лута).
fn vex_ai_step(m: &mut Mob, s: &mut Senses) {
    m.no_gravity = true;
    if m.limited_life > 0 {
        m.limited_life -= 1;
        if m.limited_life == 0 {
            m.discard = true;
            return;
        }
    }
    let target = m
        .target
        .and_then(|t| s.players.iter().find(|p| p.uuid == t).copied())
        .or_else(|| {
            s.players
                .iter()
                .copied()
                .filter(|p| dist2(p.pos, m.pos) <= 16.0 * 16.0)
                .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
        });
    let Some(p) = target else {
        m.zza = 0.0;
        m.xxa = 0.0;
        m.vel[1] *= 0.9;
        return;
    };
    m.target = Some(p.uuid);
    let dx = p.pos[0] - m.pos[0];
    let dz = p.pos[2] - m.pos[2];
    let dy = p.pos[1] + 1.0 - m.pos[1];
    let horizontal = (dx * dx + dz * dz).sqrt();
    m.yaw = (path::atan2(dz, dx) * 57.295_776) as f32 - 90.0;
    m.head_yaw = m.yaw;
    m.pitch = -(path::atan2(dy, horizontal.max(1e-4)) * 57.295_776) as f32;
    if horizontal > 0.4 {
        m.vel[0] = dx / horizontal * 0.45;
        m.vel[2] = dz / horizontal * 0.45;
    } else {
        m.vel[0] = 0.0;
        m.vel[2] = 0.0;
    }
    m.vel[1] = (dy * 0.15).clamp(-0.3, 0.3);
    m.zza = 0.0;
    m.xxa = 0.0;
    let distance = (dx * dx + dy * dy + dz * dz).sqrt();
    if distance <= 1.5 && m.tick_count.is_multiple_of(20) {
        m.strike = Some(p.uuid);
    }
}

fn wither_ai_step(m: &mut Mob, s: &mut Senses) {
    m.no_gravity = true;
    let target = m
        .target
        .and_then(|t| s.players.iter().find(|p| p.uuid == t).copied())
        .or_else(|| {
            s.players
                .iter()
                .copied()
                .filter(|p| dist2(p.pos, m.pos) <= 40.0 * 40.0)
                .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
        });
    let Some(p) = target else {
        m.zza = 0.0;
        m.xxa = 0.0;
        m.vel[1] *= 0.98;
        return;
    };
    m.target = Some(p.uuid);
    let dx = p.pos[0] - m.pos[0];
    let dz = p.pos[2] - m.pos[2];
    let horizontal = (dx * dx + dz * dz).sqrt();
    m.yaw = (path::atan2(dz, dx) * 57.295_776) as f32 - 90.0;
    m.head_yaw = m.yaw;
    let dy = p.pos[1] + 5.0 - m.pos[1];
    m.pitch = -(path::atan2(dy, horizontal.max(1e-4)) * 57.295_776) as f32;
    m.vel[1] = (dy * 0.08).clamp(-0.2, 0.2);
    m.zza = if horizontal > 4.0 { 1.0 } else { 0.0 };
    m.xxa = 0.0;
    let period = wither_period(m.health, m.max_health());
    if m.tick_count.is_multiple_of(period) {
        m.out.push(Out::ShootSkull { target: p.uuid });
    }
}

/// `Armadillo`: сброс scute по таймеру и состояния
/// `IDLE`/`ROLLING`/`SCARED`/`UNROLLING`. Возвращает `true`, когда движение
/// и обычные цели в этот тик запрещены.
fn armadillo_ai_step(m: &mut Mob, s: &Senses) -> bool {
    if m.armadillo_scute_time > 0 {
        m.armadillo_scute_time -= 1;
    }
    if m.armadillo_scute_time == 0 {
        m.armadillo_scute_time = 6000 + (rand::random::<u32>() % 6000) as i32;
        if !m.no_ai {
            m.out.push(goals::Out::ArmadilloScute);
        }
    }
    if m.armadillo_state != ARMADILLO_IDLE {
        m.armadillo_state_time = m.armadillo_state_time.saturating_add(1);
    }
    // `Armadillo.isScaredBy`: игрок в рамке +7/±2, спринт или недавний
    // обидчик; бегущий игрок пугает и без урона.
    let hurt_recent = m
        .last_hurt_by
        .is_some_and(|(_, t)| m.tick_count.wrapping_sub(t) <= 80);
    // `Armadillo.isScaredBy`: нежить в раздутой на 7/2/7 рамке пугает даже
    // без спринта и урона.
    let undead = s.kin.iter().any(|k| {
        k.species.is_undead()
            && (k.pos[0] - m.pos[0]).abs() <= 7.7
            && (k.pos[1] - m.pos[1]).abs() <= 2.7
            && (k.pos[2] - m.pos[2]).abs() <= 7.7
    });
    let threat = hurt_recent
        || undead
        || s.prey.iter().any(|p| {
            let dx = (p.pos[0] - m.pos[0]).abs();
            let dy = (p.pos[1] - m.pos[1]).abs();
            let dz = (p.pos[2] - m.pos[2]).abs();
            dx <= 7.7
                && dy <= 2.7
                && dz <= 7.7
                && (p.sprinting
                    || m.last_hurt_by
                        .is_some_and(|(attacker, _)| attacker == p.uuid))
        });
    // `ArmadilloBallUp.tick`: таймер выглядывания сбрасывается при смене
    // состояния угрозы; сам пик — событие 64 раз в 50 + 100..=400 тиков.
    let danger_recent = threat;
    if danger_recent != m.armadillo_danger_was_around {
        m.armadillo_next_peek = 50 + (100 + rand::random::<u32>() % 301) as i32;
    }
    m.armadillo_danger_was_around = danger_recent;
    if m.armadillo_next_peek > 0 {
        m.armadillo_next_peek -= 1;
    }
    let can_stay = !m.panicking() && !m.in_water && !m.no_ai;
    match m.armadillo_state {
        ARMADILLO_IDLE if threat && can_stay => {
            // `rollUp`: остановиться, сбросить любовь, звук и ROLLING.
            m.love = 0;
            m.armadillo_state = ARMADILLO_ROLLING;
            m.armadillo_state_time = 0;
            m.out.push(goals::Out::ArmadilloSound(
                "minecraft:entity.armadillo.roll",
            ));
        }
        ARMADILLO_ROLLING if m.armadillo_state_time > 10 => {
            m.armadillo_state = ARMADILLO_SCARED;
            m.armadillo_state_time = 0;
            if m.on_ground {
                m.out.push(goals::Out::ArmadilloSound(
                    "minecraft:entity.armadillo.land",
                ));
            }
        }
        ARMADILLO_SCARED if !threat => {
            m.armadillo_state = ARMADILLO_UNROLLING;
            m.armadillo_state_time = 0;
            m.out.push(goals::Out::ArmadilloSound(
                "minecraft:entity.armadillo.unroll_start",
            ));
        }
        ARMADILLO_UNROLLING if threat => {
            m.armadillo_state = ARMADILLO_SCARED;
            m.armadillo_state_time = 0;
        }
        ARMADILLO_UNROLLING if m.armadillo_state_time > 30 => {
            m.armadillo_state = ARMADILLO_IDLE;
            m.armadillo_state_time = 0;
            m.out.push(goals::Out::ArmadilloSound(
                "minecraft:entity.armadillo.unroll_finish",
            ));
        }
        _ => {}
    }
    // `ArmadilloBallUp.tick`: в SCARED на земле при живой угрозе раз в
    // 50 + 100..=400 тиков выглядывает (клиентское событие 64).
    if m.armadillo_state == ARMADILLO_SCARED
        && m.on_ground
        && danger_recent
        && m.armadillo_next_peek == 0
    {
        m.out.push(goals::Out::ArmadilloPeek);
        m.armadillo_next_peek = 50 + (100 + rand::random::<u32>() % 301) as i32;
    }
    if m.armadillo_state != ARMADILLO_IDLE {
        // `stopInPlace`: пока свёрнут, не идёт и не прыгает.
        m.nav.stop();
        m.move_ctl.op = path::MoveOp::Wait;
        m.zza = 0.0;
        m.xxa = 0.0;
        m.jump = false;
        true
    } else {
        false
    }
}

/// `Panda.aiStep`: счётчик чихания 1..=20, затем `afterSneeze`.
fn panda_sneeze_tick(m: &mut Mob) {
    if !m.panda_flag(PANDA_SNEEZING) {
        return;
    }
    m.panda_sneeze += 1;
    if m.panda_sneeze > 20 {
        m.set_panda_flag(PANDA_SNEEZING, false);
        m.panda_sneeze = 0;
        m.out.push(goals::Out::PandaSneeze);
    } else if m.panda_sneeze == 1 {
        m.out.push(goals::Out::PandaPreSneeze);
    }
}

/// `Strider.tick`: `#minecraft:strider_warm_blocks` или лава под ногами.
fn strider_suffocating(m: &Mob, w: &World) -> bool {
    let feet = m.pos.map(|v| v.floor() as i32);
    let warm = |p: [i32; 3]| {
        path::cell(w, p).kind == path::PathType::Lava || w.info.is_some_and(|f| f(p).warm)
    };
    !(warm(feet) || warm([feet[0], feet[1] - 1, feet[2]]))
}

/// `Allay.MAX_NOTEBLOCK_DISTANCE`: квадрат радиуса слышимости блока нот.
pub const ALLAY_NOTE_DISTANCE_SQ: f64 = 1024.0;
/// `Allay.VibrationUser`: сколько тиков аллей помнит услышанный блок нот.
pub const ALLAY_NOTE_TICKS: u32 = 600;
/// `Allay.THROW_SOUND_PITCHES`: питчи звука броска.
pub const ALLAY_THROW_PITCHES: [f32; 11] = [
    0.375, 0.5625, 0.625, 0.75, 1.0, 1.125, 1.25, 1.5, 1.875, 2.0, 2.25,
];

/// `ItemBasedSteering`: 140..980 тиков бума, `DATA_BOOST_TIME`.
pub const STRIDER_BOOST_MIN: i32 = 140;
pub const STRIDER_BOOST_MAX: i32 = 980;
/// `FoodOnAStickItem`: износ гриба на палке за один буст.
pub const STRIDER_BOOST_DAMAGE: i32 = 7;

/// `ItemBasedSteering.boost`: `140 + random.nextInt(841)`.
pub fn strider_boost_total(roll: u32) -> i32 {
    STRIDER_BOOST_MIN + (roll % 841) as i32
}

/// `ItemBasedSteering.tickBoost`: счётчик идёт, пока не превысит длительность.
pub fn strider_boost_step(boosting: bool, time: i32, total: i32) -> (bool, i32) {
    if !boosting {
        return (false, time);
    }
    let time = time.saturating_add(1);
    (time <= total, time)
}

/// `Strider`: 1 HP раз в 10 тиков под водой или дождём.
pub const STRIDER_WET_DAMAGE_TICKS: i32 = 10;

pub fn strider_wet_tick(ticks: i32, wet: bool) -> (i32, bool) {
    if !wet {
        return (0, false);
    }
    let ticks = ticks + 1;
    if ticks >= STRIDER_WET_DAMAGE_TICKS {
        (0, true)
    } else {
        (ticks, false)
    }
}

/// `Sniffer.storeExploredPosition`: до 20 последних точек, новые в начале.
pub fn remember_sniff(m: &mut Mob, pos: [i32; 3]) {
    if m.sniffer_explored.contains(&pos) {
        return;
    }
    m.sniffer_explored.insert(0, pos);
    m.sniffer_explored.truncate(20);
}

/// `Strider.floatStrider`: лава держит страйдера на поверхности
/// (`getLiquidCollisionShape` — столб 16×8 пикселей, верх на 0.5 блока).
fn strider_float(m: &mut Mob, w: &World) {
    let feet = [
        m.pos[0].floor() as i32,
        m.pos[1].floor() as i32,
        m.pos[2].floor() as i32,
    ];
    let lava = |p: [i32; 3]| path::cell(w, p).kind == path::PathType::Lava;
    let surface = if lava(feet) {
        let mut top = feet[1];
        while top - feet[1] < 8 && lava([feet[0], top + 1, feet[2]]) {
            top += 1;
        }
        Some(top as f64 + 0.5)
    } else if lava([feet[0], feet[1] - 1, feet[2]]) {
        Some(f64::from(feet[1]) - 0.5)
    } else {
        None
    };
    if let Some(surface) = surface {
        if m.pos[1] < surface {
            m.pos[1] = surface;
            m.vel[1] = 0.0;
            m.on_ground = true;
        } else if m.pos[1] <= surface + 0.05 {
            m.on_ground = true;
        }
    }
}

fn server_ai_step(m: &mut Mob, w: &World, s: &mut Senses) {
    // `Mob.isEffectiveAi`: без целей, навигации и LookControl.
    if m.no_ai || m.ridden {
        return;
    }
    // `Ravager.isImmobile`: во время удара, стана и рёва не двигается и
    // не атакует (скорость 0 в ванильном `aiStep`).
    if m.species == Species::Ravager
        && (m.ravager_attack_tick > 0 || m.ravager_stun_tick > 0 || m.ravager_roar_tick > 0)
    {
        m.nav.stop();
        m.move_ctl.op = path::MoveOp::Wait;
        m.move_ctl.speed = 0.0;
        m.move_ctl.strafe_fwd = 0.0;
        m.move_ctl.strafe_right = 0.0;
        m.zza = 0.0;
        m.xxa = 0.0;
        return;
    }
    // `Warden` в рыке (`Pose.ROARING`) стоит на месте весь `ROAR_DURATION`.
    if m.species == Species::Warden && m.warden_roar_remaining > 0 {
        m.nav.stop();
        m.move_ctl.op = path::MoveOp::Wait;
        m.move_ctl.speed = 0.0;
        m.move_ctl.strafe_fwd = 0.0;
        m.move_ctl.strafe_right = 0.0;
        m.zza = 0.0;
        m.xxa = 0.0;
        return;
    }
    if m.species == Species::Strider {
        // `Strider.tick`: удушье вне лавы/тёплых блоков.
        m.strider_suffocating = strider_suffocating(m, w);
    }
    if m.species == Species::Panda {
        if m.panda_eat > 0 {
            m.panda_eat -= 1;
        }
        panda_sneeze_tick(m);
    }
    if m.species == Species::Armadillo && armadillo_ai_step(m, s) {
        return;
    }
    // `Wolf` в позе сидения (`isOrderedToSit`): цели и навигация стоят.
    if m.sitting {
        m.nav.stop();
        m.move_ctl.op = path::MoveOp::Wait;
        m.move_ctl.speed = 0.0;
        m.move_ctl.strafe_fwd = 0.0;
        m.move_ctl.strafe_right = 0.0;
        m.zza = 0.0;
        m.xxa = 0.0;
        goals::look_tick(m);
        return;
    }
    if m.species == Species::Vex {
        vex_ai_step(m, s);
        return;
    }
    if m.species == Species::Bee {
        bee_ai_step(m, s);
        path::move_control(m, w, in_water(m, w));
        goals::look_tick(m);
        return;
    }
    if m.species == Species::Dolphin && m.item_target.is_some() {
        dolphin_ai_step(m);
        path::move_control(m, w, in_water(m, w));
        goals::look_tick(m);
        return;
    }
    if m.species == Species::Wither {
        wither_ai_step(m, s);
        return;
    }
    if m.species == Species::EnderDragon {
        dragon_ai_step(m, s);
        return;
    }
    // `Ghast.GhastShootFireballGoal`: заряд растёт, пока цель ближе 64
    // блоков и видна; на 10 — звук, на 20 — шар и `chargeTime = -40`.
    if m.species == Species::Ghast {
        let target = m
            .target
            .and_then(|t| s.prey.iter().find(|p| p.uuid == t))
            .copied();
        let visible = target.is_some_and(|p| {
            dist2(p.pos, m.pos) < 64.0 * 64.0
                && (s.sight)([m.pos[0], m.pos[1] + m.size().1 * 0.5, m.pos[2]], p.eye())
        });
        if visible {
            m.ghast_charge += 1;
            if m.ghast_charge == 10 {
                m.out.push(goals::Out::GhastWarn);
            }
            if m.ghast_charge == 20 {
                if let Some(p) = target {
                    m.out.push(goals::Out::GhastFireball { target: p.uuid });
                }
                m.ghast_charge = -40;
            }
        } else if m.ghast_charge > 0 {
            m.ghast_charge -= 1;
        }
        m.ghast_charging = m.ghast_charge > 10;
    }
    let mut goals = std::mem::take(&mut m.goals);
    let mut targets = std::mem::take(&mut m.targets);
    {
        // Полный проход — на первом тике и через тик (со сдвигом на id), иначе
        // только цели с `requiresUpdateEveryTick`.
        let full = m.tick_count <= 1 || (i64::from(m.tick_count) + i64::from(s.entity_id)) % 2 == 0;
        let mut c = goals::Ctx { w, s };
        for (list, rest) in [(&mut targets, REST_TARGETS), (&mut goals, REST_GOALS)] {
            if m.resting & rest != 0 {
                list.stop_all(m, &mut c);
            } else if full {
                list.tick(m, &mut c);
            } else {
                list.tick_running(false, m, &mut c);
            }
        }
    }
    m.goals = goals;
    m.targets = targets;
    // `PolarBear`: игрок в 16 блоках становится целью, пока рядом детёныш;
    // без детёныша защитная цель снимается (обидчик остаётся через `HurtBy`).
    if m.species == Species::PolarBear {
        let cub = s.kin.iter().any(|k| {
            k.species == Species::PolarBear && k.age < 0 && dist2(k.pos, m.pos) <= 16.0 * 16.0
        });
        if cub {
            if m.target.is_none() {
                m.target = s
                    .prey
                    .iter()
                    .filter(|p| dist2(p.pos, m.pos) <= 16.0 * 16.0)
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
                    .map(|p| p.uuid);
                m.polar_bear_guard = m.target.is_some();
            }
        } else if m.polar_bear_guard
            && m.last_hurt_by
                .is_none_or(|(_, t)| m.tick_count.wrapping_sub(t) > 100)
        {
            m.target = None;
            m.polar_bear_guard = false;
        }
    }
    // `Hoglin`: бежит от блоков `#minecraft:hoglin_repellents`.
    if m.species == Species::Hoglin
        && let Some(p) = m.flee_from
    {
        let dx = m.pos[0] - p[0];
        let dz = m.pos[2] - p[2];
        m.yaw = (path::atan2(dz, dx) * 57.295_776) as f32 - 90.0;
        m.head_yaw = m.yaw;
        m.zza = 1.0;
        m.xxa = 0.0;
        m.nav.stop();
        m.move_ctl.op = path::MoveOp::Wait;
        goals::look_tick(m);
        return;
    }
    // `Creaking.checkCanMove`: под взглядом игрока замирает и неуязвим.
    if m.species == Species::Creaking && (m.creaking_observed || m.creaking_tearing > 0) {
        m.vel = [0.0; 3];
        m.zza = 0.0;
        m.xxa = 0.0;
        m.nav.stop();
        m.move_ctl.op = path::MoveOp::Wait;
        goals::look_tick(m);
        return;
    }
    // `Breeze.Shoot`: 10 тиков вдоха (`INHALING`), выстрел (`SHOOTING`),
    // затем перезарядка 20 тиков. Пока заряжается — стоит на месте.
    if m.species == Species::Breeze {
        // `Breeze.tick`: `soundTick` 1..=80, на нуле — `entity.breeze.whirl`.
        m.breeze_sound_tick = if m.breeze_sound_tick != 0 {
            m.breeze_sound_tick - 1
        } else {
            1 + ((s.rand)() * 80.0) as i32
        };
        if m.breeze_sound_tick == 0 {
            m.out.push(goals::Out::BreezeWhirl);
        }
        if m.breeze_pose_time > 0 {
            m.breeze_pose_time -= 1;
            if m.breeze_pose_time == 0 && m.pose == POSE_SHOOTING {
                m.pose = POSE_STANDING;
            }
        }
        if m.breeze_cooldown > 0 {
            m.breeze_cooldown -= 1;
        }
        if m.breeze_charge > 0 {
            m.breeze_charge -= 1;
            m.pose = POSE_INHALING;
            m.vel = [0.0; 3];
            m.zza = 0.0;
            m.xxa = 0.0;
            m.nav.stop();
            m.move_ctl.op = path::MoveOp::Wait;
            if m.breeze_charge == 0
                && let Some(target) = m.target
            {
                m.out.push(goals::Out::BreezeWindCharge { target });
                m.pose = POSE_SHOOTING;
                m.breeze_pose_time = 10;
                m.breeze_cooldown = 20;
            }
            // `Breeze.tick`: в `INHALING`/`SHOOTING` — 1 частица блока.
            m.breeze_jump_trail = 0;
            m.out.push(goals::Out::BreezeGroundParticles(1));
            goals::look_tick(m);
            return;
        }
        if m.breeze_cooldown == 0
            && let Some(target) = m.target
            && let Some(p) = s.prey.iter().find(|p| p.uuid == target)
            && dist2(p.pos, m.pos) <= 24.0 * 24.0
            && (s.sight)(m.eye(), p.eye())
        {
            m.breeze_charge = 10;
            m.pose = POSE_INHALING;
        } else if m.breeze_pose_time == 0 {
            let next = breeze_pose(m.on_ground, in_water(m, w), m.nav.is_done());
            if next == POSE_SLIDING && m.pose != POSE_SLIDING {
                // `SlideToTargetSink.start`: звук и старт анимации.
                m.out.push(goals::Out::BreezeSlide);
            }
            m.pose = next;
        }
        // `Breeze.tick` по текущей позе: 20 частиц в слайде, 1 в остальных
        // наземных позах, след из 3 частиц первые 5 тиков длинного прыжка.
        match m.pose {
            POSE_SLIDING => m.out.push(goals::Out::BreezeGroundParticles(20)),
            POSE_LONG_JUMPING => {
                m.breeze_jump_trail += 1;
                if m.breeze_jump_trail <= 5 {
                    m.out.push(goals::Out::BreezeJumpTrail);
                }
            }
            _ => {
                m.breeze_jump_trail = 0;
                m.out.push(goals::Out::BreezeGroundParticles(1));
            }
        }
    }
    if m.species == Species::Blaze {
        blaze_ai_step(m, s);
    }
    if m.species == Species::SnowGolem {
        snow_golem_ai_step(m, s);
    }
    if matches!(m.species, Species::Guardian | Species::ElderGuardian) {
        guardian_ai_step(m, s);
    }
    if m.species == Species::Shulker {
        shulker_ai_step(m, s);
        goals::look_tick(m);
        return;
    }
    let water = in_water(m, w);
    let walk = walker(m, w, s.difficulty, water);
    if let Some((to, speed)) = m.nav.tick(w, &walk, m.follow_range()) {
        m.move_ctl.set_wanted(to, speed);
    }
    if m.species.is_cube() {
        // `CubeMobMoveControl` сам ставит голову и тело; `LookControl` не трогает.
        cube::move_control(m, s.rand);
    } else {
        path::move_control(m, w, water);
        // `PhantomLookControl.tick` — пустой, `PhantomMoveControl` сам
        // поворачивает тело и голову.
        if m.species != Species::Phantom {
            goals::look_tick(m);
        }
        if m.species == Species::Ghast {
            ghast_face_movement_direction(m, s);
        }
    }
}

/// Тик моба (`LivingEntity.tick` → `aiStep`). Возвращает `true`, когда моб исчез.
/// `CopperGolem.updateWeathering`: смена стадии раз в 504000..=552000 тиков;
/// `-2` — воск (стоит), `-1` — пересчитать таймер заново.
pub fn copper_golem_weathering(m: &mut Mob) {
    if m.species != Species::CopperGolem {
        return;
    }
    m.ticks = m.ticks.saturating_add(1);
    let delta = || 504_000 + (rand::random::<u32>() % 48_001) as i64;
    match m.next_weather_age {
        -2 => {}
        -1 => m.next_weather_age = m.ticks as i64 + delta(),
        next if m.ticks as i64 >= next && m.weather_state != WeatherState::Oxidized => {
            m.weather_state = m.weather_state.next();
            m.next_weather_age = if m.weather_state == WeatherState::Oxidized {
                0
            } else {
                next + delta()
            };
        }
        _ => {}
    }
    // `CopperGolem`: полностью окисленный и не вощёный голем с шансом
    // 0.58 % за тик превращается в статую (случайная поза).
    if m.weather_state == WeatherState::Oxidized
        && m.next_weather_age != -2
        && rand::random::<f32>() < 0.0058
    {
        m.statue = true;
    }
}

/// `Axolotl.handleAirSupply` + `ValidatePlayDead`: высыхание вне воды и
/// тик памяти `PLAY_DEAD_TICKS`.
fn axolotl_tick(m: &mut Mob, w: &World) {
    if !m.alive() {
        return;
    }
    m.in_water = in_water(m, w);
    if m.in_water {
        m.axolotl_air = 6000;
    } else {
        m.axolotl_air -= 1;
        // `shouldTakeDrowningDamage`: ниже -20 — сброс в 0 и 2 урона
        // `minecraft:dry_out` (повторяется раз в 20 тиков).
        if m.axolotl_air <= -20 {
            m.axolotl_air = 0;
            let _ = hurt(m, 2.0, Source::of("minecraft:dry_out"), 0.0);
        }
    }
    m.axolotl_play_dead = m.axolotl_play_dead.saturating_sub(1);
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

/// Цели охоты аксолотля (`#minecraft:axolotl_hunt_targets`).
pub fn zoglin_target(species: Species) -> bool {
    !matches!(species, Species::Zoglin | Species::Creeper)
}

pub fn piglin_brute_target(species: Species) -> bool {
    matches!(
        species,
        Species::IronGolem | Species::SnowGolem | Species::CopperGolem | Species::WitherSkeleton
    )
}

/// `GoatAi.RAM_TARGET_CONDITIONS`: всё живое, кроме коз.
pub fn goat_ram_target(species: Species) -> bool {
    species != Species::Goat
}

/// `Frog.canEat`: мелкие слизни и магмовые кубы.
pub fn frog_can_eat(m: &Mob) -> bool {
    matches!(m.species, Species::Slime | Species::MagmaCube) && m.cube_size <= 1
}

/// `Fox.STALKABLE_PREY` + `fishTargetGoal`.
pub fn fox_prey(species: Species) -> bool {
    matches!(
        species,
        Species::Chicken
            | Species::Rabbit
            | Species::Cod
            | Species::Salmon
            | Species::TropicalFish
            | Species::Pufferfish
    )
}

pub fn axolotl_hunt_target(species: Species) -> bool {
    matches!(
        species,
        Species::Drowned
            | Species::Cod
            | Species::Salmon
            | Species::TropicalFish
            | Species::Pufferfish
            | Species::Squid
            | Species::GlowSquid
    )
}

/// `Mob.aiStep`: ближайший предмет в рамке, раздутой на 1 блок по XZ.
fn pickup_near(m: &Mob, items: &[GroundItem]) -> Option<GroundItem> {
    let (w, h) = m.size();
    let range = 1.0 + w / 2.0;
    items
        .iter()
        .filter(|i| {
            i.pickup_delay == 0
                && (i.pos[0] - m.pos[0]).abs() <= range
                && (i.pos[2] - m.pos[2]).abs() <= range
                && i.pos[1] >= m.pos[1] - 0.1
                && i.pos[1] <= m.pos[1] + h + 0.1
        })
        .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
        .copied()
}

pub fn tick(m: &mut Mob, w: &World, s: &mut Senses) -> bool {
    if m.death_time > 0 {
        m.death_time += 1;
        m.xxa = 0.0;
        if m.species == Species::EnderDragon {
            // `EnderDragon.tickDeath`: 200 тиков частиц и опыта, без движения.
            return m.death_time >= DRAGON_DEATH_TICKS;
        }
        if !m.no_ai {
            let _ = travel(m, 0.0, w);
        }
        return m.death_time > DEATH_TICKS;
    }
    if m.species == Species::EnderDragon && m.dragon_phase == DRAGON_DYING {
        dragon_death_tick(m, w);
        if m.death_time > 0 {
            return false;
        }
    }
    copper_golem_weathering(m);
    m.out.clear();
    if m.species == Species::SulfurCube {
        sulfur::tick_fuse(m);
        if m.discard {
            return false;
        }
    }
    if m.species == Species::Creeper && creeper_tick(m) {
        return true;
    }
    m.tick_count = m.tick_count.wrapping_add(1);
    // `Endermite.aiStep`: `Lifetime` растёт, на 2400 моб исчезает.
    if m.species == Species::Endermite {
        if !m.persistent {
            m.endermite_life = m.endermite_life.saturating_add(1);
        }
        if m.endermite_life >= 2400 {
            m.discard = true;
        }
    }
    if m.species == Species::Silverfish && m.silverfish_wake > 0 {
        m.silverfish_wake -= 1;
        if m.silverfish_wake == 0 {
            m.silverfish_wake_ready = true;
        }
    }
    // `PiglinAi`: `ADMIRING_ITEM` истекает через 119 тиков — бартер;
    // `ADMIRING_DISABLED` от удара держится 400 тиков.
    if m.species == Species::Piglin {
        m.piglin_hunted_recently = m.piglin_hunted_recently.saturating_sub(1);
        if m.piglin_admiring_disabled > 0 {
            m.piglin_admiring_disabled -= 1;
        }
        if m.piglin_admiring > 0 {
            m.piglin_admiring -= 1;
            if m.piglin_admiring == 0 {
                m.out.push(Out::PiglinBarter);
            }
        }
    }
    // `Shulker.updatePeekAmount`: 0.05 за тик к raw/100.
    if m.species == Species::Shulker {
        let target = f32::from(m.shulker_peek) * 0.01;
        if m.shulker_peek_amount < target {
            m.shulker_peek_amount = (m.shulker_peek_amount + 0.05).min(target);
        } else if m.shulker_peek_amount > target {
            m.shulker_peek_amount = (m.shulker_peek_amount - 0.05).max(target);
        }
    }
    m.invulnerable = m.invulnerable.saturating_sub(1);
    m.strike = None;
    m.touch_strikes.clear();
    // `LivingEntity.baseTick`: обидчик забывается через 100 тиков.
    if m.last_hurt_by
        .is_some_and(|(_, t)| m.tick_count.wrapping_sub(t) > 100)
    {
        m.last_hurt_by = None;
    }
    // `Mob.serverAiStep`: `++noActionTime`; сбрасывают удар и игрок рядом.
    m.no_action = m.no_action.saturating_add(1);
    if m.species.is_animal() || m.species == Species::SulfurCube {
        // `SkeletonHorse`/`ZombieHorse.canAgeUp` = false; `AgeLocked`
        // (золотой одуванчик) замораживает возраст совсем.
        if !matches!(m.species, Species::SkeletonHorse | Species::ZombieHorse) && !m.age_locked {
            let old_age = m.age;
            if m.age < 0 {
                m.age += 1;
            } else if m.age > 0 {
                m.age -= 1;
            }
            if m.species == Species::SulfurCube && old_age < 0 && m.age == 0 {
                m.set_size(2, true);
            }
            if Species::age_crossed_adult(m.species, old_age, m.age) {
                m.out.push(goals::Out::TurtleGrow);
            }
        }
        if m.species == Species::Tadpole && !m.age_locked && m.age >= 0 {
            m.out.push(goals::Out::TadpoleGrow);
        }
        m.love = (m.love - 1).max(0);
    }
    // `AgeableMob.aiStep`/`Tadpole.aiStep`: `makeAgeLockedParticle` каждый тик,
    // пока идёт 40-тиковая анимация; частица на чётных значениях таймера.
    if m.species.can_age_lock() && m.age_lock_particle_timer > 0 {
        if m.age_lock_particle_timer % 2 == 0 {
            let (width, height) = m.size();
            let rx = (rand::random::<f64>() * 2.0 - 1.0) * width;
            let ry = (rand::random::<f64>() * 2.0 - 1.0) * 0.2 * height
                + height
                + if m.age_locked { 0.2 } else { 0.0 };
            let rz = (rand::random::<f64>() * 2.0 - 1.0) * width;
            m.out.push(goals::Out::AgeLockParticle {
                locked: m.age_locked,
                pos: [m.pos[0] + rx, m.pos[1] + ry, m.pos[2] + rz],
            });
        }
        m.age_lock_particle_timer -= 1;
    }
    // `Fox.SleepGoal`: днём под укрытием и без игроков рядом лиса спит.
    if m.species == Species::Fox {
        let (_, h) = m.size();
        let above = [
            m.pos[0].floor() as i32,
            (m.pos[1] + h).floor() as i32,
            m.pos[2].floor() as i32,
        ];
        let sheltered = w.info.is_some_and(|f| !f(above).sky);
        let near = s.players.iter().any(|p| dist2(p.pos, m.pos) < 144.0);
        let can = s.bright_outside && sheltered && !near && !m.in_powder_snow;
        if m.fox_flag(crate::mobs::FOX_SLEEPING) {
            if !can {
                m.set_fox_flag(crate::mobs::FOX_SLEEPING, false);
                m.fox_sleep_countdown = rand::random::<u32>() as i32 % 140;
            }
        } else if m.fox_sleep_countdown > 0 {
            m.fox_sleep_countdown -= 1;
        } else if can {
            m.set_fox_flag(crate::mobs::FOX_SLEEPING, true);
            m.nav.stop();
            m.move_ctl.op = path::MoveOp::Wait;
            m.move_ctl.speed = 0.0;
            m.zza = 0.0;
        }
    }
    // `TraderLlama.maybeDespawn`: неприрученная без поводка исчезает.
    if m.species == Species::TraderLlama && !m.tamed && !m.persistent && m.leash.is_none() {
        m.trader_despawn_delay = m.trader_despawn_delay.saturating_sub(1);
        if m.trader_despawn_delay <= 0 {
            m.discard = true;
        }
    }
    // `SkeletonHorse.aiStep`: ловушка живёт 18000 тиков без имени/поводка.
    if m.species == Species::SkeletonHorse && m.skeleton_trap && !m.persistent {
        m.skeleton_trap_time = m.skeleton_trap_time.saturating_add(1);
        if m.skeleton_trap_time >= 18000 {
            m.discard = true;
        }
    }
    // `SkeletonTrapGoal.canUse`: игрок в 10 блоках снимает ловушку.
    if m.species == Species::SkeletonHorse
        && m.skeleton_trap
        && s.players.iter().any(|p| dist2(p.pos, m.pos) <= 100.0)
    {
        m.skeleton_trap = false;
        m.tamed = true;
        m.persistent = true;
        m.skeleton_trap_time = 0;
        m.out.push(Out::SkeletonTrap);
    }
    // `Camel` DASH: флаг горит 10 тиков, кулдаун 55 тиков.
    if m.species.is_camel() {
        if m.camel_dash_cooldown > 0 {
            m.camel_dash_cooldown -= 1;
        }
        if m.camel_dash_ticks > 0 {
            m.camel_dash_ticks -= 1;
            if m.camel_dash_ticks == 0 {
                m.camel_dash = false;
            }
        }
    }
    // `CamelAi.RandomSitting`: каждые 400 тиков позы без всадника
    // верблюд садится или встаёт.
    if m.species.is_camel()
        && m.age == 0
        && !m.in_water
        && m.on_ground
        && !m.camel_dash
        && !m.ridden
    {
        let now = i64::from(m.tick_count);
        if now - m.camel_last_pose_tick.saturating_abs() >= 400 {
            m.camel_last_pose_tick = if m.camel_last_pose_tick < 0 {
                now
            } else {
                -now
            };
        }
    }
    // `LivingEntity.updateUsingItem`: лук натягивается.
    if let Some(t) = &mut m.using_item {
        *t += 1;
    }
    // `LivingEntity.aiStep`: задержка прыжка тает до ИИ.
    m.no_jump_delay = m.no_jump_delay.saturating_sub(1);
    // `applyInput`: ход затухает до ИИ (`WAIT` гасит только `zza`).
    m.xxa = f64::from(m.xxa as f32 * 0.98);
    m.zza = f64::from(m.zza as f32 * 0.98);
    // `LivingEntity.aiStep` → `isSensitiveToWater`: страйдер получает 1 урон
    // за тик в воде/под дождём.
    if m.species == Species::Strider && m.alive() && in_water(m, w) {
        let _ = hurt(m, 1.0, Source::of("minecraft:drown"), 0.0);
    }
    if m.species == Species::Axolotl {
        axolotl_tick(m, w);
    }
    let nautilus_charging = m.species.is_nautilus() && nautilus::tick(m, w, s);
    if nautilus_charging {
        // `ChargeAttack` — активность FIGHT: обычные цели и навигация не тикают.
    } else if m.sulfur_filled() {
        m.sulfur_stop();
    } else if m.species == Species::Axolotl && m.axolotl_play_dead > 0 {
        // `PlayDead`: не двигается, пока идёт память `PLAY_DEAD_TICKS`.
        m.zza = 0.0;
        m.xxa = 0.0;
        m.vel = [0.0; 3];
    } else if m.species == Species::Piglin && m.piglin_admiring > 0 {
        // `ADMIRING_ITEM`: пиглин стоит с золотом в левой руке и не воюет.
        m.zza = 0.0;
        m.xxa = 0.0;
        m.nav.stop();
        m.target = None;
    } else {
        server_ai_step(m, w, s);
    }
    if m.species == Species::Ravager {
        ravager_tick(m);
    }
    // `Rabbit.aiStep`: `moreCarrotTicks -= nextInt(3)` до нуля.
    if m.species == Species::Rabbit && m.alive() && m.more_carrot_ticks > 0 {
        m.more_carrot_ticks = (m.more_carrot_ticks - (rand::random::<u32>() % 3) as i32).max(0);
    }
    // `Rabbit.aiStep`: прыжки во время движения, в панике чаще.
    if m.species == Species::Rabbit && m.alive() && m.on_ground {
        m.rabbit_jump_delay = m.rabbit_jump_delay.saturating_sub(1);
        if m.rabbit_jump_delay == 0 && (m.zza.abs() > 0.01 || m.xxa.abs() > 0.01) {
            m.jump = true;
            m.rabbit_jump_delay = if m.panicking() { 2 } else { 10 };
        }
    }
    if m.species == Species::Pufferfish {
        pufferfish_tick(m, s);
    }
    if m.species == Species::Dolphin && m.alive() {
        for p in s.players {
            if p.swimming && dist2(p.pos, m.pos) <= 16.0 * 16.0 {
                m.out.push(goals::Out::DolphinGrace { target: p.uuid });
            }
        }
    }
    // Прыжок: в воде — всплытие (`jumpInLiquid`, +0.04), с земли — не чаще
    // раза в 10 тиков подряд.
    let water = in_water(m, w);
    if m.jump {
        if water && (!m.on_ground || goals::deep_water(m, w)) {
            m.vel[1] += 0.04;
        } else if m.on_ground && m.no_jump_delay == 0 {
            m.vel[1] = m.vel[1].max(jump_power(s.jump_boost));
            m.no_jump_delay = 10;
        }
    } else {
        m.no_jump_delay = 0;
    }
    // `LivingEntity.aiStep`: без `isEffectiveAi` нет и `travel` — моба не
    // двигают ни гравитация, ни удар.
    let blocked = if m.no_ai && !m.ridden {
        m.vel = m.vel.map(|v| v * 0.98);
        m.horizontal_collision
    } else {
        travel(m, m.zza, w)
    };
    m.horizontal_collision = blocked;
    if m.species == Species::Strider {
        strider_float(m, w);
    }
    m.jump = false;
    // `Spider.tick`: лезет, пока упёрся.
    if matches!(m.species, Species::Spider | Species::CaveSpider) {
        m.climbing = blocked;
    }
    // `Mob.aiStep` → `maybePickUpLoot`: зомби подбирает снаряжение,
    // задевающее его рамку, раздутую на 1 блок.
    if m.species == Species::SulfurCube && !m.no_ai && m.alive() {
        m.sulfur.pickup_timer = m.sulfur.pickup_timer.saturating_sub(1).max(0);
        m.sulfur.push_cooldown = m.sulfur.push_cooldown.saturating_sub(1);
        if m.sulfur_can_pick_up()
            && m.sulfur.pickup_timer <= 0
            && s.mob_griefing
            && let Some(i) = pickup_near(m, s.items)
            && i.swallowable
        {
            m.out.push(Out::Pickup { item: i.id });
        }
    } else if m.species != Species::SulfurCube && m.can_pick_up_loot && m.alive() {
        m.pickup_cooldown = m.pickup_cooldown.saturating_sub(1);
        if m.pickup_cooldown == 0
            && let Some(item) = pickup_near(m, s.items)
        {
            m.out.push(Out::Pickup { item: item.id });
            m.pickup_cooldown = 10;
        }
    }
    // `playerTouch` идёт со стороны игрока, а не из целей куба: NoAI не глушит ожог.
    if m.species == Species::SulfurCube && m.alive() {
        sulfur::touch_players(m, s.players);
    }
    if m.species.is_cube() {
        cube::after_tick(m);
        // `Player.aiStep` → `Slime.playerTouch`: игрок, чья рамка (раздутая
        // на 1, 0.5, 1) задевает слизня, получает удар, если тот в досягаемости
        // и на виду (`dealDamage`).
        if cube::deals_damage(m) {
            let (wd, h) = m.size();
            let touched: Vec<u128> = s
                .prey
                .iter()
                .filter(|p| matches!(p.kind, PreyKind::Player | PreyKind::IronGolem))
                .filter(|p| {
                    let pw = PLAYER_SIZE.0 / 2.0 + 1.0;
                    (p.pos[0] - m.pos[0]).abs() < pw + wd / 2.0
                        && (p.pos[2] - m.pos[2]).abs() < pw + wd / 2.0
                        && p.pos[1] - 0.5 < m.pos[1] + h
                        && p.pos[1] + PLAYER_SIZE.1 + 0.5 > m.pos[1]
                        && in_reach(m, p)
                        && (s.sight)(m.eye(), p.eye())
                })
                .map(|p| p.uuid)
                .collect();
            m.touch_strikes.extend(touched);
        }
    }
    false
}

/// `Creeper.causeFallDamage`: падение набухает крипера на `(int)(fall * 1.5)`
/// тиков, но не выше `maxSwell - 5`.
pub fn creeper_fall_swell(m: &mut Mob, fall: f64) {
    if m.species != Species::Creeper || fall <= 0.0 {
        return;
    }
    m.swell = (m.swell + (fall * 1.5) as i32).min(m.max_swell - 5);
}

/// `charged_creeper/*` loot table: голова, которую выбивает заряженный
/// крипер из убитой сущности (только первый труп на взрыв).
pub fn charged_creeper_head(species: Species) -> Option<&'static str> {
    match species {
        Species::Creeper => Some("minecraft:creeper_head"),
        Species::Zombie => Some("minecraft:zombie_head"),
        Species::Skeleton => Some("minecraft:skeleton_skull"),
        Species::WitherSkeleton => Some("minecraft:wither_skeleton_skull"),
        Species::Piglin => Some("minecraft:piglin_head"),
        _ => None,
    }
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
    )
}

/// `HorseInventoryMenu` слот 1: `HorseArmorSlot`/`LlamaArmorSlot.mayPlace`.
pub fn mount_armor_acceptable(species: Species, item: &str) -> bool {
    match species {
        Species::Nautilus | Species::ZombieNautilus => item.ends_with("_nautilus_armor"),
        Species::Horse | Species::ZombieHorse => item.ends_with("_horse_armor"),
        Species::Llama | Species::TraderLlama => item.ends_with("_carpet"),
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

/// `Camel.getMaxPassengers`: у верблюда два места, у остальных верховых мобов
/// одно. Возвращает свободное место: 0 — переднее (управляющее), 1 — заднее.
pub fn ride_seat(species: Species, front: bool, rear: bool) -> Option<usize> {
    if !front {
        Some(0)
    } else if species.is_camel() && !rear {
        Some(1)
    } else {
        None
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

/// `Creeper.tick` до `super.tick`: набухание и взрыв. `true` — взорвался.
fn creeper_tick(m: &mut Mob) -> bool {
    if m.ignited {
        m.swell_dir = 1;
    }
    if m.swell_dir > 0 && m.swell == 0 {
        m.out.push(Out::Primed);
    }
    m.swell = (m.swell + m.swell_dir).max(0);
    if m.swell >= m.max_swell {
        m.swell = m.max_swell;
        let k = if m.powered { 2.0 } else { 1.0 };
        m.out.push(Out::Explode(m.explosion_radius as f32 * k));
        return true;
    }
    false
}

/// Источник урона (`DamageSource`): откуда и кто.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Source {
    /// Точка источника: отбрасывание от неё. Урон с точкой (удар, стрела,
    /// взрыв) пугает животных (`#panic_causes`), урон среды без точки — нет.
    pub from: Option<[f64; 3]>,
    /// Обидчик (`lastHurtByMob`) — UUID игрока: его берёт целью `HurtByTargetGoal`.
    pub attacker: Option<u128>,
    /// Снаряд (`AbstractArrow`/`WindCharge`): визер во второй половине
    /// здоровья (`isPowered`) такой урон игнорирует.
    pub projectile: bool,
    /// Ключ `damage_type`; пусто — `generic`. Для событий плагинов ещё
    /// `poison`, `melting` и `sweep`: в реестре их нет, а у Bukkit это
    /// отдельные причины.
    pub kind: &'static str,
    /// Сущность, которая задела моба сама (снаряд, динамит).
    pub direct: Option<(i32, &'static str)>,
    /// Плагины уже ответили на этот удар (`MobDamage` до расчёта).
    pub asked: bool,
    /// Уровень `breach`: ослабляет броню цели.
    pub breach: i32,
}

/// Виды урона, после которых ваниль зовёт `EnchantmentHelper.doPostAttackEffects`:
/// удары и снаряды, но не взрывы, зелья и сами шипы.
pub fn is_strike(kind: &str) -> bool {
    matches!(
        kind.strip_prefix("minecraft:").unwrap_or(kind),
        "player_attack"
            | "sweep"
            | "mob_attack"
            | "mob_attack_no_aggro"
            | "mace_smash"
            | "spear"
            | "sting"
            | "spit"
            | "arrow"
            | "trident"
            | "mob_projectile"
            | "fireball"
            | "wither_skull"
    )
}

/// Принятый урон, о котором плагины ещё не знают: `EntityDamageEvent` уходит
/// на следующем шаге, когда замок мобов свободен.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wound {
    pub src: Source,
    /// Урон события и сколько здоровья он снял.
    pub amount: f32,
    pub lost: f32,
    pub knock: [f64; 3],
    invulnerable: u8,
    last_damage: f32,
    last_hurt_by: Option<(u128, u32)>,
    dragon_phase: u8,
}

impl Wound {
    /// Отмена: отбрасывание, неуязвимость и память об обидчике — как до удара.
    pub fn undo(&self, m: &mut Mob) {
        for i in 0..3 {
            m.vel[i] -= self.knock[i];
        }
        m.invulnerable = self.invulnerable;
        m.last_damage = self.last_damage;
        m.last_hurt_by = self.last_hurt_by;
        m.dragon_phase = self.dragon_phase;
    }
}

/// Записывать ли раны: есть слушатели `EntityDamageEvent`.
pub static LOG_WOUNDS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl Source {
    /// Чары оружия `breach`.
    pub fn breach(mut self, level: i32) -> Self {
        self.breach = level;
        self
    }

    pub fn at(from: [f64; 3], attacker: Option<u128>) -> Self {
        Self {
            from: Some(from),
            attacker,
            ..Self::default()
        }
    }

    /// Урон среды: ключ `damage_type`.
    pub fn of(kind: &'static str) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }

    pub fn kind(self, kind: &'static str) -> Self {
        Self { kind, ..self }
    }

    pub fn via(self, direct: Option<(i32, &'static str)>) -> Self {
        Self { direct, ..self }
    }

    pub fn asked(self) -> Self {
        Self {
            asked: true,
            ..self
        }
    }

    /// Урон снарядом: `WitherBoss.hurtServer` отбрасывает его при `isPowered`.
    pub fn projectile(from: [f64; 3], attacker: Option<u128>) -> Self {
        Self {
            from: Some(from),
            attacker,
            projectile: true,
            ..Self::default()
        }
    }
}

/// Удар по мобу (`LivingEntity.hurt`): неуязвимость, отбрасывание, память об
/// обидчике и источнике (для `HurtByTargetGoal` и `PanicGoal`).
/// `None` — урон не прошёл; `Some(true)` — моб умер.
/// `LivingEntity.causeFallDamage`: урон только за высоту сверх безопасной.
pub fn fall_damage(fall: f64, safe: f32) -> f32 {
    ((fall - f64::from(safe)).ceil()).max(0.0) as f32
}

/// `Frog.calculateFallDamage`: `super.calculateFallDamage(distance, multiplier) - 5`.
pub fn fall_damage_for(species: Species, fall: f64, safe: f32) -> f32 {
    let base = fall_damage(fall, safe);
    if species == Species::Frog {
        (base - 5.0).max(0.0)
    } else {
        base
    }
}

/// `LivingEntity.knockback(power, xd, zd)`: отбрасывание по единичному
/// направлению `(xd, zd)`; вверх — только стоя на земле.
pub fn knockback(m: &mut Mob, power: f64, xd: f64, zd: f64) {
    let power = power
        * (1.0
            - m.attr(
                "minecraft:knockback_resistance",
                m.species.info().knockback_resistance,
            ));
    if power <= 0.0 {
        return;
    }
    let len = (xd * xd + zd * zd).sqrt();
    if len <= 1e-4 {
        return;
    }
    let before = m.vel;
    m.vel[0] = m.vel[0] / 2.0 - xd / len * power;
    m.vel[2] = m.vel[2] / 2.0 - zd / len * power;
    if m.on_ground {
        m.vel[1] = (m.vel[1] / 2.0 + power).min(0.4);
    }
    // Прибавку заберёт `EntityKnockbackEvent` после замка мобов.
    let held = m.knock.unwrap_or_default();
    m.knock = Some(std::array::from_fn(|i| held[i] + m.vel[i] - before[i]));
}

/// `Axolotl.hurtServer`: `nextInt(3) == 0`, `nextInt(3) < damage`,
/// урон не смертельный.
pub fn axolotl_plays_dead(first: u8, second: u8, amount: f32, health: f32) -> bool {
    first.is_multiple_of(3) && f32::from(second % 3) < amount && amount < health
}

/// `Enderman.hurtServer`: снаряд (`IS_PROJECTILE`) телепортирует без урона;
/// урон от не-живого источника с шансом 9/10 тоже телепортирует, от живого —
/// нет. `roll` — `RandomSource.nextInt(10)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndermanHit {
    Deflect,
    Teleport,
    Plain,
}

pub fn enderman_hit(projectile: bool, has_attacker: bool, roll: u32) -> EndermanHit {
    if projectile {
        EndermanHit::Deflect
    } else if !has_attacker && !roll.is_multiple_of(10) {
        EndermanHit::Teleport
    } else {
        EndermanHit::Plain
    }
}

pub fn hurt(m: &mut Mob, mut amount: f32, src: Source, knockback_power: f64) -> Option<bool> {
    if !m.alive() {
        return None;
    }
    // `Entity.isInvulnerableToBase` (`#bypasses_invulnerability`).
    if m.immune
        && !matches!(
            src.kind,
            "minecraft:out_of_world" | "minecraft:generic_kill"
        )
    {
        return None;
    }
    if m.species == Species::SulfurCube {
        if m.sulfur.fuse >= 0 {
            return None;
        }
        if m.sulfur_filled()
            && let Some(from) = src.from
            && (src.projectile || knockback_power > 0.0)
        {
            m.sulfur_hit(from, None, amount, 0.0);
            return Some(false);
        }
    }
    // `Enderman.hurtServer`: снаряд не ранит, а запускает телепорт.
    let enderman = (m.species == Species::Enderman).then(|| {
        enderman_hit(
            src.projectile,
            src.attacker.is_some(),
            rand::random::<u32>() % 10,
        )
    });
    if enderman == Some(EndermanHit::Deflect) {
        m.enderman_teleport = true;
        m.enderman_teleport_attempts = 64; // `repeatedlyTryToTeleport`
        return None;
    }
    // `Armadillo.hurtServer`: в шаре урон `(amount − 1) / 2`.
    if m.species == Species::Armadillo && m.armadillo_state != ARMADILLO_IDLE {
        amount = ((amount - 1.0) / 2.0).max(0.0);
    }
    // `EnderDragon.hurt`: в фазе `DYING` урон не проходит.
    if m.species == Species::EnderDragon && m.dragon_phase == DRAGON_DYING {
        return None;
    }
    // `Axolotl.hurtServer`: в воде после не смертельного удара притворяется
    // мёртвым на 200 тиков (`PLAY_DEAD_TICKS`).
    if m.species == Species::Axolotl
        && !m.no_ai
        && m.in_water
        && m.axolotl_play_dead == 0
        && (src.from.is_some() || src.attacker.is_some())
        && axolotl_plays_dead(rand::random(), rand::random(), amount, m.health)
    {
        m.axolotl_play_dead = 200;
    }
    // `WitherBoss.hurtServer`: во второй половине здоровья (`isPowered`)
    // стрелы и ветряные заряды не ранят.
    if src.projectile && m.species == Species::Wither && m.health <= m.max_health() / 2.0 {
        return None;
    }
    // `Shulker.hurtServer`: закрытая крышка (`isClosed`) не пропускает стрелы.
    if src.projectile && m.species == Species::Shulker && m.shulker_peek == 0 {
        return None;
    }
    // `Breeze.deflection`: снаряды отражаются, урона нет.
    if src.projectile && m.species == Species::Breeze {
        return None;
    }
    // `Creaking`: пока на него смотрят, урон не проходит.
    if m.species == Species::Creaking && m.creaking_observed {
        return None;
    }
    let mut wound = Wound {
        src,
        amount: 0.0,
        lost: 0.0,
        knock: m.vel,
        invulnerable: m.invulnerable,
        last_damage: m.last_damage,
        last_hurt_by: m.last_hurt_by,
        dragon_phase: m.dragon_phase,
    };
    let dealt = if m.invulnerable > INVULNERABLE / 2 {
        if amount <= m.last_damage {
            return None;
        }
        amount - m.last_damage
    } else {
        m.invulnerable = INVULNERABLE;
        amount
    };
    m.last_damage = amount;
    wound.amount = dealt;
    let taken = m.absorb(dealt, &src);
    wound.lost = m.health.min(taken);
    m.health = (m.health - taken).max(0.0);
    if dealt > 0.0 {
        // `Mob.playHurtSound` → `resetAmbientSoundTime`: таймер ambient
        // откатывается на `-getAmbientSoundInterval()`.
        m.ambient = -m.species.ambient_interval();
    }
    if m.species == Species::CopperGolem && dealt > 0.0 {
        // `CopperGolem.actuallyHurt`: урон сбрасывает задачу в IDLE.
        m.golem_state = GOLEM_STATE_IDLE;
    }
    if m.species == Species::Warden && dealt > 0.0 && !m.no_ai {
        // `Warden.hurtServer`: `ANGRY (80) + 20` обидчику; при прямом ударе
        // или ближе 5 блоков сразу ставит его целью (`setAttackTarget`).
        if let Some(attacker) = src.attacker {
            m.warden_increase_anger(attacker, 100);
            let direct = !src.projectile;
            let close = src.from.is_some_and(|f| dist2(f, m.pos) <= 25.0);
            if m.target.is_none() && (direct || close) {
                m.target = Some(attacker);
                m.sonic_cooldown = 200;
                m.warden_roar_target = None;
                m.warden_roar_remaining = 0;
                m.pose = POSE_STANDING;
            }
        }
    }
    if enderman == Some(EndermanHit::Teleport) && dealt > 0.0 {
        m.enderman_teleport = true;
        m.enderman_teleport_attempts = 1;
    }
    // `Shulker.hurtServer`: ниже половины здоровья 1/4 ударов переносит моба.
    if m.species == Species::Shulker
        && dealt > 0.0
        && m.health < m.max_health() / 2.0
        && rand::random::<u32>().is_multiple_of(4)
    {
        m.shulker_teleport = true;
    }
    // `Silverfish.hurtServer` → `SilverfishWakeUpFriendsGoal.notifyHurt`.
    if m.species == Species::Silverfish && dealt > 0.0 {
        m.silverfish_wake = 20;
    }
    m.no_action = 0;
    m.last_damage_source = Some((m.tick_count, src.from.is_some()));
    if let Some(a) = src.attacker {
        m.last_hurt_by = Some((a, m.tick_count));
        if is_strike(src.kind) {
            m.strikes.push((a, src.direct.is_none() && !src.projectile));
        }
        // `AbstractNautilus.hurtServer` → `NautilusAi.setAngerTarget`:
        // принятый урон живым обидчиком запоминается на 400 тиков (`ANGRY_AT`).
        if m.species.is_nautilus() && dealt > 0.0 && a != m.uuid && !(m.tamed && m.owner == Some(a))
        {
            m.nautilus_angry_at = Some(a);
            m.nautilus_anger_ttl = 400;
        }
        if m.species == Species::Piglin && dealt > 0.0 {
            m.piglin_admiring_disabled = PIGLIN_ADMIRE_DISABLED_TICKS;
        }
        // `Zombie.hurtServer`: на сложной сложности зомби может позвать
        // подкрепление; саму проверку уровня делает обработчик `Out`.
        if dealt > 0.0
            && matches!(
                m.species,
                Species::Zombie | Species::Husk | Species::Drowned | Species::ZombieVillager
            )
            && rand::random::<f64>() < m.reinforcement_chance
        {
            m.out.push(Out::Reinforce { attacker: a });
        }
    }
    if let Some(from) = src.from {
        knockback(m, knockback_power, from[0] - m.pos[0], from[2] - m.pos[2]);
    }
    if !src.asked && dealt > 0.0 && LOG_WOUNDS.load(std::sync::atomic::Ordering::Relaxed) {
        wound.knock = std::array::from_fn(|i| m.vel[i] - wound.knock[i]);
        m.wounds.push(wound);
    }
    if m.health <= 0.0 {
        // `EnderDragon.handleKillingBlow`: кроме `HOVERING` (`isSitting`)
        // дракон остаётся с 1 HP и уходит в `DYING`, чтобы долететь до подиума.
        if m.species == Species::EnderDragon && m.dragon_phase != DRAGON_HOVERING {
            m.health = 1.0;
            dragon_begin(m, DRAGON_DYING, None);
            return Some(false);
        }
        m.death_time = 1;
        return Some(true);
    }
    Some(false)
}

// --- Свет, солнце и исчезновение -------------------------------------------

/// Ключевые кадры `gameplay/sky_light_level` в `timeline/day.json`: множитель
/// к 15, линейно между кадрами, по кругу с периодом 24000.
const SKY_LIGHT_KEYFRAMES: [(f32, f32); 4] = [
    (133.0, 1.0),
    (11867.0, 1.0),
    (13670.0, 0.26666668),
    (22330.0, 0.26666668),
];

/// `KeyframeTrack` с линейным переходом: значение в тике `t` периода 24000.
fn sky_light_factor(t: f32) -> f32 {
    let n = SKY_LIGHT_KEYFRAMES.len();
    // Последний кадр, не позже `t`; до первого — последний прошлого периода.
    let i = SKY_LIGHT_KEYFRAMES
        .iter()
        .rposition(|k| k.0 <= t)
        .unwrap_or(n - 1);
    let (t0, v0) = SKY_LIGHT_KEYFRAMES[i];
    let (t1, v1) = SKY_LIGHT_KEYFRAMES[(i + 1) % n];
    let span = (t1 - t0).rem_euclid(24000.0);
    let x = (t - t0).rem_euclid(24000.0) / span;
    v0 + (v1 - v0) * x
}

/// Затемнение неба (`Level.updateSkyBrightness`): `(int)(15 − SKY_LIGHT_LEVEL)`.
/// Уровень — 15, умноженное на таймлайн дня, затем слои погоды
/// (`WeatherAttributes`): дождь без грозы тянет к 4 с долей 0.3125, гроза — с
/// долей 0.52734375. `day` — время суток, дождь и гроза — 0..1.
/// `DifficultyInstance.calculateDifficulty` без inhabitedTime (0) и с
/// нулевой лунной поправкой: `id × (0.75 + 0.25 × g)`, где `g` растёт от
/// 72000 до 1440000 тиков мира (`world_time` — `getGameTime`); у Easy
/// локальная часть ×0.5 (здесь 0).
pub fn phantom_effective_difficulty(id: u8, world_time: i64) -> f32 {
    if id == 0 {
        return 0.0;
    }
    let global = ((world_time as f32 - 72_000.0) / 1_440_000.0).clamp(0.0, 1.0);
    let factor = 0.75 + global * 0.25;
    f32::from(id) * factor
}

/// `NaturalSpawner.isValidEmptySpawnBlock` для фантома: не полный блок, не
/// источник сигнала, без жидкости, не в `#prevent_mob_spawning_inside` и не
/// опасный блок (`isBlockDangerous` для не-огнестойкого моба).
pub fn phantom_spawn_cell_ok(
    name: &str,
    full_shape: bool,
    fluid: bool,
    signal_source: bool,
    prevent_mob_spawning_inside: bool,
) -> bool {
    !full_shape
        && !fluid
        && !signal_source
        && !prevent_mob_spawning_inside
        && !spawn_cell_forbidden(name)
}

pub fn sky_darken(day: f32, rain: f32, thunder: f32) -> i32 {
    let mut level = 15.0 * sky_light_factor(day.rem_euclid(24000.0));
    let lerp = |a: f32, from: f32, to: f32| from + a * (to - from);
    let rain_only = rain - thunder;
    if rain_only > 0.0 {
        level = lerp(rain_only, level, lerp(0.3125, level, 4.0));
    }
    if thunder > 0.0 {
        level = lerp(thunder, level, lerp(0.52734375, level, 4.0));
    }
    (15.0 - level) as i32
}

/// `getMaxLocalRawBrightness`: блочный свет или небесный минус затемнение.
pub fn raw_brightness(sky: u8, block: u8, darken: i32) -> u8 {
    block.max((i32::from(sky) - darken).clamp(0, 15) as u8)
}

/// `LightTexture.getBrightness` при `ambient_light` 0: `f / (4 − 3f)`, `f = уровень / 15`.
pub fn brightness(level: u8) -> f32 {
    let f = f32::from(level.min(15)) / 15.0;
    f / (4.0 - 3.0 * f)
}

/// `Mob.isSunBurnTick`: светло снаружи (`skyDarken < 4`), яркость у глаз
/// больше 0.5, бросок `nextFloat × 30 < (яркость − 0.4) × 2`, не мокрый и
/// видит небо. `raw` — сырая яркость у глаз, `r` — `nextFloat`.
pub fn sun_burn_tick(raw: u8, darken: i32, sees_sky: bool, wet: bool, r: f64) -> bool {
    if darken >= 4 || wet || !sees_sky {
        return false;
    }
    let br = brightness(raw);
    br > 0.5 && (r as f32) * 30.0 < (br - 0.4) * 2.0
}

/// Световые правила спавна монстров измерения (`DimensionType`):
/// предел блочного света и диапазон `monster_spawn_light_level`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonsterLight {
    pub block_limit: u8,
    pub level: (u8, u8),
}

impl MonsterLight {
    /// Оверворлд и Край: блочный свет 0, уровень `uniform(0, 7)`.
    pub const OVERWORLD: Self = Self {
        block_limit: 0,
        level: (0, 7),
    };
    /// Ад: блочный свет до 15 не мешает, уровень 7.
    pub const NETHER: Self = Self {
        block_limit: 15,
        level: (7, 7),
    };
}

/// `Monster.isDarkEnoughToSpawn`: небесный свет больше `nextInt(32)` — нет;
/// блочный выше предела — нет; иначе сырая яркость (в грозу затемнение 10)
/// не выше случайного уровня из диапазона.
pub fn dark_enough(
    sky: u8,
    block: u8,
    darken: i32,
    thundering: bool,
    rules: MonsterLight,
    rand: &mut dyn FnMut() -> f64,
) -> bool {
    let roll = (rand() * 32.0).floor() as i32;
    if i32::from(sky) > roll {
        return false;
    }
    if rules.block_limit < 15 && block > rules.block_limit {
        return false;
    }
    let raw = raw_brightness(sky, block, if thundering { 10 } else { darken });
    let (lo, hi) = rules.level;
    let sample = lo + ((rand() * f64::from(hi - lo + 1)).floor() as u8).min(hi - lo);
    raw <= sample
}

/// `Animal.isBrightEnoughToSpawn`: `getRawBrightness(pos, 0) > 8`.
pub fn bright_enough(sky: u8, block: u8) -> bool {
    raw_brightness(sky, block, 0) > 8
}

/// `PatrollingMonster.canBeLeader`: ведьма и разоритель капитанами не бывают.
pub fn can_be_patrol_leader(s: Species) -> bool {
    s.is_raider() && !matches!(s, Species::Witch | Species::Ravager)
}

/// Есть ли домашний POI (`minecraft:home`) в радиусе `radius` от точки.
pub fn raid_home_near(homes: &[[i32; 3]], pos: [i32; 3], radius: i32) -> bool {
    let r2 = i64::from(radius) * i64::from(radius);
    homes.iter().any(|h| {
        let dx = i64::from(h[0] - pos[0]);
        let dy = i64::from(h[1] - pos[1]);
        let dz = i64::from(h[2] - pos[2]);
        dx * dx + dy * dy + dz * dz <= r2
    })
}

/// `CreakingHeartBlockEntity.updateCreakingState`: без брёвен и без защитника
/// сердце `uprooted`; иначе по времени суток `awake`/`dormant`
/// (`CreakingHeartState.AWAKE` в `blocks.json` — именно `awake`).
pub fn creaking_heart_state(logs: bool, protected: bool, awake: bool) -> &'static str {
    if !logs && !protected {
        "uprooted"
    } else if awake {
        "awake"
    } else {
        "dormant"
    }
}

/// Что `Mob.checkDespawn` знает о мобе снаружи его полей.
#[derive(Clone, Copy, Debug, Default)]
pub struct DespawnCtx {
    /// `Entity.isPassenger`: едет на ком-то или в чём-то.
    pub passenger: bool,
    /// `Raider.getCurrentRaid() != null`: числится в идущем рейде.
    pub in_raid: bool,
}

/// `Mob.requiresCustomPersistence` с переопределениями видов: наездник,
/// моб на поводке, разбойник рейда, эндермен с блоком. Ведро
/// (`Bucketable.fromBucket`) ставит `persistenceRequired`, поэтому
/// отдельной проверки ему не нужно.
pub fn requires_custom_persistence(m: &Mob, ctx: DespawnCtx) -> bool {
    ctx.passenger
        || (m.species.is_nautilus() && m.tamed)
        || m.leash.is_some()
        || (ctx.in_raid && m.species.is_raider())
        || (m.species == Species::Enderman && m.carried_block.is_some())
        || (m.species == Species::SulfurCube && (m.sulfur.from_bucket || m.body_armor.is_some()))
}

/// `Mob.removeWhenFarAway(d2)` с переопределениями видов.
pub fn remove_when_far_away(m: &Mob, ctx: DespawnCtx) -> bool {
    match m.species {
        // `AbstractFish`/`Axolotl`: `!fromBucket() && !hasCustomName()`.
        Species::Cod
        | Species::Salmon
        | Species::TropicalFish
        | Species::Pufferfish
        | Species::Axolotl => m.custom_name.is_none(),
        // `Cat`: бродячая кошка уходит, проживши 2400 тиков.
        Species::Cat => !m.tamed && m.tick_count > 2400,
        // `ZombieVillager`: не во время лечения и не торговавший.
        Species::ZombieVillager => m.conversion_time <= 0 && m.villager_xp == 0,
        // Переопределяют `true` поверх `Animal`.
        Species::ZombieHorse | Species::Hoglin => true,
        // `AbstractNautilus`, `CamelHusk`: тоже `true`.
        Species::Nautilus | Species::ZombieNautilus | Species::CamelHusk => true,
        // `Ocelot`: доверяющий, названный или на поводке остаётся.
        Species::Ocelot => !m.ocelot_trusting && m.tick_count > 2400 && m.custom_name.is_none(),
        // `Allay` и `Warden`: никогда.
        Species::Allay | Species::Warden => false,
        // `Animal` и `AbstractGolem`: никогда (курица-жокей не ставится).
        s if s.stays_far() => false,
        // `Raider`: в рейде держится; `PatrollingMonster`: патрульный
        // уходит только дальше 128 блоков (`!patrolling || d2 > 16384`,
        // дальняя проверка идёт отдельно в `check_despawn`).
        s if s.is_raider() => !ctx.in_raid && !m.patrolling,
        _ => true,
    }
}

/// `EntityType.isAllowedInPeaceful`: `notInPeaceful` стоит у всех монстров,
/// кроме зомби-лошади, шалкера, пиглина, дракона и пары новых видов.
pub fn allowed_in_peaceful(species: Species) -> bool {
    !species.is_monster()
        || matches!(
            species,
            Species::ZombieHorse
                | Species::Shulker
                | Species::Piglin
                | Species::EnderDragon
                | Species::SulfurCube
        )
}

/// `Mob.checkDespawn`. `nearest` — квадрат расстояния до ближайшего игрока
/// (`None` — игроков нет, тогда ничего не делаем), `r` — `nextInt(800)`
/// как доля [0, 1). `true` — убрать моба.
///
/// Как в ванили, имя само по себе моба не держит: держит
/// `persistenceRequired`, который ставит бирка (`NameTagItem`), а у рыб и
/// аксолотлей — `removeWhenFarAway`.
pub fn check_despawn(
    m: &mut Mob,
    ctx: DespawnCtx,
    nearest: Option<f64>,
    peaceful: bool,
    r: f64,
) -> bool {
    match m.species {
        // `EnderDragon.checkDespawn` пуст; кристалл Края — не `Mob`.
        Species::EnderDragon | Species::EndCrystal => return false,
        // `WitherBoss.checkDespawn`: только мирная сложность.
        Species::Wither => {
            if peaceful {
                return true;
            }
            m.no_action = 0;
            return false;
        }
        _ => {}
    }
    if peaceful && !allowed_in_peaceful(m.species) {
        return true;
    }
    if m.persistent || requires_custom_persistence(m, ctx) {
        m.no_action = 0;
        return false;
    }
    let Some(d2) = nearest else {
        return false;
    };
    let despawn = m.species.category().despawn_distance();
    let far_patrol = m.patrolling && m.species.is_raider() && !ctx.in_raid && d2 > 16384.0;
    if d2 > despawn * despawn && (far_patrol || remove_when_far_away(m, ctx)) {
        return true;
    }
    let keep = NO_DESPAWN_DISTANCE * NO_DESPAWN_DISTANCE;
    if m.no_action > IDLE_DESPAWN_TICKS
        && r < 1.0 / 800.0
        && d2 > keep
        && remove_when_far_away(m, ctx)
    {
        return true;
    }
    if d2 < keep {
        m.no_action = 0;
    }
    false
}

// --- Естественный спавн ----------------------------------------------------

/// Строка `spawns_by_category` биома: вид (`None` — его пока нет в сервере),
/// вес и размер группы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpawnEntry {
    pub species: Option<Species>,
    pub weight: u32,
    pub min: u32,
    pub max: u32,
}

/// `StructureSpawnOverride`: список мобов структуры и рамка, по которой он
/// действует (`piece` — по куску, `full` — по всему старту).
#[derive(Clone, Debug)]
pub struct StructureSpawn {
    pub full_box: bool,
    pub entries: Vec<SpawnEntry>,
}

/// Первая структура в точке, у которой есть `spawn_overrides` этой категории
/// (`ChunkGenerator.getMobsAt` перебирает структуры старта).
pub fn structure_spawn_for<'a>(
    piece_names: &std::collections::HashSet<String>,
    full_names: &std::collections::HashSet<String>,
    spawns: &'a std::collections::HashMap<
        String,
        std::collections::HashMap<String, StructureSpawn>,
    >,
    cat: Category,
) -> Option<&'a StructureSpawn> {
    piece_names.iter().chain(full_names).find_map(|name| {
        let spawn = spawns
            .get(name)
            .and_then(|by_category| by_category.get(cat.key()))?;
        let inside = if spawn.full_box {
            full_names.contains(name)
        } else {
            piece_names.contains(name)
        };
        inside.then_some(spawn)
    })
}

/// Взвешенный выбор (`WeightedList.getRandom`). Неизвестный вид остаётся в
/// весах: его доля просто не спавнится, а доля зомби остаётся ванильной.
pub fn pick_entry(entries: &[SpawnEntry], r: f64) -> Option<SpawnEntry> {
    let total: u32 = entries.iter().map(|e| e.weight).sum();
    if total == 0 {
        return None;
    }
    let mut pick = ((r * f64::from(total)).floor() as u32).min(total - 1);
    for e in entries {
        if pick < e.weight {
            return Some(*e);
        }
        pick -= e.weight;
    }
    None
}

/// Максимум мобов за один заход в чанк (`Mob.getMaxSpawnClusterSize`).
pub const MAX_CLUSTER: u32 = 4;

/// `PotentialCalculator`: накопленный заряд мобов за цикл спавна.
#[derive(Clone, Debug, Default)]
pub struct SpawnPotential {
    charges: Vec<([i32; 3], f64)>,
}

impl SpawnPotential {
    /// `PotentialCalculator.getPotentialEnergyChange` (заряд моба — множитель).
    pub fn energy(&self, pos: [i32; 3], charge: f64) -> f64 {
        if charge == 0.0 {
            return 0.0;
        }
        let mut sum = 0.0;
        for &(other, value) in &self.charges {
            let d = dist_sqr(other, pos);
            if d == 0.0 {
                return f64::INFINITY;
            }
            sum += value / d.sqrt();
        }
        sum * charge
    }

    pub fn add(&mut self, pos: [i32; 3], charge: f64) {
        if charge != 0.0 {
            self.charges.push((pos, charge));
        }
    }
}

fn dist_sqr(a: [i32; 3], b: [i32; 3]) -> f64 {
    let dx = f64::from(a[0] - b[0]);
    let dy = f64::from(a[1] - b[1]);
    let dz = f64::from(a[2] - b[2]);
    dx * dx + dy * dy + dz * dz
}

/// `ChunkMap.playerIsCloseEnoughForSpawning`: центр чанка и строго меньше
/// 128² по XZ. Игроки без `collects` (наблюдатели, мёртвые) не попадают.
pub fn players_near_chunk(players: &[[f64; 3]], (cx, cz): (i32, i32)) -> Vec<usize> {
    let (x, z) = (f64::from(cx * 16 + 8), f64::from(cz * 16 + 8));
    players
        .iter()
        .enumerate()
        .filter(|(_, p)| (p[0] - x).powi(2) + (p[2] - z).powi(2) < 16384.0)
        .map(|(i, _)| i)
        .collect()
}

/// `LocalMobCapCalculator.MobCounts.canSpawn`: хотя бы у одного nearby-игрока
/// счётчик категории меньше `MobCategory.maxInstancesPerChunk`.
pub fn local_cap_allows(counts: &[u32], max: u32) -> bool {
    counts.iter().any(|&c| c < max)
}

/// `NaturalSpawner.spawnCategoryForPosition`: три группы от точки `start`,
/// в каждой до `ceil(4·r)` шагов со сдвигом `nextInt(6) − nextInt(6)` по X и Z;
/// вид выбирается на первом подходящем шаге, и тогда число шагов становится
/// размером группы. Всего не больше [`MAX_CLUSTER`].
///
/// `nearest(pos)` — квадрат расстояния до ближайшего игрока от центра клетки
/// (`None` — игроков нет), `fits(вид, pos, d2)` — все проверки места: дальность
/// от игроков и точки спавна, опора, свободное место, свет. Возвращает, кого
/// и где поставить.
pub fn spawn_packs(
    start: [i32; 3],
    entries: &[SpawnEntry],
    override_at: &mut dyn FnMut([i32; 3]) -> Option<Vec<SpawnEntry>>,
    nearest: &mut dyn FnMut([i32; 3]) -> Option<f64>,
    fits: &mut dyn FnMut(Species, [i32; 3], f64) -> bool,
    rand: &mut dyn FnMut() -> f64,
) -> Vec<(Species, [i32; 3], bool)> {
    let mut out = Vec::new();
    let next_int = |rand: &mut dyn FnMut() -> f64, n: u32| {
        ((rand() * f64::from(n)).floor() as i32).min(n as i32 - 1)
    };
    for _ in 0..3 {
        let (mut x, mut z) = (start[0], start[2]);
        // Первый моб группы — взрослый (`AgeableMobGroupData.groupSize == 0`).
        let mut first = true;
        let mut chosen: Option<SpawnEntry> = None;
        let mut steps = (rand() * 4.0).ceil() as u32;
        let mut q = 0;
        while q < steps {
            q += 1;
            x += next_int(rand, 6) - next_int(rand, 6);
            z += next_int(rand, 6) - next_int(rand, 6);
            let pos = [x, start[1], z];
            let Some(d2) = nearest(pos) else {
                continue;
            };
            // `isRightDistanceToPlayerAndSpawnPoint`.
            if d2 <= MIN_SPAWN_DISTANCE * MIN_SPAWN_DISTANCE {
                continue;
            }
            let entry = match chosen {
                Some(e) => e,
                None => {
                    // `ChunkGenerator.getMobsAt` считается в этой точке:
                    // структура может начаться уже внутри пакета.
                    let overridden = override_at(pos);
                    let list = overridden.as_deref().unwrap_or(entries);
                    let Some(e) = pick_entry(list, rand()) else {
                        break;
                    };
                    chosen = Some(e);
                    steps = e.min + next_int(rand, 1 + e.max.saturating_sub(e.min)).max(0) as u32;
                    e
                }
            };
            // Вид, которого в сервере нет: группа пропадает целиком.
            let Some(species) = entry.species else {
                break;
            };
            // `isValidSpawnPostitionForType`: исчезающие не дальше 128 блоков.
            let despawn = species.category().despawn_distance();
            if species.category().despawns() && d2 > despawn * despawn {
                continue;
            }
            if !fits(species, pos, d2) {
                continue;
            }
            out.push((species, pos, first));
            first = false;
            if out.len() as u32 >= MAX_CLUSTER {
                return out;
            }
        }
    }
    out
}

/// Пусто ли место под рамку моба `w × h` с ногами в `feet` (`Level.noCollision`
/// для `EntityType.getSpawnAABB`). `shape` — коробки блока в долях клетки.
pub fn box_free<'r>(
    feet: [f64; 3],
    w: f64,
    h: f64,
    shape: &dyn Fn([i32; 3]) -> &'r [[f64; 6]],
) -> bool {
    let half = w / 2.0;
    let lo = [feet[0] - half, feet[1], feet[2] - half];
    let hi = [feet[0] + half, feet[1] + h, feet[2] + half];
    let cell = |v: f64| v.floor() as i32;
    for x in cell(lo[0])..=cell(hi[0] - EPS) {
        for y in cell(lo[1]) - 1..=cell(hi[1] - EPS) {
            for z in cell(lo[2])..=cell(hi[2] - EPS) {
                for b in shape([x, y, z]) {
                    if b[3] + f64::from(x) > lo[0] + EPS
                        && b[0] + f64::from(x) < hi[0] - EPS
                        && b[4] + f64::from(y) > lo[1] + EPS
                        && b[1] + f64::from(y) < hi[1] - EPS
                        && b[5] + f64::from(z) > lo[2] + EPS
                        && b[2] + f64::from(z) < hi[2] - EPS
                    {
                        return false;
                    }
                }
            }
        }
    }
    true
}

/// Верхняя грань блока прочна целиком (`isFaceSturdy(UP)`): есть коробка,
/// закрывающая всю клетку по X и Z и доходящая до верха.
pub fn sturdy_top(boxes: &[[f64; 6]]) -> bool {
    boxes.iter().any(|b| {
        b[0] <= EPS && b[2] <= EPS && b[3] >= 1.0 - EPS && b[5] >= 1.0 - EPS && b[4] >= 1.0 - EPS
    })
}

/// Полный куб коллизии (`isCollisionShapeFullBlock`).
pub fn full_block(boxes: &[[f64; 6]]) -> bool {
    boxes.iter().any(|b| {
        b[0] <= EPS
            && b[1] <= EPS
            && b[2] <= EPS
            && b[3] >= 1.0 - EPS
            && b[4] >= 1.0 - EPS
            && b[5] >= 1.0 - EPS
    })
}

/// Блоки, на которых не спавнится никто из наших мобов (`isValidSpawn` =
/// `never` или только для особых видов: лёд — белые медведи, листва —
/// оцелоты и попугаи, магма — огнестойкие).
pub fn spawn_floor_forbidden(name: &str) -> bool {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    matches!(
        n,
        "bedrock" | "barrier" | "magma_block" | "ice" | "packed_ice" | "blue_ice" | "frosted_ice"
    ) || n.ends_with("glass")
        || n.ends_with("leaves")
}

/// Опасные для обычного моба блоки в месте спавна (`EntityType.isBlockDangerous`)
/// и запрещающие спавн внутри (`#prevents_mob_spawning_inside` — рельсы).
pub fn spawn_cell_forbidden(name: &str) -> bool {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    matches!(
        n,
        "fire"
            | "soul_fire"
            | "lava"
            | "magma_block"
            | "sweet_berry_bush"
            | "wither_rose"
            | "powder_snow"
            | "cactus"
    ) || n.ends_with("campfire")
        || n.ends_with("rail")
}

#[cfg(test)]
mod tests {
    #[test]
    fn vex_limited_life_discards() {
        let mut m = Mob::new(Species::Vex, [0.0; 3], 1);
        m.limited_life = 2;
        let mut rnd = || 0.5;
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &sight,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        vex_ai_step(&mut m, &mut s);
        assert!(!m.discard);
        vex_ai_step(&mut m, &mut s);
        assert!(m.discard);
        assert!(m.no_gravity);
    }

    #[test]
    fn creaking_heart_state_matches_vanilla() {
        assert_eq!(creaking_heart_state(false, false, true), "uprooted");
        assert_eq!(creaking_heart_state(false, false, false), "uprooted");
        assert_eq!(creaking_heart_state(false, true, true), "awake");
        assert_eq!(creaking_heart_state(false, true, false), "dormant");
        assert_eq!(creaking_heart_state(true, false, true), "awake");
        assert_eq!(creaking_heart_state(true, false, false), "dormant");
    }

    #[test]
    fn new_passive_species_food_matches_vanilla() {
        assert!(Species::Mooshroom.is_food("minecraft:wheat"));
        assert!(Species::Rabbit.is_food("minecraft:carrot"));
        assert!(Species::Rabbit.is_food("minecraft:golden_carrot"));
        assert!(Species::Rabbit.is_food("minecraft:dandelion"));
        assert!(!Species::Rabbit.is_food("minecraft:wheat"));
        assert!(Species::PolarBear.is_food("minecraft:cod"));
        assert!(Species::PolarBear.is_food("minecraft:salmon"));
        assert!(!Species::PolarBear.is_food("minecraft:beef"));
        // `#minecraft:ocelot_food`: только треска и лосось.
        assert!(Species::Ocelot.is_food("minecraft:cod"));
        assert!(Species::Ocelot.is_food("minecraft:salmon"));
        assert!(!Species::Ocelot.is_food("minecraft:tropical_fish"));
        assert!(Species::Fox.is_food("minecraft:sweet_berries"));
        assert!(Species::Fox.is_food("minecraft:glow_berries"));
        assert!(!Species::Fox.is_food("minecraft:cod"));
        assert!(Species::Goat.is_food("minecraft:wheat"));
        assert!(!Species::Goat.is_food("minecraft:sweet_berries"));
        assert!(Species::Panda.is_food("minecraft:bamboo"));
        assert!(!Species::Panda.is_food("minecraft:wheat"));
        assert!(Species::Frog.is_food("minecraft:slime_ball"));
        assert!(!Species::Frog.is_food("minecraft:bamboo"));
        assert!(Species::Sniffer.is_food("minecraft:torchflower_seeds"));
        assert!(!Species::Sniffer.is_food("minecraft:slime_ball"));
        assert!(Species::Strider.is_food("minecraft:warped_fungus"));
        assert!(!Species::Strider.is_food("minecraft:wheat"));
        assert!(Species::Turtle.is_food("minecraft:seagrass"));
        assert!(!Species::Turtle.is_food("minecraft:warped_fungus"));
        assert!(Species::Tadpole.is_food("minecraft:slime_ball"));
        assert!(!Species::Tadpole.is_food("minecraft:seagrass"));
        assert!(Species::Camel.is_food("minecraft:cactus"));
        assert!(!Species::Camel.is_food("minecraft:wheat"));
        assert!(Species::Mule.is_food("minecraft:hay_block"));
        assert!(Species::Donkey.is_food("minecraft:golden_apple"));
        assert!(!Species::Mule.is_food("minecraft:cactus"));
        assert!(Species::Mule.is_tempted("minecraft:golden_carrot"));
        assert!(!Species::Mule.is_tempted("minecraft:wheat"));
        assert!(Species::SkeletonHorse.is_food("minecraft:golden_apple"));
        assert!(Species::Llama.is_food("minecraft:hay_block"));
        assert!(Species::TraderLlama.is_food("minecraft:wheat"));
        assert!(!Species::Llama.is_food("minecraft:golden_apple"));
        assert!(Species::Llama.is_tempted("minecraft:hay_block"));
        assert!(!Species::Llama.is_tempted("minecraft:wheat"));
    }

    #[test]
    fn horse_variant_is_inherited_like_vanilla() {
        let (m, f) = ((3, 2), (6, 4));
        assert_eq!(horse_inherit(m, f, [0, 0, 0, 0]), (3, 2));
        assert_eq!(horse_inherit(m, f, [3, 1, 0, 0]), (3, 2));
        assert_eq!(horse_inherit(m, f, [4, 2, 0, 0]), (6, 4));
        assert_eq!(horse_inherit(m, f, [7, 3, 0, 0]), (6, 4));
        assert_eq!(horse_inherit(m, f, [8, 4, 6, 4]), (6, 4));
        assert_eq!(horse_inherit(m, f, [8, 4, 50, 50]), (1, 0));
        // Некорректные значения родителей не выходят за диапазон.
        assert_eq!(horse_inherit((99, 99), (99, 99), [0, 0, 0, 0]), (1, 4));
    }

    #[test]
    fn horse_riding_and_taming_rules() {
        assert!(horse_can_be_ridden(Species::Horse, true, true, false));
        assert!(!horse_can_be_ridden(Species::Horse, false, true, false));
        assert!(!horse_can_be_ridden(Species::Horse, true, false, false));
        assert!(!horse_can_be_ridden(Species::Horse, true, true, true));
        assert!(horse_can_be_ridden(Species::Camel, false, true, false));
        assert!(horse_can_be_ridden(Species::Strider, false, true, false));
        assert!(!horse_can_be_ridden(Species::Strider, false, false, false));
        assert!(!horse_can_be_ridden(Species::Strider, false, true, true));
        assert!(horse_can_be_ridden(
            Species::ZombieHorse,
            false,
            true,
            false
        ));
        assert!(!horse_can_be_ridden(
            Species::SkeletonHorse,
            false,
            true,
            false
        ));
        assert!(!horse_can_be_ridden(Species::Pig, true, true, false));
        assert!(horse_can_mount(Species::Horse, false, false, false));
        assert!(horse_can_mount(Species::Camel, false, true, false));
        assert!(horse_can_mount(Species::ZombieHorse, false, true, false));
        assert!(!horse_can_mount(Species::Camel, false, false, false));
        assert!(!horse_can_mount(Species::SkeletonHorse, false, true, false));
        assert!(!horse_can_mount(Species::Horse, false, false, true));
        assert!(!horse_can_mount(Species::Pig, false, true, false));
        assert!(camel_dash_ready(false, 0));
        assert!(!camel_dash_ready(true, 0));
        assert!(!camel_dash_ready(false, 1));
        assert_eq!(horse_max_temper(Species::Horse), 100);
        assert_eq!(horse_max_temper(Species::Llama), 30);
        assert_eq!(horse_tame_threshold(0, 100), 0);
        assert_eq!(horse_tame_threshold(99, 100), 99);
        assert_eq!(horse_tame_threshold(100, 100), 0);
        assert_eq!(horse_tame_threshold(35, 30), 5);
        assert!(!horse_tamed_by(0, 0));
        assert!(horse_tamed_by(5, 0));
        assert!(horse_tamed_by(10, 9));
        assert!(!horse_tamed_by(9, 10));
        assert_eq!(horse_buck_temper(0, 100), 5);
        assert_eq!(horse_buck_temper(98, 100), 100);
        assert_eq!(horse_buck_temper(28, 30), 30);
        assert!(horse_tameable(Species::Horse));
        assert!(horse_tameable(Species::Llama));
        assert!(!horse_tameable(Species::SkeletonHorse));
    }

    #[test]
    fn frogspawn_hatch_delay_tadpoles_and_offset_match_vanilla() {
        // `nextInt(3600, 12000)`.
        assert_eq!(frogspawn_hatch_delay(0), 3600);
        assert_eq!(frogspawn_hatch_delay(8399), 11999);
        assert_eq!(frogspawn_hatch_delay(8400), 3600);
        // `nextInt(2, 6)`.
        assert_eq!(frogspawn_tadpole_count(0), 2);
        assert_eq!(frogspawn_tadpole_count(3), 5);
        assert_eq!(frogspawn_tadpole_count(4), 2);
        // `clamp(nextDouble, 0.2, 0.8)`.
        assert_eq!(frogspawn_offset(0.0), 0.2);
        assert_eq!(frogspawn_offset(0.5), 0.5);
        assert_eq!(frogspawn_offset(1.0), 0.8);
    }

    #[test]
    fn iron_golem_damage_is_half_plus_random() {
        assert_eq!(iron_golem_attack_damage(15.0, 0), 7.5);
        assert_eq!(iron_golem_attack_damage(15.0, 14), 21.5);
        assert_eq!(iron_golem_attack_damage(15.0, 15), 7.5);
        assert_eq!(iron_golem_attack_damage(0.0, 5), 0.0);
    }

    #[test]
    fn snow_golem_starts_with_pumpkin() {
        let m = Mob::new(Species::SnowGolem, [0.5, 64.0, 0.5], 1);
        assert!(m.has_pumpkin);
        assert_eq!(m.snowball_time, -1);
        assert_eq!(m.snowball_seen, 0);
    }

    #[test]
    fn snow_golem_trail_positions_use_quarter_offsets() {
        let p = snow_golem_trail_positions([10.5, 64.0, 3.5]);
        assert_eq!(p, [[10, 64, 3], [10, 64, 3], [10, 64, 3], [10, 64, 3]]);
        // Дробная часть меняет floor при сдвиге на ±0.25.
        let p = snow_golem_trail_positions([10.2, 64.9, 3.8]);
        assert_eq!(p, [[9, 64, 3], [10, 64, 3], [9, 64, 4], [10, 64, 4]]);
    }

    #[test]
    fn snow_golem_melts_in_hot_or_wet_biomes() {
        assert!(snow_golem_melts(1.01, false));
        assert!(snow_golem_melts(0.0, true));
        assert!(snow_golem_melts(2.0, true));
        assert!(!snow_golem_melts(1.0, false));
        assert!(!snow_golem_melts(0.0, false));
    }

    #[test]
    fn wolf_food_and_owner_protection() {
        assert!(Species::Wolf.is_food("minecraft:beef"));
        assert!(Species::Wolf.is_food("minecraft:cooked_cod"));
        assert!(Species::Wolf.is_food("minecraft:rotten_flesh"));
        assert!(!Species::Wolf.is_food("minecraft:bone"));
        assert!(!Species::Wolf.is_food("minecraft:wheat"));
        let mut wolf = Mob::new(Species::Wolf, [0.5, 64.0, 0.5], 1);
        assert!(!wolf.protects_trusted(42));
        wolf.tamed = true;
        wolf.owner = Some(42);
        assert!(wolf.protects_trusted(42));
        assert!(!wolf.protects_trusted(7));
    }

    #[test]
    fn farm_animal_variants_and_sounds_match_vanilla() {
        use crate::mobs::{
            CHICKEN_SOUND_CLASSIC, CHICKEN_SOUND_PICKY, CHICKEN_VARIANT_COLD,
            CHICKEN_VARIANT_TEMPERATE, COW_SOUND_CLASSIC, COW_SOUND_MOODY, COW_VARIANT_COLD,
            COW_VARIANT_TEMPERATE, COW_VARIANT_WARM, PIG_SOUND_BIG, PIG_SOUND_CLASSIC,
            PIG_SOUND_MINI, PIG_VARIANT_COLD, PIG_VARIANT_TEMPERATE, PIG_VARIANT_WARM,
        };
        assert_eq!(farm_variant_for_biome(true, true), COW_VARIANT_COLD);
        assert_eq!(farm_variant_for_biome(false, true), COW_VARIANT_WARM);
        assert_eq!(farm_variant_for_biome(false, false), COW_VARIANT_TEMPERATE);
        assert_eq!(cow_variant_name(COW_VARIANT_COLD), "cold");
        assert_eq!(cow_variant_name(COW_VARIANT_WARM), "warm");
        assert_eq!(
            cow_variant_from_name("minecraft:temperate"),
            Some(COW_VARIANT_TEMPERATE)
        );
        assert_eq!(pig_variant_name(PIG_VARIANT_WARM), "warm");
        assert_eq!(pig_variant_from_name("cold"), Some(PIG_VARIANT_COLD));
        assert_eq!(chicken_variant_name(CHICKEN_VARIANT_COLD), "cold");
        assert_eq!(
            chicken_variant_from_name("minecraft:temperate"),
            Some(CHICKEN_VARIANT_TEMPERATE)
        );
        assert_eq!(cow_sound_variant_from_name("moody"), Some(COW_SOUND_MOODY));
        assert_eq!(pig_sound_variant_from_name("mini"), Some(PIG_SOUND_MINI));
        assert_eq!(
            chicken_sound_variant_from_name("picky"),
            Some(CHICKEN_SOUND_PICKY)
        );
        assert_eq!(cow_random_sound_variant(1), COW_SOUND_MOODY);
        assert_eq!(pig_random_sound_variant(5), PIG_SOUND_MINI);
        assert_eq!(chicken_random_sound_variant(3), CHICKEN_SOUND_PICKY);

        let mut cow = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
        assert_eq!(cow.cow_variant, COW_VARIANT_TEMPERATE);
        assert_eq!(cow.cow_sound_variant, COW_SOUND_CLASSIC);
        assert_eq!(cow.sound("ambient"), "minecraft:entity.cow.ambient");
        assert_eq!(cow.sound("step"), "minecraft:entity.cow.step");
        cow.cow_sound_variant = COW_SOUND_MOODY;
        assert_eq!(cow.sound("hurt"), "minecraft:entity.cow_moody.hurt");
        cow.age = BABY_AGE;
        assert_eq!(cow.sound("death"), "minecraft:entity.cow_moody.death");

        let mut pig = Mob::new(Species::Pig, [0.5, 64.0, 0.5], 1);
        assert_eq!(pig.pig_variant, PIG_VARIANT_TEMPERATE);
        assert_eq!(pig.pig_sound_variant, PIG_SOUND_CLASSIC);
        assert_eq!(pig.sound("ambient"), "minecraft:entity.pig.ambient");
        pig.pig_sound_variant = PIG_SOUND_BIG;
        assert_eq!(pig.sound("eat"), "minecraft:entity.pig_big.eat");
        assert_eq!(pig.sound("step"), "minecraft:entity.pig.step");
        pig.pig_sound_variant = PIG_SOUND_MINI;
        assert_eq!(pig.sound("hurt"), "minecraft:entity.pig_mini.hurt");
        pig.age = BABY_AGE;
        assert_eq!(pig.sound("ambient"), "minecraft:entity.baby_pig.ambient");
        assert_eq!(pig.sound("eat"), "minecraft:entity.baby_pig.eat");

        let mut chicken = Mob::new(Species::Chicken, [0.5, 64.0, 0.5], 1);
        assert_eq!(chicken.chicken_variant, CHICKEN_VARIANT_TEMPERATE);
        assert_eq!(chicken.chicken_sound_variant, CHICKEN_SOUND_CLASSIC);
        assert_eq!(chicken.sound("ambient"), "minecraft:entity.chicken.ambient");
        chicken.chicken_sound_variant = CHICKEN_SOUND_PICKY;
        assert_eq!(
            chicken.sound("death"),
            "minecraft:entity.chicken_picky.death"
        );
        assert_eq!(chicken.sound("step"), "minecraft:entity.chicken.step");
        chicken.age = BABY_AGE;
        assert_eq!(chicken.sound("hurt"), "minecraft:entity.baby_chicken.hurt");
    }

    #[test]
    fn piglin_pickup_wants_gold_ingot_when_offhand_free() {
        let mut m = Mob::new(Species::Piglin, [0.5, 64.0, 0.5], 1);
        assert!(m.piglin_wants_item("minecraft:gold_ingot"));
        assert!(!m.piglin_wants_item("minecraft:bone"));
        m.age = BABY_AGE;
        assert!(!m.piglin_wants_item("minecraft:gold_ingot"));
        m.age = 0;
        m.set_item(1, Some(Stack::new(1, 1)));
        assert!(!m.piglin_wants_item("minecraft:gold_ingot"));
        m.set_item(1, None);
        m.piglin_admiring = PIGLIN_ADMIRE_TICKS;
        assert!(!m.piglin_wants_item("minecraft:gold_ingot"));
        m.piglin_admiring = 0;
        m.piglin_admiring_disabled = PIGLIN_ADMIRE_DISABLED_TICKS;
        assert!(m.piglin_wants_item("minecraft:gold_ingot"));
        m.target = Some(7);
        assert!(!m.piglin_wants_item("minecraft:gold_ingot"));
        let zombie = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
        assert!(!zombie.piglin_wants_item("minecraft:gold_ingot"));
    }

    #[test]
    fn evoker_fang_layout_line_and_rings() {
        let line = evoker_fang_layout([0.0, 64.0, 0.0], [10.0, 64.0, 0.0]);
        assert_eq!(line.len(), 5);
        for (i, (pos, warmup)) in line.iter().enumerate() {
            let d = 1.25 * (i as f64 + 1.0);
            assert!((pos[0] - d).abs() < 1e-9);
            assert!((pos[2]).abs() < 1e-9);
            assert_eq!(*warmup, 20 + i as u16 * 2);
        }
        let ring = evoker_fang_layout([0.0, 64.0, 0.0], [1.0, 64.0, 0.0]);
        assert_eq!(ring.len(), 13);
        for (pos, warmup) in ring.iter().take(5) {
            let r = (pos[0] * pos[0] + pos[2] * pos[2]).sqrt();
            assert!((r - 1.5).abs() < 1e-9);
            assert_eq!(*warmup, 20);
        }
        for (pos, warmup) in ring.iter().skip(5) {
            let r = (pos[0] * pos[0] + pos[2] * pos[2]).sqrt();
            assert!((r - 2.5).abs() < 1e-9);
            assert_eq!(*warmup, 30);
        }
    }

    #[test]
    fn ravager_roar_and_timers_match_vanilla() {
        let kb = ravager_strong_knockback([0.0, 64.0, 0.0], [1.0, 64.0, 0.0]);
        assert!((kb[0] - 4.0).abs() < 1e-9);
        assert!((kb[1] - 0.2).abs() < 1e-9);
        assert!(kb[2].abs() < 1e-9);
        let kb = ravager_strong_knockback([0.0, 64.0, 0.0], [2.0, 64.0, 0.0]);
        assert!((kb[0] - 2.0).abs() < 1e-9);
        let zero = ravager_strong_knockback([0.0, 64.0, 0.0], [0.0, 64.0, 0.0]);
        assert_eq!(zero, [0.0, 0.2, 0.0]);
        // Рамка раввагера 1.95×2.2, раздутая на 4: до 4.975 по XZ.
        assert!(ravager_roar_hits(
            [0.0, 64.0, 0.0],
            (1.95, 2.2),
            [4.9, 64.0, 0.0],
            (0.6, 1.8)
        ));
        assert!(!ravager_roar_hits(
            [0.0, 64.0, 0.0],
            (1.95, 2.2),
            [5.5, 64.0, 0.0],
            (0.6, 1.8)
        ));
        assert!(ravager_is_illager(Species::Vindicator));
        assert!(ravager_is_illager(Species::Pillager));
        assert!(ravager_is_illager(Species::Evoker));
        assert!(!ravager_is_illager(Species::Witch));
        assert!(!ravager_is_illager(Species::Ravager));

        let mut m = Mob::new(Species::Ravager, [0.5, 64.0, 0.5], 1);
        m.ravager_stun_tick = 1;
        m.out.clear();
        ravager_tick(&mut m);
        assert_eq!(m.ravager_stun_tick, 0);
        assert_eq!(m.ravager_roar_tick, 20);
        assert!(m.out.contains(&goals::Out::RavagerRoarStart));
        let mut roared = false;
        for _ in 0..10 {
            m.out.clear();
            ravager_tick(&mut m);
            roared |= m.out.contains(&goals::Out::RavagerRoar);
        }
        assert!(roared, "рёв должен сработать на 10-м тике RoarTick");
        assert_eq!(m.ravager_roar_tick, 10);
    }

    #[test]
    fn pet_variants_sounds_and_spawn_match_vanilla() {
        for name in [
            "all_black",
            "black",
            "british_shorthair",
            "calico",
            "jellie",
            "persian",
            "ragdoll",
            "red",
            "siamese",
            "tabby",
            "white",
        ] {
            let id = cat_variant_from_name(name).unwrap();
            assert_eq!(cat_variant_name(id), name);
            assert_eq!(
                cat_variant_from_name(&format!("minecraft:{name}")),
                Some(id)
            );
        }
        assert_eq!(cat_variant_from_name("nope"), None);
        assert_eq!(cat_variant_for_spawn(0, false, true), CAT_VARIANT_ALL_BLACK);
        assert_eq!(cat_variant_for_spawn(0, false, false), CAT_VARIANT_BLACK);
        assert_eq!(cat_variant_for_spawn(9, false, false), CAT_VARIANT_WHITE);
        assert_eq!(cat_variant_for_spawn(10, false, false), CAT_VARIANT_BLACK);
        assert_eq!(cat_variant_for_spawn(10, true, false), CAT_VARIANT_WHITE);
        assert!(cat_moon_bright(0));
        assert!(!cat_moon_bright(24000));
        assert!(cat_moon_bright(24000 * 8));
        assert_eq!(cat_sound_variant_from_name("royal"), Some(CAT_SOUND_ROYAL));
        assert_eq!(
            cat_sound_variant_from_name("classic"),
            Some(CAT_SOUND_CLASSIC)
        );
        assert_eq!(cat_sound_variant_from_name("other"), None);
        assert_eq!(
            cat_sound_name(CAT_SOUND_CLASSIC, false, "hurt"),
            "minecraft:entity.cat.hurt"
        );
        assert_eq!(
            cat_sound_name(CAT_SOUND_ROYAL, false, "hurt"),
            "minecraft:entity.cat_royal.hurt"
        );
        assert_eq!(
            cat_sound_name(CAT_SOUND_ROYAL, true, "hurt"),
            "minecraft:entity.baby_cat.hurt"
        );
        assert_eq!(cat_ambient_kind(false, false, 0), "stray_ambient");
        assert_eq!(cat_ambient_kind(true, true, 1), "purr");
        assert_eq!(cat_ambient_kind(true, false, 0), "purreow");
        assert_eq!(cat_ambient_kind(true, false, 1), "ambient");

        for name in [
            "ashen", "black", "chestnut", "pale", "rusty", "snowy", "spotted", "striped", "woods",
        ] {
            let id = wolf_variant_from_name(name).unwrap();
            assert_eq!(wolf_variant_name(id), name);
            assert_eq!(
                wolf_variant_from_name(&format!("minecraft:{name}")),
                Some(id)
            );
        }
        assert_eq!(wolf_variant_from_name("nope"), None);
        assert_eq!(
            wolf_variant_for_spawn(Some("minecraft:snowy_taiga"), false, false, false),
            WOLF_VARIANT_ASHEN
        );
        assert_eq!(
            wolf_variant_for_spawn(Some("old_growth_pine_taiga"), false, false, false),
            WOLF_VARIANT_BLACK
        );
        assert_eq!(
            wolf_variant_for_spawn(Some("old_growth_spruce_taiga"), false, false, false),
            WOLF_VARIANT_CHESTNUT
        );
        assert_eq!(
            wolf_variant_for_spawn(Some("grove"), false, false, false),
            WOLF_VARIANT_SNOWY
        );
        assert_eq!(
            wolf_variant_for_spawn(Some("forest"), false, false, false),
            WOLF_VARIANT_WOODS
        );
        assert_eq!(
            wolf_variant_for_spawn(Some("plains"), true, false, false),
            WOLF_VARIANT_RUSTY
        );
        assert_eq!(
            wolf_variant_for_spawn(None, false, true, false),
            WOLF_VARIANT_SPOTTED
        );
        assert_eq!(
            wolf_variant_for_spawn(None, false, false, true),
            WOLF_VARIANT_STRIPED
        );
        assert_eq!(
            wolf_variant_for_spawn(Some("minecraft:plains"), false, false, false),
            WOLF_VARIANT_PALE
        );
        for name in ["angry", "big", "classic", "cute", "grumpy", "puglin", "sad"] {
            let id = wolf_sound_variant_from_name(name).unwrap();
            assert_eq!(wolf_sound_variant_name(id), name);
            assert_eq!(
                wolf_sound_variant_from_name(&format!("minecraft:{name}")),
                Some(id)
            );
        }
        assert_eq!(wolf_sound_variant_from_name("nope"), None);
        assert_eq!(wolf_random_sound_variant(9), 2);
        assert_eq!(
            wolf_sound_name(WOLF_SOUND_CLASSIC, false, "ambient"),
            "minecraft:entity.wolf.ambient"
        );
        assert_eq!(
            wolf_sound_name(WOLF_SOUND_PUGLIN, false, "ambient"),
            "minecraft:entity.wolf_puglin.ambient"
        );
        assert_eq!(
            wolf_sound_name(WOLF_SOUND_PUGLIN, false, "step"),
            "minecraft:entity.wolf.step"
        );
        assert_eq!(
            wolf_sound_name(WOLF_SOUND_PUGLIN, true, "step"),
            "minecraft:entity.baby_wolf.step"
        );
        assert_eq!(
            wolf_sound_name(99, false, "hurt"),
            "minecraft:entity.wolf.hurt"
        );

        assert_eq!(
            parrot_variant_from_name("minecraft:yellow_blue"),
            Some(PARROT_VARIANT_YELLOW_BLUE)
        );
        for (id, name) in [
            (0, "red_blue"),
            (1, "blue"),
            (2, "green"),
            (3, "yellow_blue"),
            (4, "gray"),
        ] {
            assert_eq!(parrot_variant_name(id), name);
        }
        assert_eq!(parrot_variant_from_name("nope"), None);
        assert_eq!(parrot_variant_by_id(-1), PARROT_VARIANT_RED_BLUE);
        assert_eq!(parrot_variant_by_id(9), PARROT_VARIANT_GRAY);
        assert_eq!(parrot_random_variant(6), 1);

        assert_eq!(breed_collar_color(14, 11, 0), 10); // red + blue -> purple
        assert_eq!(breed_collar_color(0, 15, 0), 7); // white + black -> gray
        assert_eq!(breed_collar_color(0, 13, 0), 5); // white + green -> lime
        assert_eq!(breed_collar_color(4, 14, 0), 1); // yellow + red -> orange
        assert_eq!(breed_collar_color(3, 5, 0), 3); // нет рецепта -> 50/50
        assert_eq!(breed_collar_color(3, 5, 1), 5);
    }

    #[test]
    fn witch_attack_potion_follows_vanilla_order() {
        // Slowness (dist >= 8) проверяется раньше Poison и остальных.
        assert_eq!(
            witch_attack_potion(8.0, 20.0, false, false, false, 0.0),
            "minecraft:slowness"
        );
        assert_eq!(
            witch_attack_potion(12.0, 20.0, false, true, false, 0.0),
            "minecraft:poison"
        );
        // Ниже 8 блоков и здоровье >= 8 без яда — Poison.
        assert_eq!(
            witch_attack_potion(4.0, 8.0, false, false, false, 0.9),
            "minecraft:poison"
        );
        // Здоровье < 8: слабость в 3 блоках с шансом 25%, иначе Harming.
        assert_eq!(
            witch_attack_potion(2.0, 7.0, false, false, false, 0.2),
            "minecraft:weakness"
        );
        assert_eq!(
            witch_attack_potion(2.0, 7.0, false, false, false, 0.3),
            "minecraft:harming"
        );
        assert_eq!(
            witch_attack_potion(2.0, 7.0, false, false, true, 0.1),
            "minecraft:harming"
        );
        assert_eq!(
            witch_attack_potion(5.0, 7.0, false, false, false, 0.0),
            "minecraft:harming"
        );
    }

    #[test]
    fn parrot_tame_roll_is_one_in_ten() {
        assert!(parrot_tame_roll(0));
        assert!(!parrot_tame_roll(1));
        assert!(parrot_tame_roll(10));
        assert!(!parrot_tame_roll(19));
        assert!(parrot_tame_roll(20));
    }

    #[test]
    fn parrot_imitation_and_cat_begging_match_vanilla() {
        assert_eq!(PARROT_IMITATIONS.len(), 42);
        assert_eq!(
            parrot_imitation_sound(Species::Creeper),
            Some("minecraft:entity.parrot.imitate.creeper")
        );
        assert_eq!(
            parrot_imitation_sound(Species::CaveSpider),
            Some("minecraft:entity.parrot.imitate.spider")
        );
        assert_eq!(
            parrot_imitation_sound(Species::ZombieVillager),
            Some("minecraft:entity.parrot.imitate.zombie_villager")
        );
        assert_eq!(
            parrot_imitation_sound(Species::Zoglin),
            Some("minecraft:entity.parrot.imitate.zoglin")
        );
        assert_eq!(parrot_imitation_sound(Species::Enderman), None);
        assert_eq!(parrot_imitation_sound(Species::Parrot), None);

        // `MOB_SOUND_MAP.values()`: happy_ghast намеренно пустой (индекс 13).
        assert_eq!(
            parrot_ambient_imitation(0),
            Some("minecraft:entity.parrot.imitate.blaze")
        );
        assert_eq!(
            parrot_ambient_imitation(42),
            Some("minecraft:entity.parrot.imitate.blaze")
        );
        assert_eq!(parrot_ambient_imitation(13), None);
        assert_eq!(
            parrot_ambient_sound(false, 0, 0),
            Some("minecraft:entity.parrot.imitate.blaze")
        );
        assert_eq!(
            parrot_ambient_sound(false, 1, 0),
            Some("minecraft:entity.parrot.ambient")
        );
        assert_eq!(
            parrot_ambient_sound(true, 0, 0),
            Some("minecraft:entity.parrot.ambient")
        );
        assert!(parrot_imitation_roll(400, 2));
        assert!(!parrot_imitation_roll(400, 1));
        assert!(!parrot_imitation_roll(399, 2));
        assert_eq!(parrot_imitation_pitch(1.0, 0.0), 1.2);
        assert!((parrot_imitation_pitch(0.0, 1.0) - 0.8).abs() < 1e-6);

        // `AABB.inflate(20)`: 0.5 + 0.5 + 20 по X/Z, высоты рамок по Y.
        let parrot_pos = [0.5, 64.0, 0.5];
        let parrot_size = (0.5, 0.9);
        let target_size = (0.6, 1.9);
        assert!(parrot_target_in_range(
            parrot_pos,
            parrot_size,
            [20.8, 64.0, 0.5],
            target_size
        ));
        assert!(!parrot_target_in_range(
            parrot_pos,
            parrot_size,
            [21.5, 64.0, 0.5],
            target_size
        ));
        assert!(!parrot_target_in_range(
            parrot_pos,
            parrot_size,
            [0.5, 85.0, 0.5],
            target_size
        ));

        // `CatTemptGoal`: еда — только `#minecraft:cat_food`, цель — только
        // неприрученная кошка; `Cat.mobTick` выпрашивает каждые 100 тиков.
        assert!(Species::Cat.is_tempted("minecraft:cod"));
        assert!(Species::Cat.is_tempted("minecraft:salmon"));
        assert!(!Species::Cat.is_tempted("minecraft:wheat"));
        assert_eq!(
            cat_sound_name(CAT_SOUND_CLASSIC, false, "beg_for_food"),
            "minecraft:entity.cat.beg_for_food"
        );
        assert_eq!(
            cat_sound_name(CAT_SOUND_ROYAL, false, "beg_for_food"),
            "minecraft:entity.cat_royal.beg_for_food"
        );
        assert_eq!(
            cat_sound_name(CAT_SOUND_ROYAL, true, "beg_for_food"),
            "minecraft:entity.baby_cat.beg_for_food"
        );
        assert!(cat_begs_for_food(Species::Cat, false, 100, true));
        assert!(cat_begs_for_food(Species::Cat, false, 200, true));
        assert!(!cat_begs_for_food(Species::Cat, false, 99, true));
        assert!(!cat_begs_for_food(Species::Cat, true, 100, true));
        assert!(!cat_begs_for_food(Species::Cat, false, 100, false));
        assert!(!cat_begs_for_food(Species::Ocelot, false, 100, true));
    }

    #[test]
    fn cat_morning_gift_chance_matches_day_timeline() {
        assert_eq!(cat_waking_up_gift_chance(0), 0.7);
        assert_eq!(cat_waking_up_gift_chance(361), 0.7);
        assert_eq!(cat_waking_up_gift_chance(362), 0.0);
        assert_eq!(cat_waking_up_gift_chance(1000), 0.0);
        assert_eq!(cat_waking_up_gift_chance(23_666), 0.0);
        assert_eq!(cat_waking_up_gift_chance(23_667), 0.7);
        assert_eq!(cat_waking_up_gift_chance(23_999), 0.7);
        assert_eq!(cat_waking_up_gift_chance(24_000 + 361), 0.7);
        assert_eq!(cat_waking_up_gift_chance(24_000 + 362), 0.0);
    }

    #[test]
    fn creaking_heart_interval_is_twenty_to_twenty_four_ticks() {
        assert_eq!(creaking_heart_interval(0), 20);
        assert_eq!(creaking_heart_interval(4), 24);
        assert_eq!(creaking_heart_interval(5), 20);
    }

    #[test]
    fn mount_equipment_slots_follow_entity_tags() {
        // `#minecraft:can_equip_saddle`.
        assert!(mount_can_equip_saddle(Species::Horse));
        assert!(mount_can_equip_saddle(Species::ZombieHorse));
        assert!(mount_can_equip_saddle(Species::Camel));
        assert!(mount_can_equip_saddle(Species::Strider));
        assert!(!mount_can_equip_saddle(Species::Llama));
        assert!(!mount_can_equip_saddle(Species::Cow));
        // `#minecraft:can_wear_horse_armor` + ковёр ламы.
        assert!(mount_supports_body_armor(Species::Horse));
        assert!(mount_supports_body_armor(Species::ZombieHorse));
        assert!(mount_supports_body_armor(Species::Llama));
        assert!(!mount_supports_body_armor(Species::Camel));
        assert!(!mount_supports_body_armor(Species::SkeletonHorse));
        assert!(mount_armor_acceptable(
            Species::Horse,
            "minecraft:iron_horse_armor"
        ));
        assert!(!mount_armor_acceptable(
            Species::Horse,
            "minecraft:red_carpet"
        ));
        assert!(!mount_armor_acceptable(
            Species::Camel,
            "minecraft:iron_horse_armor"
        ));
        assert!(mount_armor_acceptable(
            Species::Llama,
            "minecraft:red_carpet"
        ));
        assert!(!mount_armor_acceptable(Species::Llama, "minecraft:saddle"));
    }

    #[test]
    fn golden_dandelion_age_lock_rules() {
        assert!(Species::Cow.can_age_lock());
        assert!(Species::Tadpole.can_age_lock());
        assert!(Species::Sniffer.can_age_lock());
        assert!(!Species::SkeletonHorse.can_age_lock());
        assert!(!Species::ZombieHorse.can_age_lock());
        assert_eq!(Species::Cow.baby_start_age(), BABY_AGE);
        assert_eq!(Species::Tadpole.baby_start_age(), BABY_AGE);
        assert_eq!(Species::Sniffer.baby_start_age(), -48000);
    }

    #[test]
    fn armadillo_state_reduces_damage_and_eats_spider_eye() {
        assert!(Species::Armadillo.is_food("minecraft:spider_eye"));
        assert!(!Species::Armadillo.is_food("minecraft:wheat"));
        let mut m = Mob::new(Species::Armadillo, [0.5, 64.0, 0.5], 1);
        m.health = 12.0;
        m.armadillo_state = ARMADILLO_SCARED;
        hurt(&mut m, 10.0, Source::default(), 0.0);
        // `(10 − 1) / 2 = 4.5`.
        assert!((m.health - 7.5).abs() < 1e-6, "{}", m.health);
    }

    #[test]
    fn goat_horn_drop_removes_one_horn() {
        let mut m = Mob::new(Species::Goat, [0.5, 64.0, 0.5], 1);
        m.goat_left_horn = true;
        m.goat_right_horn = false;
        assert!(goat_remove_horn(&mut m));
        assert!(!m.goat_left_horn);
        assert!(!m.goat_right_horn);
        assert!(!goat_remove_horn(&mut m));
        assert_eq!(REGULAR_GOAT_HORNS[0], "minecraft:ponder_goat_horn");
        assert_eq!(SCREAMING_GOAT_HORNS[0], "minecraft:admire_goat_horn");
    }

    #[test]
    fn goat_screaming_sound_and_inheritance() {
        let mut m = Mob::new(Species::Goat, [0.5, 64.0, 0.5], 1);
        m.goat_screaming = true;
        assert_eq!(
            m.sound("ambient"),
            "minecraft:entity.goat.screaming.ambient"
        );
        assert_eq!(m.sound("hurt"), "minecraft:entity.goat.screaming.hurt");
        m.goat_screaming = false;
        assert_eq!(m.sound("death"), "minecraft:entity.goat.death");
        // `getBreedOffspring`: крик от случайного родителя или 2 %.
        assert!(goat_inherit_screaming(true, false, || true, || 0.5));
        assert!(!goat_inherit_screaming(false, false, || true, || 0.5));
        assert!(goat_inherit_screaming(false, false, || true, || 0.01));
    }

    /// `Llama.getBreedOffspring`: `nextInt(max(сил)) + 1`, +1 с шансом 3 %,
    /// вариант от случайного родителя (не выше 3).
    #[test]
    fn llama_breed_offspring_inherits_strength_and_variant() {
        let mut child = Mob::new(Species::Llama, [0.5, 64.0, 0.5], 1);
        llama_inherit_with(&mut child, (2, 1), (4, 2), |_| 0, || 0.5, || true);
        assert_eq!((child.llama_strength, child.llama_variant), (1, 1));

        llama_inherit_with(&mut child, (2, 1), (4, 2), |_| 3, || 0.01, || false);
        assert_eq!((child.llama_strength, child.llama_variant), (5, 2));

        // `setStrength` зажимает силу в 1..=5.
        llama_inherit_with(&mut child, (5, 0), (5, 4), |_| 4, || 0.0, || false);
        assert_eq!(child.llama_strength, 5);
        assert_eq!(child.llama_variant, 3);
    }

    #[test]
    fn panda_gene_attributes_and_sounds() {
        let mut m = Mob::new(Species::Panda, [0.5, 64.0, 0.5], 1);
        assert_eq!(m.max_health(), 20.0);
        assert!((m.speed() - 0.15).abs() < 1e-9);
        m.panda_main_gene = PANDA_WEAK;
        assert_eq!(m.max_health(), 10.0);
        m.panda_main_gene = PANDA_LAZY;
        assert!((m.speed() - 0.07).abs() < 1e-9);
        m.panda_main_gene = PANDA_AGGRESSIVE;
        assert_eq!(
            m.sound("ambient"),
            "minecraft:entity.panda.aggressive_ambient"
        );
        m.panda_main_gene = PANDA_WORRIED;
        assert_eq!(m.sound("ambient"), "minecraft:entity.panda.worried_ambient");
        m.panda_main_gene = PANDA_NORMAL;
        assert_eq!(m.sound("ambient"), "minecraft:entity.panda.ambient");
    }

    #[test]
    fn panda_genes_come_from_parents() {
        let mut child = Mob::new(Species::Panda, [0.5, 64.0, 0.5], 1);
        let mut bools = [true, false, true].into_iter();
        let mut ints = [31u32, 15].into_iter();
        panda_inherit_genes_with(
            &mut child,
            (PANDA_BROWN, PANDA_LAZY),
            (PANDA_AGGRESSIVE, PANDA_WEAK),
            || bools.next().unwrap(),
            |n| ints.next().unwrap() % n,
        );
        // Главный — от матери (lazy), скрытый — от отца (aggressive),
        // обе замены 1/32 не сработали.
        assert_eq!(child.panda_main_gene, PANDA_LAZY);
        assert_eq!(child.panda_hidden_gene, PANDA_AGGRESSIVE);
    }

    #[test]
    fn panda_sneeze_counter_emits_pre_and_after() {
        let mut m = Mob::new(Species::Panda, [0.5, 64.0, 0.5], 1);
        m.set_panda_flag(PANDA_SNEEZING, true);
        panda_sneeze_tick(&mut m);
        assert!(
            m.out
                .iter()
                .any(|o| matches!(o, goals::Out::PandaPreSneeze)),
            "нет pre_sneeze: {:?}",
            m.out
        );
        m.panda_sneeze = 20;
        m.out.clear();
        panda_sneeze_tick(&mut m);
        assert!(!m.panda_flag(PANDA_SNEEZING));
        assert!(
            m.out.iter().any(|o| matches!(o, goals::Out::PandaSneeze)),
            "нет afterSneeze: {:?}",
            m.out
        );
    }

    #[test]
    fn armadillo_fears_undead_and_peeks() {
        let mut rnd = || 0.5;
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let kin = [Kin {
            hunted_recently: false,
            armadillo_scared: false,
            id: 2,
            species: Species::Zombie,
            pos: [3.5, 64.0, 0.5],
            age: 0,
            in_love: false,
            panicking: false,
            tamed: false,
            leashed: false,
            caravan_head: None,
            caravan_tail: false,
        }];
        let senses = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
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
        let mut m = Mob::new(Species::Armadillo, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        // `Armadillo.isScaredBy`: зомби в рамке 7/2/7 пугает без спринта.
        assert!(armadillo_ai_step(&mut m, &senses));
        assert_eq!(m.armadillo_state, ARMADILLO_ROLLING);
        assert!(m.armadillo_next_peek > 0);

        // `ArmadilloBallUp.tick`: в SCARED на земле с угрозой — событие 64.
        m.armadillo_state = ARMADILLO_SCARED;
        m.armadillo_state_time = 0;
        m.armadillo_next_peek = 0;
        m.armadillo_danger_was_around = true;
        m.out.clear();
        assert!(armadillo_ai_step(&mut m, &senses));
        assert!(
            m.out.iter().any(|o| matches!(o, goals::Out::ArmadilloPeek)),
            "нет события выглядывания: {:?}",
            m.out
        );
        assert!(m.armadillo_next_peek >= 50);
    }

    #[test]
    fn breeze_pose_matches_vanilla_slide_conditions() {
        // `Slide.checkExtraStartConditions`: на земле и не в воде.
        assert_eq!(breeze_pose(false, false, false), POSE_LONG_JUMPING);
        assert_eq!(breeze_pose(true, false, false), POSE_SLIDING);
        assert_eq!(breeze_pose(true, true, false), POSE_STANDING);
        assert_eq!(breeze_pose(true, false, true), POSE_STANDING);
    }

    #[test]
    fn raider_species_match_tag() {
        for species in [
            Species::Pillager,
            Species::Vindicator,
            Species::Evoker,
            Species::Illusioner,
            Species::Witch,
            Species::Ravager,
        ] {
            assert!(species.is_raider(), "{:?}", species);
        }
        assert!(!Species::Cow.is_raider());
        assert!(!Species::Zombie.is_raider());
    }

    #[test]
    fn warden_species_matches_vanilla() {
        assert_eq!(Species::Warden.name(), "minecraft:warden");
        assert_eq!(Species::Warden.category(), Category::Monster);
        assert_eq!(Species::Warden.max_health(), 500.0);
        assert_eq!(Species::Warden.size(), (0.9, 2.9));
        assert_eq!(Species::Warden.attack_damage(), 30.0);
        assert_eq!(Species::Warden.follow_range(), 24.0);
        assert_eq!(Species::Warden.volume(), 4.0);
    }

    #[test]
    fn warden_anger_matches_vanilla() {
        assert_eq!(Mob::warden_anger_level(0), 0);
        assert_eq!(Mob::warden_anger_level(39), 0);
        assert_eq!(Mob::warden_anger_level(40), 1);
        assert_eq!(Mob::warden_anger_level(79), 1);
        assert_eq!(Mob::warden_anger_level(80), 2);
        assert_eq!(Mob::warden_anger_level(150), 2);

        let mut m = Mob::new(Species::Warden, [0.5, 64.0, 0.5], 1);
        assert_eq!(m.sound("ambient"), "minecraft:entity.warden.ambient");
        assert_eq!(m.warden_increase_anger(0xaaaa, 35), 35);
        assert_eq!(m.sound("ambient"), "minecraft:entity.warden.ambient");
        assert_eq!(m.warden_increase_anger(0xbbbb, 100), 100);
        assert_eq!(m.sound("ambient"), "minecraft:entity.warden.angry");
        assert_eq!(m.warden_increase_anger(0xbbbb, 100), 150);
        m.target = Some(0xaaaa);
        assert_eq!(m.warden_active_anger(), 35);
        assert_eq!(m.warden_anger_level_now(), 0);
        m.target = None;
        assert_eq!(m.warden_active_anger(), 150);

        // Сортировка: ANGRY раньше остальных, игрок при равной злости раньше моба.
        let mut s = Mob::new(Species::Warden, [0.5, 64.0, 0.5], 1);
        s.warden_increase_anger(0x1, 90);
        s.warden_increase_anger(0x2, 120);
        s.warden_increase_anger(0x3, 100);
        s.warden_sort_anger(|u| u == 0x3);
        assert_eq!(s.warden_anger[0], (0x3, 100));
        assert_eq!(s.warden_top_target(|_| true).map(|(u, _)| u), Some(0x3));
        assert_eq!(s.warden_top_target(|u| u != 0x3).map(|(u, _)| u), Some(0x2));

        // Затухание: -1 каждые 20 тиков, 1 и 0 удаляются.
        s.warden_clear_anger(0x2);
        s.warden_clear_anger(0x3);
        assert_eq!(s.warden_anger_for(0x1), 90);
        for _ in 0..89 {
            s.warden_decay_anger();
        }
        assert_eq!(s.warden_anger_for(0x1), 1);
        s.warden_decay_anger();
        assert!(s.warden_anger.is_empty());
        assert_eq!(s.warden_highest_anger, 0);
    }

    #[test]
    fn warden_hurt_angers_and_targets_attacker() {
        let mut w = Mob::new(Species::Warden, [0.5, 64.0, 0.5], 1);
        let attacker = 0x1234_5678u128;
        let r = hurt(
            &mut w,
            1.0,
            Source::at([1.5, 64.0, 0.5], Some(attacker)),
            0.0,
        );
        assert_eq!(r, Some(false));
        assert_eq!(w.warden_anger_for(attacker), 100);
        assert_eq!(w.target, Some(attacker));
        assert_eq!(w.sonic_cooldown, 200);
        assert!(!Mob::warden_can_listen("minecraft:flap"));
        assert!(Mob::warden_can_listen("minecraft:step"));
        assert!(Mob::warden_can_listen("minecraft:block_place"));
    }

    #[test]
    fn illusioner_species_matches_vanilla() {
        assert_eq!(
            Species::from_name("minecraft:illusioner"),
            Some(Species::Illusioner)
        );
        assert_eq!(Species::Illusioner.name(), "minecraft:illusioner");
        assert_eq!(Species::Illusioner.category(), Category::Monster);
        assert_eq!(Species::Illusioner.max_health(), 32.0);
        assert_eq!(Species::Illusioner.speed(), 0.5);
        assert_eq!(Species::Illusioner.follow_range(), 18.0);
        assert_eq!(Species::Illusioner.size(), (0.6, 1.95));
        assert_eq!(Species::Illusioner.eye_height(), 1.6575);
        assert_eq!(Species::Illusioner.loot(), "minecraft:entities/illusioner");
        assert!(Species::Illusioner.is_raider());
        assert!(ravager_is_illager(Species::Illusioner));
        let mut m = Mob::new(Species::Illusioner, [0.5, 64.0, 0.5], 1);
        assert_eq!(m.sound("celebrate"), "minecraft:entity.illusioner.ambient");
        m.raider_celebrating = true;
        assert!(m.raider_celebrating);
    }

    #[test]
    fn copper_golem_weathering_advances_stages() {
        let mut m = Mob::new(Species::CopperGolem, [0.0; 3], 1);
        // Первый тик назначает таймер в диапазоне ванили.
        copper_golem_weathering(&mut m);
        assert!(
            (504_000..=552_000).contains(&m.next_weather_age),
            "таймер вне диапазона: {}",
            m.next_weather_age
        );
        // Досрочная смена стадии (в NBT пришло `next_weather_age`).
        m.next_weather_age = 1;
        m.ticks = 2;
        copper_golem_weathering(&mut m);
        assert_eq!(m.weather_state, WeatherState::Exposed);
        m.next_weather_age = 1;
        copper_golem_weathering(&mut m);
        assert_eq!(m.weather_state, WeatherState::Weathered);
        m.next_weather_age = 1;
        copper_golem_weathering(&mut m);
        assert_eq!(m.weather_state, WeatherState::Oxidized);
        // Воск (`-2`) останавливает окисление.
        m.next_weather_age = -2;
        for _ in 0..5 {
            copper_golem_weathering(&mut m);
        }
        assert_eq!(m.weather_state, WeatherState::Oxidized);
        // Снятие воска (`-1`) снова включает таймер.
        m.next_weather_age = -1;
        copper_golem_weathering(&mut m);
        assert!(m.next_weather_age >= 504_000);
    }

    #[test]
    fn wither_ignores_projectiles_in_second_phase() {
        // `WitherBoss.hurtServer`: `isPowered` (здоровье <= max/2)
        // отбрасывает урон стрел и ветряных зарядов.
        let mut full = Mob::new(Species::Wither, [0.0; 3], 1);
        assert_eq!(
            hurt(&mut full, 10.0, Source::projectile([0.0; 3], None), 0.0),
            Some(false)
        );
        let mut weak = Mob::new(Species::Wither, [0.0; 3], 1);
        weak.health = weak.max_health() / 2.0;
        assert_eq!(
            hurt(&mut weak, 10.0, Source::projectile([0.0; 3], None), 0.0),
            None
        );
        assert_eq!(
            hurt(&mut weak, 10.0, Source::at([0.0; 3], None), 0.0),
            Some(false)
        );
    }

    /// `Enderman.hurtServer`: снаряд не ранит и запускает телепорт, удар
    /// живого существа ранит без телепорта.
    #[test]
    fn enderman_projectiles_teleport_and_melee_hurts() {
        use EndermanHit::{Deflect, Plain, Teleport};
        assert_eq!(enderman_hit(true, false, 0), Deflect);
        assert_eq!(enderman_hit(true, true, 0), Deflect);
        assert_eq!(enderman_hit(false, true, 0), Plain);
        assert_eq!(enderman_hit(false, false, 0), Plain);
        assert_eq!(enderman_hit(false, false, 1), Teleport);
        assert_eq!(enderman_hit(false, false, 9), Teleport);

        let mut m = Mob::new(Species::Enderman, [0.0; 3], 1);
        let health = m.health;
        assert_eq!(
            hurt(&mut m, 5.0, Source::projectile([0.0; 3], Some(7)), 0.0),
            None
        );
        assert_eq!(m.health, health);
        assert!(m.enderman_teleport);
        assert_eq!(m.enderman_teleport_attempts, 64);

        m.enderman_teleport = false;
        m.enderman_teleport_attempts = 0;
        assert_eq!(
            hurt(&mut m, 5.0, Source::at([0.0; 3], Some(7)), 0.0),
            Some(false)
        );
        assert_eq!(m.health, health - 5.0);
        assert!(!m.enderman_teleport);
        assert_eq!(m.enderman_teleport_attempts, 0);
    }

    #[test]
    fn wither_shoots_faster_in_second_phase() {
        assert_eq!(wither_period(300.0, 300.0), 40);
        assert_eq!(wither_period(151.0, 300.0), 40);
        assert_eq!(wither_period(150.0, 300.0), 20);
        assert_eq!(wither_period(1.0, 300.0), 20);
    }

    #[test]
    fn dragon_flies_without_gravity() {
        let mut m = Mob::new(Species::EnderDragon, [0.0; 3], 1);
        m.dragon_phase = DRAGON_HOLDING;
        let mut rnd = || 0.5;
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &sight,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        dragon_ai_step(&mut m, &mut s);
        assert!(m.no_gravity);
        assert!(m.vel[1].abs() <= 0.3);
    }

    #[test]
    fn dragon_hovers_until_a_fight_starts() {
        let mut m = Mob::new(Species::EnderDragon, [0.5, 80.0, 0.5], 1);
        // `EnderDragonPhaseManager` в конструкторе выставляет `HOVERING`.
        assert_eq!(m.dragon_phase, DRAGON_HOVERING);
        let mut rnd = || 0.99;
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut s = dragon_senses(&[], &mut rnd, &sight);
        dragon_ai_step(&mut m, &mut s);
        assert_eq!(m.dragon_phase, DRAGON_HOVERING);
        assert_eq!(m.vel, [0.0; 3]);
        assert_eq!(m.dragon_target, None);
    }

    #[test]
    fn dragon_lethal_blow_enters_dying_and_lands_at_podium() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::EnderDragon, [0.5, 80.0, 0.5], 1);
        m.dragon_phase = DRAGON_HOLDING;
        let mut rnd = || 0.5;
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut s = dragon_senses(&[], &mut rnd, &sight);
        // `handleKillingBlow`: 1 HP и `DYING` вместо мгновенной смерти.
        assert_eq!(
            hurt(&mut m, 1000.0, Source::at([0.5, 80.0, 0.5], None), 0.0),
            Some(false)
        );
        assert_eq!(m.dragon_phase, DRAGON_DYING);
        assert_eq!(m.health, 1.0);
        assert_eq!(
            hurt(&mut m, 1000.0, Source::at([0.5, 80.0, 0.5], None), 0.0),
            None
        );
        let start = m.pos[1];
        let mut landed = false;
        for _ in 0..600 {
            assert!(!tick(&mut m, &w, &mut s));
            if m.death_time > 0 {
                landed = true;
                break;
            }
        }
        assert!(landed, "дракон не долетел до подиума");
        assert!(m.pos[1] < start, "дракон должен снижаться");
        assert!(m.pos[1] < 75.0, "погиб слишком далеко: {}", m.pos[1]);
        // `EnderDragon.tickDeath`: 200 тиков до исчезновения.
        let mut removed = false;
        for _ in 0..250 {
            if tick(&mut m, &w, &mut s) {
                removed = true;
                break;
            }
        }
        assert!(removed, "дракон не исчез через 200 тиков");
    }

    #[test]
    fn wither_flies_without_gravity() {
        let mut m = Mob::new(Species::Wither, [0.0; 3], 1);
        let mut rnd = || 0.5;
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &sight,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        wither_ai_step(&mut m, &mut s);
        assert!(m.no_gravity);
    }

    #[test]
    fn dragon_phases_include_landing_and_flaming_breath() {
        let mut m = Mob::new(Species::EnderDragon, [0.5, 80.0, 0.5], 3);
        m.dragon_phase = DRAGON_HOLDING;
        let players = [Prey {
            kind: crate::mobs::PreyKind::Other,
            uuid: 7,
            pos: [0.5, 70.0, 5.5],
            swimming: false,
            gold: false,
            sprinting: false,
        }];
        // Детерминированный `RandomSource` (LCG), чтобы расписание фаз
        // охватило и посадку, и атаку.
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &players,
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &sight,
            difficulty: 2,
            entity_id: 3,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        let mut seen = [false; 11];
        let mut breaths = 0;
        for _ in 0..4000 {
            m.out.clear();
            dragon_ai_step(&mut m, &mut s);
            // Простая интеграция скорости: цель кольца должна быть достигнута.
            for (p, v) in m.pos.iter_mut().zip(m.vel) {
                *p += v;
            }
            seen[usize::from(m.dragon_phase)] = true;
            breaths += m
                .out
                .iter()
                .filter(|o| matches!(o, Out::DragonBreathAt(_)))
                .count();
        }
        for phase in [
            DRAGON_STRAFE,
            DRAGON_LANDING_APPROACH,
            DRAGON_LANDING,
            DRAGON_SITTING_SCANNING,
            DRAGON_SITTING_ATTACKING,
            DRAGON_SITTING_FLAMING,
            DRAGON_TAKEOFF,
        ] {
            assert!(seen[usize::from(phase)], "фаза {phase} не встретилась");
        }
        assert!(breaths >= 1, "дыхание не появилось в sitting flaming");
    }

    fn dragon_senses<'a>(
        players: &'a [Prey],
        rnd: &'a mut dyn FnMut() -> f64,
        sight: &'a dyn Fn([f64; 3], [f64; 3]) -> bool,
    ) -> Senses<'a> {
        Senses {
            nautilus_targets: &[],
            team: None,
            players,
            rand: rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight,
            difficulty: 2,
            entity_id: 3,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        }
    }

    /// `DragonHoldingPatternPhase.findNewTarget`: бросок 0 при нуле кристаллов
    /// сразу уводит в посадку (`nextInt(0 + 3) == 0`).
    #[test]
    fn dragon_holding_lands_when_roll_is_zero() {
        let mut m = Mob::new(Species::EnderDragon, [0.5, 80.0, 0.5], 3);
        m.dragon_phase = DRAGON_HOLDING;
        let mut rnd = || 0.0;
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut s = dragon_senses(&[], &mut rnd, &sight);
        dragon_ai_step(&mut m, &mut s);
        assert_eq!(m.dragon_phase, DRAGON_LANDING_APPROACH);
        assert_eq!(m.dragon_target, Some([0.5, 70.0, 0.5]));
    }

    /// Иначе выбирается соседний узел кольца радиуса 24 на высоте 80.
    #[test]
    fn dragon_holding_targets_next_ring_node() {
        let mut m = Mob::new(Species::EnderDragon, [0.5, 80.0, 0.5], 3);
        m.dragon_phase = DRAGON_HOLDING;
        let mut rnd = || 0.99;
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut s = dragon_senses(&[], &mut rnd, &sight);
        dragon_ai_step(&mut m, &mut s);
        assert_eq!(m.dragon_phase, DRAGON_HOLDING);
        let t = m.dragon_target.expect("нет цели облёта");
        let radius = ((t[0] - 0.5).powi(2) + (t[2] - 0.5).powi(2)).sqrt();
        assert!((radius - 24.0).abs() < 1e-6, "{t:?}");
        assert!((t[1] - 80.0).abs() < 1e-6, "{t:?}");
        assert_eq!(m.dragon_node, 1);
        // Долетели — выбирается следующий узел (2).
        m.pos = t;
        dragon_ai_step(&mut m, &mut s);
        assert_eq!(m.dragon_node, 2);
    }

    #[test]
    fn weather_state_ids_match_vanilla() {
        assert_eq!(WeatherState::Unaffected.id(), 0);
        assert_eq!(WeatherState::Exposed.id(), 1);
        assert_eq!(WeatherState::Weathered.id(), 2);
        assert_eq!(WeatherState::Oxidized.id(), 3);
        assert_eq!(
            WeatherState::Unaffected.previous(),
            WeatherState::Unaffected
        );
        assert_eq!(WeatherState::Exposed.previous(), WeatherState::Unaffected);
        assert_eq!(WeatherState::Weathered.previous(), WeatherState::Exposed);
        assert_eq!(WeatherState::Oxidized.previous(), WeatherState::Weathered);
    }

    #[test]
    fn leash_rules_match_vanilla() {
        assert!(Species::Cow.can_be_leashed());
        assert!(Species::Wolf.can_be_leashed());
        assert!(Species::Camel.can_be_leashed());
        assert!(!Species::Zombie.can_be_leashed());
        assert!(!Species::Panda.can_be_leashed());
        assert!(!Species::Turtle.can_be_leashed());
    }

    #[test]
    fn ambient_intervals_match_vanilla() {
        assert_eq!(Species::Cow.ambient_interval(), 80);
        assert_eq!(Species::Horse.ambient_interval(), 400);
        assert_eq!(Species::Donkey.ambient_interval(), 400);
        assert_eq!(Species::Mule.ambient_interval(), 400);
        assert_eq!(Species::Llama.ambient_interval(), 400);
        assert_eq!(Species::TraderLlama.ambient_interval(), 400);
        assert_eq!(Species::Cat.ambient_interval(), 120);
        assert_eq!(Species::Ocelot.ambient_interval(), 900);
        assert_eq!(Species::Turtle.ambient_interval(), 200);
        let mut m = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
        assert_eq!(m.ambient, 0);
        m.ambient = -Species::Cow.ambient_interval();
        assert_eq!(m.ambient, -80);
    }

    #[test]
    fn turtle_sounds_follow_age_and_land() {
        let mut m = Mob::new(Species::Turtle, [0.5, 64.0, 0.5], 1);
        assert_eq!(m.sound("hurt"), "minecraft:entity.turtle.hurt");
        assert_eq!(m.sound("death"), "minecraft:entity.turtle.death");
        assert_eq!(m.sound("step"), "minecraft:entity.turtle.shamble");
        assert_eq!(m.sound("swim"), "minecraft:entity.turtle.swim");
        assert_eq!(m.sound("ambient"), "minecraft:entity.turtle.ambient_land");
        m.age = BABY_AGE;
        assert_eq!(m.sound("hurt"), "minecraft:entity.turtle.hurt_baby");
        assert_eq!(m.sound("death"), "minecraft:entity.turtle.death_baby");
        assert_eq!(m.sound("step"), "minecraft:entity.turtle.shamble_baby");
    }

    #[test]
    fn eat_sounds_follow_species() {
        let frog = Mob::new(Species::Frog, [0.5, 64.0, 0.5], 1);
        let (sound, volume, pitch) = frog.eat_sound();
        assert_eq!(sound, "minecraft:entity.frog.eat");
        assert_eq!((volume, pitch), (2.0, 1.0));
        let fox = Mob::new(Species::Fox, [0.5, 64.0, 0.5], 1);
        assert_eq!(fox.eat_sound().0, "minecraft:entity.fox.eat");
        let sniffer = Mob::new(Species::Sniffer, [0.5, 64.0, 0.5], 1);
        assert_eq!(sniffer.eat_sound().0, "minecraft:entity.sniffer.eat");
        let armadillo = Mob::new(Species::Armadillo, [0.5, 64.0, 0.5], 1);
        assert_eq!(armadillo.eat_sound().0, "minecraft:entity.armadillo.eat");
        let mut goat = Mob::new(Species::Goat, [0.5, 64.0, 0.5], 1);
        assert_eq!(goat.eat_sound().0, "minecraft:entity.goat.eat");
        goat.goat_screaming = true;
        assert_eq!(goat.eat_sound().0, "minecraft:entity.goat.screaming.eat");
        let cow = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
        assert_eq!(cow.eat_sound().0, "minecraft:entity.generic.eat");
    }

    #[test]
    fn turtle_grows_up_and_drops_scute_once() {
        assert!(Species::age_crossed_adult(Species::Turtle, -1, 0));
        assert!(!Species::age_crossed_adult(Species::Turtle, -2, -1));
        assert!(!Species::age_crossed_adult(Species::Turtle, 0, -1));
        assert!(!Species::age_crossed_adult(Species::Cow, -1, 0));
    }

    #[test]
    fn turtle_with_egg_cannot_fall_in_love() {
        let mut t = Mob::new(Species::Turtle, [0.5, 64.0, 0.5], 1);
        assert!(t.can_fall_in_love());
        t.turtle_has_egg = true;
        assert!(!t.can_fall_in_love());
        t.turtle_has_egg = false;
        t.love = 10;
        assert!(!t.can_fall_in_love());
        let cow = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
        assert!(cow.can_fall_in_love());
    }

    #[test]
    fn oxidized_golem_turns_into_statue_but_waxed_does_not() {
        let mut m = Mob::new(Species::CopperGolem, [0.0; 3], 1);
        m.weather_state = WeatherState::Oxidized;
        m.next_weather_age = 0;
        for _ in 0..20_000 {
            copper_golem_weathering(&mut m);
            if m.statue {
                break;
            }
        }
        assert!(m.statue, "окисленный голем не стал статуей");

        let mut waxed = Mob::new(Species::CopperGolem, [0.0; 3], 2);
        waxed.weather_state = WeatherState::Oxidized;
        waxed.next_weather_age = -2;
        for _ in 0..20_000 {
            copper_golem_weathering(&mut waxed);
        }
        assert!(!waxed.statue, "вощёный голем стал статуей");
    }

    #[test]
    fn copper_golem_sounds_follow_oxidation() {
        let mut m = Mob::new(Species::CopperGolem, [0.0; 3], 1);
        assert_eq!(m.sound("hurt"), "minecraft:entity.copper_golem.hurt");
        m.weather_state = WeatherState::Exposed;
        assert_eq!(m.sound("death"), "minecraft:entity.copper_golem.death");
        m.weather_state = WeatherState::Weathered;
        assert_eq!(
            m.sound("hurt"),
            "minecraft:entity.copper_golem_weathered.hurt"
        );
        m.weather_state = WeatherState::Oxidized;
        assert_eq!(
            m.sound("death"),
            "minecraft:entity.copper_golem_oxidized.death"
        );
    }

    use super::*;

    #[test]
    fn equipment_population_matches_vanilla() {
        // rng = 0: броня есть (0 < 0.15), все три апгрейда типа дают 3
        // (кольчуга), после шлема `partial` стоп; оружие зомби — меч.
        let mut zero = || 0.0f32;
        let gear = random_equipment(Species::Zombie, 2, 1.0, &mut zero);
        assert!(gear.contains(&(5, "minecraft:chainmail_helmet")));
        assert!(!gear.iter().any(|(slot, _)| *slot == 4));
        assert!(gear.contains(&(0, "minecraft:iron_sword")));

        // rng = 0.99: ни брони, ни оружия; скелет всё равно с луком.
        let mut high = || 0.99f32;
        assert!(random_equipment(Species::Zombie, 2, 1.0, &mut high).is_empty());
        assert_eq!(
            random_equipment(Species::Skeleton, 0, 0.0, &mut high),
            vec![(0, "minecraft:bow")]
        );

        // Тип 1 (медь) и полный комплект: броня не прерывается.
        let seq = [0.1f32, 0.5, 0.9, 0.9, 0.9, 0.9, 0.9, 0.9, 0.9];
        let mut i = 0;
        let mut rng = || {
            let v = seq[i % seq.len()];
            i += 1;
            v
        };
        let gear = random_equipment(Species::Zombie, 2, 1.0, &mut rng);
        for (slot, piece) in [(5usize, 0usize), (4, 1), (3, 2), (2, 3)] {
            assert!(gear.contains(&(slot, ARMOR_NAMES[piece][1])));
        }
        assert!(!gear.iter().any(|(slot, _)| *slot == 0));

        // Броню катают только зомби и скелеты: корова, утопленник, визер-скелет
        // и зомби-пиглин её не получают даже при rng = 0.
        let mut zero = || 0.0f32;
        assert!(random_equipment(Species::Cow, 3, 1.0, &mut zero).is_empty());
        assert_eq!(
            random_equipment(Species::WitherSkeleton, 3, 1.0, &mut zero),
            vec![(0, "minecraft:stone_sword")]
        );
        assert_eq!(
            random_equipment(Species::ZombifiedPiglin, 3, 1.0, &mut zero),
            vec![(0, "minecraft:golden_spear")]
        );
        assert_eq!(
            random_equipment(Species::ZombifiedPiglin, 3, 1.0, &mut high),
            vec![(0, "minecraft:golden_sword")]
        );
        // Утопленник: > 0.9 — оружие, 0.99 × 16 = 15 ≥ 10 — удочка.
        assert!(random_equipment(Species::Drowned, 3, 1.0, &mut zero).is_empty());
        assert_eq!(
            random_equipment(Species::Drowned, 3, 1.0, &mut high),
            vec![(0, "minecraft:fishing_rod")]
        );
        assert!(
            random_equipment(Species::Stray, 3, 1.0, &mut zero)
                .contains(&(5, "minecraft:chainmail_helmet"))
        );
    }

    /// Форма блока для тестового мира.
    type ShapeFn<'a> = Box<dyn Fn([i32; 3]) -> &'static [[f64; 6]] + 'a>;
    /// Вода в блоке для тестового мира.
    type WaterFn = Box<dyn Fn([i32; 3]) -> bool>;

    fn floor(p: [i32; 3]) -> bool {
        p[1] < 64
    }

    /// Мир-пол без воды: пара владеемых замыканий под `World`.
    fn flat_world(f: &dyn Fn([i32; 3]) -> bool) -> (ShapeFn<'_>, WaterFn) {
        let shape = move |p: [i32; 3]| if f(p) { FULL } else { &[] };
        (Box::new(shape), Box::new(|_: [i32; 3]| false))
    }

    fn settle(m: &mut Mob, w: &World) {
        for _ in 0..60 {
            travel(m, 0.0, w);
        }
    }

    /// Без целей, путь к `to` (`navigation.moveTo`): проверка ходьбы отдельно от ИИ.
    fn walk_to(m: &mut Mob, w: &World, to: [f64; 3], speed: f64) {
        m.goals = Selector::default();
        m.targets = Selector::default();
        let walk = walker(m, w, 2, false);
        let found = m.nav.path_to(w, &walk, to, 1, m.follow_range());
        assert!(m.nav.move_to(w, &walk, found, speed), "нет пути к {to:?}");
    }

    /// Детерминированный ГСЧ (LCG) для целей со случайными точками.
    fn lcg(seed: u64) -> impl FnMut() -> f64 {
        let mut s = seed;
        move || {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (s >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    /// Скорость ходьбы закреплена на ванильном значении.
    ///
    /// Сверено с байткодом 26.3. `travelInAir` передаёт в `moveRelative`
    /// `getFrictionInfluencedSpeed(f)`, а `input.zza` у моба равен его скорости
    /// (`Mob.setSpeed` вызывает `setZza(f)`). На обычном блоке
    /// `f = computeModifiedFriction(0.6, friction_modifier=1.0) = 0.6`, поэтому
    /// `getFrictionInfluencedSpeed = getSpeed() * 0.216 / f³ = getSpeed()`.
    /// Итоговое ускорение за тик — `speed²`, установившаяся скорость —
    /// `speed² / (1 - 0.6 * 0.91)`: для коровы (0.2) это 0.0881 блока за тик.
    #[test]
    fn slime_player_touch_hits_every_overlapping_player() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Slime, [8.5, 64.0, 8.5], 1);
        m.set_size(4, true);
        m.on_ground = true;
        let prey = [
            Prey {
                kind: crate::mobs::PreyKind::Player,
                uuid: 7,
                pos: [8.5, 64.0, 8.5],
                swimming: false,
                gold: false,
                sprinting: false,
            },
            Prey {
                kind: crate::mobs::PreyKind::Player,
                uuid: 8,
                pos: [9.5, 64.0, 8.5],
                swimming: false,
                gold: false,
                sprinting: false,
            },
        ];
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut rnd = || 0.5;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &prey,
            rand: &mut rnd,
            prey: &prey,
            tempters: &[],
            kin: &[],
            sight: &sight,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        tick(&mut m, &w, &mut s);
        assert_eq!(m.touch_strikes, vec![7, 8]);
    }

    #[test]
    fn lava_counts_as_liquid_for_cube_mobs() {
        let shape = |_: [i32; 3]| FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Lava,
            flags: 0,
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let m = Mob::new(Species::Slime, [0.5, 64.0, 0.5], 1);
        assert!(in_liquid(&m, &w));
    }

    #[test]
    fn walk_speed_matches_vanilla() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        // Путь не длиннее `follow_range` (16): цель в его пределах.
        walk_to(&mut m, &w, [15.5, 64.0, 0.5], 1.0);
        let mut rnd = || 0.5;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        // Первые тики — разгон от нуля (за 30 тиков скорость сходится до 1e-8).
        for _ in 0..30 {
            tick(&mut m, &w, &mut s);
        }
        let start = m.pos;
        let ticks = 100u32;
        for _ in 0..ticks {
            tick(&mut m, &w, &mut s);
        }
        let per_tick = (m.pos[0] - start[0]) / ticks as f64;
        let speed = Species::Cow.speed();
        let expected = friction_speed(speed, 0.6) * speed / (1.0 - GROUND_FRICTION);
        assert!(
            (per_tick - expected).abs() < 1e-4,
            "cow walks {per_tick:.5} blocks/tick, vanilla gives {expected:.5}"
        );
        // И это заметно медленнее прежней ошибочной формулы (speed/(1-slip)).
        assert!(per_tick < 0.09, "cow still too fast: {per_tick:.5}");
    }

    #[test]
    fn falls_and_lands() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Cow, [0.5, 70.0, 0.5], 1);
        settle(&mut m, &w);
        assert!((m.pos[1] - 64.0).abs() < 1e-6, "{:?}", m.pos);
        assert!(m.on_ground);
    }

    #[test]
    fn chicken_egg_timer_pauses_and_uses_current_variant() {
        let mut hen = Mob::new(Species::Chicken, [0.5, 64.0, 0.5], 1);
        assert!((6000..12000).contains(&hen.egg_time));
        hen.egg_time = 2;
        hen.age = BABY_AGE;
        assert_eq!(hen.tick_chicken_egg(), None);
        assert_eq!(hen.egg_time, 2);
        hen.age = 0;
        assert_eq!(hen.tick_chicken_egg(), None);
        hen.chicken_jockey = true;
        for _ in 0..20 {
            assert_eq!(hen.tick_chicken_egg(), None);
        }
        assert_eq!(hen.egg_time, 1);
        hen.chicken_variant = CHICKEN_VARIANT_COLD;
        hen.chicken_jockey = false;
        assert_eq!(hen.tick_chicken_egg(), Some("minecraft:blue_egg"));
        assert!((6000..12000).contains(&hen.egg_time));
        assert_eq!(hen.tick_chicken_egg(), None);
        hen.egg_time = 0;
        hen.chicken_variant = CHICKEN_VARIANT_WARM;
        assert_eq!(hen.tick_chicken_egg(), Some("minecraft:brown_egg"));
        hen.egg_time = 1;
        hen.chicken_variant = CHICKEN_VARIANT_TEMPERATE;
        assert_eq!(hen.tick_chicken_egg(), Some("minecraft:egg"));
    }

    #[test]
    fn chicken_glides() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut c = Mob::new(Species::Chicken, [0.5, 80.0, 0.5], 1);
        let mut p = Mob::new(Species::Pig, [0.5, 80.0, 0.5], 2);
        for _ in 0..10 {
            travel(&mut c, 0.0, &w);
            travel(&mut p, 0.0, &w);
        }
        assert!(c.pos[1] > p.pos[1] + 1.0, "{} {}", c.pos[1], p.pos[1]);
    }

    /// Пол y < 64 и неполный блок `top` в столбце x = 3 на y = 64.
    fn ledge(top: &'static [[f64; 6]]) -> impl Fn([i32; 3]) -> &'static [[f64; 6]] {
        move |p| {
            if p[1] < 64 {
                FULL
            } else if p[1] == 64 && p[0] == 3 {
                top
            } else {
                &[]
            }
        }
    }

    const SLAB: &[[f64; 6]] = &[[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]];
    const PATH: &[[f64; 6]] = &[[0.0, 0.0, 0.0, 1.0, 0.9375, 1.0]];

    #[test]
    fn rests_on_partial_blocks() {
        for (top, y) in [(SLAB, 64.5), (PATH, 64.9375)] {
            let w = World {
                shape: &ledge(top),
                water: &|_| false,
                cell: None,
                info: None,
                min_y: -64,
            };
            let mut m = Mob::new(Species::Cow, [3.5, 70.0, 0.5], 1);
            settle(&mut m, &w);
            assert!((m.pos[1] - y).abs() < 1e-9, "{:?} on {top:?}", m.pos);
            assert!(m.on_ground);
        }
    }

    #[test]
    fn steps_onto_slab_without_jump() {
        let w = World {
            shape: &ledge(SLAB),
            water: &|_| false,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Pig, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        m.set_speed(0.25);
        let mut highest: f64 = 64.0;
        for _ in 0..60 {
            m.yaw = -90.0;
            travel(&mut m, 0.25, &w);
            highest = highest.max(m.pos[1]);
            if m.pos[0] > 3.6 {
                break;
            }
        }
        assert!(m.pos[0] > 3.0, "stuck at {:?}", m.pos);
        assert!(
            (highest - 64.5).abs() < 1e-9,
            "climbed to {highest}, not a slab step"
        );
    }

    #[test]
    fn walks_through_flowers() {
        let w = World {
            shape: &ledge(&[]),
            water: &|_| false,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Cow, [3.5, 70.0, 0.5], 1);
        settle(&mut m, &w);
        assert!((m.pos[1] - 64.0).abs() < 1e-9, "{:?}", m.pos);
    }

    #[test]
    fn wall_stops_and_jumps() {
        // Стена из одного блока на x = 3: моб упирается, прыгает и забирается.
        let wall = |p: [i32; 3]| p[1] < 64 || (p[0] == 3 && p[1] == 64);
        let (shape, water) = flat_world(&wall);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Pig, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        walk_to(&mut m, &w, [10.5, 64.0, 0.5], 1.0);
        let mut rnd = || 0.9;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        let mut max_x: f64 = 0.0;
        for _ in 0..200 {
            tick(&mut m, &w, &mut s);
            max_x = max_x.max(m.pos[0]);
            // Внутри стены не бывает.
            assert!(
                !(m.pos[0] + 0.45 > 3.0 + EPS && m.pos[0] - 0.45 < 4.0 && m.pos[1] < 65.0 - EPS),
                "{:?}",
                m.pos
            );
        }
        assert!(max_x > 4.0, "{max_x}");
    }

    #[test]
    fn panics_away_from_attacker() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        let hit = Source::at([-2.0, 64.0, 0.5], None);
        assert_eq!(hurt(&mut m, 1.0, hit, KNOCKBACK), Some(false));
        // Повторный такой же удар в неуязвимости не проходит.
        assert_eq!(hurt(&mut m, 1.0, hit, KNOCKBACK), None);
        // `PanicGoal` бежит в случайную точку `DefaultRandomPos.getPos(5, 4)`, не
        // обязательно прочь от обидчика: важно, что бежит и с `panic_speed`.
        let mut rnd = lcg(7);
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        let start = m.pos;
        let mut ran = false;
        for _ in 0..40 {
            tick(&mut m, &w, &mut s);
            ran |= m.panicking() && m.nav.speed == Species::Cow.panic_speed();
        }
        assert!(ran, "не запаниковала");
        assert!(dist2(m.pos, start) > 4.0, "{:?}", m.pos);
        assert_eq!(m.health, 9.0);
    }

    #[test]
    fn dies_and_despawns() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Chicken, [0.5, 64.0, 0.5], 1);
        assert_eq!(hurt(&mut m, 10.0, Source::default(), 0.0), Some(true));
        let mut rnd = || 0.5;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        let gone = (0..30).position(|_| tick(&mut m, &w, &mut s));
        assert_eq!(gone, Some(19));
    }

    #[test]
    fn follows_food() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Sheep, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        let food = [Temper {
            pos: [0.5, 64.0, 8.5],
            yaw: 0.0,
            pitch: 0.0,
            kind: 0,
        }];
        let mut rnd = || 0.99;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &food,
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        for _ in 0..100 {
            tick(&mut m, &w, &mut s);
        }
        assert!(m.pos[2] > 5.0 && m.pos[2] < 7.0, "{:?}", m.pos);
    }

    /// Строка выгрузки накрывает измеримое, поведение остаётся встроенным.
    #[test]
    fn vanilla_data_overrides_builtin() {
        let row = |line: &str| {
            let f: Vec<&str> = line.split(';').collect();
            let num = |i: usize| f[i].parse::<f64>().ok();
            chunkwake_data::world::EntityTypeInfo {
                name: f[0].into(),
                tracking_range: 8,
                update_interval: 3,
                width: f[3].parse().unwrap(),
                height: f[4].parse().unwrap(),
                category: f[5].into(),
                fire_immune: false,
                eye_height: f[7].parse().unwrap(),
                attributes: Some(chunkwake_data::world::DefaultAttributes {
                    max_health: num(8).unwrap(),
                    movement_speed: num(9).unwrap(),
                    follow_range: num(10).unwrap(),
                    attack_damage: num(11),
                    armor: num(12).unwrap(),
                    knockback_resistance: num(13).unwrap(),
                    step_height: num(14).unwrap(),
                    safe_fall_distance: num(15).unwrap(),
                }),
            }
        };
        let types = [row(
            "minecraft:zombie;8;3;0.6;1.95;monster;false;1.74;20.0;0.23000000417232513;35.0;3.0;2.0;0.0;0.6;3.0",
        )];
        let z = merge(&BUILTIN[Species::Zombie as usize], &types);
        assert_eq!(z.speed, 0.23000000417232513);
        assert_eq!((z.follow_range, z.attack_damage, z.armor), (35.0, 3.0, 2.0));
        assert!(z.burns_in_sun && z.category == Category::Monster);
        // Нет строки — встроенные значения как есть.
        assert_eq!(merge(&BUILTIN[0], &types), BUILTIN[0]);
        // Встроенные совпадают с ванилью до f32.
        assert_eq!(
            BUILTIN[Species::Zombie as usize].speed as f32,
            z.speed as f32
        );
    }

    #[test]
    fn effects_merge_tick_and_expire() {
        use crate::survival::{Effect, EffectKinds};
        let mut m = Mob::new(Species::Cow, [0.0; 3], 1);
        m.add_effect(Effect::plain(1, 0, 100));
        // Слабже и короче — не заменяет.
        m.add_effect(Effect::plain(1, 0, 50));
        assert_eq!(m.effects[0].duration, 100);
        // Сильнее — заменяет целиком.
        m.add_effect(Effect::plain(1, 1, 40));
        assert_eq!((m.effects[0].amplifier, m.effects[0].duration), (1, 40));

        let kinds = EffectKinds {
            poison: Some(2),
            ..EffectKinds::default()
        };
        m.add_effect(Effect::plain(2, 0, 25));
        assert!(m.tick_effects(kinds).poison);
        assert_eq!(m.effects[1].duration, 24);
        for _ in 0..24 {
            m.tick_effects(kinds);
        }
        assert!(!m.has_effect(2), "яд должен истечь: {:?}", m.effects);
    }

    #[test]
    fn effects_change_speed_and_damage() {
        use crate::survival::{Effect, EffectKinds};
        let mut m = Mob::new(Species::Zombie, [0.0; 3], 1);
        let base = m.speed();
        let damage = m.attack_damage();
        assert_eq!(damage, 3.0);
        m.add_effect(Effect::plain(10, 0, 100));
        m.add_effect(Effect::plain(12, 0, 100));
        let kinds = EffectKinds {
            speed: Some(10),
            weakness: Some(12),
            ..EffectKinds::default()
        };
        m.tick_effects(kinds);
        assert!((m.speed() - base * 1.2).abs() < 1e-9);
        assert_eq!(m.attack_damage(), 0.0);
        // Замедление складывается с ускорением: 1 + 0.2 − 0.15.
        m.add_effect(Effect::plain(11, 0, 100));
        let kinds = EffectKinds {
            speed: Some(10),
            slowness: Some(11),
            weakness: Some(12),
            ..EffectKinds::default()
        };
        m.tick_effects(kinds);
        assert!((m.speed() - base * 1.05).abs() < 1e-9);
    }

    #[test]
    fn jump_boost_raises_jump_and_safe_fall() {
        assert!((jump_power(None) - 0.42).abs() < 1e-9);
        assert!((jump_power(Some(0)) - 0.52).abs() < 1e-9);
        assert!((jump_power(Some(2)) - 0.72).abs() < 1e-9);
        assert_eq!(safe_fall_distance(3.0, None), 3.0);
        assert_eq!(safe_fall_distance(3.0, Some(0)), 4.0);
        assert_eq!(safe_fall_distance(3.0, Some(4)), 8.0);
        assert_eq!(fall_damage(10.0, safe_fall_distance(3.0, Some(3))), 3.0);
    }

    #[test]
    fn fall_damage_starts_above_safe_distance() {
        assert_eq!(fall_damage(3.0, 3.0), 0.0);
        assert_eq!(fall_damage(3.1, 3.0), 1.0);
        assert_eq!(fall_damage(10.0, 3.0), 7.0);
        assert_eq!(fall_damage(0.0, 3.0), 0.0);
        // `Frog.calculateFallDamage`: −5 к базовому урону, не ниже нуля.
        assert_eq!(fall_damage_for(Species::Frog, 10.0, 3.0), 2.0);
        assert_eq!(fall_damage_for(Species::Frog, 8.0, 3.0), 0.0);
        assert_eq!(fall_damage_for(Species::Frog, 6.0, 3.0), 0.0);
        assert_eq!(fall_damage_for(Species::Cow, 10.0, 3.0), 7.0);
        // Данные `DefaultAttributes` доходят до вида.
        assert_eq!(Species::Cow.safe_fall(), 3.0);
    }

    #[test]
    fn species_names() {
        assert_eq!(Species::from_name("minecraft:cow"), Some(Species::Cow));
        assert_eq!(Species::from_name("sheep"), Some(Species::Sheep));
        assert!(Species::Pig.is_food("minecraft:carrot"));
    }

    /// Зомби на полу y = 64 и игрок в `at`; `sight` — видимость.
    fn zombie_run(
        at: [f64; 3],
        sight: &dyn Fn([f64; 3], [f64; 3]) -> bool,
        ticks: usize,
    ) -> (Mob, Vec<usize>) {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        let prey = [Prey {
            kind: crate::mobs::PreyKind::Other,
            uuid: 7,
            pos: at,
            swimming: false,
            gold: false,
            sprinting: false,
        }];
        let players = prey;
        // 0.05: выбор цели (< 0.1) проходит, прогулка (< 1/120) — нет.
        let mut rnd = || 0.05;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &players,
            rand: &mut rnd,
            prey: &prey,
            tempters: &[],
            kin: &[],
            sight,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        let mut strikes = Vec::new();
        for t in 0..ticks {
            tick(&mut m, &w, &mut s);
            if m.strike == Some(7) {
                strikes.push(t);
            }
        }
        (m, strikes)
    }

    #[test]
    fn zombie_chases_and_strikes_every_second() {
        let (m, strikes) = zombie_run([8.5, 64.0, 0.5], &always_visible, 200);
        assert_eq!(m.target, Some(7));
        assert!(m.pos[0] > 6.0 && m.pos[0] < 8.5, "{:?}", m.pos);
        assert!(strikes.len() >= 4, "{strikes:?}");
        // Дойдя до игрока, зомби завершает путь: `MeleeAttackGoal` встаёт
        // (`canContinueToUse` — `!navigation.isDone()`) и через 20 тиков проверки
        // `canUse` запускается снова, а `start` обнуляет `ticksUntilNextAttack`.
        // Поэтому второй удар раньше (как в байткоде), дальше — ровно раз в 20.
        assert!(
            strikes[1] - strikes[0] <= ATTACK_INTERVAL as usize,
            "{strikes:?}"
        );
        for pair in strikes[1..].windows(2) {
            assert_eq!(pair[1] - pair[0], ATTACK_INTERVAL as usize, "{strikes:?}");
        }
    }

    /// Стена в два блока между зомби и игроком: раньше зомби упирался в неё,
    /// теперь обходит по пути и бьёт.
    #[test]
    fn zombie_walks_around_wall() {
        let wall = |p: [i32; 3]| p[1] < 64 || (p[0] == 3 && (-3..=3).contains(&p[2]) && p[1] < 66);
        let (shape, water) = flat_world(&wall);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        let at = [6.5, 64.0, 0.5];
        let prey = [Prey {
            kind: crate::mobs::PreyKind::Other,
            uuid: 7,
            pos: at,
            swimming: false,
            gold: false,
            sprinting: false,
        }];
        let players = prey;
        let mut rnd = || 0.05;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &players,
            rand: &mut rnd,
            prey: &prey,
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        let mut hit = None;
        for t in 0..400 {
            tick(&mut m, &w, &mut s);
            assert!(
                !(m.pos[0] + 0.3 > 3.0 && m.pos[0] - 0.3 < 4.0 && m.pos[2].abs() < 3.6),
                "inside the wall at {:?}",
                m.pos
            );
            if m.strike == Some(7) {
                hit = Some(t);
                break;
            }
        }
        assert!(hit.is_some(), "never reached the player: {:?}", m.pos);
    }

    /// Загон из `mob_path_probe`: забор-«П» (передняя стенка z−4, боковые x±3
    /// до z−8), зомби в нём, игрок снаружи. Ваниль 26.3 проходит клетки
    /// (0,−6) (1,−7) (2,−8) (2,−9) (3,−9) (4,−9) (4,−8)…(4,−3) (3,−2) (2,−1)
    /// (1,0) и подходит на 1.5 блока за 131 тик движения.
    #[test]
    fn zombie_leaves_fence_pen_like_vanilla() {
        let pen =
            |x: i32, z: i32| (z == -4 && x.abs() <= 3) || (x.abs() == 3 && (-8..=-5).contains(&z));
        const POST: [f64; 6] = [0.375, 0.0, 0.375, 0.625, 1.5, 0.625];
        let shapes: std::collections::HashMap<[i32; 3], Vec<[f64; 6]>> = (-3..=3)
            .flat_map(|x| (-8..=-4).map(move |z| [x, 64, z]))
            .filter(|p| pen(p[0], p[2]))
            .map(|p| {
                let mut v = vec![POST];
                let arm = |dx: i32, dz: i32| pen(p[0] + dx, p[2] + dz);
                if arm(1, 0) {
                    v.push([0.625, 0.0, 0.375, 1.0, 1.5, 0.625]);
                }
                if arm(-1, 0) {
                    v.push([0.0, 0.0, 0.375, 0.375, 1.5, 0.625]);
                }
                if arm(0, 1) {
                    v.push([0.375, 0.0, 0.625, 0.625, 1.5, 1.0]);
                }
                if arm(0, -1) {
                    v.push([0.375, 0.0, 0.0, 0.625, 1.5, 0.375]);
                }
                (p, v)
            })
            .collect();
        let shape = |p: [i32; 3]| -> &[[f64; 6]] {
            if p[1] < 64 {
                FULL
            } else {
                shapes.get(&p).map_or(&[], |v| v.as_slice())
            }
        };
        let cell = |p: [i32; 3]| {
            if p[1] < 64 {
                path::Cell {
                    kind: path::PathType::Blocked,
                    flags: path::Cell::SOLID,
                }
            } else if shapes.contains_key(&p) {
                path::Cell {
                    kind: path::PathType::Fence,
                    flags: path::Cell::SOLID | path::Cell::FENCE,
                }
            } else {
                path::Cell::AIR_CELL
            }
        };
        let w = World {
            shape: &shape,
            water: &|_| false,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Zombie, [0.5, 64.0, -5.5], 1);
        m.on_ground = true;
        // После `/summon` зомби несколько тиков стоит: гравитация успевает
        // прижать его к полу, и первый шаг идёт уже с земли.
        settle(&mut m, &w);
        let at = [0.5, 64.0, 0.5];
        let prey = [Prey {
            kind: crate::mobs::PreyKind::Other,
            uuid: 7,
            pos: at,
            swimming: false,
            gold: false,
            sprinting: false,
        }];
        let players = prey;
        let mut rnd = || 0.05;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &players,
            rand: &mut rnd,
            prey: &prey,
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        // `mob_path_probe` на `server.jar`: (тик движения, x, z) относительно
        // игрока по шаговым дельтам `move_entity` (трекер шлёт раз в 3 тика).
        const VANILLA: &[(i32, f64, f64)] = &[
            (1, 0.0530, -6.0000),
            (3, 0.1895, -6.0984),
            (5, 0.3396, -6.2493),
            (6, 0.4158, -6.3323),
            (9, 0.6453, -6.5906),
            (12, 0.8833, -6.8455),
            (15, 1.1255, -7.0974),
            (18, 1.3687, -7.3486),
            (21, 1.6118, -7.5996),
            (24, 1.7520, -7.9087),
            (27, 1.8391, -8.2444),
            (30, 1.9143, -8.5854),
            (33, 2.1584, -8.7749),
            (36, 2.4810, -8.8806),
            (39, 2.8218, -8.9421),
            (42, 3.1697, -8.9663),
            (45, 3.5186, -8.9792),
            (48, 3.7771, -8.8542),
            (51, 3.8918, -8.5503),
            (54, 3.9492, -8.2114),
            (57, 3.9707, -7.8640),
            (60, 3.9792, -7.5149),
            (63, 3.9829, -7.1655),
            (66, 3.9854, -6.8159),
            (69, 3.9885, -6.4666),
            (72, 3.9905, -6.1169),
            (75, 3.9919, -5.7676),
            (78, 3.9939, -5.4180),
            (81, 3.9946, -5.0684),
            (84, 3.9954, -4.7188),
            (87, 3.9966, -4.3694),
            (90, 3.9971, -4.0198),
            (93, 3.9976, -3.6702),
            (96, 3.9678, -3.3301),
            (99, 3.7988, -3.0359),
            (102, 3.5925, -2.7563),
            (105, 3.3784, -2.4805),
            (108, 3.1536, -2.2134),
            (111, 2.9153, -1.9578),
            (114, 2.6743, -1.7046),
            (117, 2.4326, -1.4519),
            (120, 2.1895, -1.2009),
            (123, 1.9438, -0.9521),
            (126, 1.6980, -0.7039),
            (129, 1.4519, -0.4556),
        ];
        let start = m.pos;
        let mut moving = 0;
        let mut arrived = None;
        let mut worst = (0.0f64, 0);
        for _ in 0..400 {
            tick(&mut m, &w, &mut s);
            if m.pos == start && moving == 0 {
                continue;
            }
            moving += 1;
            assert_eq!(m.pos[1], 64.0, "сошёл с пола на тике {moving}");
            if let Some(&(_, x, z)) = VANILLA.iter().find(|v| v.0 == moving) {
                let d = (m.pos[0] - 0.5 - x).hypot(m.pos[2] - 0.5 - z);
                if d > worst.0 {
                    worst = (d, moving);
                }
            }
            if (m.pos[0] - at[0]).hypot(m.pos[2] - at[2]) < 1.5 {
                arrived = Some(moving);
                break;
            }
        }
        // Остаток в сотые доли блока набегает на повороте у узла (4,−9);
        // его не видно по 3-тиковым пакетам ванили, а клетки и время те же.
        assert!(
            worst.0 < 0.02,
            "отклонение {:.4} на тике {}",
            worst.0,
            worst.1
        );
        let t = arrived.expect("не дошёл");
        assert!((t - 131).abs() <= 2, "{t} тиков против 131 в ванили");
    }

    #[test]
    fn zombie_needs_sight_and_range() {
        let (m, strikes) = zombie_run([8.5, 64.0, 0.5], &|_, _| false, 100);
        assert_eq!(m.target, None);
        assert!(strikes.is_empty());
        // Дальше 35 блоков не замечает.
        let (m, _) = zombie_run([40.5, 64.0, 0.5], &always_visible, 100);
        assert_eq!(m.target, None);
        // Игрока ищут `getNearestPlayer` без рамки по высоте: на 8 блоков выше
        // в дальности и на виду — цель (прежняя рамка ±4 была не из ванили).
        let (m, _) = zombie_run([3.5, 72.0, 0.5], &always_visible, 20);
        assert_eq!(m.target, Some(7));
    }

    #[test]
    fn zombie_forgets_unseen_target() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        let prey = [Prey {
            kind: crate::mobs::PreyKind::Other,
            uuid: 7,
            pos: [20.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
        }];
        let visible = std::cell::Cell::new(true);
        let sight = |_: [f64; 3], _: [f64; 3]| visible.get();
        let mut rnd = || 0.05;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &prey,
            rand: &mut rnd,
            prey: &prey,
            tempters: &[],
            kin: &[],
            sight: &sight,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        tick(&mut m, &w, &mut s);
        assert_eq!(m.target, Some(7));
        // `TargetGoal.canContinueToUse` считает невидимые полные проходы
        // селектора (раз в 2 тика) до `reducedTickDelay(60)` = 30.
        visible.set(false);
        for _ in 0..UNSEEN_MEMORY {
            tick(&mut m, &w, &mut s);
        }
        assert_eq!(m.target, Some(7));
        for _ in 0..3 {
            tick(&mut m, &w, &mut s);
        }
        assert_eq!(m.target, None);
    }

    /// `HurtByTargetGoal`: обидчика берёт целью без взгляда и дальности поиска,
    /// зовёт своих (`alertOthers`); творческого (нет в `prey`) — нет.
    #[test]
    fn zombie_targets_attacker_and_alerts() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let player = Prey {
            kind: crate::mobs::PreyKind::Other,
            uuid: 7,
            pos: [10.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
        };
        for (prey, want) in [(vec![player], Some(7)), (vec![], None)] {
            let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
            m.on_ground = true;
            let mut rnd = || 0.9;
            let mut s = Senses {
                nautilus_targets: &[],
                team: None,
                players: &[player],
                rand: &mut rnd,
                prey: &prey,
                tempters: &[],
                kin: &[],
                sight: &|_, _| false,
                difficulty: 2,
                entity_id: 1,
                bright_outside: false,
                mob_griefing: false,
                jump_boost: None,
                items: &[],
                trusted_hurts: &[],
            };
            tick(&mut m, &w, &mut s);
            assert_eq!(m.target, None);
            hurt(&mut m, 1.0, Source::at(player.pos, Some(7)), KNOCKBACK);
            tick(&mut m, &w, &mut s);
            let mut alerted = m.out.contains(&Out::Alert(7));
            tick(&mut m, &w, &mut s);
            alerted |= m.out.contains(&Out::Alert(7));
            assert_eq!(m.target, want);
            assert_eq!(alerted, want.is_some());
        }
    }

    #[test]
    fn monsters_do_not_panic_and_babies_stay_babies() {
        let mut z = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
        z.age = -1;
        hurt(&mut z, 1.0, Source::at([2.0, 64.0, 0.5], None), KNOCKBACK);
        assert!(z.vel[0] < 0.0, "knockback {:?}", z.vel);
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut rnd = || 0.9;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        for _ in 0..10 {
            tick(&mut z, &w, &mut s);
        }
        assert!(!z.panicking());
        assert!(z.is_baby());
        assert!((z.speed() - 0.345).abs() < 1e-9);
        assert_eq!(Species::Zombie.xp(true, 0.0), 12);
        assert_eq!(Species::Zombie.xp(false, 0.0), 5);
        assert_eq!(Species::Cow.xp(false, 0.999), 3);
    }

    #[test]
    fn sky_darkens_at_night_and_in_rain() {
        // Полдень и полночь.
        assert_eq!(sky_darken(6000.0, 0.0, 0.0), 0);
        assert_eq!(sky_darken(18000.0, 0.0, 0.0), 11);
        // Рассвет нового мира (тик 0): таймлайн уже почти поднялся до 1.
        assert_eq!(sky_darken(0.0, 0.0, 0.0), 0);
        assert_eq!(sky_darken(3.0, 0.0, 0.0), 0);
        // Середина заката: 15 × (1 − 0.733 × 1133 / 1803) = 8.09.
        assert_eq!(sky_darken(13000.0, 0.0, 0.0), 6);
        // Дождь и гроза днём.
        assert_eq!(sky_darken(6000.0, 1.0, 0.0), 3);
        assert_eq!(sky_darken(6000.0, 1.0, 1.0), 5);
    }

    #[test]
    fn zombies_burn_only_in_bright_sun() {
        assert!(sun_burn_tick(15, 0, true, false, 0.0));
        // Бросок: (1.0 − 0.4) × 2 / 30 = 4 % на тик.
        assert!(!sun_burn_tick(15, 0, true, false, 0.05));
        assert!(!sun_burn_tick(15, 4, true, false, 0.0));
        assert!(!sun_burn_tick(15, 0, false, false, 0.0));
        assert!(!sun_burn_tick(15, 0, true, true, 0.0));
        // Яркость выше 0.5 — с уровня 12: во `float` 12/15 даёт 0.50000001,
        // как и в ванили (`LightTexture.getBrightness`).
        assert!(!sun_burn_tick(11, 0, true, false, 0.0));
        assert!(sun_burn_tick(12, 0, true, false, 0.0));
    }

    #[test]
    fn monster_light_rules() {
        let mut high = || 0.999;
        let mut low = || 0.0;
        // Днём под небом — нет: сырая яркость 15.
        assert!(!dark_enough(
            15,
            0,
            0,
            false,
            MonsterLight::OVERWORLD,
            &mut high
        ));
        // Ночью под небом: 15 − 11 = 4 ≤ 7 при высоком броске.
        assert!(dark_enough(
            15,
            0,
            11,
            false,
            MonsterLight::OVERWORLD,
            &mut high
        ));
        // Небесный свет 15 больше `nextInt(32)` = 0.
        assert!(!dark_enough(
            15,
            0,
            11,
            false,
            MonsterLight::OVERWORLD,
            &mut low
        ));
        // В пещере темно; факел (блочный свет 1+) запрещает.
        assert!(dark_enough(
            0,
            0,
            0,
            false,
            MonsterLight::OVERWORLD,
            &mut low
        ));
        assert!(!dark_enough(
            0,
            1,
            0,
            false,
            MonsterLight::OVERWORLD,
            &mut high
        ));
        // В Аду блочный свет до 7 не мешает.
        assert!(dark_enough(0, 7, 0, false, MonsterLight::NETHER, &mut low));
        assert!(!dark_enough(0, 8, 0, false, MonsterLight::NETHER, &mut low));
        assert!(bright_enough(15, 0));
        assert!(!bright_enough(0, 8));
    }

    #[test]
    fn despawn_rules() {
        let none = DespawnCtx::default();
        let mut z = Mob::new(Species::Zombie, [0.0; 3], 1);
        assert!(check_despawn(&mut z, none, Some(129.0 * 129.0), false, 0.5));
        assert!(!check_despawn(&mut z, none, None, false, 0.0));
        z.no_action = 700;
        assert!(check_despawn(&mut z, none, Some(40.0 * 40.0), false, 0.0));
        assert!(!check_despawn(&mut z, none, Some(40.0 * 40.0), false, 0.5));
        assert_eq!(z.no_action, 700, "дальше 32 блоков счётчик не сбрасывается");
        assert!(!check_despawn(&mut z, none, Some(10.0 * 10.0), false, 0.0));
        assert_eq!(z.no_action, 0);
        assert!(check_despawn(&mut z, none, Some(1.0), true, 0.5));
        // Имя без бирки моба не держит (`/summon` с `CustomName`), бирка — да.
        let mut named = Mob::new(Species::Zombie, [0.0; 3], 1);
        named.custom_name = Some("Боб".into());
        assert!(check_despawn(&mut named, none, Some(1e9), false, 0.0));
        named.persistent = true;
        assert!(!check_despawn(&mut named, none, Some(1e9), false, 0.0));
        // Рыбу с именем держит `AbstractFish.removeWhenFarAway`.
        let mut fish = Mob::new(Species::Cod, [0.0; 3], 1);
        assert!(check_despawn(&mut fish, none, Some(1e9), false, 0.0));
        fish.custom_name = Some("Немо".into());
        assert!(!check_despawn(&mut fish, none, Some(1e9), false, 0.0));
        // Наездник и разбойник рейда держатся.
        let rider = DespawnCtx {
            passenger: true,
            ..none
        };
        assert!(!check_despawn(&mut z, rider, Some(1e9), false, 0.0));
        let mut pillager = Mob::new(Species::Pillager, [0.0; 3], 1);
        let raid = DespawnCtx {
            in_raid: true,
            ..none
        };
        assert!(!check_despawn(&mut pillager, raid, Some(1e9), false, 0.0));
        assert!(check_despawn(&mut pillager, none, Some(1e9), false, 0.0));
        // Животные, големы и хранитель вдали не исчезают.
        let mut cow = Mob::new(Species::Cow, [0.0; 3], 1);
        assert!(!check_despawn(&mut cow, none, Some(1e9), true, 0.0));
        for species in Species::ALL {
            if species.stays_far() || species == Species::Allay {
                let mut m = Mob::new(species, [0.0; 3], 1);
                assert!(
                    !check_despawn(&mut m, none, Some(1e9), false, 0.0),
                    "{species:?}"
                );
            }
        }
        let mut warden = Mob::new(Species::Warden, [0.0; 3], 1);
        assert!(!check_despawn(&mut warden, none, Some(1e9), false, 0.0));
        // Мирная: шалкер, пиглин и дракон остаются, иссушитель — нет.
        for kept in [Species::Shulker, Species::Piglin, Species::EnderDragon] {
            let mut m = Mob::new(kept, [0.0; 3], 1);
            m.persistent = true;
            assert!(
                !check_despawn(&mut m, none, Some(1.0), true, 0.0),
                "{kept:?}"
            );
        }
        let mut wither = Mob::new(Species::Wither, [0.0; 3], 1);
        assert!(!check_despawn(&mut wither, none, Some(1e9), false, 0.0));
        assert!(check_despawn(&mut wither, none, Some(1.0), true, 0.5));
        // Бродячая кошка уходит только прожив 2400 тиков.
        let mut cat = Mob::new(Species::Cat, [0.0; 3], 1);
        assert!(!check_despawn(&mut cat, none, Some(1e9), false, 0.0));
        cat.tick_count = 2401;
        assert!(check_despawn(&mut cat, none, Some(1e9), false, 0.0));
    }

    /// Период — у животных 400 тиков; нулевой лимит гасит и общий предел.
    #[test]
    fn spawn_rule_defaults_follow_categories() {
        assert_eq!(
            SpawnRule::vanilla(Category::Creature),
            SpawnRule {
                limit: 10,
                period: 400
            }
        );
        assert_eq!(
            SpawnRule::vanilla(Category::Monster),
            SpawnRule {
                limit: 70,
                period: 1
            }
        );
        assert_eq!(mob_cap(0, 289), 0);
        assert_eq!(mob_cap(35, 578), 70);
    }

    #[test]
    fn spawn_packs_cap_and_unknown_species() {
        let zombie = [SpawnEntry {
            species: Some(Species::Zombie),
            weight: 95,
            min: 4,
            max: 4,
        }];
        let mut rnd = || 0.99;
        let got = spawn_packs(
            [8, 64, 8],
            &zombie,
            &mut |_| None,
            &mut |_| Some(1000.0),
            &mut |_, _, _| true,
            &mut rnd,
        );
        assert_eq!(got.len(), MAX_CLUSTER as usize);
        assert!(
            got.iter()
                .all(|(s, p, _)| *s == Species::Zombie && p[1] == 64)
        );
        // Рядом с игроком (ближе 24) — никого.
        let got = spawn_packs(
            [8, 64, 8],
            &zombie,
            &mut |_| None,
            &mut |_| Some(100.0),
            &mut |_, _, _| true,
            &mut rnd,
        );
        assert!(got.is_empty());
        // Только неизвестный вид — никого, и место даже не проверяется.
        let other = [SpawnEntry {
            species: None,
            weight: 100,
            min: 4,
            max: 4,
        }];
        let got = spawn_packs(
            [8, 64, 8],
            &other,
            &mut |_| None,
            &mut |_| Some(1000.0),
            &mut |_, _, _| panic!("unknown species checked"),
            &mut rnd,
        );
        assert!(got.is_empty());
        // `spawn_overrides` структуры заменяют биомный список в точке.
        let cow = [SpawnEntry {
            species: Some(Species::Cow),
            weight: 1,
            min: 1,
            max: 1,
        }];
        let witch = Some(vec![SpawnEntry {
            species: Some(Species::Witch),
            weight: 1,
            min: 1,
            max: 1,
        }]);
        let got = spawn_packs(
            [8, 64, 8],
            &cow,
            &mut |_| witch.clone(),
            &mut |_| Some(1000.0),
            &mut |_, _, _| true,
            &mut rnd,
        );
        assert!(!got.is_empty());
        assert!(got.iter().all(|(s, _, _)| *s == Species::Witch));
        assert_eq!(mob_cap(Category::Monster.max(), 289), 70);
        assert_eq!(mob_cap(Category::Creature.max(), 578), 20);
        assert_eq!(spawn_cap_chunks(&[(3, -2)]), 289);
        assert_eq!(
            mob_cap(Category::Monster.max(), spawn_cap_chunks(&[(3, -2)])),
            70
        );
        // Категории из `MobCategory`, включая амбиент и воду.
        assert_eq!(mob_cap(Category::Ambient.max(), 289), 15);
        assert_eq!(mob_cap(Category::WaterCreature.max(), 289), 5);
        assert_eq!(mob_cap(Category::WaterAmbient.max(), 289), 20);
        assert!(Category::Ambient.despawns());
        assert!(Category::WaterCreature.despawns());
        assert!(!Category::Creature.despawns());
        assert!(Category::WaterCreature.is_water());
        assert_eq!(Category::WaterAmbient.despawn_distance(), 64.0);
        assert_eq!(Category::WaterCreature.despawn_distance(), 128.0);
        assert_eq!(Category::ALL.len(), 7);
        assert_eq!(
            Category::from_key("underground_water_creature"),
            Some(Category::UndergroundWaterCreature)
        );
        assert_eq!(Species::Bat.category(), Category::Ambient);
        assert_eq!(Species::Cod.category(), Category::WaterCreature);
        assert_eq!(Species::Salmon.category(), Category::WaterAmbient);
        assert_eq!(
            Species::GlowSquid.category(),
            Category::UndergroundWaterCreature
        );
        assert_eq!(Species::Squid.category(), Category::WaterCreature);
        // Соседние игроки делят квадраты: 17 × 18, а не 2 × 289.
        assert_eq!(spawn_cap_chunks(&[(0, 0), (1, 0)]), 306);
        assert_eq!(spawn_cap_chunks(&[]), 0);
    }

    /// Спрут: данные вида, лут и водная навигация.
    #[test]
    fn blaze_charge_and_volley_follow_vanilla_steps() {
        let mut m = Mob::new(Species::Blaze, [0.5, 64.0, 0.5], 1);
        let far = 100.0;
        assert!(!blaze_attack_tick(&mut m, true, far));
        assert_eq!((m.blaze_step, m.blaze_time), (1, 60));
        assert!(m.blaze_charged);
        for step in 2..=4 {
            m.blaze_time = 1;
            assert!(blaze_attack_tick(&mut m, true, far));
            assert_eq!(m.blaze_step, step);
            assert_eq!(m.blaze_time, 6);
        }
        m.blaze_time = 1;
        assert!(!blaze_attack_tick(&mut m, true, far));
        assert_eq!((m.blaze_step, m.blaze_time), (0, 100));
        assert!(!m.blaze_charged);
        // Без линии видимости и в ближнем бою залп не идёт.
        m.blaze_step = 1;
        m.blaze_time = 1;
        assert!(!blaze_attack_tick(&mut m, false, far));
        m.blaze_time = 1;
        assert!(!blaze_attack_tick(&mut m, true, 2.0));

        // Ближний бой: BlazeAttackGoal бьёт в упор раз в 20 тиков и
        // подлетает к цели, не выходя из `d² < 4`.
        let target = Prey {
            uuid: 7,
            pos: [1.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
            kind: PreyKind::Player,
        };
        let prey = [target];
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut rnd = || 0.5;
        let s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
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
        m.target = Some(7);
        m.blaze_time = 0;
        m.strike = None;
        blaze_ai_step(&mut m, &s);
        assert_eq!(m.blaze_time, 20);
        assert_eq!(m.strike, Some(7));
        assert_eq!(m.move_ctl.wanted, [1.5, 64.0, 0.5]);
        m.blaze_time = 5;
        m.strike = None;
        blaze_ai_step(&mut m, &s);
        assert_eq!(m.blaze_time, 4);
        assert_eq!(m.strike, None);
    }

    /// `Ghast`: 4×4, 10 HP, без гравитации, дальность цели 100.
    #[test]
    fn ghast_is_a_flying_nether_monster() {
        let m = Mob::new(Species::Ghast, [0.5, 64.0, 0.5], 1);
        assert_eq!(m.size(), (4.0, 4.0));
        assert_eq!(m.max_health(), 10.0);
        assert_eq!(m.species.eye_height(), 2.5);
        assert_eq!(m.species.category(), Category::Monster);
        assert_eq!(m.follow_range(), 100.0);
        assert!(m.no_gravity);
        assert!(m.species.info().fire_immune);

        // `Ghast` — `FlyingMob`: MoveControl должен набирать и вертикальную
        // скорость, а не только горизонтальную.
        let shape = |_: [i32; 3]| FULL;
        let water = |_: [i32; 3]| false;
        let w = World {
            shape: &shape,
            water: &water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut ghast = Mob::new(Species::Ghast, [0.5, 64.0, 0.5], 1);
        ghast.move_ctl.set_wanted([0.5, 70.0, 0.5], 1.0);
        path::move_control(&mut ghast, &w, false);
        assert!(ghast.yya > 0.0);

        // `GhastLookGoal`: на цель в 64 блоках, иначе по вектору движения.
        let prey = [Prey {
            uuid: 7,
            pos: [10.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
            kind: PreyKind::Player,
        }];
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut rnd = || 0.5;
        let s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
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
        ghast.target = Some(7);
        ghast.yaw = 0.0;
        ghast.head_yaw = 0.0;
        ghast_face_movement_direction(&mut ghast, &s);
        assert!((ghast.yaw + 90.0).abs() < 0.01);
        assert_eq!(ghast.head_yaw, ghast.yaw);
        ghast.target = None;
        ghast.vel = [0.0, 0.0, 1.0];
        ghast_face_movement_direction(&mut ghast, &s);
        assert!(ghast.yaw.abs() < 0.01);
    }

    /// `Shulker`: 30 HP, 1×1, без гравитации, цель в 16 блоках.
    #[test]
    fn shulker_is_a_fire_immune_turret() {
        let m = Mob::new(Species::Shulker, [0.5, 64.0, 0.5], 1);
        assert_eq!(m.size(), (1.0, 1.0));
        assert_eq!(m.max_health(), 30.0);
        assert_eq!(m.species.eye_height(), 0.5);
        assert_eq!(m.species.category(), Category::Monster);
        assert_eq!(m.follow_range(), 16.0);
        assert!(m.no_gravity);
        assert!(m.species.info().fire_immune);
        assert_eq!(m.shulker_color, 16);
    }

    /// `Shulker.getDefaultDimensions`: при DOWN крышка растит рамку.
    #[test]
    fn shulker_peek_grows_bounding_box() {
        let mut m = Mob::new(Species::Shulker, [0.5, 64.0, 0.5], 1);
        assert_eq!(m.size().1, 1.0);
        m.shulker_peek_amount = 1.0;
        assert_eq!(m.size().1, 2.0);
        m.shulker_attach = 1;
        assert_eq!(m.size().1, 1.0);
    }

    #[test]
    fn shulker_attack_timing_range_peaceful_and_peek() {
        let prey = [Prey {
            uuid: 7,
            pos: [5.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
            kind: PreyKind::Player,
        }];
        // ShulkerAttackGoal не проверяет прямую видимость перед выстрелом.
        let sight = |_: [f64; 3], _: [f64; 3]| false;
        let mut rnd = || 0.0;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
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
        let mut m = Mob::new(Species::Shulker, [0.5, 64.0, 0.5], 1);
        assert_eq!(m.shulker_attack_time, 20);
        m.target = Some(7);
        for tick in 0..19 {
            m.out.clear();
            shulker_ai_step(&mut m, &mut s);
            assert!(
                !m.out.iter().any(|o| matches!(o, Out::ShulkerBullet { .. })),
                "преждевременный выстрел на тике {tick}"
            );
        }
        m.out.clear();
        shulker_ai_step(&mut m, &mut s);
        assert!(
            m.out
                .iter()
                .any(|o| matches!(o, Out::ShulkerBullet { target: 7 }))
        );
        assert_eq!(m.shulker_attack_time, 20);
        assert_eq!(m.shulker_peek, 100);

        // Дальше 20 блоков цель сбрасывается.
        m.pos = [30.5, 64.0, 0.5];
        m.target = Some(7);
        m.out.clear();
        shulker_ai_step(&mut m, &mut s);
        assert_eq!(m.target, None);
        assert!(m.out.is_empty());

        // На мирной сложности цель снимается и выстрелов нет.
        m.pos = [0.5, 64.0, 0.5];
        m.target = Some(7);
        s.difficulty = 0;
        m.out.clear();
        shulker_ai_step(&mut m, &mut s);
        assert_eq!(m.target, None);
        assert!(m.out.is_empty());

        // Без цели ShulkerPeekGoal с шансом 1/40 поднимает крышку на 20–60 тиков.
        m.shulker_peek = 0;
        m.shulker_peek_time = 0;
        let mut peek_rnd = || 0.0;
        let mut peek_s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut peek_rnd,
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
        shulker_ai_step(&mut m, &mut peek_s);
        assert_eq!(m.shulker_peek, 30);
        assert_eq!(m.shulker_peek_time, 20);
        for _ in 0..20 {
            shulker_ai_step(&mut m, &mut peek_s);
        }
        assert_eq!(m.shulker_peek, 0);
    }

    /// Размеры, здоровье и солнечный ожог новых враждебных видов.
    #[test]
    fn new_hostile_variants_match_vanilla() {
        for (species, size, health, burns) in [
            (Species::Husk, (0.6, 1.95), 20.0, false),
            (Species::Stray, (0.6, 1.99), 20.0, true),
            (Species::CaveSpider, (0.7, 0.5), 12.0, false),
            (Species::Silverfish, (0.4, 0.3), 8.0, false),
            (Species::Endermite, (0.4, 0.3), 8.0, false),
            (Species::ElderGuardian, (1.9975, 1.9975), 80.0, false),
            (Species::Hoglin, (1.3964844, 1.4), 40.0, false),
            (Species::Zoglin, (1.3964844, 1.4), 40.0, false),
            (Species::PiglinBrute, (0.6, 1.95), 50.0, false),
            (Species::Bogged, (0.6, 1.99), 16.0, true),
            (Species::Breeze, (0.6, 1.77), 30.0, false),
            (Species::Creaking, (0.9, 2.7), 1.0, false),
            (Species::Giant, (3.6, 12.0), 100.0, false),
            (Species::ZombieHorse, (1.396_484_4, 1.6), 25.0, false),
        ] {
            assert_eq!(species.size(), size, "{species:?}");
            assert_eq!(species.max_health(), health, "{species:?}");
            assert_eq!(species.burns_in_sun(), burns, "{species:?}");
        }
        assert_eq!(Species::ElderGuardian.xp(false, 0.0), 10);
        assert!(Species::Zoglin.info().fire_immune);
        assert!(!Species::Hoglin.info().fire_immune);
        assert!(Species::Breeze.safe_fall() > 100.0);
        assert_eq!(Species::Creaking.info().step_height, 1.0625);
        // `Hoglin`: животное с категорией MONSTER, ест багровый гриб.
        assert!(Species::Hoglin.is_animal());
        assert!(Species::Hoglin.is_ageable());
        assert!(Species::Hoglin.is_food("minecraft:crimson_fungus"));
        assert!(!Species::Hoglin.is_food("minecraft:warped_fungus"));
    }

    #[test]
    fn zoglin_and_brute_targets_match_vanilla() {
        assert!(zoglin_target(Species::Cow));
        assert!(zoglin_target(Species::IronGolem));
        assert!(!zoglin_target(Species::Zoglin));
        assert!(!zoglin_target(Species::Creeper));
        assert!(piglin_brute_target(Species::IronGolem));
        assert!(piglin_brute_target(Species::WitherSkeleton));
        assert!(!piglin_brute_target(Species::Cow));
        assert!(!piglin_brute_target(Species::Zoglin));
    }

    /// `Silverfish.hurtServer`: удар запускает поиск заражённых блоков.
    #[test]
    fn silverfish_hurt_schedules_wake_up() {
        let mut m = Mob::new(Species::Silverfish, [0.5, 64.0, 0.5], 1);
        let _ = hurt(&mut m, 1.0, Source::at([0.0, 64.0, 0.0], None), 0.0);
        assert_eq!(m.silverfish_wake, 20);
        assert!(!m.silverfish_wake_ready);
    }

    /// `PiglinAi`: 119 тиков любования золотом заканчиваются бартером,
    /// а удар с обидчиком отключает любование на 400 тиков.
    #[test]
    fn piglin_admire_timer_barters_and_hurt_disables_admiring() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Piglin, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        m.piglin_admiring = 2;
        let mut rnd = || 0.5;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        tick(&mut m, &w, &mut s);
        assert_eq!(m.piglin_admiring, 1);
        assert!(!m.out.iter().any(|o| matches!(o, Out::PiglinBarter)));
        tick(&mut m, &w, &mut s);
        assert_eq!(m.piglin_admiring, 0);
        assert!(m.out.iter().any(|o| matches!(o, Out::PiglinBarter)));

        let mut m = Mob::new(Species::Piglin, [0.5, 64.0, 0.5], 1);
        let _ = hurt(&mut m, 1.0, Source::at([0.0, 64.0, 0.0], Some(7)), 0.0);
        assert_eq!(m.piglin_admiring_disabled, PIGLIN_ADMIRE_DISABLED_TICKS);
        // Без удара счётчик остаётся 0, а не уходит в минус.
        let mut fresh = Mob::new(Species::Piglin, [0.5, 64.0, 0.5], 1);
        tick(&mut fresh, &w, &mut s);
        tick(&mut fresh, &w, &mut s);
        assert_eq!(fresh.piglin_admiring_disabled, 0);
    }

    #[test]
    fn guardian_beam_charges_and_fires() {
        let mut m = Mob::new(Species::Guardian, [0.5, 64.0, 0.5], 1);
        let target = 7;
        let mut started = false;
        for _ in 0..10 {
            let (start, _, _) = guardian_attack_tick(&mut m, true, 100.0, target);
            started |= start;
        }
        assert!(started);
        assert!(m.guardian_beam);
        assert_eq!(m.guardian_attack_time, 0);
        let mut hits = 0;
        for _ in 0..80 {
            let (_, hit, stop) = guardian_attack_tick(&mut m, true, 100.0, target);
            assert!(!stop);
            hits += i32::from(hit);
        }
        assert_eq!(hits, 1);
        assert!(!m.guardian_beam);
        assert_eq!(m.guardian_attack_time, -10);
        m.guardian_beam = true;
        let (_, _, stop) = guardian_attack_tick(&mut m, true, 9.0, target);
        assert!(stop, "ближе 3 блоков луч выключается");
        assert!(!m.guardian_beam);
    }

    #[test]
    fn structure_mobs_data_matches_vanilla() {
        let cases = [
            (
                Species::Blaze,
                "minecraft:blaze",
                (0.6, 1.8),
                20.0,
                true,
                "minecraft:entities/blaze",
            ),
            (
                Species::WitherSkeleton,
                "minecraft:wither_skeleton",
                (0.7, 2.4),
                20.0,
                true,
                "minecraft:entities/wither_skeleton",
            ),
            (
                Species::MagmaCube,
                "minecraft:magma_cube",
                (0.52, 0.52),
                1.0,
                true,
                "minecraft:entities/magma_cube",
            ),
            (
                Species::Guardian,
                "minecraft:guardian",
                (0.85, 0.85),
                30.0,
                false,
                "minecraft:entities/guardian",
            ),
            (
                Species::ZombifiedPiglin,
                "minecraft:zombified_piglin",
                (0.6, 1.95),
                20.0,
                true,
                "minecraft:entities/zombified_piglin",
            ),
        ];
        for (species, name, size, health, fire_immune, loot) in cases {
            let info = species.info();
            assert_eq!(Species::from_name(name), Some(species));
            assert_eq!(info.name, name);
            assert_eq!(info.size, size);
            assert_eq!(info.max_health, health);
            assert_eq!(info.fire_immune, fire_immune);
            assert_eq!(info.category, Category::Monster);
            assert_eq!(info.loot, loot);
        }
        assert_eq!(Species::Blaze.attack_damage(), 6.0);
        assert_eq!(Species::Guardian.follow_range(), 16.0);
        assert_eq!(Species::WitherSkeleton.eye_height(), 2.1);
    }

    #[test]
    fn magma_cube_uses_cube_stats_and_sounds() {
        let mut m = Mob::new(Species::MagmaCube, [0.5, 64.0, 0.5], 1);
        m.set_size(2, true);
        assert_eq!(m.max_health(), 4.0);
        assert_eq!(m.attack_damage(), 2.0);
        assert_eq!(m.size(), (1.04, 1.04));
        assert_eq!(m.volume(), 0.8);
        assert_eq!(m.sound("hurt"), "minecraft:entity.magma_cube.hurt");
        m.set_size(1, true);
        assert_eq!(m.sound("hurt"), "minecraft:entity.magma_cube.hurt_small");
        assert!(m.species.is_cube());
        assert!(!Species::Guardian.is_cube());
    }

    #[test]
    fn structure_mob_goals_are_hostile() {
        let has = |s: Species, f: fn(&goals::Goal) -> bool| {
            goals::for_species(s).0.goals.iter().any(|g| f(&g.goal))
        };
        assert!(!has(Species::Blaze, |g| matches!(g, goals::Goal::Melee(_))));
        assert!(has(Species::WitherSkeleton, |g| matches!(
            g,
            goals::Goal::Melee(_)
        )));
        assert!(has(Species::MagmaCube, |g| matches!(
            g,
            goals::Goal::CubeAttack { .. }
        )));
        // У стража нет ближнего боя: только луч и плавание.
        assert!(!has(Species::Guardian, |g| matches!(
            g,
            goals::Goal::Melee(_)
        )));
        assert!(has(Species::Guardian, |g| matches!(
            g,
            goals::Goal::Stroll { swim: true, .. }
        )));
        // Зомбифицированный пиглин нейтрален: целится только после удара.
        let (_, targets) = goals::for_species(Species::ZombifiedPiglin);
        assert_eq!(targets.goals.len(), 1);
        assert!(matches!(targets.goals[0].goal, goals::Goal::HurtBy { .. }));
    }

    #[test]
    fn squid_species_data_and_water_navigation() {
        assert_eq!(Species::Squid.max_health(), 10.0);
        assert_eq!(Species::Squid.size(), (0.8, 0.8));
        assert_eq!(Species::Squid.speed(), 0.7);
        assert_eq!(Species::Squid.info().loot, "minecraft:entities/squid");
        let m = Mob::new(Species::Squid, [0.5, 64.0, 0.5], 1);
        assert!(matches!(m.nav.kind, path::NavKind::Water { .. }));
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let walk = walker(&m, &w, 2, true);
        assert_eq!(walk.malus(path::PathType::Water), 0.0);
    }

    /// Дельфин: данные вида, океанский спавн и `allowBreaching` в навигации.
    #[test]
    fn dolphin_species_data_and_breaching_navigation() {
        assert_eq!(Species::Dolphin.category(), Category::WaterCreature);
        assert_eq!(Species::Dolphin.max_health(), 10.0);
        assert_eq!(Species::Dolphin.size(), (0.9, 0.6));
        assert_eq!(Species::Dolphin.speed(), 1.2);
        assert_eq!(Species::Dolphin.info().loot, "minecraft:entities/dolphin");
        let m = Mob::new(Species::Dolphin, [0.5, 64.0, 0.5], 1);
        assert!(matches!(
            m.nav.kind,
            path::NavKind::Water { breaching: true }
        ));
    }

    /// Тропическая рыба: данные вида, водная навигация и имя для ведра/спавна.
    #[test]
    fn tropical_fish_species_data_and_water_navigation() {
        assert_eq!(
            Species::from_name("minecraft:tropical_fish"),
            Some(Species::TropicalFish)
        );
        assert_eq!(Species::TropicalFish.category(), Category::WaterAmbient);
        assert_eq!(Species::TropicalFish.max_health(), 3.0);
        assert_eq!(Species::TropicalFish.size(), (0.5, 0.4));
        assert_eq!(Species::TropicalFish.speed(), 0.7);
        assert_eq!(
            Species::TropicalFish.info().loot,
            "minecraft:entities/tropical_fish"
        );
        let m = Mob::new(Species::TropicalFish, [0.5, 64.0, 0.5], 1);
        assert!(matches!(
            m.nav.kind,
            path::NavKind::Water { breaching: false }
        ));
        assert_eq!(tropical_variant(3, 4, 5), 3 | (4 << 16) | (5 << 24));
        assert_eq!(tropical_variant(0, 0, 0), 0);
    }

    /// Иглобрюх: данные вида, водная навигация и имя для ведра/спавна.
    #[test]
    fn pufferfish_species_data_and_water_navigation() {
        assert_eq!(
            Species::from_name("minecraft:pufferfish"),
            Some(Species::Pufferfish)
        );
        assert_eq!(Species::Pufferfish.category(), Category::WaterAmbient);
        assert_eq!(Species::Pufferfish.max_health(), 3.0);
        assert_eq!(Species::Pufferfish.size(), (0.7, 0.7));
        assert_eq!(Species::Pufferfish.speed(), 0.7);
        assert_eq!(
            Species::Pufferfish.info().loot,
            "minecraft:entities/pufferfish"
        );
        let m = Mob::new(Species::Pufferfish, [0.5, 64.0, 0.5], 1);
        assert!(matches!(
            m.nav.kind,
            path::NavKind::Water { breaching: false }
        ));
    }

    /// Аксолотль: данные вида, категория `axolotls` и амфибийная навигация.
    #[test]
    fn axolotl_species_data_and_amphibious_navigation() {
        assert_eq!(
            Species::from_name("minecraft:axolotl"),
            Some(Species::Axolotl)
        );
        assert_eq!(Species::Axolotl.category(), Category::Axolotls);
        assert!(Species::Axolotl.category().is_water());
        assert_eq!(Species::Axolotl.max_health(), 14.0);
        assert_eq!(Species::Axolotl.size(), (0.75, 0.42));
        assert_eq!(Species::Axolotl.speed(), 1.0);
        assert_eq!(Species::Axolotl.info().loot, "minecraft:entities/axolotl");
        let m = Mob::new(Species::Axolotl, [0.5, 64.0, 0.5], 1);
        assert!(matches!(m.nav.kind, path::NavKind::Amphibious));
    }

    #[test]
    fn donkey_accepts_chest_only_when_tamed_and_bare() {
        let mut m = Mob::new(Species::Donkey, [0.5, 64.0, 0.5], 1);
        assert_eq!(
            Species::from_name("minecraft:donkey"),
            Some(Species::Donkey)
        );
        assert_eq!(Species::Donkey.size(), (1.396_484_4, 1.5));
        assert!(!accepts_donkey_chest(&m), "дикий осёл не берёт сундук");
        m.tamed = true;
        assert!(accepts_donkey_chest(&m));
        m.chested = true;
        assert!(!accepts_donkey_chest(&m), "второй сундук не надевается");
        m.chested = false;
        m.age = -24000;
        assert!(!accepts_donkey_chest(&m), "детёныш не берёт сундук");
    }

    #[test]
    fn axolotl_play_dead_roll_matches_vanilla() {
        // 1/3 (nextInt(3) == 0), урон больше nextInt(3), удар не смертельный.
        assert!(axolotl_plays_dead(0, 0, 1.0, 10.0));
        assert!(axolotl_plays_dead(3, 1, 2.0, 10.0));
        assert!(!axolotl_plays_dead(1, 0, 1.0, 10.0));
        assert!(!axolotl_plays_dead(0, 2, 2.0, 10.0));
        assert!(!axolotl_plays_dead(0, 0, 10.0, 10.0));
    }

    #[test]
    fn axolotl_dries_out_after_air_runs_out() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Axolotl, [0.5, 64.0, 0.5], 1);
        m.axolotl_air = -19;
        let before = m.health;
        let mut rnd = || 0.5;
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &sight,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        tick(&mut m, &w, &mut s);
        assert_eq!(m.axolotl_air, 0);
        assert_eq!(m.health, before - 2.0);
    }

    #[test]
    fn axolotl_stays_still_while_playing_dead() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Axolotl, [0.5, 64.0, 0.5], 1);
        m.axolotl_play_dead = 2;
        let mut rnd = || 0.5;
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &sight,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        let pos = m.pos;
        tick(&mut m, &w, &mut s);
        assert_eq!(m.axolotl_play_dead, 1);
        assert_eq!(m.pos[0], pos[0]);
        assert_eq!(m.pos[2], pos[2]);
        tick(&mut m, &w, &mut s);
        assert_eq!(m.axolotl_play_dead, 0);
    }

    /// Иглобрюх раздувается у игрока и на контакте выдаёт `1 + puff` урона
    /// и яд на `60 × puff` тиков.
    #[test]
    fn pufferfish_puffs_and_stings_nearby_player() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Pufferfish, [0.5, 64.5, 0.5], 1);
        let prey = [Prey {
            kind: crate::mobs::PreyKind::Other,
            uuid: 7,
            pos: [0.5, 64.5, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
        }];
        let mut rnd = || 0.5;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &prey,
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        tick(&mut m, &w, &mut s);
        assert_eq!(m.puff_state, 1);
        assert!(m.out.iter().any(|o| matches!(
            o,
            goals::Out::PufferSting {
                target: 7,
                damage,
                poison: 60
            } if *damage == 2.0
        )));
        for _ in 0..45 {
            tick(&mut m, &w, &mut s);
        }
        assert_eq!(m.puff_state, 2);
        assert!(m.out.iter().any(|o| matches!(
            o,
            goals::Out::PufferSting {
                target: 7,
                damage,
                poison: 120
            } if *damage == 3.0
        )));
    }

    /// Пчела собирает нектар у цветка и начинает цикл роста урожая.
    #[test]
    fn bee_collects_nectar_at_flower() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Bee, [0.5, 64.5, 0.5], 1);
        m.flower_target = Some([0, 64, 0]);
        let mut rnd = || 0.5;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        tick(&mut m, &w, &mut s);
        assert!(m.has_nectar);
        assert_eq!(m.crops_grown, 0);
        assert!(m.flower_target.is_none());
    }

    /// Пчела с нектаром возвращается в свой улей и входит в него.
    #[test]
    fn bee_returns_and_enters_hive() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Bee, [0.5, 64.5, 0.5], 1);
        m.has_nectar = true;
        m.hive_pos = Some([0, 64, 0]);
        let mut rnd = || 0.5;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        tick(&mut m, &w, &mut s);
        assert_eq!(m.enter_hive, Some([0, 64, 0]));
    }

    /// `Bee.customServerAiStep`: без жала пчела умирает примерно через 1200 тиков.
    #[test]
    fn bee_dies_after_sting() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Bee, [0.5, 66.0, 0.5], 1);
        m.has_stung = true;
        m.time_since_sting = 1199;
        let mut rnd = || 0.0;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        tick(&mut m, &w, &mut s);
        assert!(!m.alive(), "bee survived the stinger death roll");
    }

    /// Дельфин плывёт к цели-предмету (`Dolphin.ItemGoal`).
    #[test]
    fn dolphin_swims_to_item_target() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Dolphin, [0.5, 64.5, 0.5], 1);
        m.item_target = Some([5.0, 64.5, 0.5]);
        m.item_target_id = Some(1);
        let mut rnd = || 0.5;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        for _ in 0..40 {
            tick(&mut m, &w, &mut s);
        }
        assert!(m.pos[0] > 2.0, "dolphin did not chase item: {:?}", m.pos);
    }

    /// Дельфин даёт `Dolphin's Grace` только плывущему игроку в 16 блоках.
    #[test]
    fn dolphin_grace_only_for_swimming_player() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Dolphin, [0.5, 64.0, 0.5], 1);
        let swimmer = [Prey {
            kind: crate::mobs::PreyKind::Other,
            uuid: 7,
            pos: [2.5, 64.0, 0.5],
            swimming: true,
            gold: false,
            sprinting: false,
        }];
        let walker = [Prey {
            kind: crate::mobs::PreyKind::Other,
            uuid: 8,
            pos: [2.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
        }];
        let mut rnd = || 0.5;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &swimmer,
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        tick(&mut m, &w, &mut s);
        assert!(
            m.out
                .iter()
                .any(|o| matches!(o, goals::Out::DolphinGrace { target: 7 }))
        );
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &walker,
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        tick(&mut m, &w, &mut s);
        assert!(
            !m.out
                .iter()
                .any(|o| matches!(o, goals::Out::DolphinGrace { .. }))
        );
    }

    /// `AgeableMob`-поле (16) шлётся только видам с детёнышем; иначе Bat
    /// получает Boolean в `DATA_ID_FLAGS` и клиент падает.
    #[test]
    fn ageable_metadata_only_for_ageable_mobs() {
        assert!(!Species::Bat.is_ageable());
        assert!(!Species::IronGolem.is_ageable());
        assert!(Species::Bee.is_ageable());
        assert!(Species::Dolphin.is_ageable());
        assert!(Species::Squid.is_ageable());
    }

    /// `PotentialCalculator` и локальный лимит на игрока.
    #[test]
    fn spawn_potential_and_local_caps_match_vanilla() {
        let mut potential = SpawnPotential::default();
        assert_eq!(potential.energy([0, 0, 0], 1.0), 0.0);
        potential.add([0, 0, 0], 2.0);
        assert!(potential.energy([0, 0, 0], 1.0).is_infinite());
        assert!((potential.energy([4, 0, 0], 1.0) - 0.5).abs() < 1e-9);
        assert!((potential.energy([4, 0, 0], 2.0) - 1.0).abs() < 1e-9);

        assert!(local_cap_allows(&[69, 70], 70));
        assert!(!local_cap_allows(&[70, 70], 70));
        assert!(!local_cap_allows(&[10], 10));

        // Центр чанка (8, 8); 128 блоков — строго меньше.
        let players = [[8.0, 0.0, 8.0], [136.0, 0.0, 8.0], [135.0, 64.0, 8.0]];
        assert_eq!(players_near_chunk(&players, (0, 0)), vec![0, 2]);
    }

    #[test]
    fn pick_entry_keeps_weights() {
        let e = [
            SpawnEntry {
                species: Some(Species::Zombie),
                weight: 95,
                min: 4,
                max: 4,
            },
            SpawnEntry {
                species: None,
                weight: 100,
                min: 4,
                max: 4,
            },
        ];
        assert_eq!(pick_entry(&e, 0.0).unwrap().species, Some(Species::Zombie));
        assert_eq!(
            pick_entry(&e, 94.0 / 195.0).unwrap().species,
            Some(Species::Zombie)
        );
        assert_eq!(pick_entry(&e, 96.0 / 195.0).unwrap().species, None);
        assert_eq!(pick_entry(&e, 0.99999).unwrap().species, None);
    }

    #[test]
    fn structure_spawn_lookup_takes_matching_category() {
        let mut spawns = std::collections::HashMap::new();
        let witch = StructureSpawn {
            full_box: false,
            entries: vec![SpawnEntry {
                species: Some(Species::Witch),
                weight: 1,
                min: 1,
                max: 1,
            }],
        };
        spawns.insert(
            "minecraft:swamp_hut".to_owned(),
            std::collections::HashMap::from([("monster".to_owned(), witch)]),
        );
        let names = std::collections::HashSet::from(["minecraft:swamp_hut".to_owned()]);
        let empty = std::collections::HashSet::new();
        let found = structure_spawn_for(&names, &empty, &spawns, Category::Monster).unwrap();
        assert_eq!(found.entries[0].species, Some(Species::Witch));
        assert!(structure_spawn_for(&names, &empty, &spawns, Category::Creature).is_none());
        assert!(
            structure_spawn_for(
                &std::collections::HashSet::from(["minecraft:plains".to_owned()]),
                &empty,
                &spawns,
                Category::Monster
            )
            .is_none()
        );
        // `bounding_box: full` ищется по рамке старта, а не по кускам.
        let pillager = StructureSpawn {
            full_box: true,
            entries: vec![SpawnEntry {
                species: Some(Species::Pillager),
                weight: 1,
                min: 1,
                max: 1,
            }],
        };
        spawns.insert(
            "minecraft:pillager_outpost".to_owned(),
            std::collections::HashMap::from([("monster".to_owned(), pillager)]),
        );
        let outpost = std::collections::HashSet::from(["minecraft:pillager_outpost".to_owned()]);
        assert!(
            structure_spawn_for(&empty, &outpost, &spawns, Category::Monster).is_some(),
            "точка между кусками внутри полной рамки"
        );
        assert!(
            structure_spawn_for(&outpost, &empty, &spawns, Category::Monster).is_none(),
            "кусок без полной рамки не подходит для full"
        );
    }

    #[test]
    fn spawn_space_checks() {
        let ground = |p: [i32; 3]| if p[1] < 64 { FULL } else { &[] as &[[f64; 6]] };
        assert!(box_free([0.5, 64.0, 0.5], 0.6, 1.95, &ground));
        assert!(!box_free([0.5, 63.5, 0.5], 0.6, 1.95, &ground));
        let low_ceiling = |p: [i32; 3]| {
            if p[1] < 64 || p[1] == 65 {
                FULL
            } else {
                &[] as &[[f64; 6]]
            }
        };
        assert!(!box_free([0.5, 64.0, 0.5], 0.6, 1.95, &low_ceiling));
        assert!(sturdy_top(FULL));
        assert!(!sturdy_top(&[[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]]));
        assert!(full_block(FULL));
        assert!(!full_block(&[[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]]));
        assert!(spawn_floor_forbidden("minecraft:oak_leaves"));
        assert!(spawn_floor_forbidden("minecraft:white_stained_glass"));
        assert!(!spawn_floor_forbidden("minecraft:stone"));
        assert!(spawn_cell_forbidden("minecraft:powered_rail"));
        assert!(!spawn_cell_forbidden("minecraft:short_grass"));
    }

    #[test]
    fn zombie_name_round_trip() {
        assert_eq!(
            Species::from_name("minecraft:zombie"),
            Some(Species::Zombie)
        );
        assert_eq!(Species::Zombie.short(), "zombie");
        assert!(Species::Zombie.is_monster());
    }

    /// Прогон монстра `species` на мире `solid` против игрока в `at`.
    /// Возвращает моба и события тиков (`Out`) с номерами тиков.
    #[allow(clippy::too_many_arguments)]
    fn monster_run(
        species: Species,
        from: [f64; 3],
        at: [f64; 3],
        solid: &dyn Fn([i32; 3]) -> bool,
        brightness: f32,
        difficulty: u8,
        rnd: &mut dyn FnMut() -> f64,
        ticks: usize,
    ) -> (Mob, Vec<(usize, Out)>) {
        monster_run_armed(
            species, from, at, solid, brightness, difficulty, rnd, ticks, None, false,
        )
    }

    /// `monster_run` с предметом в главной руке.
    #[allow(clippy::too_many_arguments)]
    fn monster_run_armed(
        species: Species,
        from: [f64; 3],
        at: [f64; 3],
        solid: &dyn Fn([i32; 3]) -> bool,
        brightness: f32,
        difficulty: u8,
        rnd: &mut dyn FnMut() -> f64,
        ticks: usize,
        hand: Option<Stack>,
        gold: bool,
    ) -> (Mob, Vec<(usize, Out)>) {
        let (shape, water) = flat_world(solid);
        let info = move |_: [i32; 3]| CellInfo {
            brightness,
            ..CellInfo::default()
        };
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: Some(&info),
            min_y: -64,
        };
        let mut m = Mob::new(species, from, 1);
        m.on_ground = true;
        m.equipment[0] = hand;
        let prey = [Prey {
            kind: crate::mobs::PreyKind::Player,
            uuid: 7,
            pos: at,
            swimming: false,
            gold,
            sprinting: false,
        }];
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &prey,
            rand: rnd,
            prey: &prey,
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        let mut outs = Vec::new();
        for t in 0..ticks {
            let gone = tick(&mut m, &w, &mut s);
            outs.extend(m.out.iter().map(|o| (t, *o)));
            if gone {
                break;
            }
        }
        (m, outs)
    }

    /// `SwellGoal`: в двух блоках крипер встаёт, шипит один раз и через
    /// `maxSwell` = 30 тиков набухания взрывается с мощностью 3.
    #[test]
    fn creeper_swells_and_explodes() {
        let mut rnd = || 0.05;
        let (m, outs) = monster_run(
            Species::Creeper,
            [0.5, 64.0, 0.5],
            [2.5, 64.0, 0.5],
            &floor,
            0.0,
            2,
            &mut rnd,
            100,
        );
        let primed: Vec<usize> = outs
            .iter()
            .filter(|(_, o)| *o == Out::Primed)
            .map(|(t, _)| *t)
            .collect();
        let boom: Vec<(usize, Out)> = outs
            .iter()
            .filter(|(_, o)| matches!(o, Out::Explode(_)))
            .copied()
            .collect();
        assert_eq!(primed.len(), 1, "{outs:?}");
        assert_eq!(boom.len(), 1, "{outs:?}");
        // Набухание считается в `Creeper.tick` до ИИ: шипение на тике после
        // `SwellGoal.tick`, взрыв ещё через 29.
        assert_eq!(boom[0].0 - primed[0], 29, "{outs:?}");
        assert_eq!(boom[0].1, Out::Explode(3.0));
        assert_eq!(m.swell, 30);
    }

    /// Без цели крипер сдувается; заряженный бахает вдвое сильнее.
    #[test]
    fn creeper_deflates_and_powered_doubles() {
        let mut m = Mob::new(Species::Creeper, [0.5, 64.0, 0.5], 1);
        m.swell = 10;
        let mut rnd = || 0.99;
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        for _ in 0..12 {
            assert!(!tick(&mut m, &w, &mut s));
        }
        assert_eq!(m.swell, 0);
        let mut c = Mob::new(Species::Creeper, [0.5, 64.0, 0.5], 1);
        c.powered = true;
        c.ignited = true;
        c.swell = 29;
        assert!(creeper_tick(&mut c));
        assert_eq!(c.out, vec![Out::Explode(6.0)]);
    }

    /// `Creeper.causeFallDamage`: `swell += (int)(fall * 1.5)`, но не выше
    /// `maxSwell - 5`; не-криперы от падения не набухают.
    #[test]
    fn creeper_swells_from_fall_damage() {
        let mut c = Mob::new(Species::Creeper, [0.5, 64.0, 0.5], 1);
        creeper_fall_swell(&mut c, 10.0);
        assert_eq!(c.swell, 15);
        creeper_fall_swell(&mut c, 20.0);
        assert_eq!(c.swell, 25, "cap is maxSwell - 5");
        creeper_fall_swell(&mut c, 0.0);
        assert_eq!(c.swell, 25);
        let mut z = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
        creeper_fall_swell(&mut z, 10.0);
        assert_eq!(z.swell, 0);
    }

    /// `charged_creeper/*`: головы только у этих пяти видов.
    #[test]
    fn charged_creeper_heads_match_loot_tables() {
        assert_eq!(
            charged_creeper_head(Species::Creeper),
            Some("minecraft:creeper_head")
        );
        assert_eq!(
            charged_creeper_head(Species::Zombie),
            Some("minecraft:zombie_head")
        );
        assert_eq!(
            charged_creeper_head(Species::Skeleton),
            Some("minecraft:skeleton_skull")
        );
        assert_eq!(
            charged_creeper_head(Species::WitherSkeleton),
            Some("minecraft:wither_skeleton_skull")
        );
        assert_eq!(
            charged_creeper_head(Species::Piglin),
            Some("minecraft:piglin_head")
        );
        assert_eq!(charged_creeper_head(Species::Husk), None);
        assert_eq!(charged_creeper_head(Species::Cow), None);
    }

    /// `RangedBowAttackGoal`: натяжение 20 тиков, затем пауза 40 (20 на сложной).
    #[test]
    fn skeleton_shoots_at_bow_interval() {
        for (difficulty, period) in [(2u8, 60usize), (3, 40)] {
            let mut rnd = lcg(5);
            let (m, outs) = monster_run(
                Species::Skeleton,
                [0.5, 64.0, 0.5],
                [8.5, 64.0, 0.5],
                &floor,
                0.0,
                difficulty,
                &mut rnd,
                300,
            );
            let shots: Vec<usize> = outs
                .iter()
                .filter_map(|(t, o)| match o {
                    Out::Shoot { target: 7, power } => {
                        assert_eq!(*power, 1.0);
                        Some(*t)
                    }
                    _ => None,
                })
                .collect();
            assert!(shots.len() >= 3, "{shots:?}");
            for pair in shots.windows(2) {
                assert_eq!(pair[1] - pair[0], period, "{difficulty}: {shots:?}");
            }
            assert!(m.aggressive);
        }
        assert_eq!(goals::bow_power(20), 1.0);
        assert!((goals::bow_power(10) - 0.41666666).abs() < 1e-6);
    }

    /// `RangedCrossbowAttackGoal`: разбойник с арбалетом в 6 блоках стоит,
    /// заряжает 25 тиков, ждёт 20–39 и стреляет; без арбалета не стреляет.
    #[test]
    fn pillager_charges_and_fires_crossbow() {
        set_crossbow_item(Some(1));
        let mut rnd = lcg(3);
        let (m, outs) = monster_run_armed(
            Species::Pillager,
            [0.5, 64.0, 0.5],
            [6.5, 64.0, 0.5],
            &floor,
            0.0,
            2,
            &mut rnd,
            300,
            Some(Stack::new(1, 1)),
            false,
        );
        let shots: Vec<usize> = outs
            .iter()
            .filter_map(|(t, o)| matches!(o, Out::ShootCrossbow { target: 7 }).then_some(*t))
            .collect();
        assert!(shots.len() >= 3, "{shots:?}");
        for pair in shots.windows(2) {
            let gap = pair[1] - pair[0];
            assert!((45..=70).contains(&gap), "{shots:?}");
        }
        assert!(m.aggressive);
        let mut rnd = lcg(3);
        let (_, outs) = monster_run(
            Species::Pillager,
            [0.5, 64.0, 0.5],
            [6.5, 64.0, 0.5],
            &floor,
            0.0,
            2,
            &mut rnd,
            300,
        );
        assert!(
            !outs
                .iter()
                .any(|(_, o)| matches!(o, Out::ShootCrossbow { .. }))
        );
    }

    /// Пиглин с арбалетом стреляет в игрока без золота и не трогает игрока
    /// в золотой броне.
    #[test]
    fn piglin_spares_gold_wearers() {
        set_crossbow_item(Some(1));
        for (gold, shoots) in [(false, true), (true, false)] {
            let mut rnd = lcg(4);
            let (m, outs) = monster_run_armed(
                Species::Piglin,
                [0.5, 64.0, 0.5],
                [6.5, 64.0, 0.5],
                &floor,
                0.0,
                2,
                &mut rnd,
                200,
                Some(Stack::new(1, 1)),
                gold,
            );
            let fired = outs
                .iter()
                .any(|(_, o)| matches!(o, Out::ShootCrossbow { target: 7 }));
            assert_eq!(fired, shoots, "gold {gold}");
            assert_eq!(m.target.is_some(), shoots, "gold {gold}");
        }
    }

    /// Видя цель 20 тиков в 15 блоках, скелет встаёт и кружит боком.
    #[test]
    fn skeleton_strafes_in_range() {
        let mut rnd = lcg(9);
        let (m, _) = monster_run(
            Species::Skeleton,
            [0.5, 64.0, 0.5],
            [8.5, 64.0, 0.5],
            &floor,
            0.0,
            2,
            &mut rnd,
            60,
        );
        assert!(m.nav.is_done());
        assert!(m.xxa.abs() > 0.1, "xxa = {}", m.xxa);
        assert_eq!(m.pos[1], 64.0);
    }

    /// Паук, упёршись в стену, лезет вверх (`onClimbable`: 0.2 вверх) и
    /// забирается на неё.
    #[test]
    fn spider_climbs_wall() {
        let wall = |p: [i32; 3]| p[1] < 64 || (p[0] >= 3 && p[1] < 68);
        let mut rnd = lcg(3);
        let (m, _) = monster_run(
            Species::Spider,
            [0.5, 64.0, 0.5],
            [6.5, 68.0, 0.5],
            &wall,
            0.0,
            2,
            &mut rnd,
            200,
        );
        assert!(m.pos[1] >= 68.0, "{:?}", m.pos);
        assert!(m.pos[0] > 3.0, "{:?}", m.pos);
    }

    /// Днём (яркость ≥ 0.5) паук не берёт цель, ночью — берёт.
    #[test]
    fn spider_neutral_in_light() {
        for (light, hunts) in [(1.0, false), (0.0, true)] {
            let mut rnd = || 0.05;
            let (m, _) = monster_run(
                Species::Spider,
                [0.5, 64.0, 0.5],
                [6.5, 64.0, 0.5],
                &floor,
                light,
                2,
                &mut rnd,
                20,
            );
            assert_eq!(m.target.is_some(), hunts, "яркость {light}");
        }
    }

    /// `LeapAtTargetGoal`: в 2–4 блоках от цели паук прыгает на 0.4 вверх и к ней.
    #[test]
    fn spider_leaps_at_target() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Spider, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        m.target = Some(7);
        let prey = [Prey {
            kind: crate::mobs::PreyKind::Other,
            uuid: 7,
            pos: [3.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
        }];
        let mut rnd = || 0.0;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &prey,
            rand: &mut rnd,
            prey: &prey,
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        let y0 = m.pos[1];
        tick(&mut m, &w, &mut s);
        assert!(m.pos[1] > y0 + 0.3, "{:?}", m.pos);
        assert!(m.vel[0] > 0.2, "{:?}", m.vel);
    }

    #[test]
    fn nautilus_water_path_and_attributes() {
        let shape = |p: [i32; 3]| if p[1] < 64 { FULL } else { &[][..] };
        let water = |p: [i32; 3]| (64..=70).contains(&p[1]);
        let w = World {
            shape: &shape,
            water: &water,
            cell: None,
            info: None,
            min_y: -64,
        };
        for (kind, cat, speed) in [
            (Species::Nautilus, Category::WaterCreature, 1.0),
            (
                Species::ZombieNautilus,
                Category::Monster,
                f64::from(1.1_f32),
            ),
        ] {
            assert_eq!(Species::from_name(kind.name()), Some(kind));
            assert_eq!(kind.category(), cat);
            assert_eq!(kind.max_health(), 15.0);
            assert_eq!(kind.attack_damage(), 3.0);
            assert_eq!(kind.speed(), speed);
            assert_eq!(kind.size(), (0.875, 0.95));
            assert_eq!(kind.is_undead(), kind == Species::ZombieNautilus);
            assert!(!kind.is_zombie_like());
            let mut m = Mob::new(kind, [0.5, 65.0, 0.5], 1);
            assert!(matches!(m.nav.kind, path::NavKind::Water { .. }));
            let walk = walker(&m, &w, 2, true);
            assert!(
                m.nav
                    .path_to(&w, &walk, [5.0, 67.0, 0.5], 1, 16.0)
                    .is_some()
            );
            knockback(&mut m, 1.0, 1.0, 0.0);
            assert!((m.vel[0] + 0.7).abs() < 1e-6);
            m.vel = [0.0; 3];
            travel(&mut m, 0.0, &w);
            assert_eq!(m.vel[1], 0.0);
        }
    }

    /// Треска (`WaterBoundPathNavigation`) плывёт по воде: путь строится,
    /// `MoveControl` ведёт её вперёд, из воды она не выходит.
    #[test]
    fn cod_swims_along_water_path() {
        let shape = |p: [i32; 3]| if p[1] < 64 { FULL } else { &[][..] };
        let water = |p: [i32; 3]| (64..=70).contains(&p[1]);
        let w = World {
            shape: &shape,
            water: &water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Cod, [0.5, 65.0, 0.5], 1);
        m.on_ground = false;
        let walk = walker(&m, &w, 2, true);
        let found = m.nav.path_to(&w, &walk, [6.0, 66.0, 0.5], 1, 16.0);
        assert!(found.is_some(), "no water path");
        assert!(m.nav.move_to(&w, &walk, found, 1.0));
        let mut rnd = || 0.99;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        for _ in 0..200 {
            tick(&mut m, &w, &mut s);
            assert!(
                (64..=70).contains(&(m.pos[1].floor() as i32)),
                "left water: {:?}",
                m.pos
            );
        }
        assert!(m.pos[0] > 2.0, "did not swim: {:?}", m.pos);
    }

    /// `Allay.travel` — `travelFlying`: без активной цели аллей не падает.
    #[test]
    fn allay_flies_without_gravity_when_idle() {
        let floor = |p: [i32; 3]| p[1] < 64;
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Allay, [0.5, 70.0, 0.5], 1);
        m.no_gravity = false;
        for _ in 0..60 {
            travel(&mut m, 0.0, &w);
        }
        assert!(m.pos[1] > 69.0, "аллей упал без цели: {:?}", m.pos);
    }

    /// `PhantomMoveControl`: летит к `move_target` без гравитации
    /// (`travelFlying`), разгоняется и не падает; флаг `NoGravity` не ставится.
    #[test]
    fn phantom_move_control_flies_to_target() {
        let shape = |p: [i32; 3]| if p[1] < 64 { FULL } else { &[][..] };
        let water = |_: [i32; 3]| false;
        let w = World {
            shape: &shape,
            water: &water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Phantom, [0.5, 68.5, 0.5], 1);
        m.on_ground = false;
        m.goals = Selector::default();
        m.targets = Selector::default();
        m.phantom_move_target = [12.5, 70.0, 0.5];
        let mut rnd = || 0.99;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        for _ in 0..200 {
            tick(&mut m, &w, &mut s);
            assert!((64.0..=72.0).contains(&m.pos[1]), "{:?}", m.pos);
        }
        assert!(!m.no_gravity, "Phantom не выставляет NoGravity");
        assert!(m.pos[0] > 10.0, "не долетел: {:?}", m.pos);
        // `PhantomMoveControl.tick`: при `horizontalCollision` разворот на
        // 180° и сброс `speed` к 0.1.
        let mut hit = Mob::new(Species::Phantom, [0.5, 70.0, 0.5], 1);
        hit.yaw = 10.0;
        hit.horizontal_collision = true;
        hit.phantom_speed = 1.8;
        path::move_control(&mut hit, &w, false);
        // Разворот на 180° (`10 + 180`), затем доворот к точке на 4°:
        // `wrapDegrees(190 + 90) = -80` → `-76`, `yRot = -166`.
        assert_eq!(hit.yaw, -166.0);
        // Разница 4° ≥ 3° — скорость подтягивается к 0.2 на 0.025.
        assert!((hit.phantom_speed - 0.125).abs() < 1e-6);
    }

    /// `Phantom.getDefaultDimensions`/`updatePhantomSizeInfo`: масштаб
    /// `1 + 0.15·size`, урон `6 + size`, размер ограничен 0..=64.
    #[test]
    fn phantom_size_scales_dimensions_and_damage() {
        let mut m = Mob::new(Species::Phantom, [0.5, 64.0, 0.5], 1);
        assert_eq!(m.species.size(), (0.9, 0.5));
        assert!((m.attack_damage() - 6.0).abs() < 1e-6);
        m.set_phantom_size(2);
        let k = 1.3;
        assert!((m.size().0 - 0.9 * k).abs() < 1e-9);
        assert!((m.size().1 - 0.5 * k).abs() < 1e-9);
        assert!((m.eye_height() - 0.175 * k).abs() < 1e-9);
        assert!((m.attack_damage() - 8.0).abs() < 1e-6);
        m.set_phantom_size(-5);
        assert_eq!(m.phantom_size, 0);
        m.set_phantom_size(100);
        assert_eq!(m.phantom_size, 64);
        assert!((m.size().0 - 0.9 * (1.0 + 0.15 * 64.0)).abs() < 1e-9);
        assert!((m.attack_damage() - 70.0).abs() < 1e-6);
        assert!(Species::Phantom.burns_in_sun());
    }

    /// `PhantomSpawner`: DifficultyInstance без inhabitedTime/луны и
    /// проверка клетки `NaturalSpawner.isValidEmptySpawnBlock` для фантома.
    #[test]
    fn phantom_spawner_difficulty_and_cell_rules() {
        assert_eq!(phantom_effective_difficulty(0, 1_000), 0.0);
        assert_eq!(phantom_effective_difficulty(1, 1_000), 0.75);
        assert_eq!(phantom_effective_difficulty(2, 1_000), 1.5);
        assert_eq!(phantom_effective_difficulty(3, 1_000), 2.25);
        assert_eq!(phantom_effective_difficulty(2, 72_000 + 1_440_000), 2.0);
        assert_eq!(phantom_effective_difficulty(3, 72_000 + 2_880_000), 3.0);
        assert!(phantom_spawn_cell_ok(
            "minecraft:air",
            false,
            false,
            false,
            false
        ));
        assert!(!phantom_spawn_cell_ok(
            "minecraft:stone",
            true,
            false,
            false,
            false
        ));
        assert!(!phantom_spawn_cell_ok(
            "minecraft:air",
            false,
            true,
            false,
            false
        ));
        assert!(!phantom_spawn_cell_ok(
            "minecraft:air",
            false,
            false,
            true,
            false
        ));
        assert!(!phantom_spawn_cell_ok(
            "minecraft:air",
            false,
            false,
            false,
            true
        ));
        assert!(!phantom_spawn_cell_ok(
            "minecraft:lava",
            false,
            false,
            false,
            false
        ));
        assert!(!phantom_spawn_cell_ok(
            "minecraft:sweet_berry_bush",
            false,
            false,
            false,
            false
        ));
        assert!(crate::redstone::is_signal_source(
            "minecraft:redstone_block"
        ));
        assert!(crate::redstone::is_signal_source("minecraft:observer"));
        assert!(!crate::redstone::is_signal_source("minecraft:stone"));
    }

    /// Утопленник ходит `AmphibiousPathNavigation`: вода дешевле суши,
    /// проходимый блок — дороже, граница воды — посередине.
    #[test]
    fn drowned_uses_amphibious_navigation() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let m = Mob::new(Species::Drowned, [0.5, 64.0, 0.5], 1);
        assert!(matches!(m.nav.kind, path::NavKind::Amphibious));
        let walk = walker(&m, &w, 2, false);
        assert_eq!(walk.malus(path::PathType::Water), 0.0);
        assert_eq!(walk.malus(path::PathType::Walkable), 6.0);
        assert_eq!(walk.malus(path::PathType::WaterBorder), 4.0);
    }

    /// Пчела злится, летит к игроку и жалит (`strike`), после укуса злость
    /// сбрасывается.
    #[test]
    fn bee_stings_target_and_anger_expires() {
        let (shape, water) = flat_world(&floor);
        let w = World {
            shape: &*shape,
            water: &*water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Bee, [0.5, 66.0, 0.5], 1);
        assert!(matches!(m.nav.kind, path::NavKind::Fly));
        m.target = Some(7);
        m.anger_time = 400;
        let prey = [Prey {
            kind: crate::mobs::PreyKind::Other,
            uuid: 7,
            pos: [3.5, 66.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
        }];
        let mut rnd = || 0.5;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &prey,
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &always_visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: false,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        let mut stung = false;
        for _ in 0..100 {
            tick(&mut m, &w, &mut s);
            if m.strike == Some(7) {
                stung = true;
                break;
            }
        }
        assert!(stung, "bee did not sting: {:?}", m.pos);
        assert!(m.no_gravity);
        assert!(m.pos[0] > 1.0, "bee did not fly: {:?}", m.pos);
        assert_eq!(m.anger_time, 0);
    }

    #[test]
    fn strider_warm_blocks_prevent_suffocation() {
        use crate::mobs::goals::CellInfo;
        let shape = |_: [i32; 3]| &[] as &[[f64; 6]];
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Open,
            flags: path::Cell::AIR,
        };
        let m = Mob::new(Species::Strider, [0.5, 64.0, 0.5], 1);
        let warm_info = |_: [i32; 3]| CellInfo {
            warm: true,
            ..CellInfo::default()
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: Some(&warm_info),
            min_y: -64,
        };
        assert!(
            !strider_suffocating(&m, &w),
            "warm block must not suffocate"
        );
        let cold_info = |_: [i32; 3]| CellInfo::default();
        let cold = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: Some(&cold_info),
            min_y: -64,
        };
        assert!(strider_suffocating(&m, &cold));
    }

    #[test]
    fn strider_boost_roll_and_tick() {
        assert_eq!(strider_boost_total(0), STRIDER_BOOST_MIN);
        assert_eq!(strider_boost_total(840), STRIDER_BOOST_MAX);
        assert_eq!(strider_boost_total(841), STRIDER_BOOST_MIN);
        assert_eq!(strider_boost_step(false, 5, 140), (false, 5));
        assert_eq!(strider_boost_step(true, 0, 140), (true, 1));
        assert_eq!(strider_boost_step(true, 140, 140), (false, 141));
    }

    #[test]
    fn strider_wet_tick_ticks_to_damage() {
        assert_eq!(strider_wet_tick(0, false), (0, false));
        assert_eq!(strider_wet_tick(8, true), (9, false));
        assert_eq!(strider_wet_tick(9, true), (0, true));
        assert_eq!(strider_wet_tick(5, false), (0, false));
    }

    #[test]
    fn strider_walks_on_lava_and_floats() {
        let shape = |_: [i32; 3]| &[] as &[[f64; 6]];
        let water = |_: [i32; 3]| false;
        let cell = |p: [i32; 3]| {
            if p[1] <= 63 {
                path::Cell {
                    kind: path::PathType::Lava,
                    flags: 0,
                }
            } else {
                path::Cell {
                    kind: path::PathType::Open,
                    flags: path::Cell::AIR,
                }
            }
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Strider, [0.5, 63.2, 0.5], 1);
        assert_eq!(
            walker(&m, &w, 1, false).malus(path::PathType::Lava),
            0.0,
            "strider must path through lava"
        );
        strider_float(&mut m, &w);
        assert!(m.on_ground);
        assert!((m.pos[1] - 63.5).abs() < 1e-9, "pos={:?}", m.pos);
    }

    #[test]
    fn sniffer_remembers_up_to_twenty_positions() {
        let mut m = Mob::new(Species::Sniffer, [0.5, 64.0, 0.5], 1);
        for i in 0..25 {
            remember_sniff(&mut m, [i, 63, 0]);
        }
        assert_eq!(m.sniffer_explored.len(), 20);
        assert_eq!(m.sniffer_explored[0], [24, 63, 0]);
        assert!(!m.sniffer_explored.contains(&[0, 63, 0]));
        remember_sniff(&mut m, [24, 63, 0]);
        assert_eq!(m.sniffer_explored.len(), 20);
        assert_eq!(m.sniffer_explored[0], [24, 63, 0]);
    }

    #[test]
    fn strider_settles_on_lava_surface() {
        let shape = |p: [i32; 3]| {
            if p[1] < 99 { FULL } else { &[] as &[[f64; 6]] }
        };
        let water = |_: [i32; 3]| false;
        let cell = |p: [i32; 3]| match p[1] {
            99 => path::Cell {
                kind: path::PathType::Lava,
                flags: 0,
            },
            y if y < 99 => path::Cell {
                kind: path::PathType::Blocked,
                flags: path::Cell::SOLID,
            },
            _ => path::Cell {
                kind: path::PathType::Open,
                flags: path::Cell::AIR | path::Cell::LAND,
            },
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Strider, [0.5, 100.0, 0.5], 1);
        let mut rnd = || 0.5;
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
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
        for _ in 0..40 {
            tick(&mut m, &w, &mut s);
        }
        assert!(m.alive(), "strider died in lava");
        assert!(
            (m.pos[1] - 99.5).abs() < 0.1,
            "strider did not settle on lava: {:?}",
            m.pos
        );
    }

    #[test]
    fn sniffer_digs_after_cooldown() {
        use crate::mobs::goals::CellInfo;
        let shape = |p: [i32; 3]| {
            if p[1] < 64 { FULL } else { &[] as &[[f64; 6]] }
        };
        let water = |_: [i32; 3]| false;
        let cell = |p: [i32; 3]| {
            if p[1] < 64 {
                path::Cell {
                    kind: path::PathType::Blocked,
                    flags: path::Cell::SOLID,
                }
            } else {
                path::Cell {
                    kind: path::PathType::Open,
                    flags: path::Cell::AIR | path::Cell::LAND,
                }
            }
        };
        let info = |p: [i32; 3]| CellInfo {
            sniffable: p[1] == 63,
            ..CellInfo::default()
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: Some(&info),
            min_y: -64,
        };
        let mut m = Mob::new(Species::Sniffer, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        let mut rnd = || 0.5;
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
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
        let mut dug = false;
        for _ in 0..600 {
            tick(&mut m, &w, &mut s);
            if m.out.iter().any(|o| matches!(o, Out::SnifferDig)) {
                dug = true;
                break;
            }
            m.out.clear();
        }
        assert!(dug, "sniffer did not dig: state={}", m.sniffer_state);
        m.out.clear();
        let mut happy = false;
        for _ in 0..120 {
            tick(&mut m, &w, &mut s);
            if m.sniffer_state == SNIFFER_FEELING_HAPPY {
                happy = true;
                break;
            }
            m.out.clear();
        }
        assert!(happy, "sniffer never felt happy: {}", m.sniffer_state);
        let mut dug_again = false;
        for _ in 0..600 {
            m.out.clear();
            tick(&mut m, &w, &mut s);
            if m.out.iter().any(|o| matches!(o, Out::SnifferDig)) {
                dug_again = true;
                break;
            }
        }
        assert!(!dug_again, "sniffer dug again inside the 8-minute cooldown");
    }

    #[test]
    fn camel_sitting_dimensions_are_shorter() {
        let mut m = Mob::new(Species::Camel, [0.5, 64.0, 0.5], 1);
        m.camel_last_pose_tick = -1;
        let (w, h) = m.size();
        assert!(
            (w - 1.7).abs() < 1e-9 && (h - 0.945).abs() < 1e-9,
            "{w} {h}"
        );
        assert!((m.eye_height() - 0.845).abs() < 1e-9);
        m.age = -1;
        m.camel_last_pose_tick = 1;
        let (w, h) = m.size();
        assert!((w - 0.95).abs() < 1e-9 && (h - 1.4).abs() < 1e-9, "{w} {h}");
        assert!((m.eye_height() - 1.38).abs() < 1e-9);
        m.camel_last_pose_tick = -1;
        let (w, h) = m.size();
        assert!(
            (w - 0.95).abs() < 1e-9 && (h - 0.425).abs() < 1e-9,
            "{w} {h}"
        );
        assert!((m.eye_height() - 0.41).abs() < 1e-9);
    }

    #[test]
    fn skeleton_trap_triggers_near_a_player_and_becomes_persistent() {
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
            min_y: -64,
        };
        let mut m = Mob::new(Species::SkeletonHorse, [0.5, 64.0, 0.5], 1);
        m.skeleton_trap = true;
        let players = [Prey {
            kind: crate::mobs::PreyKind::Other,
            uuid: 7,
            pos: [4.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
        }];
        let mut rnd = || 0.0;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &players,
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
        tick(&mut m, &w, &mut s);
        assert!(!m.skeleton_trap);
        assert!(m.tamed);
        assert!(m.persistent);
        assert!(m.out.iter().any(|o| matches!(o, Out::SkeletonTrap)));
    }

    #[test]
    fn camel_has_two_ride_seats() {
        use crate::mobs::Species;
        assert_eq!(ride_seat(Species::Camel, false, false), Some(0));
        assert_eq!(ride_seat(Species::Camel, true, false), Some(1));
        assert_eq!(ride_seat(Species::Camel, true, true), None);
        // Второго места у остальных верховых мобов нет.
        assert_eq!(ride_seat(Species::Horse, true, false), None);
    }

    #[test]
    fn camel_husk_species_rules() {
        use crate::mobs::Species;
        let s = Species::CamelHusk;
        assert_eq!(s.category(), Category::Monster);
        assert_eq!(s.size(), (1.7, 2.375));
        assert_eq!(s.eye_height(), 2.275);
        assert_eq!(s.max_health(), 32.0);
        assert!((s.speed() - 0.09).abs() < 1e-9);
        assert_eq!(s.follow_range(), 16.0);
        assert!(s.is_animal() && s.is_undead() && s.is_monster());
        assert!(s.is_food("minecraft:rabbit_foot"));
        assert!(!s.is_food("minecraft:cactus"));
        assert!(s.can_be_leashed());
        assert!(s.is_ageable());
        assert!(!s.can_age_lock());
        assert!(mount_can_equip_saddle(s));
        assert!(horse_can_be_ridden(s, false, false, false));
        assert!(horse_can_be_ridden(s, false, true, false));
        assert!(!horse_can_be_ridden(s, true, true, true));
        assert!(horse_can_mount(s, false, false, false));
        assert_eq!(ride_seat(s, false, false), Some(0));
        assert_eq!(ride_seat(s, true, false), Some(1));
        assert_eq!(ride_seat(s, true, true), None);
        let mut m = Mob::new(s, [0.5, 64.0, 0.5], 1);
        m.age = BABY_AGE;
        assert!(!m.is_baby());
        assert!(!m.can_fall_in_love());
        m.camel_last_pose_tick = -1;
        let (w, h) = m.size();
        assert!((w - 1.7).abs() < 1e-9 && (h - 0.945).abs() < 1e-9);
        assert!((m.eye_height() - 0.845).abs() < 1e-9);
        m.camel_last_pose_tick = 5;
        assert!((m.size().1 - 2.375).abs() < 1e-9);
    }

    #[test]
    fn fox_eats_food_from_mouth_after_wait() {
        use crate::mobs::{FOX_SLEEPING, FoxEat, Mob, Species};
        let mut m = Mob::new(Species::Fox, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        m.fox_ticks_since_eaten = 600;
        assert_eq!(m.fox_eat_tick(true, 0.5), FoxEat::Finish);
        assert_eq!(m.fox_ticks_since_eaten, 0);

        m.fox_ticks_since_eaten = 561;
        assert_eq!(m.fox_eat_tick(true, 0.05), FoxEat::Sound);
        assert_eq!(m.fox_eat_tick(true, 0.5), FoxEat::None);

        m.fox_ticks_since_eaten = 600;
        m.target = Some(1);
        assert_eq!(m.fox_eat_tick(true, 0.5), FoxEat::None);
        m.target = None;
        m.on_ground = false;
        assert_eq!(m.fox_eat_tick(true, 0.5), FoxEat::None);
        m.on_ground = true;
        m.set_fox_flag(FOX_SLEEPING, true);
        assert_eq!(m.fox_eat_tick(true, 0.5), FoxEat::None);
        m.set_fox_flag(FOX_SLEEPING, false);
        assert_eq!(m.fox_eat_tick(false, 0.5), FoxEat::None);
    }
}
