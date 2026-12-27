//! Постоянные движения, памяти и исчезновения.

/// Гравитация и сопротивление по вертикали (`LivingEntity.travel`).
pub const GRAVITY: f64 = 0.08;

pub const AIR_DRAG: f64 = 0.98f32 as f64;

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

/// `WitherBoss.makeInvulnerable`: столько тиков призванный визер неуязвим.
pub const WITHER_SPAWN_TICKS: i32 = 220;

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
