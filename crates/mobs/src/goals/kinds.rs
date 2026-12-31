//! Виды целей и намерения, которые они отдают миру.

use super::*;

/// `Goal.Flag`.
pub const MOVE: u8 = 1;

pub const LOOK: u8 = 2;

pub const JUMP: u8 = 4;

pub const TARGET: u8 = 8;

/// `Mob.getHeadRotSpeed`, `getMaxHeadXRot`, `getMaxHeadYRot`.
pub const HEAD_ROT_SPEED: f32 = 10.0;

pub const MAX_HEAD_X: f32 = 40.0;

pub const MAX_HEAD_Y: f32 = 75.0;

/// Чем слышна зарядка арбалета: пятая часть, половина и конец.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossbowPull {
    Start,
    Middle,
    Loaded,
}

/// Что моб сообщает серверу за тик: события, которые трогают мир или
/// других мобов.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Out {
    /// `IronGolem.offerFlower`: протянул мак или убрал.
    OfferFlower(bool),
    /// Медный голем берёт мак себе на антенну.
    GiveFlower(u128),
    /// `ResetUniversalAngerTargetGoal`: сородичи тоже забывают цель.
    ResetAnger,
    /// `FollowFlockLeaderGoal`: рыбы, вставшие за вожаком (`-1` — пусто).
    JoinSchool {
        leader: i32,
        joined: [i32; 8],
    },
    /// `AbstractSchoolingFish.stopFollowing`.
    LeaveSchool {
        leader: i32,
    },
    /// `DolphinSwimToTreasureGoal.start`: где ближайшее сокровище.
    DolphinTreasure,
    /// Событие сущности 38: искры дельфина.
    DolphinSparkle,
    /// `DragonStrafePlayerPhase`: выстрел драконьим шаром.
    DragonFireball {
        target: u128,
    },
    /// `Bat` сорвалась с потолка (`levelEvent 1025`).
    BatTakeoff,
    /// `Shulker.hitByShulkerBullet` после телепорта: шанс копии в `at`.
    ShulkerSplit {
        at: [f64; 3],
    },
    /// `BreedGoal.breed` с партнёром (id сущности).
    Breed(i32),
    /// `EatBlockGoal.start`: событие сущности 10 (анимация).
    EatStart,
    /// `EatBlockGoal.tick`: съесть траву в клетке (`true`) или дёрн под ногами.
    Eat([i32; 3], bool),
    /// `BreakDoorGoal.tick`: удар по двери (`levelEvent 1019`) и взмах.
    DoorHit([i32; 3]),
    /// `BreakDoorGoal.tick`: прогресс ломания (`destroyBlockProgress`), -1 — сброс.
    DoorBreakProgress {
        pos: [i32; 3],
        progress: i32,
    },
    /// `BreakDoorGoal.tick`: дверь сломана (`removeBlock` и события).
    DoorBroken([i32; 3]),
    /// `HurtByTargetGoal.alertOthers`: позвать своих на обидчика.
    Alert(u128),
    /// `Creeper.tick`: набухание началось (звук `creeper.primed`, `prime_fuse`).
    Primed,
    /// `Creeper.explodeCreeper`: взрыв этой мощности, моб исчез.
    Explode(f32),
    /// `AbstractSkeleton.performRangedAttack`: стрела в игрока с силой лука.
    Shoot {
        target: u128,
        power: f32,
    },
    /// `CrossbowAttackMob.performCrossbowAttack`: болт из арбалета в цель.
    ShootCrossbow {
        target: u128,
    },
    /// `CrossbowItem.onUseTick`: тетива натягивается.
    Crossbow(CrossbowPull),
    /// `Llama.performRangedAttack`: плевок `LlamaSpit` в цель.
    LlamaSpit {
        target: u128,
    },
    /// `Llama.joinCaravan`: связать хвост головы с этой ламой.
    LlamaJoinCaravan {
        head: i32,
    },
    /// `Llama.leaveCaravan`: снять хвост у головы.
    LlamaLeaveCaravan {
        head: i32,
    },
    /// `Zombie.hurtServer`: зомби зовёт подкрепление на сложной сложности.
    Reinforce {
        attacker: u128,
    },
    /// `Mob.aiStep`: подобрать предмет-сущность (`item` — id сущности).
    Pickup {
        item: i32,
    },
    /// `LongDistancePatrolGoal.tick`: лидер передал спутникам точку пути.
    PatrolTarget([i32; 3]),
    /// `Raider.HoldGroundAttackGoal.shoutTargeting`: союзники в 8 блоках
    /// получают цель (и флаг агрессии при остановке).
    RaiderShout {
        target: u128,
        attacking: bool,
    },
    /// `HoldGroundAttackGoal.tick`: случайный ambient-звук разбойника.
    RaiderAmbient,
    /// `BlazeAttackGoal`: малый огненный шар в цель.
    BlazeFireball {
        target: u128,
    },
    /// `Ghast.GhastShootFireballGoal`: звук `entity.ghast.warn` (1015).
    GhastWarn,
    /// `Ghast.GhastShootFireballGoal`: большой огненный шар в цель.
    GhastFireball {
        target: u128,
    },
    /// `Shulker.ShulkerAttackGoal`: снаряд с левитацией в цель.
    ShulkerBullet {
        target: u128,
    },
    /// `Breeze.Shoot`: ветряной заряд в цель.
    BreezeWindCharge {
        target: u128,
    },
    /// `BreezeAi.SlideToTargetSink.start`: звук `entity.breeze.slide`.
    BreezeSlide,
    /// `Phantom.PhantomAttackStrategyGoal.tick`: звук `entity.phantom.swoop`.
    PhantomSwoop,
    /// `Phantom.PhantomSweepAttackGoal.tick`: укус (`levelEvent 1039`).
    PhantomBite,
    /// `Phantom.PhantomSweepAttackGoal`: `Cat.hiss()` у кошки в 16 блоках.
    CatHiss(i32),
    /// `Armadillo`: звук (`roll`, `land`, `unroll_start`, `unroll_finish`).
    ArmadilloSound(&'static str),
    /// `Armadillo.customServerAiStep`: сброс `armadillo_scute`.
    ArmadilloScute,
    /// `Turtle.ageBoundaryReached`: выросшая черепаха роняет `turtle_scute`.
    TurtleGrow,
    /// `AgeableMob.aiStep`: зелёная искра накормленного детёныша.
    GrowSparkle([f64; 3]),
    /// `AgeableMob.makeAgeLockedParticle`: частица заморозки/возобновления роста.
    AgeLockParticle {
        locked: bool,
        pos: [f64; 3],
    },
    /// `ArmadilloBallUp.tick`: `ServerLevel.broadcastEntityEvent(64)`.
    ArmadilloPeek,
    /// `Panda`: счётчик чихания стал 1 — звук `entity.panda.pre_sneeze`.
    PandaPreSneeze,
    /// Панда доела или уронила то, что держала в лапах.
    PandaPaw {
        drop: Option<chunkwake_protocol::inventory::Stack>,
    },
    /// `Panda.afterSneeze`: частица, звук, прыжки соседних панд, дроп слизи.
    PandaSneeze,
    /// `Goat.dropHorn`: таран блока из `#minecraft:snaps_goat_horn`.
    GoatHornBreak,
    /// `Allay`: подобрать предмет с земли (id сущности).
    AllayPickup(i32),
    /// `AllayAi.GoAndGiveItemsToTarget`: throw collected items at the target.
    AllayThrow([f64; 3]),
    /// `Silverfish.SilverfishMergeWithStoneGoal.start`: спрятаться в соседний
    /// блок-хозяин (заменить на `infested_*`, событие 20 и удалить моба).
    SilverfishMerge {
        pos: [i32; 3],
    },
    /// `GoatAi`: звук подготовки/удара тарана.
    Sound(&'static str, f32),
    /// `Camel.sitDown`/`standUp`: звук `sit` или `stand`.
    CamelPose(&'static str),
    /// `Frog.DATA_TONGUE_TARGET_ID`: цель языка (UUID) или сброс.
    FrogTongue(Option<u128>),
    /// `ShootTongue`: выстрел языком — звук и рывок добычи к лягушке.
    FrogCatch(u128),
    /// `ShootTongue.eatEntity`: звук проглатывания.
    FrogEat,
    /// `Squid.aiStep`: новый взмах щупалец (событие 19).
    SquidPulse,
    /// `Sniffer.dropSeed`: древнее семя из `sniffer_digging`.
    SnifferDig,
    /// `SnifferAi.FeelingHappy`: звук `entity.sniffer.happy`.
    SnifferHappy,
    /// `RandomStandGoal`: звук `entity.horse.angry` при подъёме на дыбы.
    HorseStand,
    /// `Turtle.TurtleLayEggGoal`: поставить блок `turtle_egg`.
    TurtleEgg([i32; 3]),
    /// `Tadpole.ageUp`: превратиться в лягушку.
    TadpoleGrow,
    /// `SkeletonTrapGoal`: молния и скелет-всадник.
    SkeletonTrap,
    /// `Guardian.setActiveAttackTarget`: включить/выключить луч (`DATA_ID_ATTACK_TARGET`).
    GuardianTarget {
        target: Option<u128>,
    },
    /// `GuardianAttackGoal`: урон луча после `ATTACK_TIME`.
    GuardianBeam {
        target: u128,
    },
    /// `WitherBoss.performRangedAttack(head, target)`: череп в цель.
    ShootSkull {
        head: u8,
        target: u128,
    },
    /// Синий череп скучающей боковой головы — в случайную точку.
    WitherSpit {
        head: u8,
        to: [f64; 3],
    },
    /// `DragonSittingFlamingPhase.end`: облако дыхания исчезает.
    DragonBreathEnd(i32),
    /// EnderDragon sitting-flaming: облако в заданной точке.
    DragonBreathAt([f64; 3]),
    /// Слизень прыгнул (`jump`) или шлёпнулся на землю: звук `jump`/`squish`.
    CubeSound {
        jump: bool,
    },
    /// `Pufferfish.playerTouch`: урон `1 + puff` и яд на `60 × puff` тиков.
    PufferSting {
        target: u128,
        damage: f32,
        poison: i32,
    },
    /// `Guardian.hurtServer`: шипы, 2 урона ударившему.
    Thorns {
        target: u128,
    },
    /// `Squid.spawnInk`: облако чернил раненого спрута.
    Ink,
    /// `Creaking.hurtServer`: удар ушёл в сердце, `by` — кто бил.
    CreakingStruck {
        by: Option<u128>,
    },
    /// `Pufferfish.tick`: звук раздувания (`true`) или сдувания.
    PufferSound {
        blow_up: bool,
    },
    /// `DolphinSwimWithPlayerGoal`: игроку рядом с дельфином — Dolphin's Grace.
    DolphinGrace {
        target: u128,
    },
    /// `Rabbit.RaidGardenGoal`: съесть стадию моркови (`age - 1` или воздух).
    RabbitRaid {
        pos: [i32; 3],
        age: Option<u8>,
    },
    /// `Fox.DefendTrustedTargetGoal.start`: звук `entity.fox.aggro`.
    FoxAggro,
    /// `Fox.FoxEatBerriesGoal.tick`: звук `entity.fox.sniff` на пути к кусту.
    FoxSniff,
    /// `RemoveBlockGoal.tick`: крошки яйца, треск и исчезновение.
    EggCrumbs([i32; 3]),
    EggCrack([i32; 3]),
    EggGone([i32; 3]),
    /// `Fox.FoxEatBerriesGoal`: сорвать ягоды (куст/лиана), `count` — сколько
    /// выпадет, `mouth` — лиса сначала берёт одну ягоду в пасть.
    FoxEatBerries {
        pos: [i32; 3],
        glow: bool,
        count: i32,
        mouth: bool,
    },
    /// `PiglinAi.stopHoldingOffHandItem`: бартер по истечении любования.
    PiglinBarter,
    /// То же без бартера: пиглина ударили, пока он любовался.
    PiglinLetGo,
    /// `broadcastRetreat`: взрослые сородичи рядом бегут от этого же врага.
    Rout(u128),
    /// `HoglinAi.broadcastAttackTarget`: взрослые хоглины рядом берут цель,
    /// если она ближе их собственной.
    Herd(u128),
    /// Детёныш пиглина садится на детёныша хоглина или на того, кто уже
    /// сидит на нём (`Piglin.getTopPassenger`).
    Climb(u128),
    /// `stopRiding`.
    StepOff,
    /// `DoorBlock.setOpen`.
    SwingDoor {
        at: [i32; 3],
        open: bool,
    },
    /// `KineticWeapon.damageEntities`: копьё держат `used` тиков.
    Stab {
        used: i32,
    },
    /// Сменил занятие: `getSoundForCurrentActivity`.
    Voice,
    /// `PiglinAi.broadcastAngerTarget`: соседние взрослые пиглины тоже
    /// начинают охоту на хоглина.
    PiglinHunt {
        target: u128,
    },
    /// `SnowGolem.performRangedAttack`: снежок в цель.
    Snowball {
        target: u128,
    },
    /// `RangedZombie.performRangedAttack`: ледяной шар в цель.
    IceBall {
        target: u128,
    },
    /// `Drowned.performRangedAttack`: трезубец в цель.
    ThrowTrident {
        target: u128,
    },
    /// `Evoker.EvokerAttackSpellGoal`: клык в точке с задержкой warmup.
    EvokerFang {
        fang: Fang,
        low: f64,
        high: f64,
    },
    /// `Evoker.EvokerWololoSpellGoal`: синяя овца становится красной.
    EvokerWololo {
        target: u128,
    },
    /// `Illusioner.IllusionerMirrorSpellGoal`: невидимость на 1200 тиков.
    IllusionerMirror,
    /// `Illusioner.IllusionerBlindnessSpellGoal`: слепота 400 тиков на цель.
    IllusionerBlindness {
        target: u128,
    },
    /// `Ravager.post_tick`: `StunTick` истёк — звук рёва и `RoarTick = 20`.
    RavagerRoarStart,
    /// `Ravager.post_tick`: `RoarTick == 10` — урон и отбрасывание в 4 блоках.
    RavagerRoar,
    /// Звук самого моба с обычной громкостью.
    Say(&'static str),
    /// `Evoker.EvokerSummonSpellGoal`: досаждатель и срок его жизни.
    SummonVex {
        at: [i32; 3],
        life: i32,
    },
    /// `Witch.performRangedAttack`.
    WitchAttack {
        target: u128,
    },
    /// `LandOnOwnersShoulderGoal`: сесть хозяину на плечо.
    Shoulder {
        owner: u128,
    },
    /// `CatRelaxOnOwnerGoal.stop`: утренний подарок после полного сна владельца.
    CatMorningGift,
    /// `PathfindToRaidGoal.tick`: позвать соседних разбойников в текущую волну.
    RaidRecruit,
    /// `RaiderCelebration.tick`: победный/пораженческий звук разбойника.
    RaiderCelebrate,
    /// `Raider.pickUpItem`: поднять знамя капитана рейда (`item` — id предмета).
    RaidBannerPickup(i32),
    /// `ChargeAttack.start`: звук боевого рывка наутилуса.
    NautilusChargeSound {
        species: Species,
    },
    /// `ChargeAttack.dealDamageToTarget`/`dealKnockBack`.
    NautilusChargeHit {
        attacker: u128,
        victim: u128,
        player: bool,
        from: [f64; 3],
        yaw: f32,
        damage: f32,
        /// `f1 * knockbackForce` из `dealKnockBack` до сопротивления цели.
        power: f32,
    },
    /// `SulfurCube.primeTime`: звук `tnt.primed` и событие `prime_fuse`.
    SulfurPrime,
    /// `SulfurCube.tickFuse`: взрыв и удаление куба.
    SulfurExplode {
        power: f32,
        fire: bool,
    },
    /// Звуки архетипа серного куба: 0 — `absorb`/`eject`/`eat` и т. п.
    SulfurSound(u8),
    /// Контактный урон архетипа: `index` в `mob.sulfur.contact_damage`.
    SulfurContact {
        target: u128,
        index: u8,
    },
}

/// Сородич рядом: для `BreedGoal`, `FollowParentGoal` и `AvoidEntityGoal`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kin {
    pub id: i32,
    pub species: Species,
    pub pos: [f64; 3],
    pub age: i32,
    pub in_love: bool,
    pub panicking: bool,
    /// `TamableAnimal.isTame`: лиса не боится прирученных волков.
    pub tamed: bool,
    /// `Leashable.isLeashed`: лама на поводке может быть головой каравана.
    pub leashed: bool,
    /// `Llama.caravanHead`: id ламы впереди.
    pub caravan_head: Option<i32>,
    /// `Llama.caravanTail != null`.
    pub caravan_tail: bool,
    /// `Armadillo.isScared()`: паук не боится свернувшегося броненосца.
    pub armadillo_scared: bool,
    /// `PiglinAi.huntedRecently`: взрослый пиглин уже недавно охотился.
    pub hunted_recently: bool,
    /// `AbstractSchoolingFish.leader` и `schoolSize`.
    pub school_leader: Option<i32>,
    pub school_size: i32,
}

/// Клетка для случайных точек прогулки (`getWalkTargetValue`) и еды овцы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellInfo {
    /// Блок в клетке — дёрн (`Blocks.GRASS_BLOCK`).
    pub grass_block: bool,
    /// Блок в клетке съедобен овце (`#edible_for_sheep`).
    pub short_grass: bool,
    /// `getLightLevelDependentMagicValue`.
    pub brightness: f32,
    /// `Level.canSeeSky`.
    pub sky: bool,
    /// `SweetBerryBushBlock.AGE`: `Some(age)` для созревшего куста (`age >= 2`).
    pub sweet_berry_age: Option<u8>,
    /// `CaveVines.hasGlowBerries`: на лиане есть светящиеся ягоды.
    pub glow_berries: bool,
    /// `CarrotBlock.AGE`: возраст моркови (`7` - максимум).
    pub carrot_age: Option<u8>,
    /// Блок в `#minecraft:strider_warm_blocks` (`Strider.tick`).
    pub warm: bool,
    /// Блок в `#minecraft:sniffer_diggable_block` (`Sniffer.canDig`).
    pub sniffable: bool,
    /// В клетке вода (`FluidTags.WATER`) для `Turtle.getWalkTargetValue`.
    pub water: bool,
    /// Под клеткой блок `#minecraft:sand` (`TurtleEggBlock.onSand`).
    pub sand_below: bool,
    /// Блок-хозяин заражённого варианта (`InfestedBlock.isCompatibleHostBlock`).
    pub silverfish_host: bool,
    /// `Level.getSeaLevel()` (`Phantom.setAnchorAboveTarget`).
    pub sea_level: i32,
    /// Блок в клетке — воздух (`Level.isEmptyBlock`).
    pub air: bool,
    /// `BlockState.isRedstoneConductor` (только для летучей мыши).
    pub conductor: bool,
    /// Листва или бревно (`Parrot.ParrotWanderGoal`).
    pub perch: bool,
    /// Слой снега (`Blocks.SNOW`): в него лиса ныряет мордой.
    pub snow: bool,
    /// `BlockState.canBeReplaced`: над чем лиса может прыгнуть.
    pub replaceable: bool,
    /// Черепашьи яйца.
    pub turtle_egg: bool,
    /// Бамбук (`Panda.PandaBreedGoal.canFindBamboo`).
    pub bamboo: bool,
}

impl Default for CellInfo {
    fn default() -> Self {
        Self {
            grass_block: false,
            short_grass: false,
            brightness: 0.5,
            sky: false,
            sweet_berry_age: None,
            glow_berries: false,
            carrot_age: None,
            warm: false,
            sniffable: false,
            water: false,
            sand_below: false,
            silverfish_host: false,
            sea_level: 63,
            air: false,
            conductor: false,
            perch: false,
            snow: false,
            replaceable: true,
            turtle_egg: false,
            bamboo: false,
        }
    }
}

/// Кого обходит `AvoidKin` (`AvoidEntityGoal` лисы и крипера).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AvoidKind {
    /// Дикий волк (прирученных лиса и оцелот не боятся).
    Wolf,
    /// Все волки: `AbstractSkeleton.registerGoals` берёт `Wolf.class` без
    /// фильтра приручения.
    WolfAll,
    PolarBear,
    /// `Creeper.registerGoals`: `AvoidEntityGoal<Cat>`.
    Cat,
    /// `Creeper.registerGoals`: `AvoidEntityGoal<Ocelot>`.
    Ocelot,
    /// `Evoker`/`Illusioner`: `AvoidEntityGoal<Creaking>`.
    Creaking,
    /// `Spider`: `AvoidEntityGoal<Armadillo>`.
    Armadillo,
    /// `Dolphin`: `AvoidEntityGoal<Guardian>`.
    Guardian,
    /// `Wolf.WolfAvoidEntityGoal<Llama>`: дикий волк перед сильной ламой.
    Llama,
    /// `Rabbit`, встревоженная `Panda`: любой `Monster`.
    Monster,
}

