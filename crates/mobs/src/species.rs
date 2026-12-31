//! Виды мобов и их данные.

use super::*;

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

#[chunkwake_units::own_unit]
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

#[chunkwake_units::own_unit]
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
    Frostbite,
    HappyGhast,
    Mannequin,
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
    /// Префикс звуков: `.ambient`, `.hurt`, `.death`, `.step`.
    /// Подаёт голос (`getAmbientSound` не `null`): у крипера его нет.
    pub ambient: bool,
    pub sound: &'static str,
    /// Таблица лута (`entities/<вид>`).
    pub loot: &'static str,
}

pub(super) const fn base(
    name: &'static str,
    sound: &'static str,
    loot: &'static str,
) -> SpeciesInfo {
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
        ambient: true,
        sound,
        loot,
    }
}

/// Встроенная таблица в порядке [`Species::ALL`]: числа из `createAttributes`
/// и `EntityType` 26.3.
pub(super) const BUILTIN: [SpeciesInfo; 91] = [
    SpeciesInfo {
        size: (0.9, 1.4),
        eye_height: 1.3,
        max_health: 10.0,
        speed: 0.2,
        panic_speed: 2.0,
        tempt_speed: 1.25,
        follow_parent_speed: 1.25,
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
        panic_speed: 1.5,
        tempt_speed: 0.6,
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
            "minecraft:entity.puffer_fish",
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
        panic_speed: 2.0,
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
        panic_speed: 2.0,
        tempt_speed: 1.25,
        follow_parent_speed: 1.25,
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
        panic_speed: 2.0,
        tempt_speed: 1.25,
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
        panic_speed: 2.0,
        tempt_speed: 1.25,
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
        panic_speed: 2.0,
        tempt_speed: 1.25,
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
        panic_speed: 4.0,
        tempt_speed: 2.5,
        follow_parent_speed: 2.5,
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
        panic_speed: 4.0,
        tempt_speed: 2.5,
        follow_parent_speed: 2.5,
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
        ..base(
            "minecraft:trader_llama",
            "minecraft:entity.llama",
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
        ambient: false,
        ..base(
            "minecraft:sulfur_cube",
            "minecraft:entity.sulfur_cube",
            "minecraft:entities/sulfur_cube",
        )
    },
    // `Frostbite`: зомби холодных биомов, бросает ледяные шары.
    SpeciesInfo {
        category: Category::Monster,
        size: (0.6, 1.95),
        eye_height: 1.74,
        max_health: 24.0,
        speed: 0.21_f32 as f64,
        follow_range: 35.0,
        attack_damage: 3.0,
        armor: 2.0,
        burns_in_sun: true,
        ..base(
            "minecraft:frostbite",
            "minecraft:entity.frostbite",
            "minecraft:entities/frostbite",
        )
    },
    SpeciesInfo {
        size: (4.0, 4.0),
        eye_height: 2.6,
        speed: 0.05,
        panic_speed: 2.0,
        tempt_speed: 1.25,
        ..base(
            "minecraft:happy_ghast",
            "minecraft:entity.happy_ghast",
            "minecraft:entities/happy_ghast",
        )
    },
    // `Mannequin`: атрибуты `createLivingAttributes`, голос — общий.
    SpeciesInfo {
        eye_height: 1.62,
        speed: 0.7,
        ambient: false,
        ..base(
            "minecraft:mannequin",
            "minecraft:entity.generic",
            "minecraft:entities/mannequin",
        )
    },
];

pub(super) static INSTALLED: std::sync::OnceLock<Vec<SpeciesInfo>> = std::sync::OnceLock::new();

/// Размеры всех типов сущностей из выгрузки, не только мобов.
pub(super) static TYPE_SIZES: std::sync::OnceLock<std::collections::HashMap<String, (f32, f32)>> =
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
pub(super) fn merge(
    b: &SpeciesInfo,
    types: &[chunkwake_data::world::EntityTypeInfo],
) -> SpeciesInfo {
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

#[chunkwake_units::own_unit]
impl Species {
    pub const ALL: [Species; 91] = [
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
        Species::Frostbite,
        Species::HappyGhast,
        Species::Mannequin,
    ];

    /// `AbstractFish` с `FishMoveControl` (у головастика управление своё).
    pub fn is_schooling_fish(self) -> bool {
        matches!(
            self,
            Species::Cod | Species::Salmon | Species::TropicalFish | Species::Pufferfish
        )
    }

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

    /// Наследник `Monster`, а не просто категория «монстры».
    pub fn is_monster_class(self) -> bool {
        use Species::*;
        self.is_monster()
            && !self.is_cube()
            && !matches!(
                self,
                Ghast
                    | Phantom
                    | EnderDragon
                    | Hoglin
                    | Shulker
                    | ZombieHorse
                    | CamelHusk
                    | ZombieNautilus
            )
    }

    /// Скелеты, что стреляют из лука (`AbstractSkeleton`, кроме иссушителя).
    pub fn is_bow_skeleton(self) -> bool {
        matches!(
            self,
            Species::Skeleton | Species::Stray | Species::Bogged | Species::Parched
        )
    }

    /// `Mob.canBeLeashed` (`!(this instanceof Enemy)`) и переопределения:
    /// панду и черепаху привязать нельзя.
    pub fn can_be_leashed(self) -> bool {
        matches!(
            self,
            Species::CamelHusk | Species::Hoglin | Species::Zoglin | Species::ZombieHorse
        ) || self.is_nautilus()
            || (!self.is_monster()
                && !matches!(
                    self,
                    Species::Panda
                        | Species::Turtle
                        | Species::Mannequin
                        | Species::EndCrystal
                        | Species::Bat
                        | Species::Cod
                        | Species::Salmon
                        | Species::Pufferfish
                        | Species::TropicalFish
                        | Species::Tadpole
                ))
    }

    /// `MobCategory.MISC`: големы, манекен и кристалл Края. Такой категории нет среди
    /// спавнящихся (`Category` берёт `Creature` по умолчанию), поэтому в
    /// лимит мобов (`NaturalSpawner.createState`) они не идут.
    pub fn is_misc(self) -> bool {
        matches!(
            self,
            Species::IronGolem
                | Species::SnowGolem
                | Species::CopperGolem
                | Species::EndCrystal
                | Species::Mannequin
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
        !self.is_monster() && self != Species::Mannequin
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
                | Species::HappyGhast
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
                | Species::HappyGhast
        )
    }

    /// `Zombie` и наследники: общий `DATA_BABY_ID` (16), детёныш, курица-наездник.
    pub fn is_zombie_like(self) -> bool {
        matches!(
            self,
            Species::Zombie
                | Species::ZombieVillager
                | Species::Husk
                | Species::Frostbite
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

    /// Тег `#fall_damage_immune`.
    pub fn never_falls(self) -> bool {
        matches!(
            self,
            Self::CopperGolem
                | Self::IronGolem
                | Self::SnowGolem
                | Self::Shulker
                | Self::Allay
                | Self::Bat
                | Self::Bee
                | Self::Blaze
                | Self::Cat
                | Self::Chicken
                | Self::Ghast
                | Self::HappyGhast
                | Self::Phantom
                | Self::MagmaCube
                | Self::Ocelot
                | Self::Parrot
                | Self::Wither
                | Self::Breeze
        )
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
                | Species::Frostbite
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

    /// `FloatGoal` ставит `PathNavigation.setCanFloat(true)`; часть видов
    /// ставит его сама. Остальные ищут путь по дну: голем, утопленник, скелеты,
    /// конь-скелет.
    pub fn can_float(self) -> bool {
        matches!(
            self,
            Species::Allay
                | Species::Armadillo
                | Species::Camel
                | Species::CamelHusk
                | Species::Chicken
                | Species::Cow
                | Species::Mooshroom
                | Species::Horse
                | Species::Donkey
                | Species::Mule
                | Species::Llama
                | Species::TraderLlama
                | Species::ZombieHorse
                | Species::Cat
                | Species::Ocelot
                | Species::Fox
                | Species::Goat
                | Species::HappyGhast
                | Species::Panda
                | Species::Parrot
                | Species::Pig
                | Species::PolarBear
                | Species::Rabbit
                | Species::Sheep
                | Species::Sniffer
                | Species::Wolf
                | Species::Wither
                | Species::Creaking
                | Species::Creeper
                | Species::Slime
                | Species::MagmaCube
                | Species::SulfurCube
                | Species::Enderman
                | Species::Endermite
                | Species::Evoker
                | Species::Illusioner
                | Species::Pillager
                | Species::Vindicator
                | Species::Ravager
                | Species::Silverfish
                | Species::Spider
                | Species::CaveSpider
                | Species::Vex
                | Species::Warden
                | Species::Witch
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
        use Species::*;
        // `Animal`, `WaterAnimal` и `AgeableWaterCreature`: 1 + nextInt(3), в
        // том числе у нежити и хищников, которые по классу звери.
        let beast = !self.is_monster()
            || matches!(
                self,
                ZombieNautilus | CamelHusk | ZombieHorse | SkeletonHorse
            );
        match self {
            // `xpReward` не задан; дракон раздаёт опыт сам (`tickDeath`).
            EnderDragon | EndCrystal | Creaking | IronGolem | SnowGolem | CopperGolem | Bat
            | Allay | Mannequin => 0,
            Endermite | Vex => 3,
            Hoglin if baby => 3,
            Blaze | Breeze | Guardian | ElderGuardian | Evoker => 10,
            Ravager | PiglinBrute => 20,
            Wither => 50,
            _ if beast => 1 + (r * 3.0).floor().min(2.0) as i32,
            // `Zombie.getBaseExperienceReward`.
            Zombie | Husk | Drowned | ZombieVillager | ZombifiedPiglin | Frostbite if baby => 12,
            _ => 5,
        }
    }

    /// `Mob.getBaseExperienceReward` прибавляет за снаряжение; звери, хоглин и
    /// пиглин его переопределяют.
    pub(crate) fn pays_for_gear(self) -> bool {
        use Species::*;
        self.is_monster()
            && !matches!(
                self,
                ZombieNautilus | CamelHusk | ZombieHorse | SkeletonHorse | Hoglin | Piglin
            )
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

    /// `#can_breathe_under_water`: под водой не задыхается.
    pub fn breathes_under_water(self) -> bool {
        use Species::*;
        self.is_undead()
            || self.is_water_animal()
            || matches!(
                self,
                Axolotl | Frog | Guardian | ElderGuardian | Turtle | CopperGolem | Nautilus
            )
    }

    /// База `Attributes.FLYING_SPEED`.
    pub fn flying_speed(self) -> f64 {
        match self {
            Self::Ghast => 0.06,
            Self::HappyGhast => 0.05,
            Self::Allay => 0.1,
            Self::Bee | Self::Wither => 0.6,
            _ => 0.4,
        }
    }

    /// `Entity.getMaxAirSupply`.
    pub fn max_air(self) -> i32 {
        match self {
            Self::Axolotl => 6000,
            Self::Dolphin => 4800,
            _ => 300,
        }
    }

    /// `LivingEntity.isSensitiveToWater`.
    pub fn sensitive_to_water(self) -> bool {
        matches!(
            self,
            Self::Blaze | Self::Enderman | Self::SnowGolem | Self::Strider
        )
    }

    /// Детёныш хранится флагом `IsBaby`, а не отрицательным `Age`.
    /// `AbstractSkeleton`.
    pub fn is_skeleton_like(self) -> bool {
        matches!(
            self,
            Self::Skeleton | Self::Stray | Self::Bogged | Self::Parched | Self::WitherSkeleton
        )
    }

    pub fn has_baby_flag(self) -> bool {
        self.is_zombie_like() || matches!(self, Self::Piglin | Self::Zoglin)
    }

    pub fn is_llama(self) -> bool {
        matches!(self, Self::Llama | Self::TraderLlama)
    }

    /// Лошади и ламы: `AbstractHorse`.
    pub fn is_horse_like(self) -> bool {
        matches!(
            self,
            Self::Horse
                | Self::Donkey
                | Self::Mule
                | Self::SkeletonHorse
                | Self::ZombieHorse
                | Self::Llama
                | Self::TraderLlama
                | Self::Camel
                | Self::CamelHusk
        )
    }

    /// Здоровье, скорость и прыжок до `randomizeAttributes`: их получает
    /// лошадь, прочитанная из NBT без атрибутов.
    pub fn horse_defaults(self) -> Option<(f32, f64, f64)> {
        Some(match self {
            Self::Horse => (53.0, f64::from(0.225f32), 0.7),
            Self::Donkey | Self::Mule | Self::Llama | Self::TraderLlama => {
                (53.0, f64::from(0.175f32), 0.5)
            }
            Self::SkeletonHorse => (15.0, f64::from(0.2f32), 0.7),
            _ => return None,
        })
    }

    /// `WaterAnimal.handleAirSupply`: задыхается на суше.
    pub fn is_water_animal(self) -> bool {
        use Species::*;
        matches!(
            self,
            Cod | Salmon | TropicalFish | Pufferfish | Tadpole | Squid | GlowSquid
        )
    }

    /// `Entity.isPushedByFluid`.
    pub fn pushed_by_fluid(self) -> bool {
        use Species::*;
        !(self.is_water_animal()
            || matches!(
                self,
                Dolphin | Axolotl | Frog | Turtle | Nautilus | ZombieNautilus
            ))
    }

    /// `#immune_to_freezing`: с 26.4 — вся нежить.
    pub fn never_freezes(self) -> bool {
        matches!(self, Species::PolarBear | Species::SnowGolem) || self.is_undead()
    }

    /// `LivingEntity.canBeAffected`: теги `#immune_to_<эффект>`.
    pub fn shrugs_off(self, effect: &str) -> bool {
        use Species::*;
        match effect.strip_prefix("minecraft:").unwrap_or(effect) {
            "freezing" => self.never_freezes(),
            "infested" => self == Silverfish,
            "oozing" => self == Slime,
            "poison" => {
                self.is_undead() || matches!(self, Nautilus | ZombieNautilus | Spider | CaveSpider)
            }
            "regeneration" => self.is_undead(),
            "weakness" => self == Parched,
            "wither" => matches!(self, Wither | WitherSkeleton),
            _ => false,
        }
    }

    /// `#freeze_hurts_extra_types`: мороз бьёт впятеро.
    pub fn hates_frost(self) -> bool {
        use Species::*;
        matches!(self, Strider | Blaze | MagmaCube)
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
            Species::Axolotl => item == "tropical_fish_bucket",
            Species::ZombieHorse => item == "red_mushroom",
            Species::Cat => matches!(item, "cod" | "salmon"),
            Species::Bee => matches!(
                item,
                "dandelion"
                    | "open_eyeblossom"
                    | "poppy"
                    | "blue_orchid"
                    | "allium"
                    | "azure_bluet"
                    | "red_tulip"
                    | "orange_tulip"
                    | "white_tulip"
                    | "pink_tulip"
                    | "oxeye_daisy"
                    | "cornflower"
                    | "lily_of_the_valley"
                    | "wither_rose"
                    | "torchflower"
                    | "sunflower"
                    | "lilac"
                    | "peony"
                    | "rose_bush"
                    | "pitcher_plant"
                    | "flowering_azalea_leaves"
                    | "flowering_azalea"
                    | "mangrove_propagule"
                    | "cherry_leaves"
                    | "pink_petals"
                    | "wildflowers"
                    | "chorus_flower"
                    | "spore_blossom"
                    | "cactus_flower"
            ),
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
            Species::HappyGhast => item == "snowball",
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
            // Свинью и страйдера манит и удочка с кормом.
            self == Species::Pig && item == "carrot_on_a_stick"
                || self == Species::Strider && item == "warped_fungus_on_a_stick"
                || self.is_food(item)
        }
    }

    pub fn sound(self) -> &'static str {
        self.info().sound
    }

    /// `getSoundVolume`; кубы и детёныш счастливого гаста — в [`Mob::volume`].
    pub fn volume(self) -> f32 {
        match self {
            Species::Bat => 0.1,
            Species::Allay
            | Species::Bee
            | Species::Cow
            | Species::Mooshroom
            | Species::Squid
            | Species::GlowSquid
            | Species::Wolf => 0.4,
            Species::Warden | Species::HappyGhast => 4.0,
            Species::Ghast | Species::EnderDragon => 5.0,
            s if s.is_horse_like() => 0.8,
            _ => 1.0,
        }
    }

    pub fn loot(self) -> &'static str {
        self.info().loot
    }
}