/// Цель и её состояние.
#[derive(Clone, Debug, PartialEq)]
pub enum Goal {
    /// Редкие цели отдельных видов ([`Errand`]).
    Errand(Errand),
    /// Повадки лисы ([`FoxGoal`]).
    Fox(FoxGoal),
    /// Черепашьи яйца и точки деревни ([`Visit`]).
    Visit(Box<Visit>),
    /// `OfferFlowerGoal`: железный голем протягивает мак жителю или медному
    /// голему; медный его берёт.
    OfferFlower {
        ticks: i32,
        target: Option<u128>,
    },
    /// Улей, цветы и прогулки пчелы.
    Bee(Box<BeeGoal>),
    /// `BreezeAi` целиком.
    Breeze(Box<Breeze>),
    /// Праздная ходьба мобов с «мозгом» ([`Roam`]).
    Roam(Roam),
    /// Праздность мирных мобов с «мозгом» ([`Muse`]).
    Muse(Box<Muse>),
    /// `Activity.AVOID` пиглина и хоглина.
    Retreat,
    /// `SetWalkTargetAwayFrom`: от отпугивающего блока и от пиглинов.
    Shun {
        to: [f64; 3],
        speed: f64,
    },
    /// `GoToWantedItem`: пиглин идёт к золоту на земле.
    Covet(Covet),
    PiglinLife(Box<PiglinLife>),
    /// Заклинание эвокера или иллюзиониста ([`Spell`]).
    Spell(Spell),
    /// `RangedAttackGoal` ведьмы и снежного голема ([`Lob`]).
    Lob(Lob),
    /// `MoveTowardsRestrictionGoal`: ушёл дальше дома — назад.
    HeadHome {
        to: [f64; 3],
    },
    /// `RaiderOpenDoorGoal`: поборник в набеге толкает дверь.
    PushDoor {
        door: [i32; 3],
    },
    /// `SpearUseGoal`: таран копьём.
    Spear(Box<Spear>),
    /// Копьё пиглина: `SpearApproach`, `SpearAttack`, `SpearRetreat`.
    Lance(Box<Lance>),
    /// Стая рыб и дельфин ([`Aqua`]).
    Aqua(Aqua),
    /// `FloatGoal`.
    Float,
    /// `SpellcasterIllager.SpellcasterCastingSpellGoal`: пока идёт каст, стоит
    /// и смотрит на цель (`MOVE | LOOK`).
    Spellcast,
    /// `PanicGoal`.
    Panic {
        speed: f64,
        to: [f64; 3],
    },
    /// `BreedGoal`.
    Breed {
        speed: f64,
        partner: Option<i32>,
        love_time: i32,
    },
    /// `TemptGoal`: игрок с едой; `anchor` — позиция/поворот игрока на
    /// прошлом тике для `canScare` (движение > 0.1 или поворот > 5°).
    Tempt {
        speed: f64,
        calm_down: i32,
        player: Option<Temper>,
        can_scare: bool,
        anchor: Option<Temper>,
    },
    /// `FollowParentGoal`.
    FollowParent {
        speed: f64,
        parent: Option<i32>,
        recalc: i32,
    },
    /// `FollowOwnerGoal(speed, start, stop)`: дальше 12 блоков от хозяина
    /// переносится к нему.
    FollowOwner {
        speed: f64,
        start: f64,
        stop: f64,
        recalc: i32,
    },
    /// `RandomStrollGoal` / `WaterAvoidingRandomStrollGoal` (`avoid_water`) /
    /// `RandomSwimmingGoal` (`swim`).
    Stroll {
        speed: f64,
        interval: i32,
        avoid_water: bool,
        swim: bool,
        to: [f64; 3],
    },
    /// `MoveTowardsTargetGoal`: к цели ближе `within` блоков.
    MoveTowardsTarget {
        speed: f64,
        within: f64,
        to: [f64; 3],
    },
    /// `RunAroundLikeCrazyGoal`: дикая лошадь мечется под седоком.
    RunCrazy {
        speed: f64,
        to: [f64; 3],
    },
    /// `MoveBackToVillageGoal`.
    MoveBackToVillage {
        speed: f64,
        to: [f64; 3],
    },
    /// `GolemRandomStrollInVillageGoal`.
    GolemStroll {
        speed: f64,
        to: [f64; 3],
    },
    /// `DefendVillageTargetGoal`: `foe` — `potentialTarget`, не забывается.
    DefendVillage {
        foe: Option<u128>,
        tg: TargetState,
    },
    /// `NearestAttackableTargetGoal<Player>(10, true, false, isAngryAt)`.
    AngryPlayer {
        tg: TargetState,
    },
    /// `Enderman.EndermanLookForPlayerGoal`: пойманный взгляд 5 тиков ждёт,
    /// потом игрок становится целью.
    EndermanLook {
        pending: Option<u128>,
        aggro: i32,
        tg: TargetState,
    },
    /// `Enderman.EndermanFreezeWhenLookedAt`.
    EndermanFreeze,
    /// `Enderman.EndermanLeaveBlockGoal` и `EndermanTakeBlockGoal`.
    EndermanHands {
        leave: bool,
    },
    /// `ResetUniversalAngerTargetGoal`.
    ResetAnger {
        alert: bool,
        timestamp: u32,
    },
    /// `Silverfish.SilverfishMergeWithStoneGoal`: при удачном броске и
    /// подходящем соседнем блоке прячется в него (`pos`), иначе ведёт себя
    /// как `RandomStrollGoal` с интервалом 10.
    SilverfishMerge {
        pos: Option<[i32; 3]>,
        to: [f64; 3],
    },
    /// `LookAtPlayerGoal(Player, range)`.
    LookAtPlayer {
        range: f64,
        at: Option<u128>,
        time: i32,
    },
    /// `RandomLookAroundGoal`.
    LookAround {
        rel: [f64; 2],
        time: i32,
    },
    /// `EatBlockGoal`.
    EatBlock {
        tick: i32,
    },
    /// `RandomStandGoal`: приручённая лошадь без седла встаёт на дыбы.
    RandomStand {
        time: i32,
    },
    /// `Fox.FoxEatBerriesGoal` (`MoveToBlockGoal`): идёт к кусту ягод,
    /// ждёт 40 тиков и срывает их.
    FoxEatBerries {
        target: Option<[i32; 3]>,
        wait: i32,
        next_start: i32,
        try_ticks: i32,
        max_stay: i32,
    },
    /// `Fox.FoxSearchForItemsGoal`: идёт к ближайшему предмету в 8 блоках,
    /// пока пасть пуста.
    FoxSearchForItems {
        target: Option<i32>,
    },
    /// `Rabbit.RaidGardenGoal` (`MoveToBlockGoal`): идёт к моркови `age=7`,
    /// откусывает одну стадию роста и ставит паузу 40 тиков.
    RabbitRaidGarden {
        target: Option<[i32; 3]>,
        next_start: i32,
        try_ticks: i32,
        max_stay: i32,
        can_raid: bool,
    },
    /// `BreakDoorGoal`: закрытая деревянная дверь в узлах пути.
    BreakDoor(BreakDoor),
    /// `MeleeAttackGoal`; `zombie` — `ZombieAttackGoal` (поднятые руки).
    Melee(Box<Melee>),
    /// `NearestAttackableTargetGoal<Player>(mustSee = true)`.
    NearestPlayer {
        interval: i32,
        /// `SpiderTargetGoal`: при яркости ≥ 0.5 не ищет.
        day_neutral: bool,
        found: Option<u128>,
        tg: TargetState,
    },
    /// `HurtByTargetGoal` (`alert` — `setAlertOthers`).
    HurtBy {
        alert: bool,
        timestamp: u32,
        tg: TargetState,
    },
    /// `SwellGoal` крипера.
    Swell {
        target: Option<u128>,
    },
    /// `RangedBowAttackGoal`.
    RangedBow(Box<RangedBow>),
    /// `Llama`/`RangedAttackGoal`: плевок раз в 40 тиков с дистанции до 20.
    LlamaSpit {
        attack_time: i32,
        see_time: i32,
    },
    /// `RangedAttackGoal(1.0, 40, 20)` визера.
    WitherSkulls {
        attack_time: i32,
        see_time: i32,
    },
    /// `DrownedGoToWaterGoal`.
    DrownedToWater {
        to: [f64; 3],
    },
    /// `DrownedTridentAttackGoal`.
    DrownedTrident {
        attack_time: i32,
        see_time: i32,
    },
    /// `DrownedGoToBeachGoal` (`MoveToBlockGoal`).
    DrownedToBeach {
        block: [i32; 3],
        next_start: i32,
        tries: i32,
        max_stay: i32,
    },
    /// `DrownedSwimUpGoal`.
    DrownedSwimUp {
        stuck: bool,
    },
    /// `WitherDoNothingGoal`: пока визер неуязвим, остальные цели стоят.
    WitherCharge,
    /// `WaterAvoidingRandomFlyingGoal`.
    FlyingStroll {
        speed: f64,
        to: [f64; 3],
    },
    /// `RangedZombie.RangedZombieRangedAttackGoal`: бросок предмета из руки.
    ZombieThrow {
        attack_time: i32,
    },
    /// `LlamaFollowCaravanGoal`: непривязанная лама идёт за караваном.
    LlamaCaravan {
        speed: f64,
        dist_check: i32,
    },
    /// `RangedCrossbowAttackGoal`.
    RangedCrossbow(Box<RangedCrossbow>),
    /// `Cat.CatRelaxOnOwnerGoal`: прирученная кошка отдыхает у спящего
    /// владельца на кровати/блоке `#minecraft:cats_can_lie_on`.
    CatRelax,
    /// `Cat.CatSitOnBlockGoal`: сесть на сундук/печь/ногу кровати.
    CatSitOnBlock,
    /// `Cat.CatLieOnBlockGoal`: лечь на блок `#minecraft:cats_can_lie_on`.
    CatLieOnBlock,
    /// `Raider.HoldGroundAttackGoal`: вне рейда в патруле не подходит к цели
    /// ближе `sqrt(radius_sqr)`, зовёт союзников в 8 блоках.
    HoldGround {
        radius_sqr: f64,
    },
    /// `Robber`... `PatrollingMonster.LongDistancePatrolGoal`: скорость спутника,
    /// скорость лидера и `cooldownUntil` (по `tick_count` моба).
    Patrol {
        speed: f64,
        leader_speed: f64,
        cooldown_until: u32,
    },
    /// `Raider.ObtainRaidLeaderBannerGoal`: идёт к выпавшему знамени капитана.
    ObtainBanner {
        item: Option<i32>,
    },
    /// `PathfindToRaidGoal`: вне деревни идёт к центру активного рейда и
    /// каждые 20 тиков зовёт соседних разбойников.
    RaidPathfind {
        speed: f64,
        next_recruit: u32,
    },
    /// `Raider.RaiderMoveThroughVillageGoal`: во время рейда обходит дома.
    RaidMoveVillage {
        speed: f64,
        poi: Option<[i32; 3]>,
        visited: Vec<[i32; 3]>,
        stuck: bool,
    },
    /// `Raider.RaiderCelebration`: праздник после поражения рейда.
    RaidCelebration,
    /// `RestrictSunGoal`: путь обрезается у неба.
    RestrictSun,
    /// `FleeSunGoal`.
    FleeSun {
        speed: f64,
        to: [f64; 3],
    },
    /// `AvoidEntityGoal<Player>`: оцелот и лиса убегают от игрока.
    AvoidPlayer {
        walk: f64,
        sprint: f64,
        range: f64,
        from: [f64; 3],
        to: [f64; 3],
    },
    /// `AvoidEntityGoal<Wolf>` / `AvoidEntityGoal<PolarBear>`: лиса убегает
    /// от волка (кроме прирученного) и белого медведя.
    AvoidKin {
        walk: f64,
        sprint: f64,
        range: f64,
        kind: AvoidKind,
        from: [f64; 3],
        to: [f64; 3],
    },
    /// `NearestAttackableTargetGoal<T>` без обязательной видимости (оцелот:
    /// курица и детёныш черепахи).
    NearestPrey {
        interval: i32,
        see: bool,
        tg: TargetState,
    },
    /// `NearestAttackableTargetGoal<T>` с выбором вида из общего пула
    /// (`Senses::prey`): игрок, житель или железный голем (`NearestOfKind`).
    NearestOfKind {
        kind: PreyKind,
        interval: i32,
        see: bool,
        /// `SpiderTargetGoal`: при яркости ≥ 0.5 не ищет.
        day_neutral: bool,
        tg: TargetState,
    },
    /// `StartHuntingHoglin`: взрослый пиглин начинает охоту на хоглина.
    HuntHoglin {
        tg: TargetState,
    },
    /// `Fox.DefendTrustedTargetGoal`: атакует обидчика доверенного игрока.
    DefendTrusted {
        /// `OwnerHurtTargetGoal`: бить того, кого ударил хозяин.
        dealt: bool,
        target: Option<u128>,
        timestamp: i64,
        tg: TargetState,
    },
    /// `TraderLlama.TraderLlamaDefendWanderingTraderGoal`: торговая лама на
    /// поводке у торговца атакует того, кто ударил торговца.
    TraderDefend {
        target: Option<u128>,
        timestamp: i64,
        tg: TargetState,
    },
    /// `OcelotAttackGoal`: погоня с рывком и удар раз в 20 тиков.
    OcelotAttack {
        target: Option<u128>,
        attack_time: i32,
    },
    /// `GoatAi` RAM: подготовка и таран ближайшего живого.
    GoatRam {
        cooldown: i32,
        target: Option<u128>,
        prepare: i32,
        ram: i32,
    },
    /// `Activity.LONG_JUMP` козы и лягушки.
    LongJump(Box<LongJump>),
    /// `Croak`: лягушка раздувает мешки 60 тиков.
    Croak {
        left: i32,
    },
    /// Лягушка ищет сушу, аксолотль — воду.
    Shore(Shore),
    /// `StriderGoToLavaGoal`: идёт к ближайшей лаве, пока не окажется в ней.
    StriderLava {
        target: Option<[i32; 3]>,
    },
    /// `Allay`: летит к предмету того же вида, что держит.
    AllayPickup {
        target: Option<i32>,
        to: [f64; 3],
    },
    /// `AllayAi.GoAndGiveItemsToTarget`: нести собранное к игроку/блоку нот.
    AllayDeliver {
        to: [f64; 3],
    },
    /// `AllayAi.StayCloseToTarget`: держаться в 16 блоках от `LikedPlayer`.
    AllayFollow {
        to: [f64; 3],
    },
    /// Повадки панды ([`PandaGoal`]).
    Panda(PandaGoal),
    /// `Panda.PandaSneezeGoal`: младенец чихает.
    PandaSneeze,
    /// `Frog`: язык по мелкому слизню/магмовому кубу.
    /// `ShootTongue`: `time` −1 — подходит к цели, дальше такты языка;
    /// `wait` — до нового пути (или новой попытки), `left` — срок поведения.
    FrogTongue {
        target: Option<u128>,
        /// `UNREACHABLE_TONGUE_TARGETS`: до этой добычи не дойти, пока `wait`.
        shun: Option<u128>,
        time: i32,
        wait: i32,
        left: i32,
    },
    /// `SnifferAi`: поиск и выкапывание древних семян.
    SnifferDig {
        cooldown: i32,
        phase: u8,
        time: i32,
        target: Option<[i32; 3]>,
    },
    /// `Turtle.TurtleLayEggGoal`: вернуться домой и отложить яйцо.
    TurtleLayEgg {
        time: i32,
        cooldown: i32,
    },
    /// `Turtle.TurtleGoToWaterGoal`: детёныш/не несущая яйцо черепаха идёт к воде.
    TurtleGoWater {
        target: Option<[i32; 3]>,
        wait: i32,
        tries: i32,
    },
    /// `Turtle.TurtleGoHomeGoal`: возвращение к `home_pos`.
    TurtleGoHome {
        stuck: bool,
        tries: i32,
    },
    /// `Turtle.TurtleTravelGoal`: дальнее плавание без яйца.
    TurtleTravel {
        stuck: bool,
    },
    /// `LeapAtTargetGoal`.
    Leap {
        y: f64,
        target: Option<u128>,
    },
    /// `CubeMobFloatGoal`: всплывать прыжками.
    CubeFloat,
    /// `CubeMobAttackGoal`: смотреть на цель и прыгать к ней, пока не устал.
    CubeAttack {
        tired: i32,
    },
    /// `CubeMobRandomDirectionGoal`: новое направление раз в 40–100 тиков.
    CubeRandomDir {
        chosen: f32,
        next: i32,
    },
    /// `CubeMobKeepOnJumpingGoal`: прыгать дальше.
    CubeKeepJumping,
    /// `SulfurCube.SulfurCubeTemptGoal`: взрослый идёт за проглатываемым
    /// предметом, детёныш — за `#sulfur_cube_food`.
    SulfurTempt {
        calm_down: i32,
        player: Option<Temper>,
    },
    /// `SulfurCube.SulfurCubeSearchForItemsGoal`: идёт к предмету в 8 блоках.
    SulfurSearch {
        target: Option<i32>,
    },
    /// `Phantom.PhantomAttackStrategyGoal`: фазы CIRCLE/SWOOP, якорь и
    /// обратный отсчёт до пикирования (в полных проходах селектора).
    PhantomAttackStrategy {
        next_sweep: i32,
    },
    /// `Phantom.PhantomSweepAttackGoal`: пикирование на цель, проверка кошек
    /// в 16 блоках (`cat_search_tick` — `tickCount` следующей проверки).
    PhantomSweepAttack {
        cat_search_tick: u32,
        scared: bool,
    },
    /// `Phantom.PhantomCircleAroundAnchorGoal`: кружение вокруг якоря.
    PhantomCircleAroundAnchor {
        angle: f32,
        distance: f32,
        height: f32,
        clockwise: f32,
    },
    /// `Phantom.PhantomAttackPlayerTargetGoal`: поиск ближайшего по высоте
    /// бессонного игрока в области `inflate(16, 64, 16)`.
    PhantomTarget {
        next_scan: i32,
        found: Option<u128>,
    },
    /// `Ghast.RandomFloatAroundGoal`: лететь в случайную точку, от которой
    /// до какого-нибудь блока меньше `blocks` (0 — неважно).
    FloatAround {
        blocks: i32,
    },
    /// `TemptGoal.ForNonPathfinders` счастливого гаста.
    GhastTempt {
        calm_down: i32,
        player: Option<Temper>,
    },
}

#[chunkwake_units::own_unit]
impl Goal {
    pub fn flags(&self) -> u8 {
        match self {
            Goal::Float => JUMP,
            Goal::FloatAround { .. } => MOVE,
            Goal::Spellcast | Goal::GhastTempt { .. } => MOVE | LOOK,
            Goal::Panic { .. } | Goal::Stroll { .. } | Goal::SilverfishMerge { .. } => MOVE,
            Goal::Aqua(a) => a.flags(),
            Goal::Errand(e) => e.flags(),
            Goal::Fox(f) => f.flags(),
            Goal::Panda(p) => p.flags(),
            Goal::Visit(v) => v.flags(),
            Goal::Bee(b) => b.flags(),
            Goal::OfferFlower { .. } => MOVE | LOOK,
            Goal::Breeze(_) => MOVE | LOOK,
            Goal::Roam(_) | Goal::Retreat | Goal::Shun { .. } => MOVE,
            Goal::Covet(_) | Goal::PiglinLife(_) => MOVE | LOOK,
            Goal::Muse(g) => g.flags(),
            Goal::Spell(_) => 0,
            Goal::Lob(_) | Goal::Spear(_) | Goal::Lance(_) => MOVE | LOOK,
            Goal::HeadHome { .. } => MOVE,
            Goal::PushDoor { .. } => 0,
            Goal::Breed { .. } | Goal::Tempt { .. } | Goal::Melee(_) => MOVE | LOOK,
            Goal::FollowParent { .. } => 0,
            Goal::FollowOwner { .. } => MOVE | LOOK,
            Goal::LookAtPlayer { .. } => LOOK,
            Goal::LookAround { .. } => MOVE | LOOK,
            Goal::EatBlock { .. } => MOVE | LOOK | JUMP,
            Goal::FoxEatBerries { .. } => MOVE | JUMP,
            Goal::RabbitRaidGarden { .. } | Goal::DrownedToBeach { .. } => MOVE | JUMP,
            Goal::DrownedSwimUp { .. } => 0,
            Goal::FoxSearchForItems { .. } => MOVE,
            Goal::BreakDoor(_) => 0,
            Goal::NearestPlayer { .. }
            | Goal::HurtBy { .. }
            | Goal::NearestPrey { .. }
            | Goal::NearestOfKind { .. }
            | Goal::HuntHoglin { .. }
            | Goal::DefendTrusted { .. }
            | Goal::TraderDefend { .. }
            | Goal::DefendVillage { .. }
            | Goal::AngryPlayer { .. }
            | Goal::EndermanLook { .. }
            | Goal::PhantomTarget { .. } => TARGET,
            Goal::EndermanFreeze => MOVE | JUMP,
            Goal::ResetAnger { .. } | Goal::EndermanHands { .. } => 0,
            Goal::MoveTowardsTarget { .. }
            | Goal::MoveBackToVillage { .. }
            | Goal::RunCrazy { .. }
            | Goal::GolemStroll { .. }
            | Goal::DrownedToWater { .. }
            | Goal::FlyingStroll { .. } => MOVE,
            Goal::WitherCharge => MOVE | JUMP | LOOK,
            Goal::PhantomAttackStrategy { .. } => 0,
            Goal::PhantomSweepAttack { .. } | Goal::PhantomCircleAroundAnchor { .. } => MOVE,
            Goal::Swell { .. }
            | Goal::FleeSun { .. }
            | Goal::AvoidPlayer { .. }
            | Goal::AvoidKin { .. }
            | Goal::AllayPickup { .. }
            | Goal::AllayDeliver { .. }
            | Goal::AllayFollow { .. }
            | Goal::LlamaCaravan { .. }
            | Goal::Shore(_)
            | Goal::StriderLava { .. } => MOVE,
            Goal::OcelotAttack { .. }
            | Goal::GoatRam { .. }
            | Goal::LongJump(_)
            | Goal::Croak { .. }
            | Goal::FrogTongue { .. }
            | Goal::SnifferDig { .. }
            | Goal::TurtleLayEgg { .. } => MOVE | LOOK,
            Goal::TurtleGoWater { .. } => MOVE | JUMP,
            // Флагов у них в ванили нет: идут вместе с любыми другими.
            Goal::TurtleGoHome { .. } | Goal::TurtleTravel { .. } => 0,
            Goal::RangedBow(_)
            | Goal::RangedCrossbow(_)
            | Goal::LlamaSpit { .. }
            | Goal::WitherSkulls { .. }
            | Goal::DrownedTrident { .. }
            | Goal::ZombieThrow { .. } => MOVE | LOOK,
            Goal::Patrol { .. } => MOVE,
            Goal::ObtainBanner { .. }
            | Goal::RaidPathfind { .. }
            | Goal::RaidMoveVillage { .. }
            | Goal::RaidCelebration => MOVE,
            Goal::CatRelax | Goal::CatSitOnBlock | Goal::CatLieOnBlock => MOVE | LOOK,
            Goal::HoldGround { .. } => MOVE | LOOK,
            Goal::RestrictSun | Goal::PandaSneeze | Goal::RandomStand { .. } => 0,
            Goal::Leap { .. } => JUMP | MOVE,
            Goal::CubeFloat | Goal::CubeKeepJumping => JUMP | MOVE,
            Goal::CubeAttack { .. } | Goal::CubeRandomDir { .. } => LOOK,
            Goal::SulfurTempt { .. } | Goal::SulfurSearch { .. } => LOOK,
        }
    }

    /// `Goal.isInterruptable`: прыжок дельфина и путь за воздухом не бросают.
    pub fn interruptable(&self) -> bool {
        !matches!(self, Goal::Aqua(a) if !a.interruptable())
            && !matches!(
                self,
                Goal::Fox(FoxGoal::Pounce) | Goal::Panda(PandaGoal::Roll)
            )
    }

    pub fn every_tick(&self) -> bool {
        if let Goal::Errand(e) = self {
            return e.every_tick();
        }
        if let Goal::Fox(f) = self {
            return f.every_tick();
        }
        if let Goal::Visit(v) = self {
            return v.every_tick();
        }
        if let Goal::Bee(b) = self {
            return b.every_tick();
        }
        matches!(
            self,
            Goal::Float
                | Goal::Breeze(_)
                | Goal::Roam(_)
                | Goal::Muse(_)
                | Goal::Retreat
                | Goal::Covet(_)
                | Goal::PiglinLife(_)
                | Goal::LookAround { .. }
                | Goal::Melee(_)
                | Goal::OcelotAttack { .. }
                | Goal::GoatRam { .. }
                | Goal::LongJump(_)
                | Goal::Croak { .. }
                | Goal::AllayPickup { .. }
                | Goal::AllayDeliver { .. }
                | Goal::AllayFollow { .. }
                | Goal::RandomStand { .. }
                | Goal::PandaSneeze
                | Goal::FrogTongue { .. }
                | Goal::SnifferDig { .. }
                | Goal::TurtleLayEgg { .. }
                | Goal::TurtleGoWater { .. }
                | Goal::FoxEatBerries { .. }
                | Goal::RabbitRaidGarden { .. }
                | Goal::Swell { .. }
                | Goal::RangedBow(_)
                | Goal::RangedCrossbow(_)
                | Goal::LlamaSpit { .. }
                | Goal::WitherSkulls { .. }
                | Goal::DrownedTrident { .. }
                | Goal::DrownedToBeach { .. }
                | Goal::ZombieThrow { .. }
                | Goal::HoldGround { .. }
                | Goal::CatSitOnBlock
                | Goal::CatLieOnBlock
                | Goal::CubeFloat
                | Goal::CubeAttack { .. }
                | Goal::BreakDoor(_)
                | Goal::Lob(_)
                | Goal::Lance(_)
        )
    }
}
