//! Цели мобов: `GoalSelector`, `LookControl` и цели из `ai.goal`, перенос 26.3.
//!
//! У моба два селектора, как в `Mob`: `goalSelector` (движение, взгляд,
//! прыжок) и `targetSelector` (выбор цели). Полный проход селекторов —
//! на нечётных тиках `(tickCount + id) % 2` и на первом; в остальные тики
//! работают только цели с `requiresUpdateEveryTick` (`Mob.serverAiStep`).
//! Поэтому задержки целей без него делятся пополам (`reducedTickDelay`).
//!
//! Случайные числа идут из `Senses::rand` в том же порядке вызовов, что и
//! `RandomSource` в ванили; сами значения, понятно, другие.

use super::path;
use super::{Mob, Prey, PreyKind, Senses, Species, Temper, World, dist2};

/// `Goal.Flag`.
pub const MOVE: u8 = 1;
pub const LOOK: u8 = 2;
pub const JUMP: u8 = 4;
pub const TARGET: u8 = 8;

/// `Mob.getHeadRotSpeed`, `getMaxHeadXRot`, `getMaxHeadYRot`.
pub const HEAD_ROT_SPEED: f32 = 10.0;
pub const MAX_HEAD_X: f32 = 40.0;
pub const MAX_HEAD_Y: f32 = 75.0;

/// `Goal.reducedTickDelay`: `Mth.positiveCeilDiv(t, 2)`.
pub fn reduced(t: i32) -> i32 {
    (t + 1).div_euclid(2)
}

/// Что моб сообщает серверу за тик: события, которые трогают мир или
/// других мобов.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Out {
    /// `BreedGoal.breed` с партнёром (id сущности).
    Breed(i32),
    /// `EatBlockGoal.start`: событие сущности 10 (анимация).
    EatStart,
    /// `EatBlockGoal.tick`: съесть траву в клетке (`true`) или дёрн под ногами.
    Eat([i32; 3], bool),
    /// `BreakDoorGoal.tick`: удар по двери (`levelEvent 1019`) и взмах.
    DoorHit([i32; 3]),
    /// `BreakDoorGoal.tick`: прогресс ломания (`destroyBlockProgress`), -1 — сброс.
    DoorBreakProgress { pos: [i32; 3], progress: i32 },
    /// `BreakDoorGoal.tick`: дверь сломана (`removeBlock` и события).
    DoorBroken([i32; 3]),
    /// `HurtByTargetGoal.alertOthers`: позвать своих на обидчика.
    Alert(u128),
    /// `Creeper.tick`: набухание началось (звук `creeper.primed`, `prime_fuse`).
    Primed,
    /// `Creeper.explodeCreeper`: взрыв этой мощности, моб исчез.
    Explode(f32),
    /// `AbstractSkeleton.performRangedAttack`: стрела в игрока с силой лука.
    Shoot { target: u128, power: f32 },
    /// `CrossbowAttackMob.performCrossbowAttack`: болт из арбалета в цель.
    ShootCrossbow { target: u128 },
    /// `Llama.performRangedAttack`: плевок `LlamaSpit` в цель.
    LlamaSpit { target: u128 },
    /// `Llama.joinCaravan`: связать хвост головы с этой ламой.
    LlamaJoinCaravan { head: i32 },
    /// `Llama.leaveCaravan`: снять хвост у головы.
    LlamaLeaveCaravan { head: i32 },
    /// `Zombie.hurtServer`: зомби зовёт подкрепление на сложной сложности.
    Reinforce { attacker: u128 },
    /// `Mob.aiStep`: подобрать предмет-сущность (`item` — id сущности).
    Pickup { item: i32 },
    /// `LongDistancePatrolGoal.tick`: лидер передал спутникам точку пути.
    PatrolTarget([i32; 3]),
    /// `Raider.HoldGroundAttackGoal.shoutTargeting`: союзники в 8 блоках
    /// получают цель (и флаг агрессии при остановке).
    RaiderShout { target: u128, attacking: bool },
    /// `HoldGroundAttackGoal.tick`: случайный ambient-звук разбойника.
    RaiderAmbient,
    /// `BlazeAttackGoal`: малый огненный шар в цель.
    BlazeFireball { target: u128 },
    /// `Ghast.GhastShootFireballGoal`: звук `entity.ghast.warn` (1015).
    GhastWarn,
    /// `Ghast.GhastShootFireballGoal`: большой огненный шар в цель.
    GhastFireball { target: u128 },
    /// `Shulker.ShulkerAttackGoal`: снаряд с левитацией в цель.
    ShulkerBullet { target: u128 },
    /// `Breeze.Shoot`: ветряной заряд в цель.
    BreezeWindCharge { target: u128 },
    /// `BreezeAi.SlideToTargetSink.start`: звук `entity.breeze.slide`.
    BreezeSlide,
    /// `Breeze.tick`: частицы блока под ногами (`count` — 1, 20 в слайде).
    BreezeGroundParticles(i32),
    /// `Breeze.emitJumpTrailParticles`: 3 частицы блока по скорости прыжка.
    BreezeJumpTrail,
    /// `Breeze.playWhirlSound`: `entity.breeze.whirl` раз в 1..=80 тиков.
    BreezeWhirl,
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
    /// `AgeableMob.makeAgeLockedParticle`: частица заморозки/возобновления роста.
    AgeLockParticle { locked: bool, pos: [f64; 3] },
    /// `ArmadilloBallUp.tick`: `ServerLevel.broadcastEntityEvent(64)`.
    ArmadilloPeek,
    /// `Panda`: счётчик чихания стал 1 — звук `entity.panda.pre_sneeze`.
    PandaPreSneeze,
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
    SilverfishMerge { pos: [i32; 3] },
    /// `GoatAi`: звук подготовки/удара тарана.
    GoatSound(&'static str),
    /// `Frog.DATA_TONGUE_TARGET_ID`: цель языка (UUID) или сброс.
    FrogTongue(Option<u128>),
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
    GuardianTarget { target: Option<u128> },
    /// `GuardianAttackGoal`: урон луча после `ATTACK_TIME`.
    GuardianBeam { target: u128 },
    /// WitherBoss.performRangedAttack: черёп визера в цель.
    ShootSkull { target: u128 },
    /// EnderDragon breath: облако dragon_breath у цели.
    DragonBreath { target: u128 },
    /// EnderDragon sitting-flaming: облако в заданной точке.
    DragonBreathAt([f64; 3]),
    /// Слизень прыгнул (`jump`) или шлёпнулся на землю: звук `jump`/`squish`.
    CubeSound { jump: bool },
    /// `Pufferfish.playerTouch`: урон `1 + puff` и яд на `60 × puff` тиков.
    PufferSting {
        target: u128,
        damage: f32,
        poison: i32,
    },
    /// `Pufferfish.tick`: звук раздувания (`true`) или сдувания.
    PufferSound { blow_up: bool },
    /// `DolphinSwimWithPlayerGoal`: игроку рядом с дельфином — Dolphin's Grace.
    DolphinGrace { target: u128 },
    /// `Rabbit.RaidGardenGoal`: съесть стадию моркови (`age - 1` или воздух).
    RabbitRaid { pos: [i32; 3], age: Option<u8> },
    /// `Fox.DefendTrustedTargetGoal.start`: звук `entity.fox.aggro`.
    FoxAggro,
    /// `Fox.FoxEatBerriesGoal.tick`: звук `entity.fox.sniff` на пути к кусту.
    FoxSniff,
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
    /// `PiglinAi.broadcastAngerTarget`: соседние взрослые пиглины тоже
    /// начинают охоту на хоглина.
    PiglinHunt { target: u128 },
    /// `SnowGolem.performRangedAttack`: снежок в цель.
    Snowball { target: u128 },
    /// `Evoker.EvokerAttackSpellGoal`: клык в точке с задержкой warmup.
    EvokerFang { pos: [f64; 3], warmup: u16 },
    /// `Evoker.EvokerWololoSpellGoal`: синяя овца становится красной.
    EvokerWololo { target: u128 },
    /// `Illusioner.IllusionerMirrorSpellGoal`: невидимость на 1200 тиков.
    IllusionerMirror,
    /// `Illusioner.IllusionerBlindnessSpellGoal`: слепота 400 тиков на цель.
    IllusionerBlindness { target: u128 },
    /// `Witch.performRangedAttack`: splash-зелье в цель.
    WitchThrow { target: u128, potion: &'static str },
    /// `Ravager.post_tick`: `StunTick` истёк — звук рёва и `RoarTick = 20`.
    RavagerRoarStart,
    /// `Ravager.post_tick`: `RoarTick == 10` — урон и отбрасывание в 4 блоках.
    RavagerRoar,
    /// `Ravager.stunEffect`: частица `ENTITY_EFFECT` у головы.
    RavagerStunParticle,
    /// `CatRelaxOnOwnerGoal.stop`: утренний подарок после полного сна владельца.
    CatMorningGift,
    /// `PathfindToRaidGoal.tick`: позвать соседних разбойников в текущую волну.
    RaidRecruit,
    /// `RaiderCelebration.tick`: победный/пораженческий звук разбойника.
    RaiderCelebrate,
    /// `Raider.pickUpItem`: поднять знамя капитана рейда (`item` — id предмета).
    RaidBannerPickup(i32),
    /// `ChargeAttack.start`: звук боевого рывка наутилуса.
    NautilusChargeSound { species: Species },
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
    SulfurExplode { power: f32, fire: bool },
    /// Звуки архетипа серного куба: 0 — `absorb`/`eject`/`eat` и т. п.
    SulfurSound(u8),
    /// Контактный урон архетипа: `index` в `mob.sulfur.contact_damage`.
    SulfurContact { target: u128, index: u8 },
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
        }
    }
}

/// `LookControl`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LookControl {
    pub wanted: [f64; 3],
    pub y_max: f32,
    pub x_max: f32,
    pub cooldown: u8,
}

impl LookControl {
    /// `setLookAt(x, y, z, yMax, xMax)`.
    pub fn set(&mut self, at: [f64; 3], y_max: f32, x_max: f32) {
        self.wanted = at;
        self.y_max = y_max;
        self.x_max = x_max;
        self.cooldown = 2;
    }

    /// `setLookAt(x, y, z)`: скорости моба по умолчанию.
    pub fn look(&mut self, at: [f64; 3]) {
        self.set(at, HEAD_ROT_SPEED, MAX_HEAD_X);
    }
}

fn degrees_difference(from: f32, to: f32) -> f32 {
    super::wrap(to - from)
}

/// `Mth.rotateIfNecessary`.
fn rotate_if_necessary(current: f32, target: f32, max: f32) -> f32 {
    let d = degrees_difference(current, target).clamp(-max, max);
    target - d
}

/// `LookControl.rotateTowards`.
fn rotate_towards(from: f32, to: f32, max: f32) -> f32 {
    from + degrees_difference(from, to).clamp(-max, max)
}

/// `LookControl.tick`. Тело (`yBodyRot`) у нас — это `yaw`.
pub fn look_tick(m: &mut Mob) {
    // `resetXRotOnTick`.
    m.pitch = 0.0;
    let lc = m.look_ctl;
    if lc.cooldown > 0 {
        m.look_ctl.cooldown -= 1;
        let eye = m.eye();
        let d = [
            lc.wanted[0] - m.pos[0],
            lc.wanted[1] - eye[1],
            lc.wanted[2] - m.pos[2],
        ];
        const EPS: f64 = 9.999999747378752E-6;
        if d[2].abs() > EPS || d[0].abs() > EPS {
            let y = (path::atan2(d[2], d[0]) * 57.2957763671875) as f32 - 90.0;
            m.head_yaw = rotate_towards(m.head_yaw, y, lc.y_max);
        }
        let h = (d[0] * d[0] + d[2] * d[2]).sqrt();
        if d[1].abs() > EPS || h.abs() > EPS {
            let x = -(path::atan2(d[1], h) * 57.2957763671875) as f32;
            m.pitch = rotate_towards(m.pitch, x, lc.x_max);
        }
    } else {
        m.head_yaw = rotate_towards(m.head_yaw, m.yaw, 10.0);
    }
    // `clampHeadRotationToBody`.
    if !m.nav.is_done() {
        m.head_yaw = rotate_if_necessary(m.head_yaw, m.yaw, MAX_HEAD_Y);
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
}

/// Цель и её состояние.
#[derive(Clone, Debug, PartialEq)]
pub enum Goal {
    /// `FloatGoal`.
    Float,
    /// `SpellcasterIllager.SpellcasterCastingSpellGoal`: пока идёт каст, стоит
    /// и смотрит на цель (`MOVE | LOOK`).
    Spellcast,
    /// `PanicGoal`.
    Panic { speed: f64, to: [f64; 3] },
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
    /// `FollowOwnerGoal`: идёт за владельцем (start=10, stop=2) и
    /// телепортируется при расстоянии больше 12.
    FollowOwner {
        speed: f64,
        recalc: i32,
        teleport_cooldown: i32,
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
    /// `Silverfish.SilverfishMergeWithStoneGoal`: при удачном броске и
    /// подходящем соседнем блоке прячется в него (`pos`), иначе ведёт себя
    /// как `RandomStrollGoal` с интервалом 10.
    SilverfishMerge { pos: Option<[i32; 3]>, to: [f64; 3] },
    /// `LookAtPlayerGoal(Player, range)`.
    LookAtPlayer {
        range: f64,
        at: Option<u128>,
        time: i32,
    },
    /// `RandomLookAroundGoal`.
    LookAround { rel: [f64; 2], time: i32 },
    /// `EatBlockGoal`.
    EatBlock { tick: i32 },
    /// `RandomStandGoal`: приручённая лошадь без седла встаёт на дыбы.
    RandomStand { time: i32 },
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
    FoxSearchForItems { target: Option<i32> },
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
    Swell { target: Option<u128> },
    /// `RangedBowAttackGoal`.
    RangedBow(Box<RangedBow>),
    /// `Llama`/`RangedAttackGoal`: плевок раз в 40 тиков с дистанции до 20.
    LlamaSpit { attack_time: i32, see_time: i32 },
    /// `LlamaFollowCaravanGoal`: непривязанная лама идёт за караваном.
    LlamaCaravan { speed: f64, dist_check: i32 },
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
    HoldGround { radius_sqr: f64 },
    /// `Robber`... `PatrollingMonster.LongDistancePatrolGoal`: скорость спутника,
    /// скорость лидера и `cooldownUntil` (по `tick_count` моба).
    Patrol {
        speed: f64,
        leader_speed: f64,
        cooldown_until: u32,
    },
    /// `Raider.ObtainRaidLeaderBannerGoal`: идёт к выпавшему знамени капитана.
    ObtainBanner { item: Option<i32> },
    /// `PathfindToRaidGoal`: вне деревни идёт к центру активного рейда и
    /// каждые 20 тиков зовёт соседних разбойников.
    RaidPathfind { speed: f64, next_recruit: u32 },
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
    FleeSun { speed: f64, to: [f64; 3] },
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
    HuntHoglin { tg: TargetState },
    /// `Fox.DefendTrustedTargetGoal`: атакует обидчика доверенного игрока.
    DefendTrusted {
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
    /// `GoatAi.LONG_JUMP`: прыжок в случайную точку (`LONG_JUMPING`).
    GoatLongJump { cooldown: i32 },
    /// `StriderGoToLavaGoal`: идёт к ближайшей лаве, пока не окажется в ней.
    StriderLava { target: Option<[i32; 3]> },
    /// `Allay`: летит к предмету того же вида, что держит.
    AllayPickup { target: Option<i32>, to: [f64; 3] },
    /// `AllayAi.GoAndGiveItemsToTarget`: нести собранное к игроку/блоку нот.
    AllayDeliver { to: [f64; 3] },
    /// `AllayAi.StayCloseToTarget`: держаться в 16 блоках от `LikedPlayer`.
    AllayFollow { to: [f64; 3] },
    /// `Panda`: сидеть, лежать на спине или кататься.
    PandaIdle { action: u8, time: i32 },
    /// `Panda.PandaSneezeGoal`: младенец чихает.
    PandaSneeze,
    /// `Frog`: язык по мелкому слизню/магмовому кубу.
    FrogTongue { target: Option<u128>, time: i32 },
    /// `SnifferAi`: поиск и выкапывание древних семян.
    SnifferDig {
        cooldown: i32,
        phase: u8,
        time: i32,
        target: Option<[i32; 3]>,
    },
    /// `Turtle.TurtleLayEggGoal`: вернуться домой и отложить яйцо.
    TurtleLayEgg { time: i32, cooldown: i32 },
    /// `Turtle.TurtleGoToWaterGoal`: детёныш/не несущая яйцо черепаха идёт к воде.
    TurtleGoWater { target: Option<[i32; 3]> },
    /// `Turtle.TurtleGoHomeGoal`: возвращение к `home_pos`.
    TurtleGoHome {
        target: Option<[i32; 3]>,
        tries: i32,
    },
    /// `Turtle.TurtleTravelGoal`: дальнее плавание без яйца.
    TurtleTravel {
        target: Option<[i32; 3]>,
        tries: i32,
    },
    /// `LeapAtTargetGoal`.
    Leap { y: f64, target: Option<u128> },
    /// `CubeMobFloatGoal`: всплывать прыжками.
    CubeFloat,
    /// `CubeMobAttackGoal`: смотреть на цель и прыгать к ней, пока не устал.
    CubeAttack { tired: i32 },
    /// `CubeMobRandomDirectionGoal`: новое направление раз в 40–100 тиков.
    CubeRandomDir { chosen: f32, next: i32 },
    /// `CubeMobKeepOnJumpingGoal`: прыгать дальше.
    CubeKeepJumping,
    /// `SulfurCube.SulfurCubeTemptGoal`: взрослый идёт за проглатываемым
    /// предметом, детёныш — за `#sulfur_cube_food`.
    SulfurTempt {
        calm_down: i32,
        player: Option<Temper>,
    },
    /// `SulfurCube.SulfurCubeSearchForItemsGoal`: идёт к предмету в 8 блоках.
    SulfurSearch { target: Option<i32> },
    /// `Phantom.PhantomAttackStrategyGoal`: фазы CIRCLE/SWOOP, якорь и
    /// обратный отсчёт до пикирования (в полных проходах селектора).
    PhantomAttackStrategy { next_sweep: i32 },
    /// `Phantom.PhantomSweepAttackGoal`: пикирование на цель, проверка кошек
    /// в 16 блоках (`cat_search_tick` — `tickCount` следующей проверки).
    PhantomSweepAttack { cat_search_tick: u32, scared: bool },
    /// `Phantom.PhantomCircleAroundAnchorGoal`: кружение вокруг якоря.
    PhantomCircleAroundAnchor {
        angle: f32,
        distance: f32,
        height: f32,
        clockwise: f32,
    },
    /// `Phantom.PhantomAttackPlayerTargetGoal`: поиск ближайшего по высоте
    /// бессонного игрока в области `inflate(16, 64, 16)`.
    PhantomTarget { next_scan: i32, found: Option<u128> },
}

/// Состояние `BreakDoorGoal`.
#[derive(Clone, Debug, PartialEq)]
pub struct BreakDoor {
    /// Верхняя половина двери (ванильный `DoorInteractGoal.doorPos`).
    pub door: Option<[i32; 3]>,
    pub break_time: i32,
    pub last_progress: i32,
}

impl BreakDoor {
    pub fn new() -> Self {
        Self {
            door: None,
            break_time: 0,
            last_progress: -1,
        }
    }
}

impl Default for BreakDoor {
    fn default() -> Self {
        Self::new()
    }
}

/// Состояние `MeleeAttackGoal`.
#[derive(Clone, Debug, PartialEq)]
pub struct Melee {
    pub speed: f64,
    pub zombie: bool,
    pub path: Option<path::Path>,
    pub pathed: [f64; 3],
    pub recalc: i32,
    pub next_attack: i32,
    pub last_can_use: i64,
    pub raise_arm: i32,
    /// `followingTargetEvenIfNotSeen`.
    pub follow: bool,
    /// `SpiderAttackGoal`: на свету бросает цель.
    pub spider: bool,
}

impl Melee {
    pub fn new(speed: f64, zombie: bool) -> Self {
        Self {
            speed,
            zombie,
            path: None,
            pathed: [0.0; 3],
            recalc: 0,
            next_attack: 0,
            // Первая проверка `canUse` проходит сразу.
            last_can_use: i64::MIN / 2,
            raise_arm: 0,
            follow: false,
            spider: false,
        }
    }
}

/// Состояние `RangedBowAttackGoal`.
#[derive(Clone, Debug, PartialEq)]
pub struct RangedBow {
    pub speed: f64,
    /// `attackIntervalMin`; `None` — ванильный `bow_interval(difficulty)`.
    pub fixed_interval: Option<i32>,
    pub attack_time: i32,
    pub see_time: i32,
    pub strafing_time: i32,
    pub clockwise: bool,
    pub backwards: bool,
}

impl RangedBow {
    pub fn new(speed: f64) -> Self {
        Self {
            speed,
            fixed_interval: None,
            attack_time: -1,
            see_time: 0,
            strafing_time: -1,
            clockwise: false,
            backwards: false,
        }
    }

    /// `RangedBowAttackGoal(mob, speed, attackIntervalMin, attackRadius)`.
    pub fn with_interval(speed: f64, interval: i32) -> Self {
        Self {
            fixed_interval: Some(interval),
            ..Self::new(speed)
        }
    }
}

/// Состояние `RangedCrossbowAttackGoal` (`CrossbowState`: 0 не заряжен,
/// 1 заряжается, 2 заряжен, 3 готов стрелять).
#[derive(Clone, Debug, PartialEq)]
pub struct RangedCrossbow {
    pub speed: f64,
    pub state: u8,
    pub see_time: i32,
    pub attack_delay: i32,
    pub update_path_delay: i32,
}

impl RangedCrossbow {
    pub fn new(speed: f64) -> Self {
        Self {
            speed,
            state: 0,
            see_time: 0,
            attack_delay: 0,
            update_path_delay: 0,
        }
    }
}

/// `attackRadius` 8 у разбойника, в квадрате.
const CROSSBOW_RADIUS_SQR: f64 = 8.0 * 8.0;
/// `CrossbowItem.getChargeDuration` без «быстрой перезарядки».
const CROSSBOW_CHARGE: i32 = 25;

/// `attackRadius` 15 у скелета, в квадрате.
const BOW_RADIUS_SQR: f32 = 15.0 * 15.0;

/// `BowItem.getPowerForTime`.
pub fn bow_power(ticks: i32) -> f32 {
    let f = ticks as f32 / 20.0;
    ((f * f + f * 2.0) / 3.0).min(1.0)
}

/// `AbstractSkeleton.reassessWeaponGoal`: пауза между выстрелами.
pub fn bow_interval(difficulty: u8) -> i32 {
    if difficulty == 3 { 20 } else { 40 }
}

/// `Mob.lookAt(entity, yMax, xMax)`: поворот тела сразу, без `LookControl`.
fn look_at(m: &mut Mob, p: &Prey, y_max: f32, x_max: f32) {
    let dx = p.pos[0] - m.pos[0];
    let dz = p.pos[2] - m.pos[2];
    let dy = p.eye()[1] - m.eye()[1];
    let d = (dx * dx + dz * dz).sqrt();
    let yaw = (path::atan2(dz, dx) * 57.2957763671875) as f32 - 90.0;
    let pitch = -(path::atan2(dy, d) * 57.2957763671875) as f32;
    m.pitch += degrees_difference(m.pitch, pitch).clamp(-x_max, x_max);
    m.yaw += degrees_difference(m.yaw, yaw).clamp(-y_max, y_max);
}

/// `getLightLevelDependentMagicValue` моба: яркость у глаз.
fn mob_brightness(m: &Mob, c: &Ctx) -> f32 {
    let e = m.eye();
    c.info([
        e[0].floor() as i32,
        e[1].floor() as i32,
        e[2].floor() as i32,
    ])
    .brightness
}

/// Общее у `TargetGoal`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetState {
    /// `targetMob`.
    pub target_mob: Option<u128>,
    pub unseen: i32,
    pub unseen_memory: i32,
}

impl Default for TargetState {
    fn default() -> Self {
        Self {
            target_mob: None,
            unseen: 0,
            unseen_memory: 60,
        }
    }
}

impl Goal {
    pub fn flags(&self) -> u8 {
        match self {
            Goal::Float => JUMP,
            Goal::Spellcast => MOVE | LOOK,
            Goal::Panic { .. } | Goal::Stroll { .. } | Goal::SilverfishMerge { .. } => MOVE,
            Goal::Breed { .. } | Goal::Tempt { .. } | Goal::Melee(_) => MOVE | LOOK,
            Goal::FollowParent { .. } => 0,
            Goal::FollowOwner { .. } => MOVE | LOOK,
            Goal::LookAtPlayer { .. } => LOOK,
            Goal::LookAround { .. } => MOVE | LOOK,
            Goal::EatBlock { .. } => MOVE | LOOK | JUMP,
            Goal::FoxEatBerries { .. } => MOVE | JUMP,
            Goal::RabbitRaidGarden { .. } => MOVE | JUMP,
            Goal::FoxSearchForItems { .. } => MOVE,
            Goal::BreakDoor(_) => 0,
            Goal::NearestPlayer { .. }
            | Goal::HurtBy { .. }
            | Goal::NearestPrey { .. }
            | Goal::NearestOfKind { .. }
            | Goal::HuntHoglin { .. }
            | Goal::DefendTrusted { .. }
            | Goal::TraderDefend { .. }
            | Goal::PhantomTarget { .. } => TARGET,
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
            | Goal::StriderLava { .. } => MOVE,
            Goal::OcelotAttack { .. }
            | Goal::GoatRam { .. }
            | Goal::GoatLongJump { .. }
            | Goal::PandaIdle { .. }
            | Goal::FrogTongue { .. }
            | Goal::SnifferDig { .. }
            | Goal::TurtleLayEgg { .. }
            | Goal::TurtleGoWater { .. }
            | Goal::TurtleGoHome { .. }
            | Goal::TurtleTravel { .. } => MOVE | LOOK,
            Goal::RangedBow(_) | Goal::RangedCrossbow(_) | Goal::LlamaSpit { .. } => MOVE | LOOK,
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

    pub fn every_tick(&self) -> bool {
        matches!(
            self,
            Goal::Float
                | Goal::LookAround { .. }
                | Goal::Melee(_)
                | Goal::OcelotAttack { .. }
                | Goal::GoatRam { .. }
                | Goal::GoatLongJump { .. }
                | Goal::AllayPickup { .. }
                | Goal::AllayDeliver { .. }
                | Goal::AllayFollow { .. }
                | Goal::RandomStand { .. }
                | Goal::PandaIdle { .. }
                | Goal::PandaSneeze
                | Goal::FrogTongue { .. }
                | Goal::SnifferDig { .. }
                | Goal::TurtleLayEgg { .. }
                | Goal::FoxEatBerries { .. }
                | Goal::RabbitRaidGarden { .. }
                | Goal::Swell { .. }
                | Goal::RangedBow(_)
                | Goal::RangedCrossbow(_)
                | Goal::LlamaSpit { .. }
                | Goal::HoldGround { .. }
                | Goal::CatSitOnBlock
                | Goal::CatLieOnBlock
                | Goal::CubeFloat
                | Goal::CubeAttack { .. }
                | Goal::BreakDoor(_)
                | Goal::Spellcast
        )
    }
}

/// `WrappedGoal`.
#[derive(Clone, Debug, PartialEq)]
pub struct Wrapped {
    pub priority: u8,
    pub running: bool,
    pub goal: Goal,
}

/// `GoalSelector`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selector {
    pub goals: Vec<Wrapped>,
    /// `lockedFlags` по битам флагов.
    locked: [Option<usize>; 4],
}

impl Selector {
    pub fn new(goals: Vec<(u8, Goal)>) -> Self {
        Self {
            goals: goals
                .into_iter()
                .map(|(priority, goal)| Wrapped {
                    priority,
                    running: false,
                    goal,
                })
                .collect(),
            locked: [None; 4],
        }
    }

    pub fn running(&self, f: impl Fn(&Goal) -> bool) -> bool {
        self.goals.iter().any(|g| g.running && f(&g.goal))
    }

    fn stop(&mut self, i: usize, m: &mut Mob, c: &mut Ctx) {
        if self.goals[i].running {
            self.goals[i].running = false;
            stop(&mut self.goals[i].goal, m, c);
        }
    }

    /// Остановить всё, что идёт: моба ведёт плагин.
    pub fn stop_all(&mut self, m: &mut Mob, c: &mut Ctx) {
        for i in 0..self.goals.len() {
            self.stop(i, m, c);
        }
        self.locked = [None; 4];
    }

    /// `GoalSelector.tick`: снять отпавшие, запустить подходящие, тикнуть.
    pub fn tick(&mut self, m: &mut Mob, c: &mut Ctx) {
        for i in 0..self.goals.len() {
            if self.goals[i].running && !can_continue(&mut self.goals[i].goal, m, c) {
                self.stop(i, m, c);
            }
        }
        for slot in &mut self.locked {
            if slot.is_some_and(|i| !self.goals[i].running) {
                *slot = None;
            }
        }
        for i in 0..self.goals.len() {
            if self.goals[i].running {
                continue;
            }
            let flags = self.goals[i].goal.flags();
            let priority = self.goals[i].priority;
            // `goalCanBeReplacedForAllFlags`: у всех целей прерываемо.
            let free = (0..4)
                .filter(|b| flags & (1 << b) != 0)
                .all(|b| self.locked[b].is_none_or(|j| priority < self.goals[j].priority));
            if !free || !can_use(&mut self.goals[i].goal, m, c) {
                continue;
            }
            for b in 0..4 {
                if flags & (1 << b) != 0 {
                    if let Some(j) = self.locked[b] {
                        self.stop(j, m, c);
                    }
                    self.locked[b] = Some(i);
                }
            }
            self.goals[i].running = true;
            start(&mut self.goals[i].goal, m, c);
        }
        self.tick_running(true, m, c);
    }

    /// `tickRunningGoals`.
    pub fn tick_running(&mut self, all: bool, m: &mut Mob, c: &mut Ctx) {
        for g in &mut self.goals {
            if g.running && (all || g.goal.every_tick()) {
                tick(&mut g.goal, m, c);
            }
        }
    }
}

/// Всё, что цели читают из мира за тик.
pub struct Ctx<'c, 'a, 's, 'r, 'e> {
    pub w: &'c World<'a, 's, 'r>,
    pub s: &'c mut Senses<'e>,
}

impl Ctx<'_, '_, '_, '_, '_> {
    fn next_float(&mut self) -> f32 {
        (self.s.rand)() as f32
    }

    fn next_double(&mut self) -> f64 {
        (self.s.rand)()
    }

    fn next_int(&mut self, n: i32) -> i32 {
        if n <= 0 {
            return 0;
        }
        (((self.s.rand)() * f64::from(n)) as i32).min(n - 1)
    }

    fn player(&self, uuid: u128) -> Option<Prey> {
        self.s.players.iter().find(|p| p.uuid == uuid).copied()
    }

    fn prey(&self, uuid: u128) -> Option<Prey> {
        self.s
            .prey
            .iter()
            .chain(self.s.trusted_hurts.iter().map(|h| &h.attacker))
            .find(|p| p.uuid == uuid)
            .copied()
    }

    fn kin(&self, id: i32) -> Option<Kin> {
        self.s.kin.iter().find(|k| k.id == id).copied()
    }

    fn info(&self, p: [i32; 3]) -> CellInfo {
        self.w.info.map_or_else(CellInfo::default, |f| f(p))
    }

    /// `Mob.hasLineOfSight`: от глаз до глаз.
    fn sees(&self, m: &Mob, p: &Prey) -> bool {
        if m.species == Species::Ravager && (m.ravager_stun_tick > 0 || m.ravager_roar_tick > 0) {
            return false;
        }
        (self.s.sight)(m.eye(), p.eye())
    }
}

/// `navigation.moveTo(x, y, z | entity, reach, speed)`.
pub fn move_to(m: &mut Mob, c: &mut Ctx, to: [f64; 3], reach: i32, speed: f64) -> bool {
    let water = super::in_water(m, c.w);
    let walk = super::walker(m, c.w, c.s.difficulty, water);
    let found = m.nav.path_to(c.w, &walk, to, reach, m.follow_range());
    m.nav.move_to(c.w, &walk, found, speed)
}

/// `DoorInteractGoal`: расстояние по горизонтали до центра двери.
fn door_flat_dist2(pos: [f64; 3], door: [i32; 3]) -> f64 {
    let dx = pos[0] - (f64::from(door[0]) + 0.5);
    let dz = pos[2] - (f64::from(door[2]) + 0.5);
    dx * dx + dz * dz
}

/// `doorPos.closerToCenterThan(mob.position(), 2.0)`.
fn door_close(pos: [f64; 3], door: [i32; 3]) -> bool {
    let dx = pos[0] - (f64::from(door[0]) + 0.5);
    let dy = pos[1] - (f64::from(door[1]) + 0.5);
    let dz = pos[2] - (f64::from(door[2]) + 0.5);
    dx * dx + dy * dy + dz * dz < 4.0
}

/// `DoorBlock.isWoodenDoor` для закрытой двери: тип клетки пути.
fn wooden_door_closed(w: &World, p: [i32; 3]) -> bool {
    path::cell(w, p).kind == path::PathType::DoorWoodClosed
}

fn door_open(w: &World, p: [i32; 3]) -> bool {
    path::cell(w, p).kind == path::PathType::DoorOpen
}

/// `BreakDoorGoal.canUse`/`DoorInteractGoal.canUse`.
fn break_door_can_use(g: &mut BreakDoor, m: &Mob, c: &Ctx) -> bool {
    if !m.can_break_doors || c.s.difficulty != 3 || !c.s.mob_griefing || !m.horizontal_collision {
        return false;
    }
    let Some(path) = m.nav.path.as_ref().filter(|p| !p.is_done()) else {
        return false;
    };
    g.door = None;
    for node in path.nodes.iter().take(path.next + 2) {
        let n = node.0;
        // Ванильный `DoorInteractGoal` берёт блок над узлом пути.
        let door = [n[0], n[1] + 1, n[2]];
        if door_flat_dist2(m.pos, door) > 2.25 || !wooden_door_closed(c.w, door) {
            continue;
        }
        g.door = Some(door);
        return true;
    }
    // `blockPosition().above()`.
    let b = m.pos.map(|v| v.floor() as i32);
    let door = [b[0], b[1] + 1, b[2]];
    if wooden_door_closed(c.w, door) {
        g.door = Some(door);
        return true;
    }
    false
}

// --- Случайные точки (`RandomPos`, `DefaultRandomPos`, `LandRandomPos`) ----

/// `getWalkTargetValue`.
fn walk_value(m: &Mob, c: &Ctx, p: [i32; 3]) -> f64 {
    let info = c.info(p);
    if m.species == Species::Turtle && !m.turtle_has_egg && info.water {
        return 10.0;
    }
    if m.species == Species::Turtle && info.sand_below {
        return 10.0;
    }
    // `Silverfish.getWalkTargetValue`: блок-хозяин под точкой притягивает.
    if m.species == Species::Silverfish && c.info([p[0], p[1] - 1, p[2]]).silverfish_host {
        return 10.0;
    }
    if m.species.is_animal() {
        if c.info([p[0], p[1] - 1, p[2]]).grass_block {
            10.0
        } else {
            f64::from(info.brightness - 0.5)
        }
    } else if m.species.is_monster() {
        f64::from(-(info.brightness - 0.5))
    } else {
        0.0
    }
}

/// `Fox.FoxEatBerriesGoal.isValidTarget`: спелый куст (`age >= 2`) или
/// светящиеся ягоды на пещерной лиане.
fn berry_valid(c: &Ctx, p: [i32; 3]) -> bool {
    let info = c.info(p);
    info.sweet_berry_age.is_some_and(|age| age >= 2) || info.glow_berries
}

/// `MoveToBlockGoal.findNearestBlock`: ближайшее кольцо вокруг моба, сначала
/// `y - 1`, затем `y` (у лисы `searchRange = 12`, `verticalSearchRange = 1`).
fn find_berry(m: &Mob, c: &Ctx, search: i32, vertical: i32) -> Option<[i32; 3]> {
    let base = m.pos.map(|v| v.floor() as i32);
    for vy in 0..=vertical {
        let y = base[1] + vy - 1;
        for radius in 0..=search {
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    if dx.abs().max(dz.abs()) != radius {
                        continue;
                    }
                    let p = [base[0] + dx, y, base[2] + dz];
                    if berry_valid(c, p) {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

/// `Fox.canMove`: не спит, не сидит и не лежит лицом вниз.
fn fox_can_move(m: &Mob) -> bool {
    !m.fox_flag(super::FOX_SLEEPING)
        && !m.fox_flag(super::FOX_SITTING)
        && !m.fox_flag(super::FOX_FACEPLANTED)
}

/// `Fox.FoxSearchForItemsGoal.canUse`: предмет без задержки подбора в кубе
/// `boundingBox.inflate(8, 8, 8)`.
fn fox_item_target(m: &Mob, c: &Ctx) -> Option<i32> {
    c.s.items
        .iter()
        .filter(|i| i.pickup_delay == 0)
        .filter(|i| {
            (i.pos[0] - m.pos[0]).abs() <= 8.0
                && (i.pos[1] - m.pos[1]).abs() <= 8.0
                && (i.pos[2] - m.pos[2]).abs() <= 8.0
        })
        .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
        .map(|i| i.id)
}

/// `Rabbit.RaidGardenGoal.isValidTarget`: морковь максимального возраста.
fn find_carrot(m: &Mob, c: &Ctx, search: i32, vertical: i32) -> Option<[i32; 3]> {
    let base = m.pos.map(|v| v.floor() as i32);
    for vy in 0..=vertical {
        let y = base[1] + vy - 1;
        for radius in 0..=search {
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    if dx.abs().max(dz.abs()) != radius {
                        continue;
                    }
                    let p = [base[0] + dx, y, base[2] + dz];
                    if c.info(p).carrot_age == Some(7) {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

/// `BlockPos.closerToCenterThan(pos, d)`.
fn closer_to_block(pos: [f64; 3], p: [i32; 3], d: f64) -> bool {
    let dx = pos[0] - (f64::from(p[0]) + 0.5);
    let dy = pos[1] - (f64::from(p[1]) + 0.5);
    let dz = pos[2] - (f64::from(p[2]) + 0.5);
    dx * dx + dy * dy + dz * dz < d * d
}

/// `BlockPos.closerToCenterThan(mob.position(), 2.0)` для `blockPos.above()`.
fn closer_to_above(pos: [f64; 3], p: [i32; 3], d: f64) -> bool {
    let dx = pos[0] - (f64::from(p[0]) + 0.5);
    let dy = pos[1] - (f64::from(p[1]) + 1.5);
    let dz = pos[2] - (f64::from(p[2]) + 0.5);
    dx * dx + dy * dy + dz * dz < d * d
}

/// `Fox.FoxEatBerriesGoal.pickSweetBerries`/`pickGlowBerry`.
fn eat_berries(m: &mut Mob, c: &mut Ctx, p: [i32; 3]) {
    let info = c.info(p);
    if let Some(age) = info.sweet_berry_age {
        let mut count = 1 + c.next_int(2) + i32::from(age == 3);
        let mouth = m.equipment[0].is_none();
        if mouth {
            count -= 1;
        }
        m.out.push(Out::FoxEatBerries {
            pos: p,
            glow: false,
            count,
            mouth,
        });
    } else if info.glow_berries {
        m.out.push(Out::FoxEatBerries {
            pos: p,
            glow: true,
            count: 1,
            mouth: false,
        });
    }
}

/// `RandomPos.generateRandomDirection`.
fn random_dir(c: &mut Ctx, h: i32, v: i32) -> [i32; 3] {
    let x = c.next_int(2 * h + 1) - h;
    let y = c.next_int(2 * v + 1) - v;
    let z = c.next_int(2 * h + 1) - h;
    [x, y, z]
}

/// `RandomPos.generateRandomPosTowardDirection` без дома: `BlockPos.containing`.
fn toward(m: &Mob, d: [i32; 3]) -> [i32; 3] {
    [
        (f64::from(d[0]) + m.pos[0]).floor() as i32,
        (f64::from(d[1]) + m.pos[1]).floor() as i32,
        (f64::from(d[2]) + m.pos[2]).floor() as i32,
    ]
}

/// `GoalUtils.isOutsideLimits`.
fn outside(c: &Ctx, p: [i32; 3]) -> bool {
    p[1] < c.w.min_y || p[1] >= c.w.min_y + 384
}

/// `GroundPathNavigation.isStableDestination`: под точкой цельный блок.
fn stable(c: &Ctx, p: [i32; 3]) -> bool {
    super::full_block((c.w.shape)([p[0], p[1] - 1, p[2]]))
}

/// `GoalUtils.hasMalus`.
fn has_malus(m: &Mob, c: &Ctx, p: [i32; 3]) -> bool {
    let walk = super::walker(m, c.w, c.s.difficulty, false);
    walk.malus(path::type_static(c.w, &walk, p)) != 0.0
}

/// `RandomPos.generateRandomPos`: 10 попыток, лучшая по `getWalkTargetValue`.
fn generate(
    m: &Mob,
    c: &mut Ctx,
    mut next: impl FnMut(&Mob, &mut Ctx) -> Option<[i32; 3]>,
) -> Option<[f64; 3]> {
    let mut best = f64::NEG_INFINITY;
    let mut found = None;
    for _ in 0..10 {
        if let Some(p) = next(m, c) {
            let v = walk_value(m, c, p);
            if v > best {
                best = v;
                found = Some(p);
            }
        }
    }
    found.map(|p| {
        [
            f64::from(p[0]) + 0.5,
            f64::from(p[1]),
            f64::from(p[2]) + 0.5,
        ]
    })
}

/// `DefaultRandomPos.getPos`.
pub fn default_pos(m: &Mob, c: &mut Ctx, h: i32, v: i32) -> Option<[f64; 3]> {
    generate(m, c, |m, c| {
        let d = random_dir(c, h, v);
        let p = toward(m, d);
        (!outside(c, p) && stable(c, p) && !has_malus(m, c, p)).then_some(p)
    })
}

/// `DefaultRandomPos.getPosAway`: 10 случайных точек в секторе ±90° от
/// направления «прочь от угрозы», лучшая по `getWalkTargetValue`.
fn pos_away(m: &Mob, c: &mut Ctx, h: i32, v: i32, from: [f64; 3]) -> Option<[f64; 3]> {
    let dir = [m.pos[0] - from[0], m.pos[2] - from[2]];
    generate(m, c, |m, c| {
        // `RandomPos.generateRandomDirectionWithinRadians(rand, 0, h, 0, v,
        // dir.x, dir.z, PI / 2)`.
        let theta = path::atan2(dir[1], dir[0]) - std::f64::consts::FRAC_PI_2;
        let theta = theta + (c.next_double() * 2.0 - 1.0) * std::f64::consts::FRAC_PI_2;
        let dist = c.next_double().sqrt() * f64::from(h) * std::f64::consts::SQRT_2;
        let dx = -dist * theta.sin();
        let dz = dist * theta.cos();
        if dx.abs() > f64::from(h) || dz.abs() > f64::from(h) {
            return None;
        }
        let y = c.next_int(2 * v + 1) - v;
        let p = toward(m, [dx.floor() as i32, y, dz.floor() as i32]);
        (!outside(c, p) && stable(c, p) && !has_malus(m, c, p)).then_some(p)
    })
}

/// `DefaultRandomPos.getPosTowards`: 10 точек в ±h/v в секторе ±max_xz
/// радиан от направления к точке; лучшая по `getWalkTargetValue`.
fn pos_towards(
    m: &Mob,
    c: &mut Ctx,
    h: i32,
    v: i32,
    towards: [f64; 3],
    max_xz_radians_from_dir: f64,
) -> Option<[f64; 3]> {
    let dir = [
        towards[0] - m.pos[0],
        towards[1] - m.pos[1],
        towards[2] - m.pos[2],
    ];
    generate(m, c, |m, c| {
        let y_radians_center = dir[2].atan2(dir[0]) - std::f64::consts::FRAC_PI_2;
        let y_radians = (2.0 * c.next_double() - 1.0) * max_xz_radians_from_dir + y_radians_center;
        let dist = c.next_double().sqrt() * f64::from(h) * std::f64::consts::SQRT_2;
        let xt = -dist * y_radians.sin();
        let zt = dist * y_radians.cos();
        if xt.abs() > f64::from(h) || zt.abs() > f64::from(h) {
            return None;
        }
        let yt = c.next_int(2 * v + 1) - v;
        let p = toward(m, [xt.floor() as i32, yt, zt.floor() as i32]);
        (!outside(c, p) && stable(c, p) && !has_malus(m, c, p)).then_some(p)
    })
}

/// `LandRandomPos.getPos`.
pub fn land_pos(m: &Mob, c: &mut Ctx, h: i32, v: i32) -> Option<[f64; 3]> {
    generate(m, c, |m, c| {
        let d = random_dir(c, h, v);
        let mut p = toward(m, d);
        if outside(c, p) || !stable(c, p) {
            return None;
        }
        // `RandomPos.moveUpOutOfSolid`.
        let max = c.w.min_y + 383;
        while p[1] <= max && path::cell(c.w, p).has(path::Cell::SOLID) {
            p[1] += 1;
        }
        (!(c.w.water)(p) && !has_malus(m, c, p)).then_some(p)
    })
}

/// `BehaviorUtils.getRandomSwimmablePos`: `DefaultRandomPos.getPos` до 10 раз,
/// пока точка не окажется в воде (`WaterBoundPathNavigation.isStableDestination`
/// — блок не цельный).
pub fn swim_pos(m: &Mob, c: &mut Ctx, h: i32, v: i32) -> Option<[f64; 3]> {
    for _ in 0..10 {
        let p = generate(m, c, |m, c| {
            let d = random_dir(c, h, v);
            let p = toward(m, d);
            (!outside(c, p) && !path::cell(c.w, p).has(path::Cell::SOLID)).then_some(p)
        });
        if let Some(p) = p {
            let at = [
                p[0].floor() as i32,
                p[1].floor() as i32,
                p[2].floor() as i32,
            ];
            if (c.w.water)(at) {
                return Some(p);
            }
        }
    }
    None
}

// --- Сами цели ------------------------------------------------------------

/// `isInFluidDeeperThan(WATER, getFluidJumpThreshold)`.
pub fn deep_water(m: &Mob, w: &World) -> bool {
    let threshold = if m.eye_height() < 0.4 { 0.0 } else { 0.4 };
    (w.water)([
        m.pos[0].floor() as i32,
        (m.pos[1] + threshold).floor() as i32,
        m.pos[2].floor() as i32,
    ])
}

/// `PanicGoal.shouldPanic`: урон из `panic_causes` за последние 40 тиков.
fn should_panic(m: &Mob) -> bool {
    m.last_damage_source
        .is_some_and(|(stamp, panic)| panic && m.tick_count.wrapping_sub(stamp) <= 40)
}

/// `TargetingConditions.forCombat` к цели: в дальности (от ног моба) и
/// виден, если надо.
fn combat_ok(m: &Mob, c: &Ctx, p: &Prey, range: f64, see: bool) -> bool {
    dist2(p.pos, m.pos) <= range.max(2.0) * range.max(2.0) && (!see || c.sees(m, p))
}

/// `Shulker.ShulkerNearestAttackGoal.getTargetSearchArea` и
/// `ShulkerDefenseAttackGoal.getTargetSearchArea`: коробка поиска вытянута
/// вдоль оси крепления, а поперёк неё — не дальше 4 блоков.
fn shulker_axis_area(m: &Mob, p: &Prey) -> bool {
    let (w, h) = m.size();
    let half_w = w / 2.0 + 0.3;
    let half_h = h / 2.0 + 0.9;
    let dx = (p.pos[0] - m.pos[0]).abs();
    let dy = ((p.pos[1] + 0.9) - (m.pos[1] + h / 2.0)).abs();
    let dz = (p.pos[2] - m.pos[2]).abs();
    let range = m.follow_range();
    // `DATA_ATTACH_FACE_ID`: 2/3 — север/юг (ось Z), 4/5 — запад/восток (X),
    // 0/1 — низ/верх (Y).
    let (ix, iy, iz) = match m.shulker_attach {
        4 | 5 => (4.0, range, range),
        2 | 3 => (range, range, 4.0),
        _ => (range, 4.0, range),
    };
    dx <= ix + half_w && dz <= iz + half_w && dy <= iy + half_h
}

fn mob_has_team(c: &Ctx) -> bool {
    c.s.team.is_some_and(|t| t.has_team())
}

fn mob_allied(c: &Ctx, uuid: u128) -> bool {
    c.s.team.is_some_and(|t| t.allied(uuid))
}

/// `LlamaFollowCaravanGoal.firstIsLeashed`: голова каравана или её голова
/// (до восьми звеньев) держит поводок.
fn first_is_leashed(c: &Ctx, llama: i32, depth: i32) -> bool {
    if depth > 8 {
        return false;
    }
    let Some(k) = c.kin(llama) else {
        return false;
    };
    let Some(head) = k.caravan_head else {
        return false;
    };
    let Some(h) = c.kin(head) else {
        return false;
    };
    h.leashed || first_is_leashed(c, head, depth + 1)
}

/// `Level.getEntities(this, getBoundingBox().inflate(9, 4, 9))` для ламы.
fn caravan_near(m: &Mob, k: &Kin) -> bool {
    let (w, h) = m.size();
    let (kw, kh) = k.species.size();
    let (kw, kh) = if k.age < 0 {
        (kw * 0.5, kh * 0.5)
    } else {
        (kw, kh)
    };
    (k.pos[0] - m.pos[0]).abs() <= 9.0 + (w + kw) / 2.0
        && (k.pos[2] - m.pos[2]).abs() <= 9.0 + (w + kw) / 2.0
        && k.pos[1] + kh >= m.pos[1] - 4.0
        && k.pos[1] <= m.pos[1] + h + 4.0
}

/// `GoatAi.TIME_BETWEEN_RAMS` / `TIME_BETWEEN_RAMS_SCREAMER`.
fn goat_ram_cooldown(m: &Mob, c: &mut Ctx) -> i32 {
    if m.goat_screaming {
        100 + c.next_int(201)
    } else {
        600 + c.next_int(5401)
    }
}

/// `TargetGoal.canContinueToUse`.
fn target_prey(m: &Mob, c: &Ctx, uuid: u128) -> Option<Prey> {
    c.prey(uuid).or_else(|| {
        let player_ok = match m.species {
            Species::Llama | Species::TraderLlama => true,
            Species::IronGolem => !m.player_created,
            _ => false,
        };
        player_ok.then(|| c.player(uuid)).flatten()
    })
}

fn target_continue(tg: &mut TargetState, must_see: bool, m: &mut Mob, c: &mut Ctx) -> bool {
    let Some(uuid) = m.target.or(tg.target_mob) else {
        return false;
    };
    // `canAttack`: игрок жив и не в творческом.
    let Some(p) = target_prey(m, c, uuid) else {
        return false;
    };
    let range = m.follow_range();
    if dist2(m.pos, p.pos) > range * range {
        return false;
    }
    if m.species == Species::Ghast && (p.pos[1] - m.pos[1]).abs() > 4.0 {
        return false;
    }
    if matches!(m.species, Species::Guardian | Species::ElderGuardian) && dist2(m.pos, p.pos) <= 9.0
    {
        return false;
    }
    if m.species == Species::Shulker && dist2(m.pos, p.pos) >= 400.0 {
        return false;
    }
    // `ShulkerDefenseAttackGoal`: цель только из чужой команды и только
    // пока у шалкера есть команда (`TargetGoal.canContinueToUse`).
    if m.species == Species::Shulker
        && p.kind == PreyKind::Enemy
        && (!mob_has_team(c) || mob_allied(c, p.uuid))
    {
        return false;
    }
    if must_see {
        if c.sees(m, &p) {
            tg.unseen = 0;
        } else {
            tg.unseen += 1;
            if tg.unseen > reduced(tg.unseen_memory) {
                return false;
            }
        }
    }
    m.target = Some(uuid);
    true
}

/// `Allay.getLikedPlayer` + услышанный блок нот: ближайшая цель доставки.
/// Блок нот важнее игрока и живёт `ALLAY_NOTE_TICKS` тиков.
fn allay_liked_target(m: &Mob, c: &Ctx) -> Option<[f64; 3]> {
    let liked = m.allay_liked?;
    c.s.players
        .iter()
        .find(|p| p.uuid == liked && dist2(p.pos, m.pos) <= 64.0 * 64.0)
        .map(|p| p.pos)
}

fn allay_target(m: &Mob, c: &Ctx) -> Option<[f64; 3]> {
    if let Some(pos) = m.allay_note_block
        && i64::from(m.tick_count) < i64::from(m.allay_note_block_until)
    {
        // `BlockPosTracker(noteBlock.above())`: центр пространства над блоком.
        let target = [
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]) + 1.0,
            f64::from(pos[2]) + 0.5,
        ];
        if dist2(target, m.pos) <= super::ALLAY_NOTE_DISTANCE_SQ {
            return Some(target);
        }
    }
    allay_liked_target(m, c)
}

/// `Level.isEmptyBlock`: в клетке воздух (или пустая форма без `info`).
fn phantom_empty_block(c: &Ctx, p: [i32; 3]) -> bool {
    if c.w.info.is_some() {
        c.info(p).air
    } else {
        (c.w.shape)(p).is_empty()
    }
}

/// `Level.getHeightmapPos(MOTION_BLOCKING, p)`: верхний блок/вода и позиция
/// над ним. Без `info` (тесты без рельефа) возвращает исходную точку.
fn phantom_heightmap_pos(c: &Ctx, p: [i32; 3]) -> [i32; 3] {
    if let Some(info) = c.w.info {
        let mut y = c.w.min_y + 383;
        while y >= c.w.min_y {
            let cell = info([p[0], y, p[2]]);
            if !cell.sky || cell.water {
                return [p[0], y + 1, p[2]];
            }
            y -= 1;
        }
    }
    p
}

/// `Phantom.PhantomAttackStrategyGoal.setAnchorAboveTarget`.
fn phantom_set_anchor_above_target(m: &mut Mob, c: &mut Ctx) {
    if m.phantom_anchor.is_none() {
        return;
    }
    let Some(p) = m.target.and_then(|t| target_prey(m, c, t)) else {
        return;
    };
    let base = p.pos.map(|v| v.floor() as i32);
    let sea = c.info(base).sea_level;
    let mut y = base[1] + 20 + c.next_int(20);
    if y < sea {
        y = sea + 1;
    }
    m.phantom_anchor = Some([base[0], y, base[2]]);
}

/// `Phantom.PhantomCircleAroundAnchorGoal.selectNext`.
fn phantom_circle_select_next(
    m: &mut Mob,
    angle: &mut f32,
    distance: f32,
    height: f32,
    clockwise: f32,
) {
    if m.phantom_anchor.is_none() {
        m.phantom_anchor = Some(m.pos.map(|v| v.floor() as i32));
    }
    // 15° = `Math.PI / 12`.
    *angle += clockwise * 0.261_799_4;
    if let Some(a) = m.phantom_anchor {
        let cos = chunkwake_worldgen::carver::cos(f64::from(*angle));
        let sin = chunkwake_worldgen::carver::sin(f64::from(*angle));
        m.phantom_move_target = [
            f64::from(a[0]) + f64::from(distance * cos),
            f64::from(a[1]) + f64::from(-4.0 + height),
            f64::from(a[2]) + f64::from(distance * sin),
        ];
    }
}

/// `Phantom.PhantomMoveTargetGoal.touchingTarget`: точка ближе 2 блоков.
fn phantom_touching_target(m: &Mob) -> bool {
    dist2(m.phantom_move_target, m.pos) < 4.0
}

/// `LivingEntity.wasHurtRecently`: `hurtTime > 0` (10 тиков после урона).
fn was_hurt_recently(m: &Mob) -> bool {
    m.last_damage_source
        .is_some_and(|(stamp, _)| m.tick_count.wrapping_sub(stamp) <= 10)
}

fn can_use(g: &mut Goal, m: &mut Mob, c: &mut Ctx) -> bool {
    match g {
        Goal::Float => deep_water(m, c.w),
        Goal::Spellcast => m.spell_cast > 0,
        Goal::Panic { to, .. } => {
            if !should_panic(m) {
                return false;
            }
            match default_pos(m, c, 5, 4) {
                Some(p) => {
                    *to = p;
                    true
                }
                None => false,
            }
        }
        Goal::Breed { partner, .. } => {
            if m.love <= 0 {
                return false;
            }
            // `getFreePartner`: влюблённый того же вида в 8 блоках, не в панике.
            let me = c.s.entity_id;
            *partner =
                c.s.kin
                    .iter()
                    .filter(|k| {
                        k.id != me
                            && k.species == m.species
                            && k.in_love
                            && !k.panicking
                            && dist2(k.pos, m.pos) <= 64.0
                            && (k.pos[0] - m.pos[0]).abs() <= 8.0 + m.size().0
                            && (k.pos[1] - m.pos[1]).abs() <= 8.0 + m.size().1
                            && (k.pos[2] - m.pos[2]).abs() <= 8.0 + m.size().0
                    })
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
                    .map(|k| k.id);
            partner.is_some()
        }
        Goal::Tempt {
            calm_down, player, ..
        } => {
            // `CatTemptGoal.canUse`: только неприрученная кошка.
            if m.species == Species::Cat && m.tamed {
                return false;
            }
            if *calm_down > 0 {
                *calm_down -= 1;
                return false;
            }
            // Атрибут `tempt_range` — 10.
            *player =
                c.s.tempters
                    .iter()
                    .filter(|p| dist2(p.pos, m.pos) <= 100.0)
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
                    .copied();
            player.is_some()
        }
        Goal::FollowParent { parent, .. } => {
            if m.age >= 0 {
                return false;
            }
            let (w, h) = m.size();
            let near =
                c.s.kin
                    .iter()
                    .filter(|k| {
                        k.species == m.species
                            && k.age >= 0
                            && (k.pos[0] - m.pos[0]).abs() <= 8.0 + w
                            && (k.pos[1] - m.pos[1]).abs() <= 4.0 + h
                            && (k.pos[2] - m.pos[2]).abs() <= 8.0 + w
                    })
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)));
            match near {
                Some(k) if dist2(k.pos, m.pos) >= 9.0 => {
                    *parent = Some(k.id);
                    true
                }
                _ => false,
            }
        }
        Goal::FollowOwner { .. } => {
            if !m.tamed || m.sitting {
                return false;
            }
            m.owner
                .and_then(|o| c.player(o))
                .is_some_and(|p| dist2(m.pos, p.pos) >= 100.0)
        }
        Goal::Stroll {
            interval,
            avoid_water,
            swim,
            to,
            ..
        } => {
            // `CopperGolemAi`: `RunOne(WALK_TARGET absent && cooldown present)`
            // — прогулка только во время памяти кулдауна и без активного пути.
            if m.species == Species::CopperGolem
                && (m.transport_cooldown.is_none() || !m.nav.is_done())
            {
                return false;
            }
            if m.no_action >= 100 {
                return false;
            }
            if c.next_int(reduced(*interval)) != 0 {
                return false;
            }
            let (h, v) = if m.species == Species::CopperGolem {
                (2, 2)
            } else {
                (10, 7)
            };
            let p = if *swim {
                swim_pos(m, c, h, v)
            } else if *avoid_water {
                if super::in_water(m, c.w) {
                    land_pos(m, c, h + 5, v)
                } else if c.next_float() >= 0.001 {
                    land_pos(m, c, h, v)
                } else {
                    default_pos(m, c, h, v)
                }
            } else {
                default_pos(m, c, h, v)
            };
            match p {
                Some(p) => {
                    *to = p;
                    true
                }
                None => false,
            }
        }
        // `Silverfish.SilverfishMergeWithStoneGoal.canUse`: без цели и при
        // законченной навигации шанс спрятаться в соседний блок-хозяин;
        // иначе — обычный `RandomStrollGoal` с интервалом 10.
        Goal::SilverfishMerge { pos, to } => {
            if m.target.is_some() || !m.nav.is_done() {
                *pos = None;
                return false;
            }
            let base = [
                m.pos[0].floor() as i32,
                (m.pos[1] + 0.5).floor() as i32,
                m.pos[2].floor() as i32,
            ];
            if c.s.mob_griefing && c.next_int(reduced(10)) == 0 {
                let dirs: [[i32; 3]; 6] = [
                    [0, -1, 0],
                    [0, 1, 0],
                    [0, 0, -1],
                    [0, 0, 1],
                    [-1, 0, 0],
                    [1, 0, 0],
                ];
                let dir = dirs[c.next_int(6) as usize];
                let p = [base[0] + dir[0], base[1] + dir[1], base[2] + dir[2]];
                if c.info(p).silverfish_host {
                    *pos = Some(p);
                    *to = [0.0; 3];
                    return true;
                }
            }
            *pos = None;
            if m.no_action >= 100 || c.next_int(reduced(10)) != 0 {
                return false;
            }
            let Some(p) = default_pos(m, c, 10, 7) else {
                return false;
            };
            *to = p;
            true
        }
        Goal::LookAtPlayer { range, at, .. } => {
            // `CopperGolemAi`: взгляд на игрока не перекрывает транспорт.
            if m.species == Species::CopperGolem && m.transport_active() {
                return false;
            }
            if c.next_float() >= 0.02 {
                return false;
            }
            *at = if let Some(t) = m.target {
                Some(t)
            } else {
                // `getNearestPlayer(lookAtContext, x, eyeY, z)`: в дальности и на виду.
                let eye = m.eye();
                let r = range.max(2.0);
                c.s.players
                    .iter()
                    .filter(|p| dist2(p.pos, m.pos) <= r * r && c.sees(m, p))
                    .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
                    .map(|p| p.uuid)
            };
            at.is_some()
        }
        Goal::LookAround { .. } => c.next_float() < 0.02,
        Goal::EatBlock { .. } => {
            let chance = reduced(if m.is_baby() { 50 } else { 1000 });
            if c.next_int(chance) != 0 {
                return false;
            }
            let p = m.pos.map(|v| v.floor() as i32);
            c.info(p).short_grass || c.info([p[0], p[1] - 1, p[2]]).grass_block
        }
        // `RandomStandGoal.canUse`: только приручённая взрослая лошадь без
        // седла и всадника, не ест и не стоит; шанс 1/1000 за проход.
        Goal::RandomStand { time } => {
            if !matches!(
                m.species,
                Species::Horse
                    | Species::Donkey
                    | Species::Mule
                    | Species::SkeletonHorse
                    | Species::ZombieHorse
                    | Species::Llama
                    | Species::TraderLlama
            ) || !m.tamed
                || m.horse_saddle
                || m.ridden
                || m.is_baby()
                || m.horse_eating
                || m.horse_standing
            {
                return false;
            }
            if c.next_int(1000) != 0 {
                return false;
            }
            *time = 20 + c.next_int(20);
            true
        }
        // `MoveToBlockGoal.canUse`: поиск раз в 100–200 тиков.
        Goal::FoxEatBerries {
            target,
            wait,
            next_start,
            try_ticks,
            ..
        } => {
            if m.fox_flag(super::FOX_SLEEPING) {
                return false;
            }
            if *next_start > 0 {
                *next_start -= 1;
                return false;
            }
            *next_start = reduced(200 + c.next_int(200));
            let Some(p) = find_berry(m, c, 12, 1) else {
                return false;
            };
            *target = Some(p);
            *wait = 0;
            *try_ticks = 0;
            true
        }
        // `Fox.FoxSearchForItemsGoal.canUse`: пустая пасть, нет цели/обидчика,
        // можно двигаться и `nextInt(reducedTickDelay(10)) == 0`.
        Goal::FoxSearchForItems { target } => {
            if m.equipment[0].is_some()
                || m.target.is_some()
                || m.last_hurt_by.is_some()
                || !fox_can_move(m)
                || c.next_int(reduced(10)) != 0
            {
                return false;
            }
            let Some(item) = fox_item_target(m, c) else {
                return false;
            };
            *target = Some(item);
            true
        }
        // `Rabbit.RaidGardenGoal.canUse`: `mobGriefing`, пауза `nextStartTick`,
        // `wantsMoreFood` (`moreCarrotTicks <= 0`) и морковь `age=7`.
        Goal::RabbitRaidGarden {
            target,
            next_start,
            try_ticks,
            can_raid,
            ..
        } => {
            if !c.s.mob_griefing {
                return false;
            }
            if *next_start > 0 {
                *next_start -= 1;
                return false;
            }
            *next_start = reduced(200 + c.next_int(200));
            if m.more_carrot_ticks > 0 {
                return false;
            }
            let Some(p) = find_carrot(m, c, 16, 1) else {
                return false;
            };
            *target = Some(p);
            *try_ticks = 0;
            *can_raid = true;
            true
        }
        Goal::Melee(g) => {
            // `MeleeAttack` пиглина: не с арбалетом в руке и не детёнышем.
            if m.species == Species::Piglin && (super::holds_crossbow(m) || m.is_baby()) {
                return false;
            }
            // `IronGolem.canAttack`: созданный игроком голем не бьёт игроков.
            if m.species == Species::IronGolem
                && m.player_created
                && m.target.is_some_and(|t| c.player(t).is_some())
            {
                return false;
            }
            if i64::from(m.tick_count) - g.last_can_use < 20 {
                return false;
            }
            g.last_can_use = i64::from(m.tick_count);
            let Some(p) = m.target.and_then(|t| target_prey(m, c, t)) else {
                return false;
            };
            let water = super::in_water(m, c.w);
            let walk = super::walker(m, c.w, c.s.difficulty, water);
            g.path = m.nav.path_to(c.w, &walk, p.pos, 0, m.follow_range());
            g.path.is_some() || super::in_reach(m, &p)
        }
        Goal::NearestPlayer {
            interval,
            day_neutral,
            found,
            ..
        } => {
            // `ShulkerNearestAttackGoal.canUse`: на мирной сложности не цель.
            if m.species == Species::Shulker && c.s.difficulty == 0 {
                return false;
            }
            if *day_neutral && mob_brightness(m, c) >= 0.5 {
                return false;
            }
            if *interval > 0 && c.next_int(*interval) != 0 {
                return false;
            }
            let range = m.follow_range();
            let eye = m.eye();
            *found =
                c.s.prey
                    .iter()
                    // `NearestAttackableTargetGoal<Player>`: не защитная цель
                    // `ShulkerDefenseAttackGoal` (враждебные мобы).
                    .filter(|p| p.kind != PreyKind::Enemy)
                    // `Slime` и `Ghast`: цель не дальше 4 блоков по высоте.
                    .filter(|p| {
                        !matches!(m.species, Species::Slime | Species::Ghast)
                            || (p.pos[1] - m.pos[1]).abs() <= 4.0
                    })
                    // `GuardianAttackSelector`: не ближе трёх блоков.
                    .filter(|p| {
                        !matches!(m.species, Species::Guardian | Species::ElderGuardian)
                            || dist2(p.pos, m.pos) > 9.0
                    })
                    // `ShulkerNearestAttackGoal`: область поиска зависит от
                    // стороны крепления.
                    .filter(|p| m.species != Species::Shulker || shulker_axis_area(m, p))
                    // `NEAREST_TARGETABLE_PLAYER_NOT_WEARING_GOLD`: пиглин не
                    // трогает игрока в золотой броне, детёныш — никого.
                    .filter(|p| m.species != Species::Piglin || (!p.gold && !m.is_baby()))
                    .filter(|p| combat_ok(m, c, p, range, true))
                    .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
                    .map(|p| p.uuid);
            found.is_some()
        }
        Goal::HurtBy { timestamp, .. } => {
            let Some((attacker, stamp)) = m.last_hurt_by else {
                return false;
            };
            // `HURT_BY_TARGETING` без дальности и взгляда: лишь бы можно было бить.
            stamp != *timestamp && target_prey(m, c, attacker).is_some()
        }
        Goal::Swell { .. } => {
            m.swell_dir > 0
                || m.target
                    .and_then(|t| c.player(t))
                    .is_some_and(|p| dist2(m.pos, p.pos) < 9.0)
        }
        Goal::RangedBow(_) => m.target.is_some(),
        // `RangedAttackGoal.canUse`: цель жива и видна.
        Goal::LlamaSpit { .. } => {
            if m.species != Species::Llama && m.species != Species::TraderLlama {
                return false;
            }
            if m.is_baby() {
                return false;
            }
            let Some(t) = m.target else {
                return false;
            };
            let Some(p) = c.prey(t).or_else(|| c.player(t)) else {
                return false;
            };
            dist2(m.pos, p.pos) <= 400.0 && c.sees(m, &p)
        }
        // `LlamaFollowCaravanGoal.canUse`: непривязанная лама присоединяется
        // к хвосту каравана или к одинокой ламе на поводке. `joinCaravan`
        // в ванили вызывается прямо здесь, до проверки флагов.
        Goal::LlamaCaravan { .. } => {
            if !matches!(m.species, Species::Llama | Species::TraderLlama)
                || m.leash.is_some()
                || m.caravan_head.is_some()
            {
                return false;
            }
            let nearest = |tail: bool| -> Option<Kin> {
                c.s.kin
                    .iter()
                    .filter(|k| {
                        matches!(k.species, Species::Llama | Species::TraderLlama)
                            && caravan_near(m, k)
                            && if tail {
                                k.caravan_head.is_some() && !k.caravan_tail
                            } else {
                                k.leashed && !k.caravan_tail
                            }
                    })
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
                    .copied()
            };
            let Some(head) = nearest(true).or_else(|| nearest(false)) else {
                return false;
            };
            if dist2(m.pos, head.pos) < 4.0 {
                return false;
            }
            if !head.leashed && !first_is_leashed(c, head.id, 1) {
                return false;
            }
            m.caravan_head = Some(head.id);
            m.out.push(Out::LlamaJoinCaravan { head: head.id });
            true
        }
        // `isValidTarget && isHoldingCrossbow`: оружие в главной руке.
        Goal::RangedCrossbow(_) => m.target.is_some() && super::holds_crossbow(m),
        Goal::CatRelax => {
            m.species == Species::Cat
                && m.tamed
                && !m.sitting
                && m.cat_relax_target.is_some()
                && m.cat_relax_owner_pos.is_some()
        }
        Goal::CatSitOnBlock => {
            m.species == Species::Cat && m.tamed && !m.sitting && m.cat_sit_target.is_some()
        }
        Goal::CatLieOnBlock => {
            m.species == Species::Cat
                && m.tamed
                && !m.sitting
                && !m.cat_lying
                && m.cat_lie_target.is_some()
        }
        Goal::HoldGround { .. } => hold_ground_eligible(m, c.s.players),
        Goal::ObtainBanner { item } => {
            if cannot_pick_up_banner(m) {
                false
            } else if let Some(found) = ominous_banner_near(m, c) {
                *item = Some(found);
                true
            } else {
                false
            }
        }
        Goal::RaidPathfind { .. } => {
            m.species.is_raider() && m.target.is_none() && m.raider_raid_calling
        }
        Goal::RaidMoveVillage {
            poi,
            visited,
            stuck,
            ..
        } => raid_move_village_can_use(m, c, poi, visited, stuck),
        Goal::RaidCelebration => {
            m.species.is_raider() && m.alive() && m.target.is_none() && m.raider_raid_lost
        }
        Goal::Patrol { cooldown_until, .. } => patrol_can_use(m, *cooldown_until),
        // `RestrictSunGoal.canUse`: при светлом времени суток и пустом слоте
        // головы (шлем отменяет страх солнца).
        Goal::RestrictSun => c.s.bright_outside && m.equipment[5].is_none(),
        Goal::FleeSun { to, .. } => {
            if m.target.is_some() || !c.s.bright_outside || !m.on_fire || m.equipment[5].is_some() {
                return false;
            }
            let b = m.pos.map(|v| v.floor() as i32);
            if !c.info(b).sky {
                return false;
            }
            // `getHidePos`.
            for _ in 0..10 {
                let p = [
                    b[0] + c.next_int(20) - 10,
                    b[1] + c.next_int(6) - 3,
                    b[2] + c.next_int(20) - 10,
                ];
                if !c.info(p).sky && walk_value(m, c, p) < 0.0 {
                    *to = [
                        f64::from(p[0]) + 0.5,
                        f64::from(p[1]),
                        f64::from(p[2]) + 0.5,
                    ];
                    return true;
                }
            }
            false
        }
        // `Ocelot.reassessTrustingGoals`: без доверия игрок в 16 блоках
        // включает убегание (0.8 → спринт 1.33).
        Goal::AvoidPlayer {
            range, from, to, ..
        } => {
            let range = *range;
            if m.species == Species::Ocelot && m.ocelot_trusting {
                return false;
            }
            if m.species == Species::Cat && m.tamed {
                return false;
            }
            let Some(p) =
                c.s.players
                    .iter()
                    .filter(|p| m.species != Species::Fox || !m.fox_trusts(p.uuid))
                    .filter(|p| dist2(p.pos, m.pos) <= range * range)
                    .filter(|_| !(m.species == Species::Fox && m.fox_flag(super::FOX_DEFENDING)))
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
            else {
                return false;
            };
            *from = p.pos;
            let Some(pos) = pos_away(m, c, range as i32, 7, p.pos) else {
                return false;
            };
            // `AvoidEntityGoal.canUse`: новая точка должна быть дальше от
            // угрозы, чем сам моб.
            if dist2(p.pos, pos) < dist2(p.pos, m.pos) {
                return false;
            }
            *to = pos;
            true
        }
        // `AvoidEntityGoal<Wolf>` / `<PolarBear>`: прирученного волка лиса
        // не боится, а в стойке защиты (`FOX_DEFENDING`) не убегает ни от кого.
        Goal::AvoidKin {
            range,
            kind,
            from,
            to,
            ..
        } => {
            if m.species == Species::Fox && m.fox_flag(super::FOX_DEFENDING) {
                return false;
            }
            let species = match kind {
                AvoidKind::Wolf | AvoidKind::WolfAll => Species::Wolf,
                AvoidKind::PolarBear => Species::PolarBear,
                AvoidKind::Cat => Species::Cat,
                AvoidKind::Ocelot => Species::Ocelot,
                AvoidKind::Creaking => Species::Creaking,
                AvoidKind::Armadillo => Species::Armadillo,
            };
            let range = *range;
            let Some(k) =
                c.s.kin
                    .iter()
                    .filter(|k| k.species == species)
                    .filter(|k| *kind != AvoidKind::Wolf || !k.tamed)
                    .filter(|k| *kind != AvoidKind::Armadillo || !k.armadillo_scared)
                    .filter(|k| {
                        dist2(k.pos, m.pos) <= range * range && (k.pos[1] - m.pos[1]).abs() <= 3.0
                    })
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
            else {
                return false;
            };
            *from = k.pos;
            let Some(pos) = pos_away(m, c, range as i32, 7, k.pos) else {
                return false;
            };
            if dist2(k.pos, pos) < dist2(k.pos, m.pos) {
                return false;
            }
            *to = pos;
            true
        }
        // `OcelotAttackGoal.canUse`: цель уже выбрана.
        Goal::OcelotAttack { .. } => m.target.is_some(),
        // `GoatAi`: кулдаун 600–6000 (крикун 100–300), затем подготовка
        // 20 тиков и таран в радиусе 7 блоков.
        Goal::GoatRam {
            cooldown,
            target,
            prepare,
            ram,
        } => {
            if *cooldown < 0 {
                *cooldown = goat_ram_cooldown(m, c);
            }
            if *cooldown > 0 {
                *cooldown -= 1;
                return false;
            }
            let eye = m.eye();
            let Some(p) =
                c.s.prey
                    .iter()
                    .filter(|p| combat_ok(m, c, p, 7.0, true))
                    .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
            else {
                return false;
            };
            *target = Some(p.uuid);
            *prepare = 20;
            *ram = 0;
            true
        }
        // `GoatAi.LONG_JUMP`: раз в 600–6000 тиков, на земле и без цели.
        Goal::GoatLongJump { cooldown } => {
            if *cooldown < 0 {
                *cooldown = 600 + c.next_int(5401);
            }
            if *cooldown > 0 {
                *cooldown -= 1;
                return false;
            }
            m.on_ground && m.target.is_none() && m.love == 0 && !m.panicking()
        }
        // `StriderGoToLavaGoal`: лава в 8 блоках по горизонтали и 2 по вертикали,
        // над ней проходимая клетка (`isValidTarget`).
        Goal::StriderLava { target } => {
            if m.species != Species::Strider {
                return false;
            }
            let feet = m.pos.map(|v| v.floor() as i32);
            if path::cell(c.w, feet).kind == path::PathType::Lava {
                return false;
            }
            let mut best: Option<(i32, [i32; 3])> = None;
            for dx in -8..=8 {
                for dz in -8..=8 {
                    for dy in -2..=2 {
                        let p = [feet[0] + dx, feet[1] + dy, feet[2] + dz];
                        if path::cell(c.w, p).kind != path::PathType::Lava {
                            continue;
                        }
                        if !path::cell(c.w, [p[0], p[1] + 1, p[2]]).has(path::Cell::LAND) {
                            continue;
                        }
                        let d = dx * dx + dz * dz + dy * dy;
                        if best.is_none_or(|(bd, _)| d < bd) {
                            best = Some((d, p));
                        }
                    }
                }
            }
            let Some((_, p)) = best else {
                return false;
            };
            *target = Some(p);
            true
        }
        // `AllayAi.GoAndGiveItemsToTarget`: собранное сверх предмета в руке
        // несём к блоку нот или к игроку, давшему предмет.
        Goal::AllayDeliver { to } => {
            if m.species != Species::Allay || m.allay_dancing || m.allay_throw_cooldown > 0 {
                return false;
            }
            if !m.equipment[0].is_some_and(|s| s.count > 1) {
                return false;
            }
            let Some(target) = allay_target(m, c) else {
                return false;
            };
            *to = target;
            true
        }
        // `Allay`: ищет предмет того же вида, что держит, в 16 блоках.
        // `AllayAi.StayCloseToTarget`: подтягиваемся к `LikedPlayer`,
        // если он ушёл дальше 16 блоков.
        Goal::AllayFollow { to } => {
            if m.species != Species::Allay || m.allay_dancing {
                return false;
            }
            let Some(target) = allay_liked_target(m, c) else {
                return false;
            };
            if dist2(target, m.pos) <= 16.0 * 16.0 {
                return false;
            }
            *to = target;
            true
        }
        Goal::AllayPickup { target, to } => {
            if m.species != Species::Allay
                || m.allay_dancing
                || m.allay_throw_cooldown > 0
                || !c.s.mob_griefing
            {
                return false;
            }
            let Some(wanted) = m.equipment[0] else {
                return false;
            };
            if wanted.count >= 64 {
                return false;
            }
            let Some(g) =
                c.s.items
                    .iter()
                    .filter(|g| g.item == wanted.item && g.pickup_delay == 0)
                    .filter(|g| dist2(g.pos, m.pos) <= 256.0)
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
            else {
                return false;
            };
            *target = Some(g.id);
            *to = g.pos;
            true
        }
        // `NearestAttackableTargetGoal` оцелота: `mustSee = false`.
        Goal::NearestPrey { interval, see, tg } => {
            if m.species == Species::Wolf && m.tamed {
                return false;
            }
            if *interval > 0 && c.next_int(*interval) != 0 {
                return false;
            }
            let range = m.follow_range();
            let eye = m.eye();
            tg.target_mob =
                c.s.prey
                    .iter()
                    .filter(|p| combat_ok(m, c, p, range, *see))
                    .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
                    .map(|p| p.uuid);
            tg.target_mob.is_some()
        }
        Goal::NearestOfKind {
            kind,
            interval,
            see,
            day_neutral,
            tg,
        } => {
            let shulker_defense = m.species == Species::Shulker && *kind == PreyKind::Enemy;
            // `ShulkerDefenseAttackGoal.canUse`: без команды цель не ищется.
            if shulker_defense && !mob_has_team(c) {
                return false;
            }
            if *day_neutral && mob_brightness(m, c) >= 0.5 {
                return false;
            }
            if *interval > 0 && c.next_int(*interval) != 0 {
                return false;
            }
            let range = m.follow_range();
            let eye = m.eye();
            // `Slime`/`MagmaCube`: игрок не дальше 4 блоков по высоте.
            let cube_y = matches!(m.species, Species::Slime | Species::MagmaCube)
                && *kind == PreyKind::Player;
            let piglin_player = m.species == Species::Piglin && *kind == PreyKind::Player;
            // `StartHuntingHoglin` / `SpiderTargetGoal` / `Vindicator` Johnny:
            // при выборе вида из общего пула фильтр по `PreyKind`.
            let johnny_any = m.species == Species::Vindicator && *kind == PreyKind::Any;
            if johnny_any && !m.vindicator_johnny {
                return false;
            }
            tg.target_mob =
                c.s.prey
                    .iter()
                    .filter(|p| *kind == PreyKind::Any || p.kind == *kind)
                    .filter(|p| (!johnny_any && !shulker_defense) || p.uuid != m.uuid)
                    .filter(|p| !piglin_player || (!p.gold && !m.is_baby()))
                    .filter(|p| !cube_y || (p.pos[1] - m.pos[1]).abs() <= 4.0)
                    .filter(|p| !shulker_defense || !mob_allied(c, p.uuid))
                    .filter(|p| !shulker_defense || shulker_axis_area(m, p))
                    .filter(|p| combat_ok(m, c, p, range, *see))
                    .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
                    .map(|p| p.uuid);
            tg.target_mob.is_some()
        }
        Goal::HuntHoglin { tg } => {
            if m.species != Species::Piglin
                || m.is_baby()
                || m.piglin_cannot_hunt
                || m.piglin_hunted_recently > 0
            {
                return false;
            }
            // `StartHuntingHoglin`: не охотиться, если взрослый сородич уже
            // недавно охотился.
            if c.s.kin.iter().any(|k| {
                k.id != c.s.entity_id
                    && k.species == Species::Piglin
                    && k.age >= 0
                    && k.hunted_recently
                    && dist2(k.pos, m.pos) <= 16.0 * 16.0
            }) {
                return false;
            }
            let range = m.follow_range();
            let eye = m.eye();
            tg.target_mob =
                c.s.prey
                    .iter()
                    .filter(|p| p.kind == PreyKind::Hoglin)
                    .filter(|p| combat_ok(m, c, p, range, true))
                    .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
                    .map(|p| p.uuid);
            tg.target_mob.is_some()
        }
        // `Fox.DefendTrustedTargetGoal.canUse`: обидчик доверенного игрока,
        // не доверенный сам по себе; проверка раз в 10 тиков.
        Goal::DefendTrusted {
            target,
            timestamp,
            tg,
        } => {
            if c.next_int(10) != 0 {
                return false;
            }
            let range = m.follow_range();
            let Some(h) = c.s.trusted_hurts.iter().find(|h| {
                m.protects_trusted(h.trusted)
                    && !m.protects_trusted(h.attacker.uuid)
                    && h.at != *timestamp
                    && combat_ok(m, c, &h.attacker, range, false)
            }) else {
                return false;
            };
            *target = Some(h.attacker.uuid);
            tg.target_mob = Some(h.attacker.uuid);
            *timestamp = h.at;
            true
        }
        // `TraderLlama.TraderLlamaDefendWanderingTraderGoal.canUse`: лама на
        // поводке у торговца мстит тому, кто его ударил. Проверки раз в тик,
        // как у `TargetGoal`, без случайного интервала.
        Goal::TraderDefend {
            target,
            timestamp,
            tg,
        } => {
            if m.species != Species::TraderLlama {
                return false;
            }
            let Some(crate::leash::LeashHolder::Entity(holder)) = m.leash.map(|l| l.holder) else {
                return false;
            };
            let range = m.follow_range();
            let Some(h) = c.s.trusted_hurts.iter().find(|h| {
                h.trusted == holder.as_u128()
                    && h.at != *timestamp
                    && combat_ok(m, c, &h.attacker, range, false)
            }) else {
                return false;
            };
            *target = Some(h.attacker.uuid);
            tg.target_mob = Some(h.attacker.uuid);
            *timestamp = h.at;
            true
        }
        // `PandaSitGoal`/`PandaLieOnBackGoal`/`PandaRollGoal`: редкая поза,
        // только без цели, любви, еды и воды.
        // `Panda.PandaSneezeGoal.canUse`: только младенец; слабый чихает
        // в 500 раз чаще (1/500 против 1/6000 за тик).
        Goal::PandaSneeze => {
            let chance = if m.panda_main_gene == super::PANDA_WEAK {
                500
            } else {
                6000
            };
            m.is_baby() && m.panda_can_act() && c.next_int(reduced(chance)) == 0
        }
        Goal::PandaIdle { action, time } => {
            if m.target.is_some()
                || m.love > 0
                || !m.panda_can_act()
                || super::in_water(m, c.w)
                || c.next_int(200) != 0
            {
                return false;
            }
            *action = match c.next_int(3) {
                0 => 1,
                1 => 2,
                _ => 3,
            };
            *time = match *action {
                1 | 2 => 100 + c.next_int(200),
                _ => 20 + c.next_int(40),
            };
            true
        }
        // `FrogAi.Tongue`: цель — мелкий куб в 10 блоках.
        Goal::FrogTongue { target, time } => {
            let eye = m.eye();
            let Some(p) =
                c.s.prey
                    .iter()
                    .filter(|p| combat_ok(m, c, p, 10.0, true))
                    .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
            else {
                return false;
            };
            *target = Some(p.uuid);
            *time = 0;
            true
        }
        // `Sniffer.canDig`: взрослый, на земле, не в воде, без паники.
        Goal::SnifferDig {
            cooldown,
            phase,
            time,
            target,
        } => {
            if *cooldown < 0 {
                *cooldown = 0;
            }
            if *cooldown > 0 {
                *cooldown -= 1;
                return false;
            }
            if m.is_baby()
                || m.target.is_some()
                || m.love > 0
                || !m.on_ground
                || super::in_water(m, c.w)
            {
                return false;
            }
            if target.is_some_and(|t| m.sniffer_explored.contains(&t)) {
                *target = None;
            }
            if target.is_none() {
                let feet = m.pos.map(|v| v.floor() as i32);
                let dig = [feet[0], feet[1] - 1, feet[2]];
                if c.info(dig).sniffable && !m.sniffer_explored.contains(&dig) {
                    *target = Some(dig);
                } else if let Some(p) = land_pos(m, c, 10, 3) {
                    let dig = [
                        p[0].floor() as i32,
                        p[1].floor() as i32 - 1,
                        p[2].floor() as i32,
                    ];
                    if c.info(dig).sniffable && !m.sniffer_explored.contains(&dig) {
                        *target = Some(dig);
                    } else {
                        return false;
                    }
                } else {
                    return false;
                }
            }
            *phase = 0;
            *time = 0;
            true
        }
        // `TurtleGoToWaterGoal`: не в воде, детёныш или взрослая без яйца.
        Goal::TurtleGoWater { target } => {
            if m.species != Species::Turtle || super::in_water(m, c.w) {
                return false;
            }
            if !m.is_baby() && (m.turtle_has_egg || m.turtle_laying) {
                return false;
            }
            let feet = m.pos.map(|v| v.floor() as i32);
            let mut best: Option<(i32, [i32; 3])> = None;
            for dx in -24..=24 {
                for dz in -24..=24 {
                    for dy in -4..=1 {
                        let p = [feet[0] + dx, feet[1] + dy, feet[2] + dz];
                        if path::cell(c.w, p).kind != path::PathType::Water {
                            continue;
                        }
                        let d = dx * dx + dz * dz + dy * dy;
                        if best.is_none_or(|(bd, _)| d < bd) {
                            best = Some((d, p));
                        }
                    }
                }
            }
            let Some((_, p)) = best else {
                return false;
            };
            *target = Some(p);
            true
        }
        // `Turtle.TurtleGoHomeGoal`: взрослая черепаха возвращается к дому.
        Goal::TurtleGoHome { target, tries } => {
            if m.species != Species::Turtle || m.is_baby() {
                return false;
            }
            let Some(home) = m.turtle_home else {
                return false;
            };
            let to = [
                f64::from(home[0]) + 0.5,
                f64::from(home[1]),
                f64::from(home[2]) + 0.5,
            ];
            let d2 = dist2(m.pos, to);
            if d2 <= 49.0 {
                return false;
            }
            if !m.turtle_has_egg && (d2 <= 64.0 * 64.0 || c.next_int(700) != 0) {
                return false;
            }
            *target = Some(home);
            *tries = 0;
            true
        }
        // `Turtle.TurtleTravelGoal`: плавание без яйца и любви.
        Goal::TurtleTravel { target, tries } => {
            if m.species != Species::Turtle
                || m.turtle_has_egg
                || m.turtle_laying
                || m.love > 0
                || !super::in_water(m, c.w)
            {
                return false;
            }
            if target.is_none() {
                let Some(p) = swim_pos(m, c, 16, 4) else {
                    return false;
                };
                *target = Some([
                    p[0].floor() as i32,
                    p[1].floor() as i32,
                    p[2].floor() as i32,
                ]);
            }
            *tries = 0;
            true
        }
        // `Turtle.TurtleLayEggGoal`: взрослая самка с яйцом.
        Goal::TurtleLayEgg { cooldown, .. } => {
            if *cooldown > 0 {
                *cooldown -= 1;
                return false;
            }
            if m.is_baby() || !m.turtle_has_egg || m.turtle_laying {
                return false;
            }
            if m.turtle_home.is_none() {
                m.turtle_home = Some(m.pos.map(|v| v.floor() as i32));
            }
            true
        }
        Goal::CubeFloat => super::in_liquid(m, c.w),
        Goal::CubeAttack { .. } => m.target.and_then(|t| c.prey(t)).is_some(),
        Goal::CubeRandomDir { .. } => {
            m.target.is_none() && (m.on_ground || super::in_liquid(m, c.w))
        }
        Goal::CubeKeepJumping => true,
        Goal::SulfurTempt { calm_down, player } => {
            if *calm_down > 0 {
                *calm_down -= 1;
                return false;
            }
            let baby = m.is_baby();
            *player =
                c.s.tempters
                    .iter()
                    .filter(|t| {
                        t.kind
                            == if baby {
                                super::TEMPER_FOOD
                            } else {
                                super::TEMPER_SWALLOW
                            }
                    })
                    .filter(|t| dist2(t.pos, m.pos) <= 8.0 * 8.0)
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
                    .copied();
            player.is_some()
        }
        Goal::SulfurSearch { target } => {
            if m.is_baby() || m.sulfur.pickup_timer > 0 {
                return false;
            }
            let (w, h) = m.size();
            *target =
                c.s.items
                    .iter()
                    .filter(|i| i.swallowable && i.pickup_delay == 0)
                    .filter(|i| {
                        (i.pos[0] - m.pos[0]).abs() <= 8.0 + w / 2.0
                            && (i.pos[1] - m.pos[1]).abs() <= 8.0 + h / 2.0
                            && (i.pos[2] - m.pos[2]).abs() <= 8.0 + w / 2.0
                    })
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
                    .map(|i| i.id);
            target.is_some()
        }
        Goal::BreakDoor(g) => break_door_can_use(g, m, c),
        Goal::Leap { target, .. } => {
            let Some(p) = m.target.and_then(|t| c.prey(t).or_else(|| c.player(t))) else {
                return false;
            };
            *target = Some(p.uuid);
            let d = dist2(m.pos, p.pos);
            if !(4.0..=16.0).contains(&d) || !m.on_ground {
                return false;
            }
            c.next_int(reduced(5)) == 0
        }
        // `Phantom.PhantomAttackPlayerTargetGoal.canUse`: сначала ждёт
        // `nextScanTick`, затем ищет игроков в рамке `inflate(16, 64, 16)`
        // и дальше 64 блоков; сортировка по `getY()` по убыванию.
        Goal::PhantomTarget { next_scan, found } => {
            if *next_scan > 0 {
                *next_scan -= 1;
                return false;
            }
            *next_scan = reduced(60);
            let (w, h) = m.size();
            let max_dx = w / 2.0 + 16.0;
            let min_y = m.pos[1] - 64.0;
            let max_y = m.pos[1] + h + 64.0;
            let mut list: Vec<Prey> =
                c.s.prey
                    .iter()
                    .filter(|p| p.kind == PreyKind::Player)
                    .filter(|p| {
                        (p.pos[0] - m.pos[0]).abs() <= max_dx
                            && (p.pos[2] - m.pos[2]).abs() <= max_dx
                            && p.pos[1] >= min_y
                            && p.pos[1] <= max_y
                    })
                    .filter(|p| dist2(p.pos, m.pos) <= 64.0 * 64.0)
                    .copied()
                    .collect();
            // `Comparator.comparing(Entity::getY).reversed()`, сортировка
            // устойчивая, как `List.sort` (TimSort).
            list.sort_by(|a, b| b.pos[1].total_cmp(&a.pos[1]));
            *found = list
                .into_iter()
                .find(|p| !mob_allied(c, p.uuid) && c.sees(m, p))
                .map(|p| p.uuid);
            found.is_some()
        }
        // `Phantom.PhantomAttackStrategyGoal.canUse`: цель можно атаковать
        // (`TargetingConditions.DEFAULT`).
        Goal::PhantomAttackStrategy { .. } => m
            .target
            .and_then(|t| target_prey(m, c, t))
            .is_some_and(|p| !mob_allied(c, p.uuid) && c.sees(m, &p)),
        // `Phantom.PhantomSweepAttackGoal.canUse`.
        Goal::PhantomSweepAttack { .. } => {
            m.target.is_some() && m.phantom_phase == super::PHANTOM_SWOOP
        }
        // `Phantom.PhantomCircleAroundAnchorGoal.canUse`.
        Goal::PhantomCircleAroundAnchor { .. } => {
            m.target.is_none() || m.phantom_phase == super::PHANTOM_CIRCLE
        }
    }
}

fn can_continue(g: &mut Goal, m: &mut Mob, c: &mut Ctx) -> bool {
    match g {
        Goal::Spellcast => m.spell_cast > 0,
        Goal::Panic { .. } | Goal::Stroll { .. } => !m.nav.is_done(),
        Goal::SilverfishMerge { pos, .. } => pos.is_none() && !m.nav.is_done(),
        // `LlamaFollowCaravanGoal.canContinueToUse`: голова жива, цепочка
        // заканчивается поводком; дальше 26 блоков лама ускоряется.
        Goal::LlamaCaravan { speed, dist_check } => {
            let Some(head) = m.caravan_head else {
                return false;
            };
            let Some(h) = c.kin(head) else {
                return false;
            };
            if !first_is_leashed(c, c.s.entity_id, 0) {
                return false;
            }
            if dist2(m.pos, h.pos) > 676.0 {
                if *speed <= 3.0 {
                    *speed *= 1.2;
                    *dist_check = reduced(40);
                    return true;
                }
                if *dist_check == 0 {
                    return false;
                }
            }
            if *dist_check > 0 {
                *dist_check -= 1;
            }
            true
        }
        Goal::Breed {
            partner, love_time, ..
        } => partner
            .and_then(|id| c.kin(id))
            .is_some_and(|k| k.in_love && *love_time < 60 && !k.panicking),
        Goal::FollowParent { parent, .. } => {
            m.age < 0
                && parent.and_then(|id| c.kin(id)).is_some_and(|k| {
                    let d = dist2(m.pos, k.pos);
                    (9.0..=256.0).contains(&d)
                })
        }
        Goal::FollowOwner { .. } => {
            m.tamed
                && !m.sitting
                && m.owner
                    .and_then(|o| c.player(o))
                    .is_some_and(|p| dist2(m.pos, p.pos) > 4.0)
        }
        Goal::LookAtPlayer { range, at, time } => {
            if m.species == Species::CopperGolem && m.transport_active() {
                return false;
            }
            at.and_then(|u| c.player(u))
                .is_some_and(|p| dist2(m.pos, p.pos) <= *range * *range && *time > 0)
        }
        Goal::LookAround { time, .. } => *time >= 0,
        Goal::EatBlock { tick } => *tick > 0,
        Goal::RandomStand { time } => {
            *time > 0 && !m.horse_saddle && !m.ridden && !m.is_baby() && !m.horse_eating
        }
        Goal::FoxEatBerries {
            target,
            try_ticks,
            max_stay,
            ..
        } => {
            target.is_some_and(|p| berry_valid(c, p))
                && *try_ticks >= -*max_stay
                && *try_ticks <= 1200
        }
        Goal::FoxSearchForItems { target } => {
            m.equipment[0].is_none()
                && fox_can_move(m)
                && target.is_some_and(|id| c.s.items.iter().any(|i| i.id == id))
        }
        Goal::RabbitRaidGarden {
            target,
            try_ticks,
            max_stay,
            can_raid,
            ..
        } => {
            *can_raid
                && target.is_some_and(|p| c.info(p).carrot_age == Some(7))
                && *try_ticks >= -*max_stay
                && *try_ticks <= 1200
        }
        Goal::Melee(g) => {
            if g.spider && mob_brightness(m, c) >= 0.5 && c.next_int(100) == 0 {
                m.target = None;
                return false;
            }
            // Творческий и наблюдатель — не добыча. Без `follow` — пока не дошли.
            m.target.and_then(|t| target_prey(m, c, t)).is_some() && (g.follow || !m.nav.is_done())
        }
        Goal::PandaIdle { time, .. } => *time > 0 && m.target.is_none(),
        Goal::PandaSneeze => false,
        Goal::FrogTongue { target, time } => target.and_then(|t| c.prey(t)).is_some() && *time < 10,
        Goal::SnifferDig { phase, .. } => *phase < 6 && m.target.is_none(),
        Goal::TurtleLayEgg { time, .. } => m.turtle_has_egg && (*time > 0 || !m.turtle_laying),
        Goal::TurtleGoWater { target } => {
            !super::in_water(m, c.w)
                && target.is_some_and(|p| path::cell(c.w, p).kind == path::PathType::Water)
        }
        Goal::TurtleGoHome { target, tries } => {
            target.is_some_and(|h| {
                dist2(
                    m.pos,
                    [
                        f64::from(h[0]) + 0.5,
                        f64::from(h[1]),
                        f64::from(h[2]) + 0.5,
                    ],
                ) > 49.0
            }) && *tries <= 600
        }
        Goal::TurtleTravel { target, tries } => {
            target.is_some()
                && !m.turtle_has_egg
                && !m.turtle_laying
                && m.love == 0
                && *tries < 100
                && !m.nav.is_done()
        }
        Goal::NearestPlayer { tg, .. } => target_continue(tg, true, m, c),
        Goal::HurtBy { tg, .. } => target_continue(tg, true, m, c),
        Goal::NearestPrey { see, tg, .. } => target_continue(tg, *see, m, c),
        Goal::NearestOfKind { see, tg, .. } => target_continue(tg, *see, m, c),
        Goal::HuntHoglin { tg } => target_continue(tg, true, m, c),
        Goal::DefendTrusted { tg, .. } => target_continue(tg, false, m, c),
        Goal::TraderDefend { tg, .. } => target_continue(tg, false, m, c),
        Goal::AvoidPlayer { .. } => {
            (m.species != Species::Ocelot || !m.ocelot_trusting) && !m.nav.is_done()
        }
        Goal::AvoidKin { .. } => !m.nav.is_done(),
        Goal::OcelotAttack { target, .. } => {
            target
                .and_then(|t| c.prey(t))
                .is_some_and(|p| dist2(m.pos, p.pos) <= 225.0)
                && (!m.nav.is_done() || m.target.is_some())
        }
        Goal::GoatRam {
            target,
            prepare,
            ram,
            ..
        } => {
            target
                .and_then(|t| c.prey(t))
                .is_some_and(|p| dist2(m.pos, p.pos) <= 256.0)
                && (*prepare > 0 || *ram < 60)
        }
        Goal::GoatLongJump { .. } => !m.on_ground,
        Goal::StriderLava { target } => {
            let feet = m.pos.map(|v| v.floor() as i32);
            path::cell(c.w, feet).kind != path::PathType::Lava
                && target.is_some_and(|p| path::cell(c.w, p).kind == path::PathType::Lava)
        }
        Goal::AllayPickup { target, .. } => {
            m.equipment[0].is_some_and(|s| s.count < 64)
                && target.is_some_and(|id| c.s.items.iter().any(|g| g.id == id))
        }
        Goal::AllayDeliver { .. } | Goal::AllayFollow { .. } => can_use(g, m, c),
        Goal::RangedBow(_) => m.target.is_some() || !m.nav.is_done(),
        Goal::LlamaSpit { .. } => m.target.is_some(),
        Goal::RangedCrossbow(_) => m.target.is_some() && super::holds_crossbow(m),
        Goal::Patrol { cooldown_until, .. } => patrol_can_use(m, *cooldown_until),
        Goal::FleeSun { .. } => !m.nav.is_done(),
        Goal::Leap { .. } => !m.on_ground,
        Goal::CubeAttack { tired } => {
            m.target.and_then(|t| c.prey(t)).is_some() && {
                *tired -= 1;
                *tired > 0
            }
        }
        Goal::CubeFloat | Goal::CubeRandomDir { .. } | Goal::CubeKeepJumping => can_use(g, m, c),
        Goal::SulfurTempt { player, .. } => {
            let baby = m.is_baby();
            let nearest =
                c.s.tempters
                    .iter()
                    .filter(|t| {
                        t.kind
                            == if baby {
                                super::TEMPER_FOOD
                            } else {
                                super::TEMPER_SWALLOW
                            }
                    })
                    .filter(|t| dist2(t.pos, m.pos) <= 8.0 * 8.0)
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
                    .copied();
            if let Some(p) = nearest {
                *player = Some(p);
                true
            } else {
                false
            }
        }
        Goal::SulfurSearch { target } => target.is_some_and(|id| {
            c.s.items.iter().any(|i| {
                i.id == id
                    && i.swallowable
                    && i.pickup_delay == 0
                    && (i.pos[0] - m.pos[0]).abs() <= 8.0 + m.size().0 / 2.0
                    && (i.pos[1] - m.pos[1]).abs() <= 8.0 + m.size().1 / 2.0
                    && (i.pos[2] - m.pos[2]).abs() <= 8.0 + m.size().0 / 2.0
            })
        }),
        Goal::BreakDoor(g) => {
            let Some(door) = g.door else {
                return false;
            };
            // `BreakDoorGoal.canContinueToUse`: 240 тиков, дверь ещё закрыта,
            // моб рядом, сложность всё ещё сложная.
            g.break_time <= 240
                && !door_open(c.w, door)
                && door_close(m.pos, door)
                && c.s.difficulty == 3
        }
        // `TemptGoal.canContinueToUse`: при `canScare` игрок в 6 блоках не
        // должен сдвинуться больше 0.1 или повернуть больше 5°; иначе цель
        // останавливается (`stop` ставит `calmDown`). `OcelotTemptGoal`
        // пугается только без доверия.
        Goal::Tempt {
            player,
            can_scare,
            anchor,
            ..
        } => {
            let Some(p) = *player else {
                return false;
            };
            // В ванили `player` — живая ссылка на игрока: перед проверкой
            // `canScare` освежаем снимок позиции и поворота из темптеров.
            if let Some(cur) =
                c.s.tempters
                    .iter()
                    .filter(|t| dist2(t.pos, m.pos) <= 100.0)
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
                    .copied()
            {
                *player = Some(cur);
            }
            let p = *player.as_ref().unwrap_or(&p);
            let scare = *can_scare && !(m.species == Species::Ocelot && m.ocelot_trusting);
            if scare {
                if dist2(m.pos, p.pos) < 36.0 {
                    if let Some(a) = *anchor {
                        let moved = (p.pos[0] - a.pos[0]).powi(2)
                            + (p.pos[1] - a.pos[1]).powi(2)
                            + (p.pos[2] - a.pos[2]).powi(2);
                        if moved > 0.01
                            || (p.pitch - a.pitch).abs() > 5.0
                            || (p.yaw - a.yaw).abs() > 5.0
                        {
                            return false;
                        }
                    }
                } else if let Some(a) = anchor.as_mut() {
                    a.pos = p.pos;
                }
                if let Some(a) = anchor.as_mut() {
                    a.pitch = p.pitch;
                    a.yaw = p.yaw;
                }
            }
            can_use(g, m, c)
        }
        // `CatLieOnBlockGoal.shouldContinue`: остаётся лежать, пока цель жива.
        Goal::CatLieOnBlock => {
            m.species == Species::Cat && m.tamed && !m.sitting && m.cat_lie_target.is_some()
        }
        // `CatSitOnBlockGoal` после посадки держит позу до остановки.
        Goal::CatSitOnBlock => {
            m.species == Species::Cat && m.tamed && m.cat_sit_target.is_some() && !m.sitting
        }
        // `ObtainRaidLeaderBannerGoal.canContinueToUse`: предмет жив, путь не
        // закончен и капитан всё ещё нужен.
        Goal::ObtainBanner { item } => {
            !cannot_pick_up_banner(m)
                && !m.nav.is_done()
                && item.is_some_and(|id| {
                    c.s.items
                        .iter()
                        .any(|i| i.id == id && i.ominous_banner && i.pickup_delay == 0)
                })
        }
        // `PathfindToRaidGoal.shouldContinue`: идти, пока рейд зовёт (даже с целью).
        Goal::RaidPathfind { .. } => m.species.is_raider() && m.raider_raid_calling,
        Goal::RaidMoveVillage { poi, stuck, .. } => {
            !m.nav.is_done()
                && m.target.is_none()
                && !*stuck
                && poi.is_some_and(|p| !closer_to_block(m.pos, p, m.size().0 + 1.0))
        }
        Goal::RaidCelebration => {
            m.species.is_raider() && m.alive() && m.target.is_none() && m.raider_raid_lost
        }
        // `Phantom.PhantomAttackPlayerTargetGoal.canContinueToUse`: цель жива,
        // видна и не союзник (`canAttack(DEFAULT)`); `stop` цель не сбрасывает.
        Goal::PhantomTarget { found, .. } => {
            let Some(t) = m.target.or(*found) else {
                return false;
            };
            c.s.prey
                .iter()
                .find(|p| p.uuid == t)
                .is_some_and(|p| !mob_allied(c, p.uuid) && c.sees(m, p))
        }
        // `Phantom.PhantomSweepAttackGoal.canContinueToUse`: цель жива и не
        // в творческом/наблюдателе, фаза SWOOP; раз в 20 тиков ищет кошек в
        // 16 блоках (`Cat.hiss()`), при кошке пикирование прекращается.
        Goal::PhantomSweepAttack {
            cat_search_tick,
            scared,
        } => {
            if m.target.and_then(|t| c.prey(t)).is_none() {
                return false;
            }
            if !(m.target.is_some() && m.phantom_phase == super::PHANTOM_SWOOP) {
                return false;
            }
            if m.tick_count > *cat_search_tick {
                *cat_search_tick = m.tick_count.wrapping_add(20);
                let (w, h) = m.size();
                let mut found = false;
                for k in c.s.kin.iter().filter(|k| k.species == Species::Cat) {
                    if (k.pos[0] - m.pos[0]).abs() <= w / 2.0 + 16.0
                        && (k.pos[2] - m.pos[2]).abs() <= w / 2.0 + 16.0
                        && k.pos[1] >= m.pos[1] - 16.0
                        && k.pos[1] <= m.pos[1] + h + 16.0
                    {
                        found = true;
                        m.out.push(Out::CatHiss(k.id));
                    }
                }
                *scared = found;
            }
            !*scared
        }
        // `Phantom.PhantomAttackStrategyGoal` и
        // `PhantomCircleAroundAnchorGoal` не переопределяют
        // `canContinueToUse` — это снова `canUse`.
        Goal::PhantomAttackStrategy { .. } | Goal::PhantomCircleAroundAnchor { .. } => {
            can_use(g, m, c)
        }
        // `Goal.canContinueToUse` по умолчанию — снова `canUse`.
        Goal::Float
        | Goal::Swell { .. }
        | Goal::RestrictSun
        | Goal::HoldGround { .. }
        | Goal::CatRelax => can_use(g, m, c),
    }
}

fn start(g: &mut Goal, m: &mut Mob, c: &mut Ctx) {
    match g {
        Goal::Spellcast => m.nav.stop(),
        Goal::Panic { speed, to } => {
            let (speed, to) = (*speed, *to);
            move_to(m, c, to, 1, speed);
        }
        // `LlamaFollowCaravanGoal.joinCaravan` уже случился в `canUse`.
        Goal::LlamaCaravan { dist_check, .. } => *dist_check = 0,
        Goal::FollowParent { recalc, .. } => *recalc = 0,
        Goal::FollowOwner {
            recalc,
            teleport_cooldown,
            ..
        } => {
            *recalc = 0;
            *teleport_cooldown = 0;
        }
        Goal::Stroll { speed, to, .. } => {
            let (speed, to) = (*speed, *to);
            move_to(m, c, to, 1, speed);
        }
        Goal::SilverfishMerge { pos, to } => {
            if let Some(pos) = *pos {
                m.discard = true;
                m.nav.stop();
                m.out.push(Out::SilverfishMerge { pos });
            } else {
                let to = *to;
                move_to(m, c, to, 1, 1.0);
            }
        }
        Goal::LookAtPlayer { time, .. } => {
            let t = 40 + c.next_int(40);
            *time = reduced(t);
        }
        Goal::LookAround { rel, time } => {
            let d = std::f64::consts::TAU * c.next_double();
            *rel = [d.cos(), d.sin()];
            *time = 20 + c.next_int(20);
        }
        Goal::EatBlock { tick } => {
            *tick = reduced(40);
            // `AbstractHorse` держит анимацию еды в `DATA_ID_FLAGS` (бит 16),
            // а не в entity event 10, как овца.
            if matches!(
                m.species,
                Species::Horse
                    | Species::Mule
                    | Species::Donkey
                    | Species::Llama
                    | Species::TraderLlama
            ) {
                m.horse_eating = true;
            } else {
                m.out.push(Out::EatStart);
            }
            m.nav.stop();
        }
        Goal::RandomStand { .. } => {
            m.horse_standing = true;
            m.out.push(Out::HorseStand);
            m.nav.stop();
        }
        // `Fox.FoxEatBerriesGoal.start`: встать и пойти к блоку.
        Goal::FoxEatBerries {
            target,
            wait,
            try_ticks,
            max_stay,
            ..
        } => {
            *wait = 0;
            *try_ticks = 0;
            *max_stay = 1200 + c.next_int(1200) + c.next_int(1200);
            m.set_fox_flag(super::FOX_SITTING, false);
            if let Some(p) = *target {
                move_to(
                    m,
                    c,
                    [
                        f64::from(p[0]) + 0.5,
                        f64::from(p[1]) + 1.0,
                        f64::from(p[2]) + 0.5,
                    ],
                    0,
                    1.2,
                );
            }
        }
        // `Fox.FoxSearchForItemsGoal.start`: идти к предмету (1.2).
        Goal::FoxSearchForItems { target } => {
            if let Some(pos) = target.and_then(|id| c.s.items.iter().find(|i| i.id == id)) {
                let to = pos.pos;
                move_to(m, c, to, 1, 1.2);
            }
        }
        // `Rabbit.RaidGardenGoal.start`: идти к грядке (0.7).
        Goal::RabbitRaidGarden {
            target,
            try_ticks,
            max_stay,
            ..
        } => {
            *try_ticks = 0;
            *max_stay = 1200 + c.next_int(1200) + c.next_int(1200);
            if let Some(p) = *target {
                move_to(
                    m,
                    c,
                    [
                        f64::from(p[0]) + 0.5,
                        f64::from(p[1]),
                        f64::from(p[2]) + 0.5,
                    ],
                    0,
                    0.7,
                );
            }
        }
        Goal::Melee(g) => {
            let path = g.path.take();
            let water = super::in_water(m, c.w);
            let walk = super::walker(m, c.w, c.s.difficulty, water);
            m.nav.move_to(c.w, &walk, path, g.speed);
            m.aggressive = true;
            g.recalc = 0;
            g.next_attack = 0;
            g.raise_arm = 0;
        }
        Goal::NearestPlayer { found, tg, .. } => {
            m.target = *found;
            tg.unseen = 0;
        }
        Goal::NearestPrey { tg, .. } => {
            m.target = tg.target_mob;
            tg.unseen = 0;
        }
        Goal::NearestOfKind { tg, .. } => {
            m.target = tg.target_mob;
            tg.unseen = 0;
        }
        Goal::HuntHoglin { tg } => {
            m.target = tg.target_mob;
            tg.unseen = 0;
            m.piglin_hunted_recently = 600 + c.next_int(1801) as u32;
            if let Some(target) = tg.target_mob {
                m.out.push(Out::PiglinHunt { target });
            }
        }
        // `Fox.DefendTrustedTargetGoal.start`: рычит, встаёт и защищает.
        Goal::DefendTrusted { target, tg, .. } => {
            m.target = *target;
            tg.unseen = 0;
            if m.species == Species::Fox {
                m.set_fox_flag(super::FOX_DEFENDING, true);
                m.set_fox_flag(super::FOX_SLEEPING, false);
                m.out.push(Out::FoxAggro);
            }
        }
        Goal::TraderDefend { target, tg, .. } => {
            m.target = *target;
            tg.unseen = 0;
        }
        Goal::AvoidPlayer { walk, to, .. } => {
            let (walk, to) = (*walk, *to);
            move_to(m, c, to, 0, walk);
        }
        Goal::AvoidKin { walk, to, .. } => {
            let (walk, to) = (*walk, *to);
            move_to(m, c, to, 0, walk);
        }
        Goal::OcelotAttack { target, .. } => {
            *target = m.target;
        }
        Goal::SulfurTempt { .. } => {}
        Goal::SulfurSearch { target } => *target = None,
        Goal::FrogTongue { time, .. } => *time = 0,
        Goal::SnifferDig { target, .. } => {
            m.sniffer_state = super::SNIFFER_SCENTING;
            if let Some(p) = *target {
                let to = [
                    f64::from(p[0]) + 0.5,
                    f64::from(p[1]) + 1.0,
                    f64::from(p[2]) + 0.5,
                ];
                move_to(m, c, to, 1, 1.0);
            }
        }
        Goal::TurtleLayEgg { time, .. } => *time = 0,
        Goal::TurtleGoWater { target } => {
            if let Some(p) = *target {
                let to = [
                    f64::from(p[0]) + 0.5,
                    f64::from(p[1]),
                    f64::from(p[2]) + 0.5,
                ];
                move_to(m, c, to, 1, 1.0);
            }
        }
        Goal::TurtleGoHome { target, tries } => {
            *tries = 0;
            if let Some(p) = *target {
                let to = [
                    f64::from(p[0]) + 0.5,
                    f64::from(p[1]),
                    f64::from(p[2]) + 0.5,
                ];
                move_to(m, c, to, 1, 1.0);
            }
        }
        Goal::TurtleTravel { target, tries } => {
            *tries = 0;
            if let Some(p) = *target {
                let to = [
                    f64::from(p[0]) + 0.5,
                    f64::from(p[1]),
                    f64::from(p[2]) + 0.5,
                ];
                move_to(m, c, to, 1, 1.0);
            }
        }
        Goal::PandaIdle { action, .. } => {
            m.nav.stop();
            match *action {
                1 => m.set_panda_flag(super::PANDA_SITTING, true),
                2 => m.set_panda_flag(super::PANDA_ON_BACK, true),
                _ => m.set_panda_flag(super::PANDA_ROLLING, true),
            }
        }
        // `Panda.sneeze(true)`: флаг и сброс счётчика.
        Goal::PandaSneeze => {
            m.set_panda_flag(super::PANDA_SNEEZING, true);
            m.panda_sneeze = 0;
        }
        Goal::GoatRam { .. } => {
            m.nav.stop();
            m.out.push(Out::GoatSound(if m.goat_screaming {
                "minecraft:entity.goat.screaming.prepare_ram"
            } else {
                "minecraft:entity.goat.prepare_ram"
            }));
        }
        // `LongJumpToRandomPos`: прыжок в случайную точку в 1..=5 блоках.
        Goal::GoatLongJump { .. } => {
            m.nav.stop();
            let angle = c.next_double() * std::f64::consts::TAU;
            let dist = 1.0 + c.next_double() * 4.0;
            m.vel = [angle.cos() * dist * 0.25, 0.5, angle.sin() * dist * 0.25];
            m.pose = super::POSE_LONG_JUMPING;
            m.out.push(Out::GoatSound(if m.goat_screaming {
                "minecraft:entity.goat.screaming.long_jump"
            } else {
                "minecraft:entity.goat.long_jump"
            }));
        }
        Goal::StriderLava { target } => {
            if let Some(p) = *target {
                let to = [
                    f64::from(p[0]) + 0.5,
                    f64::from(p[1]),
                    f64::from(p[2]) + 0.5,
                ];
                move_to(m, c, to, 1, 1.0);
            }
        }
        Goal::AllayPickup { to, .. } => {
            let to = *to;
            move_to(m, c, to, 1, 1.0);
        }
        Goal::HurtBy {
            alert,
            timestamp,
            tg,
        } => {
            let (attacker, stamp) = m.last_hurt_by.expect("canUse проверил");
            m.target = Some(attacker);
            tg.target_mob = Some(attacker);
            *timestamp = stamp;
            tg.unseen_memory = 300;
            if *alert {
                m.out.push(Out::Alert(attacker));
            }
            tg.unseen = 0;
        }
        Goal::Swell { target } => {
            m.nav.stop();
            *target = m.target;
        }
        Goal::RangedBow(_) | Goal::RangedCrossbow(_) => m.aggressive = true,
        Goal::LlamaSpit {
            attack_time,
            see_time,
        } => {
            *attack_time = -1;
            *see_time = 0;
            m.aggressive = true;
        }
        Goal::RestrictSun => m.nav.avoid_sun = true,
        Goal::FleeSun { speed, to } => {
            let (speed, to) = (*speed, *to);
            move_to(m, c, to, 1, speed);
        }
        Goal::Leap { y, target } => {
            let Some(p) = target.and_then(|t| c.prey(t).or_else(|| c.player(t))) else {
                return;
            };
            let d = [p.pos[0] - m.pos[0], 0.0, p.pos[2] - m.pos[2]];
            let l2 = d[0] * d[0] + d[2] * d[2];
            let mut v = d;
            if l2 > 1.0e-7 {
                let l = l2.sqrt();
                v = [
                    d[0] / l * 0.4 + m.vel[0] * 0.2,
                    0.0,
                    d[2] / l * 0.4 + m.vel[2] * 0.2,
                ];
            }
            m.vel = [v[0], *y, v[2]];
        }
        Goal::CubeAttack { tired } => *tired = reduced(300),
        Goal::BreakDoor(g) => {
            g.break_time = 0;
            g.last_progress = -1;
        }
        Goal::Float
        | Goal::Breed { .. }
        | Goal::CubeFloat
        | Goal::CubeRandomDir { .. }
        | Goal::CubeKeepJumping
        | Goal::AllayDeliver { .. }
        | Goal::AllayFollow { .. }
        | Goal::Patrol { .. }
        | Goal::RaidPathfind { .. } => {}
        // `HoldGroundAttackGoal.start`: `setNoActionTime(0)`, стоп
        // навигации и крик союзникам в 8 блоках.
        Goal::HoldGround { .. } => {
            m.no_action = 0;
            m.nav.stop();
            if let Some(target) = m.target {
                m.out.push(Out::RaiderShout {
                    target,
                    attacking: false,
                });
            }
        }
        // `CatRelaxOnOwnerGoal.start`: кошка перестаёт сидеть и идёт к цели.
        Goal::CatRelax => {
            m.sitting = false;
            if let Some(target) = m.cat_relax_target {
                let goal = [
                    f64::from(target[0]) + 0.5,
                    f64::from(target[1]),
                    f64::from(target[2]) + 0.5,
                ];
                move_to(m, c, goal, 0, 1.1);
            }
        }
        Goal::CatSitOnBlock => {
            m.sitting = false;
            if let Some(target) = m.cat_sit_target {
                cat_move_to_block(m, c, target, 0.8);
            }
        }
        Goal::CatLieOnBlock => {
            m.sitting = false;
            if let Some(target) = m.cat_lie_target {
                cat_move_to_block(m, c, target, 1.1);
            }
        }
        // `ObtainRaidLeaderBannerGoal.start`: идти к знамени со скоростью 1.15.
        Goal::ObtainBanner { item } => {
            if let Some(pos) = item.and_then(|id| c.s.items.iter().find(|i| i.id == id)) {
                let to = pos.pos;
                move_to(m, c, to, 1, 1.15);
            }
        }
        Goal::RaidMoveVillage {
            speed, poi, stuck, ..
        } => {
            *stuck = false;
            m.no_action = 0;
            if let Some(p) = *poi {
                move_to(
                    m,
                    c,
                    [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])],
                    1,
                    *speed,
                );
            }
        }
        Goal::RaidCelebration => m.raider_celebrating = true,
        Goal::Tempt { player, anchor, .. } => *anchor = *player,
        Goal::PhantomTarget { found, .. } => m.target = *found,
        Goal::PhantomAttackStrategy { next_sweep } => {
            *next_sweep = reduced(10);
            m.phantom_phase = super::PHANTOM_CIRCLE;
            phantom_set_anchor_above_target(m, c);
        }
        Goal::PhantomSweepAttack { .. } => {}
        Goal::PhantomCircleAroundAnchor {
            angle,
            distance,
            height,
            clockwise,
        } => {
            *distance = 5.0 + c.next_float() * 10.0;
            *height = -4.0 + c.next_float() * 9.0;
            *clockwise = if c.next_float() < 0.5 { 1.0 } else { -1.0 };
            let (d, h, cw) = (*distance, *height, *clockwise);
            phantom_circle_select_next(m, angle, d, h, cw);
        }
    }
}

fn stop(g: &mut Goal, m: &mut Mob, c: &mut Ctx) {
    match g {
        // `LlamaFollowCaravanGoal.stop`: покинуть караван.
        Goal::LlamaCaravan { speed, .. } => {
            if let Some(head) = m.caravan_head.take() {
                m.out.push(Out::LlamaLeaveCaravan { head });
            }
            m.nav.stop();
            *speed = 2.1;
        }
        Goal::Breed {
            partner, love_time, ..
        } => {
            *partner = None;
            *love_time = 0;
        }
        Goal::Tempt {
            calm_down,
            player,
            anchor,
            ..
        } => {
            *player = None;
            *anchor = None;
            m.nav.stop();
            *calm_down = reduced(100);
        }
        Goal::FollowParent { parent, .. } => *parent = None,
        Goal::FollowOwner { .. } => m.nav.stop(),
        Goal::Stroll { .. } | Goal::SilverfishMerge { .. } => m.nav.stop(),
        Goal::LookAtPlayer { at, .. } => *at = None,
        Goal::EatBlock { tick } => {
            *tick = 0;
            m.horse_eating = false;
        }
        Goal::RandomStand { time } => {
            *time = 0;
            m.horse_standing = false;
        }
        Goal::Melee(_) => {
            // Творческий или наблюдатель — цель сбрасывается.
            if m.target.is_some_and(|t| target_prey(m, c, t).is_none()) {
                m.target = None;
            }
            m.aggressive = false;
            m.nav.stop();
        }
        Goal::NearestPlayer { tg, .. }
        | Goal::HurtBy { tg, .. }
        | Goal::NearestPrey { tg, .. }
        | Goal::NearestOfKind { tg, .. }
        | Goal::HuntHoglin { tg } => {
            m.target = None;
            tg.target_mob = None;
        }
        Goal::DefendTrusted { tg, .. } => {
            m.target = None;
            tg.target_mob = None;
            m.set_fox_flag(super::FOX_DEFENDING, false);
        }
        Goal::TraderDefend { tg, .. } => {
            m.target = None;
            tg.target_mob = None;
        }
        Goal::OcelotAttack { target, .. } => {
            *target = None;
            m.nav.stop();
        }
        Goal::FrogTongue { target, .. } => {
            if target.is_some() {
                m.out.push(Out::FrogTongue(None));
            }
            *target = None;
        }
        Goal::SnifferDig {
            cooldown, target, ..
        } => {
            m.sniffer_state = super::SNIFFER_IDLING;
            m.sniffer_seed_tick = 0;
            *target = None;
            if *cooldown <= 0 {
                *cooldown = super::SNIFFER_DIG_COOLDOWN;
            }
        }
        Goal::TurtleLayEgg { cooldown, .. } => {
            m.turtle_laying = false;
            m.nav.stop();
            if *cooldown <= 0 {
                *cooldown = 600;
            }
        }
        Goal::TurtleGoWater { target } => {
            *target = None;
            m.nav.stop();
        }
        Goal::TurtleGoHome { target, .. } => {
            *target = None;
            m.nav.stop();
        }
        Goal::TurtleTravel { target, tries } => {
            *target = None;
            *tries = 0;
            m.nav.stop();
        }
        Goal::PandaIdle { .. } => {
            m.set_panda_flag(super::PANDA_SITTING, false);
            m.set_panda_flag(super::PANDA_ON_BACK, false);
            m.set_panda_flag(super::PANDA_ROLLING, false);
        }
        Goal::GoatRam {
            cooldown, target, ..
        } => {
            *target = None;
            if *cooldown <= 0 {
                *cooldown = goat_ram_cooldown(m, c);
            }
            m.nav.stop();
        }
        // `LongJumpMidJump.stop`: приземление — снова STANDING и кулдаун.
        Goal::GoatLongJump { cooldown } => {
            m.pose = super::POSE_STANDING;
            if *cooldown <= 0 {
                *cooldown = 600 + c.next_int(5401);
            }
        }
        Goal::Swell { target } => *target = None,
        Goal::RangedBow(g) => {
            m.aggressive = false;
            g.see_time = 0;
            g.attack_time = -1;
            m.using_item = None;
        }
        Goal::LlamaSpit {
            attack_time,
            see_time,
        } => {
            *attack_time = -1;
            *see_time = 0;
            m.aggressive = false;
        }
        // `RangedCrossbowAttackGoal.stop`: цель сбрасывается, заряд — нет.
        Goal::RangedCrossbow(g) => {
            m.aggressive = false;
            m.target = None;
            g.see_time = 0;
            m.using_item = None;
        }
        // `HoldGroundAttackGoal.stop`: снова крик союзникам, те и сам
        // разбойник переходят в агрессивное состояние.
        Goal::HoldGround { .. } => {
            m.nav.stop();
            if let Some(target) = m.target {
                m.out.push(Out::RaiderShout {
                    target,
                    attacking: true,
                });
                m.aggressive = true;
            }
        }
        // `CatRelaxOnOwnerGoal.stop`: сбросить позу и таймер; если владелец
        // проспал 100 тиков — утренний подарок.
        Goal::CatRelax => {
            m.cat_lying = false;
            m.cat_relaxed = false;
            m.cat_relax_ticks = 0;
            let gift = m.cat_relax_owner_slept;
            m.cat_relax_owner_slept = false;
            if gift {
                m.out.push(Out::CatMorningGift);
            }
            m.nav.stop();
        }
        Goal::CatSitOnBlock => {
            m.nav.stop();
            m.sitting = false;
            if m.cat_sit_target.take().is_some() {
                m.cat_sit_next = m.tick_count.saturating_add(40);
            }
        }
        Goal::CatLieOnBlock => {
            m.nav.stop();
            m.cat_lying = false;
            if m.cat_lie_target.take().is_some() {
                m.cat_lie_next = m.tick_count.saturating_add(40);
            }
        }
        Goal::RestrictSun => m.nav.avoid_sun = false,
        Goal::BreakDoor(g) => {
            // `BreakDoorGoal.stop`: убрать сетку ломания.
            if let Some(door) = g.door {
                m.out.push(Out::DoorBreakProgress {
                    pos: door,
                    progress: -1,
                });
            }
            g.door = None;
        }
        Goal::StriderLava { target } => {
            *target = None;
            m.nav.stop();
        }
        Goal::AllayPickup { target, .. } => {
            *target = None;
            m.nav.stop();
        }
        Goal::AllayDeliver { .. } | Goal::AllayFollow { .. } => m.nav.stop(),
        Goal::RaidPathfind { .. } => {}
        Goal::ObtainBanner { item } => *item = None,
        Goal::RaidMoveVillage { poi, visited, .. } => {
            if let Some(p) = *poi
                && closer_to_block(m.pos, p, 1.0)
            {
                visited.push(p);
            }
            *poi = None;
        }
        Goal::RaidCelebration => m.raider_celebrating = false,
        Goal::Float
        | Goal::Spellcast
        | Goal::Panic { .. }
        | Goal::LookAround { .. }
        | Goal::AvoidPlayer { .. }
        | Goal::AvoidKin { .. }
        | Goal::FoxEatBerries { .. }
        | Goal::FoxSearchForItems { .. }
        | Goal::RabbitRaidGarden { .. }
        | Goal::FleeSun { .. }
        | Goal::Leap { .. }
        | Goal::CubeFloat
        | Goal::CubeAttack { .. }
        | Goal::CubeRandomDir { .. }
        | Goal::CubeKeepJumping
        | Goal::PandaSneeze
        | Goal::Patrol { .. } => {}
        Goal::SulfurSearch { .. } => {}
        Goal::SulfurTempt {
            calm_down, player, ..
        } => {
            *player = None;
            *calm_down = reduced(100);
            m.cube.set_wanted_movement(0.0);
            m.cube.move_to = true;
        }
        Goal::PhantomTarget { found, .. } => *found = None,
        // `PhantomAttackStrategyGoal.stop`: якорь — на высотной карте над
        // прежней колонкой плюс 10..29 блоков.
        Goal::PhantomAttackStrategy { .. } => {
            if let Some(anchor) = m.phantom_anchor {
                let h = phantom_heightmap_pos(c, anchor);
                m.phantom_anchor = Some([h[0], h[1] + 10 + c.next_int(20), h[2]]);
            }
        }
        // `PhantomSweepAttackGoal.stop`: цель сбрасывается, фаза CIRCLE.
        Goal::PhantomSweepAttack { .. } => {
            m.target = None;
            m.phantom_phase = super::PHANTOM_CIRCLE;
        }
        // `PhantomCircleAroundAnchorGoal` своего `stop` не имеет.
        Goal::PhantomCircleAroundAnchor { .. } => {}
    }
}

fn tick(g: &mut Goal, m: &mut Mob, c: &mut Ctx) {
    match g {
        Goal::Spellcast => {
            if let Some(p) = m.target.and_then(|t| c.prey(t).or_else(|| c.player(t))) {
                m.look_ctl.set(p.eye(), 30.0, 30.0);
            }
        }
        Goal::Float => {
            if c.next_float() < 0.8 {
                m.jump = true;
            }
        }
        // `LlamaFollowCaravanGoal.tick`: цель — на два блока позади головы,
        // по прямой из текущей позиции ламы.
        Goal::LlamaCaravan { speed, .. } => {
            let Some(head) = m.caravan_head else {
                return;
            };
            let Some(h) = c.kin(head) else {
                return;
            };
            let dx = h.pos[0] - m.pos[0];
            let dy = h.pos[1] - m.pos[1];
            let dz = h.pos[2] - m.pos[2];
            let len = (dx * dx + dy * dy + dz * dz).sqrt();
            if len <= 1e-6 {
                return;
            }
            let scale = (len - 2.0).max(0.0);
            let to = [
                m.pos[0] + dx / len * scale,
                m.pos[1] + dy / len * scale,
                m.pos[2] + dz / len * scale,
            ];
            move_to(m, c, to, 0, *speed);
        }
        // `StriderGoToLavaGoal`: идёт к лаве, пока не окажется в ней.
        Goal::StriderLava { target } => {
            let Some(p) = *target else {
                return;
            };
            if path::cell(c.w, m.pos.map(|v| v.floor() as i32)).kind == path::PathType::Lava {
                *target = None;
                m.nav.stop();
                return;
            }
            let to = [
                f64::from(p[0]) + 0.5,
                f64::from(p[1]),
                f64::from(p[2]) + 0.5,
            ];
            move_to(m, c, to, 1, 1.0);
        }
        // `GoToWantedItem`: летит к предмету; подбор — в `Mob.aiStep`
        // (`ITEM_PICKUP_REACH` = (1,1,1) вокруг хитбокса).
        // `AllayAi.GoAndGiveItemsToTarget`: у цели ближе 3 блоков бросаем
        // собранное (в руке остаётся исходный предмет), затем 3 секунды
        // не подбираем новые предметы.
        Goal::AllayDeliver { to } => {
            if m.allay_throw_cooldown > 0 {
                m.nav.stop();
                return;
            }
            let Some(target) = allay_target(m, c) else {
                m.nav.stop();
                return;
            };
            *to = target;
            if dist2(target, m.pos) <= 9.0 {
                if m.equipment[0].is_some_and(|s| s.count > 1) {
                    m.allay_throw_cooldown = 60;
                    m.out.push(Out::AllayThrow(target));
                }
                m.nav.stop();
            } else {
                move_to(m, c, target, 1, 1.0);
            }
        }
        Goal::AllayFollow { to } => {
            let Some(target) = allay_liked_target(m, c) else {
                m.nav.stop();
                return;
            };
            *to = target;
            if dist2(target, m.pos) > 16.0 * 16.0 {
                move_to(m, c, target, 1, 1.0);
            } else {
                m.nav.stop();
            }
        }
        Goal::AllayPickup { target, to } => {
            let Some(gid) = *target else {
                return;
            };
            let Some(g) = c.s.items.iter().find(|g| g.id == gid) else {
                *target = None;
                m.nav.stop();
                return;
            };
            let dx = (g.pos[0] - m.pos[0]).abs();
            let dz = (g.pos[2] - m.pos[2]).abs();
            let dy = g.pos[1] - m.pos[1];
            if dx <= 1.175 && dz <= 1.175 && (-1.0..=1.6).contains(&dy) {
                m.out.push(Out::AllayPickup(gid));
                *target = None;
                m.nav.stop();
                return;
            }
            *to = g.pos;
            move_to(m, c, g.pos, 1, 1.0);
        }
        Goal::Breed {
            speed,
            partner,
            love_time,
        } => {
            let Some(k) = partner.and_then(|id| c.kin(id)) else {
                return;
            };
            let eye = [k.pos[0], k.pos[1] + k.species.eye_height(), k.pos[2]];
            m.look_ctl.set(eye, 10.0, MAX_HEAD_X);
            move_to(m, c, k.pos, 1, *speed);
            *love_time += 1;
            if *love_time >= reduced(60) && dist2(m.pos, k.pos) < 9.0 {
                m.out.push(Out::Breed(k.id));
            }
        }
        Goal::Tempt { speed, player, .. } => {
            let Some(p) = *player else {
                return;
            };
            m.look_ctl.set(
                [p.pos[0], p.pos[1] + super::PLAYER_EYE, p.pos[2]],
                MAX_HEAD_Y + 20.0,
                MAX_HEAD_X,
            );
            let stop = if m.species.is_nautilus() && !m.is_baby() {
                3.5
            } else {
                2.5
            };
            if dist2(m.pos, p.pos) < stop * stop {
                m.nav.stop();
            } else {
                move_to(m, c, p.pos, 1, *speed);
            }
        }
        Goal::FollowParent {
            speed,
            parent,
            recalc,
        } => {
            *recalc -= 1;
            if *recalc <= 0 {
                *recalc = reduced(10);
                if let Some(k) = parent.and_then(|id| c.kin(id)) {
                    move_to(m, c, k.pos, 1, *speed);
                }
            }
        }
        Goal::FollowOwner {
            speed,
            recalc,
            teleport_cooldown,
        } => {
            let Some(owner) = m.owner.and_then(|o| c.player(o)) else {
                return;
            };
            let d2 = dist2(m.pos, owner.pos);
            if d2 > 144.0 {
                *teleport_cooldown -= 1;
                if *teleport_cooldown <= 0 {
                    m.wolf_teleport_to = Some(owner.uuid);
                    *teleport_cooldown = 10;
                }
                m.nav.stop();
                return;
            }
            *teleport_cooldown = 0;
            if d2 > 4.0 {
                *recalc -= 1;
                if *recalc <= 0 {
                    *recalc = reduced(10);
                    move_to(m, c, owner.pos, 2, *speed);
                }
            } else {
                m.nav.stop();
            }
        }
        Goal::LookAtPlayer { at, time, .. } => {
            if let Some(p) = at.and_then(|u| c.player(u)) {
                let e = p.eye();
                m.look_ctl.look([p.pos[0], e[1], p.pos[2]]);
                *time -= 1;
            }
        }
        Goal::LookAround { rel, time } => {
            *time -= 1;
            let eye = m.eye();
            m.look_ctl
                .look([m.pos[0] + rel[0], eye[1], m.pos[2] + rel[1]]);
        }
        Goal::RandomStand { time } => {
            *time = (*time - 1).max(0);
        }
        Goal::EatBlock { tick } => {
            *tick = (*tick - 1).max(0);
            if *tick == reduced(4) {
                let p = m.pos.map(|v| v.floor() as i32);
                let below = [p[0], p[1] - 1, p[2]];
                if c.info(p).short_grass {
                    m.out.push(Out::Eat(p, true));
                } else if c.info(below).grass_block {
                    m.out.push(Out::Eat(below, false));
                }
            }
        }
        // `Fox.FoxEatBerriesGoal.tick`: у куста ждёт 40 тиков, иначе изредка
        // принюхивается; путь пересчитывается каждые 100 тиков.
        Goal::FoxEatBerries {
            target,
            wait,
            try_ticks,
            ..
        } => {
            let Some(p) = *target else { return };
            let reached = closer_to_above(m.pos, p, 2.0);
            if reached {
                if *wait >= 40 {
                    eat_berries(m, c, p);
                } else {
                    *wait += 1;
                }
            } else if c.next_float() < 0.05 {
                m.out.push(Out::FoxSniff);
            }
            if reached {
                *try_ticks -= 1;
            } else {
                *try_ticks += 1;
                // `Fox.FoxEatBerriesGoal.shouldRecalculatePath`: `tryTicks % 100`.
                if (*try_ticks).rem_euclid(100) == 0 {
                    move_to(
                        m,
                        c,
                        [
                            f64::from(p[0]) + 0.5,
                            f64::from(p[1]) + 1.0,
                            f64::from(p[2]) + 0.5,
                        ],
                        0,
                        1.2,
                    );
                }
            }
        }
        // `Fox.FoxSearchForItemsGoal.tick`: каждый тик держит путь к предмету.
        Goal::FoxSearchForItems { target } => {
            if m.equipment[0].is_some() {
                return;
            }
            if let Some(pos) = target.and_then(|id| c.s.items.iter().find(|i| i.id == id)) {
                let to = pos.pos;
                move_to(m, c, to, 1, 1.2);
            }
        }
        // `Rabbit.RaidGardenGoal.tick`: дойти и откусить одну стадию моркови.
        Goal::RabbitRaidGarden {
            target,
            next_start,
            try_ticks,
            can_raid,
            ..
        } => {
            let Some(p) = *target else { return };
            m.look_ctl.look([
                f64::from(p[0]) + 0.5,
                f64::from(p[1]) + 0.5,
                f64::from(p[2]) + 0.5,
            ]);
            let reached = closer_to_block(m.pos, p, 1.0);
            if reached {
                if *can_raid {
                    let age = c.info(p).carrot_age;
                    if let Some(age) = age {
                        m.out.push(Out::RabbitRaid {
                            pos: p,
                            age: age.checked_sub(1),
                        });
                        m.more_carrot_ticks = 40;
                    }
                }
                *can_raid = false;
                *next_start = 10;
            } else {
                *try_ticks += 1;
                if (*try_ticks).rem_euclid(40) == 0 {
                    move_to(
                        m,
                        c,
                        [
                            f64::from(p[0]) + 0.5,
                            f64::from(p[1]),
                            f64::from(p[2]) + 0.5,
                        ],
                        0,
                        0.7,
                    );
                }
            }
        }
        Goal::BreakDoor(g) => {
            let Some(door) = g.door else { return };
            // `BreakDoorGoal.tick`: раз в 20 тиков звук удара и взмах.
            if c.next_int(20) == 0 {
                m.out.push(Out::DoorHit(door));
            }
            g.break_time += 1;
            let progress = (g.break_time * 10 / 240).min(10);
            if progress != g.last_progress {
                g.last_progress = progress;
                m.out.push(Out::DoorBreakProgress {
                    pos: door,
                    progress,
                });
            }
            if g.break_time == 240 {
                m.out.push(Out::DoorBroken(door));
            }
        }
        Goal::AvoidPlayer {
            walk, sprint, from, ..
        }
        | Goal::AvoidKin {
            walk, sprint, from, ..
        } => {
            m.nav.speed = if dist2(m.pos, *from) < 49.0 {
                *sprint
            } else {
                *walk
            };
        }
        Goal::OcelotAttack {
            target,
            attack_time,
        } => {
            let Some(p) = target.and_then(|t| c.prey(t)) else {
                return;
            };
            m.look_ctl.set(p.eye(), 30.0, 30.0);
            let radius = m.size().0 * 2.0;
            let radius = radius * radius;
            let d = dist2(m.pos, p.pos);
            let speed = if d > radius && d < 16.0 {
                1.33
            } else if d < 225.0 {
                0.6
            } else {
                0.8
            };
            move_to(m, c, p.pos, 1, speed);
            *attack_time = (*attack_time - 1).max(0);
            if d > radius || *attack_time > 0 {
                return;
            }
            *attack_time = 20;
            m.strike = Some(p.uuid);
        }
        Goal::TurtleGoWater { target } => {
            if let Some(p) = *target {
                let to = [
                    f64::from(p[0]) + 0.5,
                    f64::from(p[1]),
                    f64::from(p[2]) + 0.5,
                ];
                move_to(m, c, to, 1, 1.0);
            }
        }
        Goal::TurtleGoHome { target, tries } => {
            *tries += 1;
            if let Some(p) = *target {
                let to = [
                    f64::from(p[0]) + 0.5,
                    f64::from(p[1]),
                    f64::from(p[2]) + 0.5,
                ];
                move_to(m, c, to, 1, 1.0);
            }
        }
        Goal::TurtleTravel { target, tries } => {
            *tries += 1;
            if m.nav.is_done() {
                let Some(p) = swim_pos(m, c, 16, 4) else {
                    *tries = 100;
                    return;
                };
                *target = Some([
                    p[0].floor() as i32,
                    p[1].floor() as i32,
                    p[2].floor() as i32,
                ]);
            }
            if let Some(p) = *target {
                let to = [
                    f64::from(p[0]) + 0.5,
                    f64::from(p[1]),
                    f64::from(p[2]) + 0.5,
                ];
                move_to(m, c, to, 1, 1.0);
            }
        }
        Goal::TurtleLayEgg { time, cooldown } => {
            let Some(home) = m.turtle_home else {
                return;
            };
            let to = [
                f64::from(home[0]) + 0.5,
                f64::from(home[1]),
                f64::from(home[2]) + 0.5,
            ];
            if !m.turtle_laying {
                if dist2(m.pos, to) > 4.0 {
                    move_to(m, c, to, 1, 1.0);
                    return;
                }
                m.turtle_laying = true;
                m.nav.stop();
                *time = 100;
                return;
            }
            m.nav.stop();
            *time -= 1;
            if *time <= 0 {
                m.out.push(Out::TurtleEgg(home));
                m.turtle_has_egg = false;
                m.turtle_laying = false;
                *cooldown = 600;
            }
        }
        Goal::SnifferDig {
            phase,
            time,
            target,
            ..
        } => {
            if *time > 0 {
                *time -= 1;
                return;
            }
            if *phase == 0 {
                let Some(p) = *target else {
                    return;
                };
                let to = [
                    f64::from(p[0]) + 0.5,
                    f64::from(p[1]) + 1.0,
                    f64::from(p[2]) + 0.5,
                ];
                if dist2(m.pos, to) > 4.0 {
                    move_to(m, c, to, 1, 1.0);
                    return;
                }
                *phase = 1;
                m.sniffer_state = super::SNIFFER_SNIFFING;
                *time = 20;
                return;
            }
            match *phase {
                1 => {
                    *phase = 2;
                    m.sniffer_state = super::SNIFFER_SEARCHING;
                    *time = 20;
                }
                2 => {
                    *phase = 3;
                    m.sniffer_state = super::SNIFFER_DIGGING;
                    m.sniffer_seed_tick = m.tick_count as i32 + 120;
                    *time = 120;
                }
                3 => {
                    m.out.push(Out::SnifferDig);
                    *phase = 4;
                    m.sniffer_state = super::SNIFFER_RISING;
                    m.sniffer_seed_tick = 0;
                    *time = 20;
                }
                // `SnifferAi.FeelingHappy`: после подъёма снюффер 2–5 секунд
                // радуется, играет `entity.sniffer.happy` и только потом замирает.
                4 => {
                    *phase = 5;
                    m.sniffer_state = super::SNIFFER_FEELING_HAPPY;
                    m.out.push(Out::SnifferHappy);
                    *time = 40 + c.next_int(61);
                }
                _ => {
                    *phase = 6;
                    m.sniffer_state = super::SNIFFER_IDLING;
                }
            }
        }
        Goal::FrogTongue { target, time } => {
            let Some(p) = target.and_then(|t| c.prey(t)) else {
                *target = None;
                return;
            };
            m.look_ctl.set(p.eye(), 30.0, 30.0);
            if *time == 0 {
                m.out.push(Out::FrogTongue(Some(p.uuid)));
                m.strike = Some(p.uuid);
            }
            *time += 1;
            if *time >= 10 {
                m.out.push(Out::FrogTongue(None));
                *target = None;
            }
        }
        Goal::PandaIdle { time, .. } => {
            *time -= 1;
            m.nav.stop();
        }
        Goal::GoatRam {
            cooldown,
            target,
            prepare,
            ram,
        } => {
            let Some(p) = target.and_then(|t| c.prey(t)) else {
                *target = None;
                return;
            };
            m.look_ctl.set(p.eye(), 30.0, 30.0);
            if *prepare > 0 {
                *prepare -= 1;
                return;
            }
            *ram += 1;
            if super::in_reach(m, &p) {
                m.strike = Some(p.uuid);
                m.out.push(Out::GoatSound(if m.goat_screaming {
                    "minecraft:entity.goat.screaming.ram_impact"
                } else {
                    "minecraft:entity.goat.ram_impact"
                }));
                // `RamTarget.hasRammedHornBreakingBlock` + `Goat.dropHorn`.
                m.out.push(Out::GoatHornBreak);
                *cooldown = goat_ram_cooldown(m, c);
                *target = None;
                m.nav.stop();
                return;
            }
            if *ram >= 60 {
                *cooldown = goat_ram_cooldown(m, c);
                *target = None;
                m.nav.stop();
                return;
            }
            let speed = if m.is_baby() { 1.0 } else { 2.5 };
            move_to(m, c, p.pos, 1, speed);
        }
        Goal::Melee(g) => melee_tick(g, m, c),
        Goal::Swell { target } => {
            // `SwellGoal.tick`: цель далеко (> 7) или не видна — сдуваться.
            m.swell_dir = match target.and_then(|t| c.player(t)) {
                Some(p) if dist2(m.pos, p.pos) <= 49.0 && c.sees(m, &p) => 1,
                _ => -1,
            };
        }
        Goal::RangedBow(g) => bow_tick(g, m, c),
        Goal::LlamaSpit {
            attack_time,
            see_time,
        } => llama_spit_tick(attack_time, see_time, m, c),
        Goal::RangedCrossbow(g) => crossbow_tick(g, m, c),
        Goal::Patrol {
            speed,
            leader_speed,
            cooldown_until,
        } => patrol_tick(*speed, *leader_speed, cooldown_until, m, c),
        Goal::HoldGround { radius_sqr } => hold_ground_tick(*radius_sqr, m, c),
        Goal::ObtainBanner { item } => obtain_banner_tick(*item, m, c),
        Goal::RaidPathfind {
            speed,
            next_recruit,
        } => raid_pathfind_tick(*speed, next_recruit, m, c),
        Goal::RaidMoveVillage {
            speed, poi, stuck, ..
        } => raid_move_village_tick(*speed, *poi, stuck, m, c),
        Goal::RaidCelebration => {
            if c.next_int(50) == 0 {
                m.out.push(Out::RaiderCelebrate);
            }
            if !m.passenger && c.next_int(25) == 0 {
                m.jump = true;
            }
        }
        Goal::CatRelax => cat_relax_tick(m, c),
        Goal::CatSitOnBlock => cat_sit_tick(m, c),
        Goal::CatLieOnBlock => cat_lie_tick(m, c),
        Goal::CubeFloat => {
            if c.next_float() < 0.8 {
                m.jump = true;
            }
            m.cube.set_wanted_movement(1.2);
        }
        Goal::CubeAttack { .. } => {
            if let Some(p) = m.target.and_then(|t| c.prey(t)) {
                look_at(m, &p, 10.0, 10.0);
            }
            let deals = super::cube::deals_damage(m);
            m.cube.set_direction(m.yaw, deals);
        }
        Goal::CubeRandomDir { chosen, next } => {
            *next -= 1;
            if *next <= 0 {
                *next = reduced(40 + c.next_int(60));
                *chosen = c.next_int(360) as f32;
            }
            m.cube.set_direction(*chosen, false);
        }
        Goal::CubeKeepJumping => m.cube.set_wanted_movement(1.0),
        Goal::SulfurTempt { player, .. } => {
            let baby = m.is_baby();
            if let Some(cur) =
                c.s.tempters
                    .iter()
                    .filter(|t| {
                        t.kind
                            == if baby {
                                super::TEMPER_FOOD
                            } else {
                                super::TEMPER_SWALLOW
                            }
                    })
                    .filter(|t| dist2(t.pos, m.pos) <= 64.0)
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
            {
                *player = Some(*cur);
            }
            if let Some(p) = *player {
                let eye = [p.pos[0], p.pos[1] + super::PLAYER_EYE, p.pos[2]];
                let dx = eye[0] - m.pos[0];
                let dz = eye[2] - m.pos[2];
                let dy = eye[1] - m.eye()[1];
                let d = (dx * dx + dz * dz).sqrt();
                let yaw = (path::atan2(dz, dx) * 57.2957763671875) as f32 - 90.0;
                let pitch = -(path::atan2(dy, d) * 57.2957763671875) as f32;
                let dd = |a: f32, b: f32| (b - a + 180.0).rem_euclid(360.0) - 180.0;
                m.yaw += dd(m.yaw, yaw).clamp(-10.0, 10.0);
                m.head_yaw = m.yaw;
                m.pitch += dd(m.pitch, pitch).clamp(-10.0, 10.0);
                m.cube.set_direction(m.yaw, true);
            }
        }
        Goal::SulfurSearch { target } => {
            if let Some(i) = target.and_then(|id| c.s.items.iter().find(|i| i.id == id)) {
                let eye = i.pos;
                let dx = eye[0] - m.pos[0];
                let dz = eye[2] - m.pos[2];
                let dy = eye[1] - m.eye()[1];
                let d = (dx * dx + dz * dz).sqrt();
                let yaw = (path::atan2(dz, dx) * 57.2957763671875) as f32 - 90.0;
                let pitch = -(path::atan2(dy, d) * 57.2957763671875) as f32;
                let dd = |a: f32, b: f32| (b - a + 180.0).rem_euclid(360.0) - 180.0;
                m.yaw += dd(m.yaw, yaw).clamp(-10.0, 10.0);
                m.head_yaw = m.yaw;
                m.pitch += dd(m.pitch, pitch).clamp(-10.0, 10.0);
                m.cube.set_direction(m.yaw, true);
            }
        }
        Goal::PhantomTarget { .. } => {}
        // `PhantomAttackStrategyGoal.tick`: через `nextSweepTick` полных
        // проходов — пикирование (`SWOOP`), новый якорь над целью,
        // задержка `(8..11) × 20` (reduced) и звук `entity.phantom.swoop`.
        Goal::PhantomAttackStrategy { next_sweep } => {
            if m.phantom_phase == super::PHANTOM_CIRCLE {
                *next_sweep -= 1;
                if *next_sweep <= 0 {
                    m.phantom_phase = super::PHANTOM_SWOOP;
                    phantom_set_anchor_above_target(m, c);
                    *next_sweep = reduced((8 + c.next_int(4)) * 20);
                    m.out.push(Out::PhantomSwoop);
                }
            }
        }
        // `PhantomSweepAttackGoal.tick`: цель — точка `getY(0.5)` цели;
        // пересечение рамок с запасом 0.2 — укус и возврат в CIRCLE.
        Goal::PhantomSweepAttack { .. } => {
            if let Some(p) = m.target.and_then(|t| c.prey(t)) {
                m.phantom_move_target = [p.pos[0], p.pos[1] + 0.9, p.pos[2]];
                let (w, h) = m.size();
                let half = w / 2.0 + 0.2 + super::PLAYER_SIZE.0 / 2.0;
                let hit = (m.pos[0] - p.pos[0]).abs() < half
                    && (m.pos[2] - p.pos[2]).abs() < half
                    && m.pos[1] - 0.2 < p.pos[1] + super::PLAYER_SIZE.1
                    && m.pos[1] + h + 0.2 > p.pos[1];
                if hit {
                    m.strike = Some(p.uuid);
                    m.phantom_phase = super::PHANTOM_CIRCLE;
                    m.out.push(Out::PhantomBite);
                } else if m.horizontal_collision || was_hurt_recently(m) {
                    m.phantom_phase = super::PHANTOM_CIRCLE;
                }
            }
        }
        // `PhantomCircleAroundAnchorGoal.tick`.
        Goal::PhantomCircleAroundAnchor {
            angle,
            distance,
            height,
            clockwise,
        } => {
            if c.next_int(reduced(350)) == 0 {
                *height = -4.0 + c.next_float() * 9.0;
            }
            if c.next_int(reduced(250)) == 0 {
                *distance += 1.0;
                if *distance > 15.0 {
                    *distance = 5.0;
                    *clockwise = -*clockwise;
                }
            }
            if c.next_int(reduced(450)) == 0 {
                *angle = c.next_float() * 2.0 * std::f32::consts::PI;
                let (d, h, cw) = (*distance, *height, *clockwise);
                phantom_circle_select_next(m, angle, d, h, cw);
            }
            if phantom_touching_target(m) {
                let (d, h, cw) = (*distance, *height, *clockwise);
                phantom_circle_select_next(m, angle, d, h, cw);
            }
            let block = m.pos.map(|v| v.floor() as i32);
            let below = [block[0], block[1] - 1, block[2]];
            if m.phantom_move_target[1] < m.pos[1] && !phantom_empty_block(c, below) {
                *height = (*height).max(1.0);
                let (d, h, cw) = (*distance, *height, *clockwise);
                phantom_circle_select_next(m, angle, d, h, cw);
            }
            let above = [block[0], block[1] + 1, block[2]];
            if m.phantom_move_target[1] > m.pos[1] && !phantom_empty_block(c, above) {
                *height = (*height).min(-1.0);
                let (d, h, cw) = (*distance, *height, *clockwise);
                phantom_circle_select_next(m, angle, d, h, cw);
            }
        }
        Goal::Panic { .. }
        | Goal::Stroll { .. }
        | Goal::SilverfishMerge { .. }
        | Goal::NearestPlayer { .. }
        | Goal::HurtBy { .. }
        | Goal::NearestPrey { .. }
        | Goal::NearestOfKind { .. }
        | Goal::HuntHoglin { .. }
        | Goal::DefendTrusted { .. }
        | Goal::TraderDefend { .. }
        | Goal::RestrictSun
        | Goal::FleeSun { .. }
        | Goal::PandaSneeze
        | Goal::GoatLongJump { .. }
        | Goal::Leap { .. } => {}
    }
}

/// `RangedBowAttackGoal.tick`.
fn llama_spit_tick(attack_time: &mut i32, see_time: &mut i32, m: &mut Mob, c: &mut Ctx) {
    let Some(t) = m.target else {
        return;
    };
    let Some(p) = c.prey(t).or_else(|| c.player(t)) else {
        return;
    };
    let d2 = dist2(m.pos, p.pos);
    let see = c.sees(m, &p);
    if see {
        *see_time += 1;
    } else {
        *see_time = 0;
    }
    if d2 > 400.0 || *see_time < 5 {
        move_to(m, c, p.pos, 1, 1.25);
    } else {
        m.nav.stop();
    }
    m.look_ctl.set(p.eye(), 30.0, MAX_HEAD_X);
    *attack_time -= 1;
    if *attack_time == 0 {
        if see {
            m.out.push(Out::LlamaSpit { target: t });
            *attack_time = 40;
        }
    } else if *attack_time < 0 {
        *attack_time = 40;
    }
}

fn bow_tick(g: &mut RangedBow, m: &mut Mob, c: &mut Ctx) {
    let Some(p) = m.target.and_then(|t| c.prey(t).or_else(|| c.player(t))) else {
        return;
    };
    let d2 = dist2(m.pos, p.pos);
    let see = c.sees(m, &p);
    if see != (g.see_time > 0) {
        g.see_time = 0;
    }
    if see {
        g.see_time += 1;
    } else {
        g.see_time -= 1;
    }
    if d2 <= f64::from(BOW_RADIUS_SQR) && g.see_time >= 20 {
        m.nav.stop();
        g.strafing_time += 1;
    } else {
        move_to(m, c, p.pos, 0, g.speed);
        g.strafing_time = -1;
    }
    if g.strafing_time >= 20 {
        if c.next_float() < 0.3 {
            g.clockwise = !g.clockwise;
        }
        if c.next_float() < 0.3 {
            g.backwards = !g.backwards;
        }
        g.strafing_time = 0;
    }
    if g.strafing_time > -1 {
        if d2 > f64::from(BOW_RADIUS_SQR * 0.75) {
            g.backwards = false;
        } else if d2 < f64::from(BOW_RADIUS_SQR * 0.25) {
            g.backwards = true;
        }
        m.move_ctl.strafe(
            if g.backwards { -0.5 } else { 0.5 },
            if g.clockwise { 0.5 } else { -0.5 },
        );
        look_at(m, &p, 30.0, 30.0);
    } else {
        m.look_ctl.set(p.eye(), 30.0, 30.0);
    }
    if let Some(ticks) = m.using_item {
        if !see && g.see_time < -60 {
            m.using_item = None;
        } else if see && ticks >= 20 {
            m.using_item = None;
            m.out.push(Out::Shoot {
                target: p.uuid,
                power: bow_power(ticks),
            });
            g.attack_time = g
                .fixed_interval
                .unwrap_or_else(|| bow_interval(c.s.difficulty));
        }
    } else {
        g.attack_time -= 1;
        if g.attack_time <= 0 && g.see_time >= -60 {
            m.using_item = Some(0);
        }
    }
}

/// `PatrollingMonster.registerGoals`: `LongDistancePatrolGoal(0.7, 0.595)`.
fn patrol() -> Goal {
    Goal::Patrol {
        speed: 0.7,
        leader_speed: 0.595,
        cooldown_until: 0,
    }
}

/// `MoveToTargetPosGoal` для кошки: блок считается достигнутым в пределах
/// одной клетки от его центра.
fn cat_move_to_block(m: &mut Mob, c: &mut Ctx, target: [i32; 3], speed: f64) -> bool {
    let center = [
        f64::from(target[0]) + 0.5,
        f64::from(target[1]),
        f64::from(target[2]) + 0.5,
    ];
    let reached = dist2(m.pos, center) <= 1.5;
    if !reached {
        move_to(m, c, center, 0, speed);
    } else {
        m.nav.stop();
    }
    reached
}

/// `CatRelaxOnOwnerGoal.tick`: идти к кровати/блоку владельца; в 2.5
/// (квадрат расстояния) 16 тиков лежать, до этого — relaxed и смотреть на
/// владельца; вдали снова встать.
fn cat_relax_tick(m: &mut Mob, c: &mut Ctx) {
    let Some(target) = m.cat_relax_target else {
        return;
    };
    let goal = [
        f64::from(target[0]) + 0.5,
        f64::from(target[1]),
        f64::from(target[2]) + 0.5,
    ];
    move_to(m, c, goal, 0, 1.1);
    let Some(owner) = m.cat_relax_owner_pos else {
        return;
    };
    if dist2(m.pos, owner) < 2.5 {
        m.cat_relax_ticks += 1;
        if m.cat_relax_ticks > 16 {
            m.cat_lying = true;
            m.cat_relaxed = false;
        } else {
            m.look_ctl
                .set([owner[0], owner[1] + 1.6, owner[2]], 45.0, 45.0);
            m.cat_relaxed = true;
        }
    } else {
        m.cat_lying = false;
    }
}

/// `CatSitOnBlockGoal.tick`: дойти до блока и сесть на него.
fn cat_sit_tick(m: &mut Mob, c: &mut Ctx) {
    let Some(target) = m.cat_sit_target else {
        return;
    };
    m.sitting = false;
    if cat_move_to_block(m, c, target, 0.8) {
        m.sitting = true;
        m.cat_sit_target = None;
        m.cat_sit_next = m.tick_count.saturating_add(120);
    }
}

/// `CatLieOnBlockGoal.tick`: дойти до блока и лечь; в пути не лежать.
fn cat_lie_tick(m: &mut Mob, c: &mut Ctx) {
    let Some(target) = m.cat_lie_target else {
        return;
    };
    m.sitting = false;
    m.cat_lying = cat_move_to_block(m, c, target, 1.1);
}

/// `Raider.HoldGroundAttackGoal.canUse`: патрульный разбойник вне рейда с
/// целью, ещё не агрессивный, и обидчик не игрок.
fn hold_ground_eligible(m: &Mob, players: &[Prey]) -> bool {
    m.species.is_raider()
        && m.patrolling
        && m.raider_raid_id.is_none()
        && m.target.is_some()
        && !m.aggressive
        && m.last_hurt_by
            .is_none_or(|(uuid, _)| !players.iter().any(|p| p.uuid == uuid))
}

/// `Raider.HoldGroundAttackGoal.tick`: держать дистанцию 10 блоков, смотреть
/// на цель и изредка подавать ambient-звук; в 10 блоках — перейти в атаку.
fn hold_ground_tick(radius_sqr: f64, m: &mut Mob, c: &mut Ctx) {
    let Some(target) = m.target else {
        return;
    };
    let Some(p) = c.player(target).or_else(|| c.prey(target)) else {
        return;
    };
    if dist2(m.pos, p.pos) > radius_sqr {
        m.look_ctl.set(p.eye(), 30.0, 30.0);
        if c.next_int(50) == 0 {
            m.out.push(Out::RaiderAmbient);
        }
    } else {
        m.aggressive = true;
    }
}

/// `LongDistancePatrolGoal.canUse` (`canContinueToUse` тот же): патрульный
/// без цели, с точкой пути и вне перерыва после неудачного пути.
fn patrol_can_use(m: &Mob, cooldown_until: u32) -> bool {
    m.patrolling
        && m.target.is_none()
        && m.patrol_target.is_some()
        && m.tick_count >= cooldown_until
}

/// `PatrollingMonster.findPatrolTarget`: точка в ±500 блоках по X и Z.
pub fn find_patrol_target(m: &mut Mob, c: &mut Ctx) {
    let b = block_of(m.pos);
    let dx = -500 + c.next_int(1000);
    let dz = -500 + c.next_int(1000);
    m.patrol_target = Some([b[0] + dx, b[1], b[2] + dz]);
}

fn block_of(p: [f64; 3]) -> [i32; 3] {
    [
        p[0].floor() as i32,
        p[1].floor() as i32,
        p[2].floor() as i32,
    ]
}

/// `Heightmap.Types.MOTION_BLOCKING_NO_LEAVES` у столбца рядом с `near`:
/// первый воздух над твёрдым блоком или жидкостью, листва не в счёт.
/// ИИ видит только клетки, поэтому столбец ищется в ±64 блоках от моба.
fn column_top(c: &Ctx, x: i32, z: i32, near: i32) -> i32 {
    let blocks = |y: i32| {
        let cell = path::cell(c.w, [x, y, z]);
        cell.kind != path::PathType::Leaves
            && (cell.has(path::Cell::SOLID)
                || matches!(cell.kind, path::PathType::Water | path::PathType::Lava))
    };
    let mut y = near;
    if blocks(y) {
        while y < near + 64 && blocks(y) {
            y += 1;
        }
        return y;
    }
    while y > c.w.min_y && y > near - 64 {
        if blocks(y - 1) {
            return y;
        }
        y -= 1;
    }
    near
}

/// `LongDistancePatrolGoal.tick`: когда путь кончился — лидер у цели берёт
/// новую, иначе шаг на 10 блоков к цели с уводом вбок (`yRot(90) × 0.4`);
/// лидер раздаёт точку спутникам в 16 блоках. Без спутников патруль
/// распадается. Неудачный путь — случайный шаг и перерыв 200 тиков.
fn patrol_tick(speed: f64, leader_speed: f64, cooldown_until: &mut u32, m: &mut Mob, c: &mut Ctx) {
    if !m.nav.is_done() {
        return;
    }
    let leader = m.patrol_leader;
    let reach = m.size().0 / 2.0 + 16.0;
    let (_, h) = m.size();
    let me = c.s.entity_id;
    let companions =
        c.s.kin
            .iter()
            .filter(|k| {
                k.id != me
                    && k.species.is_raider()
                    && (k.pos[0] - m.pos[0]).abs() <= reach
                    && (k.pos[2] - m.pos[2]).abs() <= reach
                    && k.pos[1] <= m.pos[1] + h + 16.0
                    && k.pos[1] >= m.pos[1] - 16.0 - k.species.size().1
            })
            .count();
    if m.patrolling && companions == 0 {
        m.patrolling = false;
        return;
    }
    let Some(t) = m.patrol_target else {
        return;
    };
    let center = [
        f64::from(t[0]) + 0.5,
        f64::from(t[1]) + 0.5,
        f64::from(t[2]) + 0.5,
    ];
    if leader && dist2(center, m.pos) < 100.0 {
        find_patrol_target(m, c);
        return;
    }
    let target = [
        f64::from(t[0]) + 0.5,
        f64::from(t[1]),
        f64::from(t[2]) + 0.5,
    ];
    let dir = [
        m.pos[0] - target[0],
        m.pos[1] - target[1],
        m.pos[2] - target[2],
    ];
    // `Vec3.yRot(90°)`: x' = x·cos + z·sin, z' = z·cos − x·sin (в float).
    let (cos, sin) = (
        f64::from(std::f32::consts::FRAC_PI_2.cos()),
        f64::from(std::f32::consts::FRAC_PI_2.sin()),
    );
    let rot = [
        dir[0] * cos + dir[2] * sin,
        dir[1],
        dir[2] * cos - dir[0] * sin,
    ];
    let aim = [
        rot[0] * 0.4 + target[0],
        rot[1] * 0.4 + target[1],
        rot[2] * 0.4 + target[2],
    ];
    let v = [aim[0] - m.pos[0], aim[1] - m.pos[1], aim[2] - m.pos[2]];
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let n = if len < 1.0e-5 {
        [0.0; 3]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    };
    let dest = block_of([
        n[0] * 10.0 + m.pos[0],
        n[1] * 10.0 + m.pos[1],
        n[2] * 10.0 + m.pos[2],
    ]);
    let near = block_of(m.pos)[1];
    let bp = [dest[0], column_top(c, dest[0], dest[2], near), dest[2]];
    let to = [f64::from(bp[0]), f64::from(bp[1]), f64::from(bp[2])];
    if !move_to(m, c, to, 1, if leader { leader_speed } else { speed }) {
        // `moveRandomly`: точка в ±8 блоках на высоте столбца.
        let b = block_of(m.pos);
        let x = b[0] - 8 + c.next_int(16);
        let z = b[2] - 8 + c.next_int(16);
        let y = column_top(c, x, z, b[1]);
        move_to(m, c, [f64::from(x), f64::from(y), f64::from(z)], 1, speed);
        *cooldown_until = m.tick_count + 200;
    } else if leader {
        m.out.push(Out::PatrolTarget(bp));
    }
}

/// `Raider.ALLOWED_ITEMS` / `is_ominous_banner`: белое знамя с именем
/// `block.minecraft.ominous_banner` и без задержки подбора.
fn is_ominous_banner_stack(stack: &super::Stack) -> bool {
    chunkwake_protocol::components::get(stack.extra)
        .custom_name
        .as_deref()
        .is_some_and(|name| name.contains("block.minecraft.ominous_banner"))
}

/// `Raider.ObtainRaidLeaderBannerGoal.cannotPickUpBanner`.
fn cannot_pick_up_banner(m: &Mob) -> bool {
    !super::can_be_patrol_leader(m.species)
        || !m.raider_raid_ongoing
        || m.raider_raid_has_leader
        || m.equipment[5].as_ref().is_some_and(is_ominous_banner_stack)
}

/// `ObtainRaidLeaderBannerGoal.canUse`: ближайшее доступное знамя в
/// `boundingBox.inflate(follow_range, 8, follow_range)`.
fn ominous_banner_near(m: &Mob, c: &Ctx) -> Option<i32> {
    let range = m.follow_range();
    let (w, h) = m.size();
    c.s.items
        .iter()
        .filter(|i| i.ominous_banner && i.pickup_delay == 0)
        .filter(|i| {
            (i.pos[0] - m.pos[0]).abs() <= range + w / 2.0 + 0.125
                && (i.pos[2] - m.pos[2]).abs() <= range + w / 2.0 + 0.125
                && i.pos[1] <= m.pos[1] + h + 8.0
                && i.pos[1] + 0.25 >= m.pos[1] - 8.0
        })
        .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
        .map(|i| i.id)
}

/// `ObtainRaidLeaderBannerGoal.tick`: поднять знамя в 1.414 блока.
fn obtain_banner_tick(item: Option<i32>, m: &mut Mob, c: &mut Ctx) {
    let Some(id) = item else { return };
    let Some(item) = c.s.items.iter().find(|i| i.id == id) else {
        return;
    };
    if dist2(m.pos, item.pos) < 1.414 * 1.414 {
        m.out.push(Out::RaidBannerPickup(id));
    }
}

/// `PathfindToRaidGoal.tick`: раз в 20 тиков зовёт соседних разбойников,
/// при простое навигации идёт к центру рейда (15×4, ±90°).
fn raid_pathfind_tick(speed: f64, next_recruit: &mut u32, m: &mut Mob, c: &mut Ctx) {
    let Some(center) = m.raider_raid_center else {
        return;
    };
    if m.tick_count >= *next_recruit {
        *next_recruit = m.tick_count.saturating_add(20);
        m.out.push(Out::RaidRecruit);
    }
    if m.nav.is_done() {
        let center = [
            f64::from(center[0].floor() as i32) + 0.5,
            f64::from(center[1].floor() as i32),
            f64::from(center[2].floor() as i32) + 0.5,
        ];
        if let Some(dest) = pos_towards(m, c, 15, 4, center, std::f64::consts::FRAC_PI_2) {
            move_to(m, c, dest, 1, speed);
        }
    }
}

/// `Raider.RaiderMoveThroughVillageGoal.canUse`: рейд активен и не окончен,
/// нет цели и есть непосещённый дом (`minecraft:home`) в 48 блоках.
fn raid_move_village_can_use(
    m: &Mob,
    c: &mut Ctx,
    poi: &mut Option<[i32; 3]>,
    visited: &mut Vec<[i32; 3]>,
    stuck: &mut bool,
) -> bool {
    if visited.len() > 2 {
        visited.remove(0);
    }
    if !m.raider_raid_ongoing || m.target.is_some() {
        return false;
    }
    let base = block_of(m.pos);
    let homes: Vec<[i32; 3]> = m
        .raid_homes
        .iter()
        .copied()
        .filter(|h| !visited.contains(h))
        .filter(|h| {
            let dx = i64::from(h[0] - base[0]);
            let dy = i64::from(h[1] - base[1]);
            let dz = i64::from(h[2] - base[2]);
            dx * dx + dy * dy + dz * dz <= 48 * 48
        })
        .collect();
    if homes.is_empty() {
        return false;
    }
    let pick = c.next_int(homes.len() as i32) as usize;
    *poi = Some(homes[pick]);
    *stuck = false;
    true
}

/// `Raider.RaiderMoveThroughVillageGoal.tick`: при конце пути — новая точка
/// в 16×7 (или 8×7) в секторе ±18°/±90° к дому; иначе застревает.
fn raid_move_village_tick(
    speed: f64,
    poi: Option<[i32; 3]>,
    stuck: &mut bool,
    m: &mut Mob,
    c: &mut Ctx,
) {
    let Some(p) = poi else { return };
    if !m.nav.is_done() {
        return;
    }
    let center = [
        f64::from(p[0]) + 0.5,
        f64::from(p[1]),
        f64::from(p[2]) + 0.5,
    ];
    let dest = match pos_towards(m, c, 16, 7, center, std::f64::consts::PI / 10.0) {
        Some(d) => Some(d),
        None => pos_towards(m, c, 8, 7, center, std::f64::consts::FRAC_PI_2),
    };
    match dest {
        Some(dest) => {
            move_to(m, c, dest, 1, speed);
        }
        None => *stuck = true,
    }
}

/// `RangedCrossbowAttackGoal.tick`: подойти, зарядить 25 тиков, выждать
/// `20 + nextInt(20)` и выстрелить, если цель видна.
fn crossbow_tick(g: &mut RangedCrossbow, m: &mut Mob, c: &mut Ctx) {
    let Some(p) = m.target.and_then(|t| c.prey(t).or_else(|| c.player(t))) else {
        return;
    };
    let see = c.sees(m, &p);
    if see != (g.see_time > 0) {
        g.see_time = 0;
    }
    if see {
        g.see_time += 1;
    } else {
        g.see_time -= 1;
    }
    let d2 = dist2(m.pos, p.pos);
    let approach = (d2 > CROSSBOW_RADIUS_SQR || g.see_time < 5) && g.attack_delay == 0;
    if approach {
        g.update_path_delay -= 1;
        if g.update_path_delay <= 0 {
            // `canRun`: бегом, только пока арбалет не заряжается.
            let speed = if g.state == 0 { g.speed } else { g.speed * 0.5 };
            move_to(m, c, p.pos, 0, speed);
            // `PATHFINDING_DELAY_RANGE`: 1–2 секунды.
            g.update_path_delay = 20 + c.next_int(21);
        }
    } else {
        g.update_path_delay = 0;
        m.nav.stop();
    }
    m.look_ctl.set(p.eye(), 30.0, 30.0);
    match g.state {
        0 => {
            if !approach {
                m.using_item = Some(0);
                g.state = 1;
            }
        }
        1 => match m.using_item {
            None => g.state = 0,
            Some(t) if t >= CROSSBOW_CHARGE => {
                m.using_item = None;
                g.state = 2;
                g.attack_delay = 20 + c.next_int(20);
            }
            Some(_) => {}
        },
        2 => {
            g.attack_delay -= 1;
            if g.attack_delay == 0 {
                g.state = 3;
            }
        }
        _ => {
            if see {
                m.out.push(Out::ShootCrossbow { target: p.uuid });
                g.state = 0;
            }
        }
    }
}

/// `MeleeAttackGoal.tick` (+ `ZombieAttackGoal.tick`).
fn melee_tick(g: &mut Melee, m: &mut Mob, c: &mut Ctx) {
    if let Some(p) = m.target.and_then(|t| target_prey(m, c, t)) {
        m.look_ctl.set(p.eye(), 30.0, 30.0);
        g.recalc = (g.recalc - 1).max(0);
        if (g.follow || c.sees(m, &p))
            && g.recalc <= 0
            && (g.pathed == [0.0; 3] || dist2(p.pos, g.pathed) >= 1.0 || c.next_float() < 0.05)
        {
            g.pathed = p.pos;
            g.recalc = 4 + c.next_int(7);
            let d = dist2(m.pos, p.pos);
            if d > 1024.0 {
                g.recalc += 10;
            } else if d > 256.0 {
                g.recalc += 5;
            }
            if !move_to(m, c, p.pos, 0, g.speed) {
                g.recalc += 15;
            }
            // `adjustedTickDelay` у цели каждого тика — без изменений.
        }
        g.next_attack = (g.next_attack - 1).max(0);
        // `checkAndPerformAttack`.
        if g.next_attack <= 0 && super::in_reach(m, &p) && c.sees(m, &p) {
            g.next_attack = 20;
            m.strike = Some(p.uuid);
        }
    }
    if g.zombie {
        g.raise_arm += 1;
        m.aggressive = g.raise_arm >= 5 && g.next_attack < 10;
    }
}

/// Цели вида (`registerGoals`, `addBehaviourGoals`): движение и выбор цели.
pub fn for_species(species: Species) -> (Selector, Selector) {
    let info = species.info();
    let stroll_at = |p, speed| {
        (
            p,
            Goal::Stroll {
                speed,
                interval: 120,
                avoid_water: true,
                swim: false,
                to: [0.0; 3],
            },
        )
    };
    let look = |p, range| {
        (
            p,
            Goal::LookAtPlayer {
                range,
                at: None,
                time: 0,
            },
        )
    };
    let around = |p| {
        (
            p,
            Goal::LookAround {
                rel: [0.0; 2],
                time: 0,
            },
        )
    };
    let hurt_by = |p, alert| {
        (
            p,
            Goal::HurtBy {
                alert,
                timestamp: 0,
                tg: TargetState::default(),
            },
        )
    };
    let nearest = |p, day_neutral| {
        (
            p,
            Goal::NearestPlayer {
                interval: reduced(10),
                day_neutral,
                found: None,
                tg: TargetState::default(),
            },
        )
    };
    let of_kind = |p, kind, see, day_neutral, unseen_memory| {
        (
            p,
            Goal::NearestOfKind {
                kind,
                interval: reduced(10),
                see,
                day_neutral,
                tg: TargetState {
                    unseen_memory,
                    ..TargetState::default()
                },
            },
        )
    };
    match species {
        // `Vex`: полёт и удар — в `vex_ai_step`; цели назначает он же.
        Species::Vex => return (Selector::default(), Selector::default()),
        // `Raider.registerGoals` (1/3/4/5) плюс заклинания эвокера.
        Species::Evoker => {
            return (
                Selector::new(
                    vec![
                        (0, Goal::Float),
                        (1, Goal::ObtainBanner { item: None }),
                        (1, Goal::Spellcast),
                        (
                            2,
                            Goal::AvoidPlayer {
                                walk: 0.6,
                                sprint: 1.0,
                                range: 8.0,
                                from: [0.0; 3],
                                to: [0.0; 3],
                            },
                        ),
                        (
                            3,
                            Goal::RaidPathfind {
                                speed: 1.0,
                                next_recruit: 0,
                            },
                        ),
                        (
                            3,
                            Goal::AvoidKin {
                                walk: 0.6,
                                sprint: 1.0,
                                range: 8.0,
                                kind: AvoidKind::Creaking,
                                from: [0.0; 3],
                                to: [0.0; 3],
                            },
                        ),
                        (4, patrol()),
                        (
                            4,
                            Goal::RaidMoveVillage {
                                speed: 1.05,
                                poi: None,
                                visited: Vec::new(),
                                stuck: false,
                            },
                        ),
                        (5, Goal::RaidCelebration),
                        stroll_at(7, 0.5),
                        look(8, 8.0),
                        around(8),
                    ]
                    .into_iter()
                    .collect(),
                ),
                Selector::new(vec![
                    hurt_by(1, true),
                    of_kind(2, PreyKind::Player, true, false, 300),
                    of_kind(3, PreyKind::Villager, false, false, 300),
                    of_kind(3, PreyKind::IronGolem, false, false, 60),
                ]),
            );
        }
        // `Illusioner.registerGoals`: лук, зеркало и слепота, боится крикинга.
        Species::Illusioner => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (1, Goal::ObtainBanner { item: None }),
                    (1, Goal::Spellcast),
                    (
                        3,
                        Goal::RaidPathfind {
                            speed: 1.0,
                            next_recruit: 0,
                        },
                    ),
                    (
                        3,
                        Goal::AvoidKin {
                            walk: 1.0,
                            sprint: 1.2,
                            range: 8.0,
                            kind: AvoidKind::Creaking,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (4, patrol()),
                    (
                        4,
                        Goal::RaidMoveVillage {
                            speed: 1.05,
                            poi: None,
                            visited: Vec::new(),
                            stuck: false,
                        },
                    ),
                    (5, Goal::RaidCelebration),
                    (
                        6,
                        Goal::RangedBow(Box::new(RangedBow::with_interval(0.5, 20))),
                    ),
                    stroll_at(8, 0.6),
                    look(9, 3.0),
                    around(10),
                ]),
                Selector::new(vec![
                    hurt_by(1, true),
                    of_kind(2, PreyKind::Player, true, false, 300),
                    of_kind(3, PreyKind::Villager, false, false, 300),
                    of_kind(3, PreyKind::IronGolem, false, false, 300),
                ]),
            );
        }
        // `Vindicator`: ближний бой; топор без отдельной логики.
        Species::Vindicator => {
            return (
                Selector::new(
                    vec![
                        (0, Goal::Float),
                        (1, Goal::ObtainBanner { item: None }),
                        (
                            1,
                            Goal::AvoidKin {
                                walk: 1.0,
                                sprint: 1.2,
                                range: 8.0,
                                kind: AvoidKind::Creaking,
                                from: [0.0; 3],
                                to: [0.0; 3],
                            },
                        ),
                        (2, Goal::HoldGround { radius_sqr: 100.0 }),
                        (3, Goal::Melee(Box::new(Melee::new(1.0, false)))),
                        (
                            3,
                            Goal::RaidPathfind {
                                speed: 1.0,
                                next_recruit: 0,
                            },
                        ),
                        (4, patrol()),
                        (
                            4,
                            Goal::RaidMoveVillage {
                                speed: 1.05,
                                poi: None,
                                visited: Vec::new(),
                                stuck: false,
                            },
                        ),
                        (5, Goal::RaidCelebration),
                        stroll_at(7, 0.5),
                        look(8, 8.0),
                        around(8),
                    ]
                    .into_iter()
                    .collect(),
                ),
                Selector::new(vec![
                    hurt_by(1, true),
                    of_kind(2, PreyKind::Player, true, false, 60),
                    of_kind(3, PreyKind::Villager, true, false, 60),
                    of_kind(3, PreyKind::IronGolem, true, false, 60),
                    of_kind(4, PreyKind::Any, true, false, 60),
                ]),
            );
        }
        // `Ravager`: `MeleeAttackGoal(1.0, true)`, ходит со скоростью 0.4;
        // удар/стан/рёв делают его неподвижным.
        Species::Ravager => {
            let mut melee = Melee::new(1.0, false);
            melee.follow = true;
            return (
                Selector::new(
                    vec![
                        (1, Goal::Float),
                        (1, Goal::ObtainBanner { item: None }),
                        (3, Goal::Melee(Box::new(melee))),
                        (
                            3,
                            Goal::RaidPathfind {
                                speed: 1.0,
                                next_recruit: 0,
                            },
                        ),
                        (4, patrol()),
                        (
                            4,
                            Goal::RaidMoveVillage {
                                speed: 1.05,
                                poi: None,
                                visited: Vec::new(),
                                stuck: false,
                            },
                        ),
                        (5, Goal::RaidCelebration),
                        stroll_at(7, 0.4),
                        look(8, 8.0),
                        around(8),
                    ]
                    .into_iter()
                    .collect(),
                ),
                Selector::new(vec![
                    hurt_by(2, true),
                    of_kind(3, PreyKind::Player, true, false, 60),
                    of_kind(4, PreyKind::Villager, true, false, 60),
                    of_kind(4, PreyKind::IronGolem, true, false, 60),
                ]),
            );
        }
        // `Shulker`: не ходит; смотрит на игрока, атака — в `shulker_ai_step`.
        // Цели: обидчик (1), игрок (2), защита команды от чужих `Enemy` (3).
        Species::Shulker => {
            return (
                Selector::new(vec![look(1, 8.0), around(8)]),
                Selector::new(vec![
                    hurt_by(1, true),
                    nearest(2, false),
                    of_kind(3, PreyKind::Enemy, true, false, 60),
                ]),
            );
        }
        // `Hoglin`: ближний бой; в Верхнем мире превращается в зоглина.
        Species::Hoglin => {
            let mut attack = Melee::new(1.0, true);
            attack.follow = true;
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (
                        2,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (3, Goal::Melee(Box::new(attack))),
                    (
                        4,
                        Goal::FollowParent {
                            speed: 1.1,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    stroll_at(5, 1.0),
                    look(6, 8.0),
                    around(6),
                ]),
                Selector::new(vec![hurt_by(1, true), nearest(2, false)]),
            );
        }
        // `Zoglin`/`PiglinBrute`: ближний бой с игроком.
        Species::Zoglin | Species::PiglinBrute => {
            let mut attack = Melee::new(1.0, true);
            attack.follow = true;
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (3, Goal::Melee(Box::new(attack))),
                    stroll_at(5, 1.0),
                    look(6, 8.0),
                    around(6),
                ]),
                Selector::new(vec![hurt_by(1, true), nearest(2, false)]),
            );
        }
        // `Breeze`: прыжки, скольжение и ветряные заряды.
        Species::Breeze => {
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (
                        3,
                        Goal::Leap {
                            y: 0.6,
                            target: None,
                        },
                    ),
                    (4, Goal::Melee(Box::new(Melee::new(1.0, false)))),
                    stroll_at(5, 1.0),
                    look(6, 8.0),
                    around(6),
                ]),
                Selector::new(vec![hurt_by(1, true), nearest(2, false)]),
            );
        }
        // `Creaking`: атакует, когда на него не смотрят.
        Species::Creaking => {
            let mut attack = Melee::new(1.0, true);
            attack.follow = true;
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (3, Goal::Melee(Box::new(attack))),
                    stroll_at(5, 1.0),
                    look(6, 8.0),
                    around(6),
                ]),
                Selector::new(vec![hurt_by(1, true), nearest(2, false)]),
            );
        }
        // `AbstractHorse.registerGoals`: float/panic/breed/tempt/follow,
        // прогулка 0.7 (избегает воды), взгляд 6, осмотр 8.
        Species::Horse => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        1,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        2,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        3,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        4,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (5, Goal::EatBlock { tick: 0 }),
                    (
                        6,
                        Goal::Stroll {
                            speed: 0.7,
                            interval: 120,
                            avoid_water: true,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    (7, Goal::RandomStand { time: 0 }),
                    (
                        7,
                        Goal::LookAtPlayer {
                            range: 6.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        8,
                        Goal::LookAround {
                            rel: [0.0; 2],
                            time: 0,
                        },
                    ),
                ]),
                Selector::default(),
            );
        }
        // `Mule`: как `AbstractHorse`, но `canMate` = false — без `BreedGoal`.
        Species::Mule => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        1,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        3,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        4,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (5, Goal::EatBlock { tick: 0 }),
                    (
                        6,
                        Goal::Stroll {
                            speed: 0.7,
                            interval: 120,
                            avoid_water: true,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    (7, Goal::RandomStand { time: 0 }),
                    (
                        7,
                        Goal::LookAtPlayer {
                            range: 6.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        8,
                        Goal::LookAround {
                            rel: [0.0; 2],
                            time: 0,
                        },
                    ),
                ]),
                Selector::default(),
            );
        }
        // `SkeletonHorse.addBehaviourGoals` пуст: без float/panic/tempt и
        // без размножения (`canMate` = false).
        Species::SkeletonHorse => {
            return (
                Selector::new(vec![
                    (
                        4,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (
                        6,
                        Goal::Stroll {
                            speed: 0.7,
                            interval: 120,
                            avoid_water: true,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    (7, Goal::RandomStand { time: 0 }),
                    (
                        7,
                        Goal::LookAtPlayer {
                            range: 6.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        8,
                        Goal::LookAround {
                            rel: [0.0; 2],
                            time: 0,
                        },
                    ),
                ]),
                Selector::default(),
            );
        }
        // `Llama.registerGoals`: float/panic/breed/tempt/follow/stroll/look.
        Species::Llama | Species::TraderLlama => {
            let mut target_goals = vec![(
                1,
                Goal::HurtBy {
                    alert: false,
                    timestamp: 0,
                    tg: TargetState::default(),
                },
            )];
            // `TraderLlama.registerGoals` добавляет защиту торговца тем же
            // приоритетом 1 после унаследованного `HurtBy`.
            if species == Species::TraderLlama {
                target_goals.push((
                    1,
                    Goal::TraderDefend {
                        target: None,
                        timestamp: 0,
                        tg: TargetState::default(),
                    },
                ));
            }
            // `LlamaAttackWolfGoal` (приоритет 2) наследуется торговой ламой;
            // её дополнительные цели на зомби и разбойников идут тем же
            // приоритетом через общий список добычи.
            target_goals.push((
                2,
                Goal::NearestPrey {
                    interval: 0,
                    // Торговая лама ищет зомби и разбойников только в прямой
                    // видимости (`mustSee = true`); унаследованный волк —
                    // без неё, но список добычи общий на вид.
                    see: species == Species::TraderLlama,
                    tg: TargetState::default(),
                },
            ));
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        1,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        2,
                        Goal::LlamaCaravan {
                            speed: 2.1,
                            dist_check: 0,
                        },
                    ),
                    (
                        3,
                        Goal::LlamaSpit {
                            attack_time: -1,
                            see_time: 0,
                        },
                    ),
                    (
                        4,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        5,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        6,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (
                        7,
                        Goal::Stroll {
                            speed: 0.7,
                            interval: 120,
                            avoid_water: true,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        8,
                        Goal::LookAtPlayer {
                            range: 6.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        9,
                        Goal::LookAround {
                            rel: [0.0; 2],
                            time: 0,
                        },
                    ),
                ]),
                Selector::new(target_goals),
            );
        }
        // `Giant` не имеет целей ИИ — только стоит.
        Species::Giant => return (Selector::default(), Selector::default()),
        // `ZombieHorse`: мирная лошадь без наездника.
        Species::ZombieHorse => {
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    stroll_at(4, 1.0),
                    look(6, 8.0),
                    around(6),
                ]),
                Selector::default(),
            );
        }
        // `Ghast.registerGoals`: RandomFloatAroundGoal(5); GhastLookGoal(7) и
        // GhastShootFireballGoal(7) ведёт `ghast_face_movement_direction` и
        // зарядка шара в `tick`.
        Species::Ghast => {
            return (
                Selector::new(vec![stroll_at(5, 1.0)]),
                Selector::new(vec![nearest(1, false)]),
            );
        }
        // `Warden`: цели и рык — через `AngerManagement`/вибрации в
        // `tick_mobs`; ближний бой и прогулка как в `WardenAi`.
        Species::Warden => {
            return (
                Selector::new(
                    vec![
                        (1, Goal::Float),
                        (3, Goal::Melee(Box::new(Melee::new(1.0, false)))),
                        stroll_at(7, 0.5),
                        look(8, 8.0),
                        around(8),
                    ]
                    .into_iter()
                    .collect(),
                ),
                Selector::default(),
            );
        }
        Species::Zombie | Species::ZombieVillager | Species::Drowned | Species::Husk => {
            let float = if species == Species::Drowned {
                vec![(0, Goal::Float)]
            } else {
                Vec::new()
            };
            return (
                Selector::new(
                    float
                        .into_iter()
                        .chain([
                            (1, Goal::BreakDoor(BreakDoor::new())),
                            (3, Goal::Melee(Box::new(Melee::new(1.0, false)))),
                            stroll_at(7, 1.0),
                            look(8, 8.0),
                            around(8),
                        ])
                        .collect(),
                ),
                Selector::new(vec![hurt_by(1, true), nearest(2, false)]),
            );
        }
        Species::Creeper => {
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (2, Goal::Swell { target: None }),
                    // `Creeper.registerGoals`: `AvoidEntityGoal<Ocelot>` и
                    // `<Cat>` в 6 блоках, спринт 1.0, шаг 1.2.
                    (
                        3,
                        Goal::AvoidKin {
                            walk: 1.0,
                            sprint: 1.2,
                            range: 6.0,
                            kind: AvoidKind::Ocelot,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (
                        3,
                        Goal::AvoidKin {
                            walk: 1.0,
                            sprint: 1.2,
                            range: 6.0,
                            kind: AvoidKind::Cat,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (4, Goal::Melee(Box::new(Melee::new(1.0, false)))),
                    stroll_at(5, 0.8),
                    look(6, 8.0),
                    around(6),
                ]),
                Selector::new(vec![nearest(1, false), hurt_by(2, false)]),
            );
        }
        // `Pillager.registerGoals`: избегает крикинга, стреляет из арбалета;
        // цели — игрок, житель (без требования видимости) и железный голем.
        Species::Pillager => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (1, Goal::ObtainBanner { item: None }),
                    (
                        1,
                        Goal::AvoidKin {
                            walk: 1.0,
                            sprint: 1.2,
                            range: 8.0,
                            kind: AvoidKind::Creaking,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (2, Goal::HoldGround { radius_sqr: 100.0 }),
                    (3, Goal::RangedCrossbow(Box::new(RangedCrossbow::new(1.0)))),
                    (
                        3,
                        Goal::RaidPathfind {
                            speed: 1.0,
                            next_recruit: 0,
                        },
                    ),
                    (4, patrol()),
                    (
                        4,
                        Goal::RaidMoveVillage {
                            speed: 1.05,
                            poi: None,
                            visited: Vec::new(),
                            stuck: false,
                        },
                    ),
                    (5, Goal::RaidCelebration),
                    stroll_at(8, 0.6),
                    look(9, 15.0),
                ]),
                Selector::new(vec![
                    hurt_by(1, true),
                    of_kind(2, PreyKind::Player, true, false, 60),
                    of_kind(3, PreyKind::Villager, false, false, 60),
                    of_kind(3, PreyKind::IronGolem, true, false, 60),
                ]),
            );
        }
        Species::Skeleton | Species::Stray | Species::Bogged | Species::Parched => {
            return (
                Selector::new(vec![
                    (2, Goal::RestrictSun),
                    (
                        3,
                        Goal::FleeSun {
                            speed: 1.0,
                            to: [0.0; 3],
                        },
                    ),
                    // `AbstractSkeleton.registerGoals`: `AvoidEntityGoal<Wolf>`
                    // в 6 блоках, шаг 1.0, спринт 1.2 (все волки).
                    (
                        3,
                        Goal::AvoidKin {
                            walk: 1.0,
                            sprint: 1.2,
                            range: 6.0,
                            kind: AvoidKind::WolfAll,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (4, Goal::RangedBow(Box::new(RangedBow::new(1.0)))),
                    stroll_at(5, 1.0),
                    look(6, 8.0),
                    around(6),
                ]),
                Selector::new(vec![hurt_by(1, false), nearest(2, false)]),
            );
        }
        // `Spider.registerGoals`: боится не свернувшегося броненосца,
        // цели — игрок и железный голем (днём на свету не ищет).
        Species::Spider | Species::CaveSpider => {
            let mut attack = Melee::new(1.0, false);
            attack.follow = true;
            attack.spider = true;
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (
                        2,
                        Goal::AvoidKin {
                            walk: 1.0,
                            sprint: 1.2,
                            range: 6.0,
                            kind: AvoidKind::Armadillo,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (
                        3,
                        Goal::Leap {
                            y: f64::from(0.4f32),
                            target: None,
                        },
                    ),
                    (4, Goal::Melee(Box::new(attack))),
                    stroll_at(5, 0.8),
                    look(6, 8.0),
                    around(6),
                ]),
                Selector::new(vec![
                    hurt_by(1, false),
                    of_kind(2, PreyKind::Player, true, true, 60),
                    of_kind(3, PreyKind::IronGolem, true, true, 60),
                ]),
            );
        }
        // `SulfurCube`: `AbstractCubeMob.registerGoals` + `Tempt`/`SearchForItems`.
        Species::SulfurCube => {
            return (
                Selector::new(vec![
                    (1, Goal::CubeFloat),
                    (
                        4,
                        Goal::CubeRandomDir {
                            chosen: 0.0,
                            next: 0,
                        },
                    ),
                    (5, Goal::CubeKeepJumping),
                    (
                        2,
                        Goal::SulfurTempt {
                            calm_down: 0,
                            player: None,
                        },
                    ),
                    (3, Goal::SulfurSearch { target: None }),
                ]),
                Selector::default(),
            );
        }
        // `AbstractCubeMob.registerGoals` + `Slime`: атака (2) после
        // направления и прыжков; цели — игрок (не дальше 4 по Y) и голем.
        Species::Slime | Species::MagmaCube => {
            return (
                Selector::new(vec![
                    (1, Goal::CubeFloat),
                    (
                        4,
                        Goal::CubeRandomDir {
                            chosen: 0.0,
                            next: 0,
                        },
                    ),
                    (5, Goal::CubeKeepJumping),
                    (2, Goal::CubeAttack { tired: 0 }),
                ]),
                Selector::new(vec![
                    of_kind(1, PreyKind::Player, true, false, 60),
                    of_kind(3, PreyKind::IronGolem, true, false, 60),
                ]),
            );
        }
        // `Blaze.registerGoals`: BlazeAttackGoal(4) — ближний бой и залпы
        // ведёт `blaze_ai_step` каждый тик; в селекторе остаются
        // RandomStrollGoal(7), LookAtPlayer(8), RandomLookAround(8).
        Species::Blaze => {
            return (
                Selector::new(vec![stroll_at(7, 1.0), look(8, 8.0), around(8)]),
                Selector::new(vec![hurt_by(1, true), nearest(2, false)]),
            );
        }
        // `WitherSkeleton`: ближний бой, цель — игрок.
        Species::WitherSkeleton => {
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (3, Goal::Melee(Box::new(Melee::new(1.0, false)))),
                    stroll_at(5, 1.0),
                    look(6, 8.0),
                    around(6),
                ]),
                Selector::new(vec![hurt_by(1, true), nearest(2, false)]),
            );
        }
        // `ZombifiedPiglin`: нейтрален, пока его не ударят; без
        // `NearestAttackableTargetGoal` по умолчанию.
        Species::ZombifiedPiglin => {
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (3, Goal::Melee(Box::new(Melee::new(1.0, false)))),
                    stroll_at(5, 1.0),
                    look(6, 8.0),
                    around(6),
                ]),
                Selector::new(vec![hurt_by(1, true)]),
            );
        }
        // `Enderman`: нейтрален, пока его не ударят; провокация взглядом
        // игрока обрабатывается в `play` (`enderman`-логика).
        Species::Enderman => {
            return (
                Selector::new(vec![
                    (3, Goal::Melee(Box::new(Melee::new(1.0, false)))),
                    stroll_at(5, 1.0),
                    look(6, 8.0),
                    around(6),
                ]),
                Selector::new(vec![hurt_by(1, true)]),
            );
        }
        // Аксолотль: вода/суша (`AmphibiousPathNavigation`), охота на
        // `#minecraft:axolotl_hunt_targets` (`MeleeAttack(20)`, урон 2) и
        // случайное плавание.
        Species::Axolotl => {
            let mut attack = Melee::new(0.6, false);
            attack.follow = true;
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (2, Goal::Melee(Box::new(attack))),
                    (
                        4,
                        Goal::Stroll {
                            speed: 0.5,
                            interval: 40,
                            avoid_water: false,
                            swim: true,
                            to: [0.0; 3],
                        },
                    ),
                    look(6, 8.0),
                    around(7),
                ]),
                Selector::default(),
            );
        }
        // Дельфин: `RandomSwimmingGoal(1.0, 10)` и взгляд по сторонам
        // (`RandomLookAroundGoal`/`LookAtPlayerGoal(6)`).
        Species::Dolphin => {
            return (
                Selector::new(vec![
                    (
                        4,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 10,
                            avoid_water: false,
                            swim: true,
                            to: [0.0; 3],
                        },
                    ),
                    around(4),
                    look(5, 6.0),
                ]),
                Selector::default(),
            );
        }
        // `TadpoleAi`: плавание и приманка слизнем.
        Species::Tadpole => {
            return (
                Selector::new(vec![
                    (
                        1,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        3,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        4,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 40,
                            avoid_water: false,
                            swim: true,
                            to: [0.0; 3],
                        },
                    ),
                ]),
                Selector::default(),
            );
        }
        Species::Nautilus | Species::ZombieNautilus => {
            let mut goals = Vec::new();
            if species == Species::Nautilus {
                goals.push((
                    0,
                    Goal::Panic {
                        speed: 1.6,
                        to: [0.0; 3],
                    },
                ));
                goals.push((
                    1,
                    Goal::Breed {
                        speed: 0.4,
                        partner: None,
                        love_time: 0,
                    },
                ));
            }
            goals.push((
                2,
                Goal::Tempt {
                    speed: if species == Species::Nautilus {
                        1.3
                    } else {
                        0.9
                    },
                    calm_down: 0,
                    player: None,
                    can_scare: false,
                    anchor: None,
                },
            ));
            goals.push((
                4,
                Goal::Stroll {
                    speed: 1.0,
                    interval: 40,
                    avoid_water: false,
                    swim: true,
                    to: [0.0; 3],
                },
            ));
            return (Selector::new(goals), Selector::default());
        }
        // Рыба, спрут и светящийся спрут: `FishSwimGoal` (
        // `RandomSwimmingGoal(1.0, 40)`); без целей.
        Species::Cod
        | Species::Salmon
        | Species::GlowSquid
        | Species::Squid
        | Species::TropicalFish
        | Species::Pufferfish => {
            return (
                Selector::new(vec![(
                    4,
                    Goal::Stroll {
                        speed: 1.0,
                        interval: 40,
                        avoid_water: false,
                        swim: true,
                        to: [0.0; 3],
                    },
                )]),
                Selector::default(),
            );
        }
        // Летучая мышь и пчела: движение отдельной строкой.
        // `Guardian.registerGoals`: RandomStrollGoal(1.0, 80) на 1,
        // GuardianAttackGoal(4) ведёт `guardian_ai_step`, взгляд на игрока
        // (8) и RandomLookAround(9); цель — `NearestAttackableTargetGoal`
        // по GuardianAttackSelector (без HurtByTargetGoal).
        Species::Guardian | Species::ElderGuardian => {
            return (
                Selector::new(vec![
                    (
                        1,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 80,
                            avoid_water: false,
                            swim: true,
                            to: [0.0; 3],
                        },
                    ),
                    look(8, 8.0),
                    around(9),
                ]),
                Selector::new(vec![nearest(2, false)]),
            );
        }
        // `Silverfish.registerGoals`: Float, MeleeAttackGoal(4),
        // SilverfishMergeWithStoneGoal(5) — он же RandomStrollGoal с
        // интервалом 10. Пробуждение сородичей — отдельный таймер в play.
        Species::Silverfish => {
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (4, Goal::Melee(Box::new(Melee::new(1.0, false)))),
                    (
                        5,
                        Goal::SilverfishMerge {
                            pos: None,
                            to: [0.0; 3],
                        },
                    ),
                ]),
                Selector::new(vec![hurt_by(1, true), nearest(2, false)]),
            );
        }
        // `Endermite.registerGoals`: Float, MeleeAttackGoal(2),
        // WaterAvoidingRandomStrollGoal(3), LookAtPlayerGoal(7, 8),
        // RandomLookAroundGoal(8).
        Species::Endermite => {
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (2, Goal::Melee(Box::new(Melee::new(1.0, false)))),
                    stroll_at(3, 1.0),
                    look(7, 8.0),
                    around(8),
                ]),
                Selector::new(vec![hurt_by(1, true), nearest(2, false)]),
            );
        }
        Species::Bat | Species::Bee => {
            return (Selector::default(), Selector::default());
        }
        // `PiglinAi`: нападает на игроков без золота и охотится на взрослых
        // хоглинов (кроме `CannotHunt`/`HUNTED_RECENTLY`); золото и бартер —
        // в `play/mobs.rs`.
        Species::Piglin => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (2, Goal::RangedCrossbow(Box::new(RangedCrossbow::new(1.0)))),
                    (3, Goal::Melee(Box::new(Melee::new(1.0, false)))),
                    stroll_at(8, 0.6),
                    look(9, 8.0),
                ]),
                Selector::new(vec![
                    hurt_by(1, true),
                    of_kind(2, PreyKind::Player, true, false, 60),
                    (
                        3,
                        Goal::HuntHoglin {
                            tg: TargetState::default(),
                        },
                    ),
                ]),
            );
        }
        // `Witch.registerGoals`: `Float`, `RangedAttackGoal(1.0, 60, 10)`
        // (бросок — в `play/mobs.rs`), прогулка 1.0, взгляд 8, цели — обидчик
        // и ближайший игрок.
        Species::Witch => {
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (1, Goal::ObtainBanner { item: None }),
                    stroll_at(2, 1.0),
                    (
                        3,
                        Goal::RaidPathfind {
                            speed: 1.0,
                            next_recruit: 0,
                        },
                    ),
                    look(3, 8.0),
                    around(3),
                    (
                        4,
                        Goal::RaidMoveVillage {
                            speed: 1.05,
                            poi: None,
                            visited: Vec::new(),
                            stuck: false,
                        },
                    ),
                    (5, Goal::RaidCelebration),
                ]),
                Selector::new(vec![hurt_by(1, true), nearest(2, false)]),
            );
        }
        // `Wolf.registerGoals`: Float, MeleeAttackGoal(1.0, true),
        // FollowOwnerGoal(1.0, 10, 2), прогулка 1.0, взгляд 8; цели —
        // защита владельца, HurtBy, охота (у не приручённых) и размножение.
        Species::Wolf => {
            let mut attack = Melee::new(1.0, false);
            attack.follow = true;
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (3, Goal::Melee(Box::new(attack))),
                    (
                        5,
                        Goal::FollowOwner {
                            speed: 1.0,
                            recalc: 0,
                            teleport_cooldown: 0,
                        },
                    ),
                    (
                        6,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        7,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    stroll_at(8, 1.0),
                    look(10, 8.0),
                    around(10),
                ]),
                Selector::new(vec![
                    (
                        1,
                        Goal::DefendTrusted {
                            target: None,
                            timestamp: 0,
                            tg: TargetState::default(),
                        },
                    ),
                    hurt_by(3, true),
                    (
                        4,
                        Goal::NearestPrey {
                            interval: reduced(10),
                            see: false,
                            tg: TargetState::default(),
                        },
                    ),
                ]),
            );
        }
        // `SnowGolem.registerGoals`: снежки, прогулка, взгляд; цели — `Enemy`
        // (в `Senses::prey` переданы враждебные мобы).
        Species::SnowGolem => {
            return (
                Selector::new(vec![stroll_at(2, 1.0), look(3, 6.0), around(4)]),
                Selector::new(vec![(
                    1,
                    Goal::NearestPrey {
                        interval: reduced(10),
                        see: true,
                        tg: TargetState::default(),
                    },
                )]),
            );
        }
        // `IronGolem.registerGoals`: `MeleeAttackGoal(1.0, true)`, прогулка
        // 0.6, взгляд; цели — обидчик и `Enemy && !Creeper`.
        Species::IronGolem => {
            let mut attack = Melee::new(1.0, false);
            attack.follow = true;
            return (
                Selector::new(vec![
                    (1, Goal::Melee(Box::new(attack))),
                    stroll_at(4, 0.6),
                    look(7, 6.0),
                    around(8),
                ]),
                Selector::new(vec![
                    hurt_by(2, false),
                    (
                        3,
                        Goal::NearestPrey {
                            interval: reduced(5),
                            see: false,
                            tg: TargetState::default(),
                        },
                    ),
                ]),
            );
        }
        // `CopperGolemAi`: `AnimalPanic(1.5)`, `SetEntityLookTargetSometimes`
        // (игрок в 6 блоках), `RunOne` с прогулкой 1.0 (2×2) при кулдауне.
        Species::CopperGolem => {
            return (
                Selector::new(vec![
                    (
                        1,
                        Goal::Panic {
                            speed: 1.5,
                            to: [0.0; 3],
                        },
                    ),
                    stroll_at(5, 1.0),
                    look(6, 6.0),
                ]),
                Selector::default(),
            );
        }
        // `Phantom.registerGoals`: стратегия (1, флагов нет), пикирование (2,
        // MOVE), кружение (3, MOVE); цель — только бессонные игроки (1, TARGET).
        Species::Phantom => {
            return (
                Selector::new(vec![
                    (1, Goal::PhantomAttackStrategy { next_sweep: 0 }),
                    (
                        2,
                        Goal::PhantomSweepAttack {
                            cat_search_tick: 0,
                            scared: false,
                        },
                    ),
                    (
                        3,
                        Goal::PhantomCircleAroundAnchor {
                            angle: 0.0,
                            distance: 0.0,
                            height: 0.0,
                            clockwise: 0.0,
                        },
                    ),
                ]),
                Selector::new(vec![(
                    1,
                    Goal::PhantomTarget {
                        next_scan: reduced(20),
                        found: None,
                    },
                )]),
            );
        }
        Species::Wither | Species::EnderDragon | Species::EndCrystal | Species::Parrot => {
            return (
                Selector::new(vec![stroll_at(5, 1.0), look(6, 8.0), around(8)]),
                Selector::default(),
            );
        }
        // `Ocelot.registerGoals` + `reassessTrustingGoals`: приманка рыбой
        // (3), убегание от игрока без доверия (4), прыжок (7), своя атака (8),
        // размножение (9), прогулка (10), взгляд (11). Цель — курица и
        // детёныш черепахи на суше (`Turtle.BABY_ON_LAND_SELECTOR`).
        Species::Ocelot => {
            return (
                Selector::new(vec![
                    (1, Goal::Float),
                    (
                        3,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: true,
                            anchor: None,
                        },
                    ),
                    (
                        4,
                        Goal::AvoidPlayer {
                            walk: 0.8,
                            sprint: 1.33,
                            range: 16.0,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (
                        7,
                        Goal::Leap {
                            y: 0.3,
                            target: None,
                        },
                    ),
                    (
                        8,
                        Goal::OcelotAttack {
                            target: None,
                            attack_time: 0,
                        },
                    ),
                    (
                        9,
                        Goal::Breed {
                            speed: 0.8,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        10,
                        Goal::Stroll {
                            speed: 0.8,
                            interval: 120,
                            avoid_water: true,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        11,
                        Goal::LookAtPlayer {
                            range: 10.0,
                            at: None,
                            time: 0,
                        },
                    ),
                ]),
                Selector::new(vec![(
                    1,
                    Goal::NearestPrey {
                        interval: reduced(10),
                        see: false,
                        tg: TargetState::default(),
                    },
                )]),
            );
        }
        // `Fox.registerGoals` (без сна): паника 2.2, размножение 1.0,
        // убегание от игроков 1.6/1.4, волков и белых медведей по 8 блоков,
        // охота на кур и кроликов, поедание ягод на 10, прыжок 0.4, ближний
        // бой 1.2, родитель 1.25, прогулка и подбор предметов на 11, взгляд 24.
        Species::Fox => {
            let mut melee = Melee::new(1.2, false);
            melee.follow = true;
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        2,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        3,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        4,
                        Goal::AvoidPlayer {
                            walk: 1.6,
                            sprint: 1.4,
                            range: 16.0,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (
                        4,
                        Goal::AvoidKin {
                            walk: 1.6,
                            sprint: 1.4,
                            range: 8.0,
                            kind: AvoidKind::Wolf,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (
                        4,
                        Goal::AvoidKin {
                            walk: 1.6,
                            sprint: 1.4,
                            range: 8.0,
                            kind: AvoidKind::PolarBear,
                            from: [0.0; 3],
                            to: [0.0; 3],
                        },
                    ),
                    (7, Goal::Melee(Box::new(melee))),
                    (
                        8,
                        Goal::FollowParent {
                            speed: 1.25,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (
                        10,
                        Goal::FoxEatBerries {
                            target: None,
                            wait: 0,
                            next_start: 0,
                            try_ticks: 0,
                            max_stay: 0,
                        },
                    ),
                    (
                        10,
                        Goal::Leap {
                            y: 0.4,
                            target: None,
                        },
                    ),
                    (
                        11,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 120,
                            avoid_water: true,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    (11, Goal::FoxSearchForItems { target: None }),
                    (
                        12,
                        Goal::LookAtPlayer {
                            range: 24.0,
                            at: None,
                            time: 0,
                        },
                    ),
                ]),
                Selector::new(vec![
                    (
                        3,
                        Goal::DefendTrusted {
                            target: None,
                            timestamp: 0,
                            tg: TargetState::default(),
                        },
                    ),
                    (
                        4,
                        Goal::NearestPrey {
                            interval: reduced(10),
                            see: false,
                            tg: TargetState::default(),
                        },
                    ),
                ]),
            );
        }
        // `GoatAi`: паника 2.0, размножение 1.0, приманка 1.1, таран
        // (600–6000 тиков, крикун 100–300), родитель 1.25, прогулка 1.0,
        // взгляд на игрока 6; длинный прыжок — раз в 600–6000 тиков.
        Species::Goat => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        1,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        1,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        2,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        2,
                        Goal::GoatRam {
                            cooldown: -1,
                            target: None,
                            prepare: 0,
                            ram: 0,
                        },
                    ),
                    (2, Goal::GoatLongJump { cooldown: -1 }),
                    (
                        3,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (
                        4,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 120,
                            avoid_water: true,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        5,
                        Goal::LookAtPlayer {
                            range: 6.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        6,
                        Goal::LookAround {
                            rel: [0.0; 2],
                            time: 0,
                        },
                    ),
                ]),
                Selector::default(),
            );
        }
        // `Panda.registerGoals`: паника 2.0, размножение 1.0, атака 1.2,
        // приманка бамбуком 1.0, редкие позы (сидит/лежит/катается), взгляд 6,
        // родитель 1.25, прогулка 1.0; цель — только обидчик.
        Species::Panda => {
            let mut melee = Melee::new(1.2, false);
            melee.follow = true;
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        2,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        2,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (3, Goal::Melee(Box::new(melee))),
                    (
                        4,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (7, Goal::PandaIdle { action: 0, time: 0 }),
                    (8, Goal::PandaSneeze),
                    (
                        9,
                        Goal::LookAtPlayer {
                            range: 6.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        10,
                        Goal::LookAround {
                            rel: [0.0; 2],
                            time: 0,
                        },
                    ),
                    (
                        13,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (
                        14,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 120,
                            avoid_water: true,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                ]),
                Selector::new(vec![hurt_by(1, true)]),
            );
        }
        // `FrogAi`: паника 1.3, размножение 1.0, приманка слизнем 1.0,
        // язык по мелким кубам, родитель 1.25, плавание/прогулка 1.0.
        Species::Frog => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        1,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        1,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        2,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        2,
                        Goal::FrogTongue {
                            target: None,
                            time: 0,
                        },
                    ),
                    (
                        4,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (
                        5,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 120,
                            avoid_water: false,
                            swim: true,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        6,
                        Goal::LookAround {
                            rel: [0.0; 2],
                            time: 0,
                        },
                    ),
                ]),
                Selector::default(),
            );
        }
        // `SnifferAi`: паника, размножение и приманка torchflower seeds,
        // выкапывание древних семян (SCENTING→SNIFFING→SEARCHING→DIGGING→
        // RISING), родитель 1.25, прогулка 1.0, взгляд 6.
        Species::Sniffer => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        1,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        1,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        2,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        2,
                        Goal::SnifferDig {
                            cooldown: 0,
                            phase: 0,
                            time: 0,
                            target: None,
                        },
                    ),
                    (
                        3,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (
                        4,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 120,
                            avoid_water: true,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        5,
                        Goal::LookAtPlayer {
                            range: 6.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        6,
                        Goal::LookAround {
                            rel: [0.0; 2],
                            time: 0,
                        },
                    ),
                ]),
                Selector::default(),
            );
        }
        // `Strider.registerGoals`: паника 1.65, размножение 1.0, приманка
        // warped fungus 1.4, родитель 1.0, прогулка 1.0/60, взгляд 8.
        Species::Strider => {
            return (
                Selector::new(vec![
                    (
                        1,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        2,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        3,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (4, Goal::StriderLava { target: None }),
                    (
                        5,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (
                        7,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 60,
                            avoid_water: false,
                            swim: true,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        8,
                        Goal::LookAtPlayer {
                            range: 8.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        8,
                        Goal::LookAround {
                            rel: [0.0; 2],
                            time: 0,
                        },
                    ),
                ]),
                Selector::default(),
            );
        }
        // `Turtle.registerGoals`: паника 1.2, размножение/кладка 1.0,
        // приманка seagrass 1.1, родитель 1.0, взгляд 8, прогулка 1.0/100.
        Species::Turtle => {
            return (
                Selector::new(vec![
                    (
                        0,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        1,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        1,
                        Goal::TurtleLayEgg {
                            time: 0,
                            cooldown: 0,
                        },
                    ),
                    (
                        2,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (3, Goal::TurtleGoWater { target: None }),
                    (
                        4,
                        Goal::TurtleGoHome {
                            target: None,
                            tries: 0,
                        },
                    ),
                    (
                        5,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (
                        7,
                        Goal::TurtleTravel {
                            target: None,
                            tries: 0,
                        },
                    ),
                    (
                        8,
                        Goal::LookAtPlayer {
                            range: 8.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        9,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 100,
                            avoid_water: false,
                            swim: true,
                            to: [0.0; 3],
                        },
                    ),
                ]),
                Selector::default(),
            );
        }
        // `AllayAi`: полёт, случайная прогулка, взгляд на игрока и вокруг.
        Species::Allay => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (1, Goal::AllayDeliver { to: [0.0; 3] }),
                    (
                        2,
                        Goal::AllayPickup {
                            target: None,
                            to: [0.0; 3],
                        },
                    ),
                    (3, Goal::AllayFollow { to: [0.0; 3] }),
                    (
                        4,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 60,
                            avoid_water: false,
                            swim: true,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        5,
                        Goal::LookAtPlayer {
                            range: 8.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        6,
                        Goal::LookAround {
                            rel: [0.0; 2],
                            time: 0,
                        },
                    ),
                ]),
                Selector::default(),
            );
        }
        // `CamelAi`/`AbstractHorse`: плавание, паника 1.6, размножение 1.0,
        // приманка кактусом 1.25, родитель 1.0, прогулка 1.0/60, взгляд 8.
        Species::Camel | Species::CamelHusk => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (
                        1,
                        Goal::Panic {
                            speed: info.panic_speed,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        1,
                        Goal::Breed {
                            speed: 1.0,
                            partner: None,
                            love_time: 0,
                        },
                    ),
                    (
                        2,
                        Goal::Tempt {
                            speed: info.tempt_speed,
                            calm_down: 0,
                            player: None,
                            can_scare: false,
                            anchor: None,
                        },
                    ),
                    (
                        5,
                        Goal::FollowParent {
                            speed: info.follow_parent_speed,
                            parent: None,
                            recalc: 0,
                        },
                    ),
                    (
                        6,
                        Goal::Stroll {
                            speed: 1.0,
                            interval: 60,
                            avoid_water: true,
                            swim: false,
                            to: [0.0; 3],
                        },
                    ),
                    (
                        7,
                        Goal::LookAtPlayer {
                            range: 8.0,
                            at: None,
                            time: 0,
                        },
                    ),
                    (
                        7,
                        Goal::LookAround {
                            rel: [0.0; 2],
                            time: 0,
                        },
                    ),
                ]),
                Selector::default(),
            );
        }
        // `PolarBear`: нейтрален; чужая цель — только обидчик (за детёныша
        // берётся в `server_ai_step`), бьёт `MeleeAttackGoal`.
        Species::PolarBear => {
            return (
                Selector::new(vec![
                    (0, Goal::Float),
                    (2, Goal::Melee(Box::new(Melee::new(1.0, false)))),
                    stroll_at(6, 0.7),
                    look(7, 6.0),
                    around(8),
                ]),
                Selector::new(vec![hurt_by(1, true)]),
            );
        }
        _ => {}
    }
    // Животные: `Cow`, `Pig`, `Sheep`, `Chicken`. У овцы своя нумерация:
    // `EatBlockGoal` на 5, прогулка и взгляд сдвинуты на единицу.
    let sheep = species == Species::Sheep;
    let pig = u8::from(species == Species::Pig);
    let rabbit = species == Species::Rabbit;
    let shift = u8::from(sheep) + pig + u8::from(rabbit);
    let mut goals = vec![
        (0, Goal::Float),
        (
            1,
            Goal::Panic {
                speed: info.panic_speed,
                to: [0.0; 3],
            },
        ),
        (
            2 + pig,
            Goal::Breed {
                speed: 1.0,
                partner: None,
                love_time: 0,
            },
        ),
        (
            3 + pig,
            Goal::Tempt {
                speed: info.tempt_speed,
                calm_down: 0,
                player: None,
                // `CatTemptGoal`: `canScare = true` (до выбора конкретного игрока).
                can_scare: species == Species::Cat,
                anchor: None,
            },
        ),
        (
            4 + pig,
            Goal::FollowParent {
                speed: info.follow_parent_speed,
                parent: None,
                recalc: 0,
            },
        ),
    ];
    if species == Species::Cat {
        // `CatRelaxOnOwnerGoal` (3), `CatAvoidEntityGoal` для неприрученных
        // (4), `CatLieOnBlockGoal` (5) и `CatSitOnBlockGoal` (7).
        goals.push((3, Goal::CatRelax));
        goals.push((
            4,
            Goal::AvoidPlayer {
                walk: 0.8,
                sprint: 1.33,
                range: 16.0,
                from: [0.0; 3],
                to: [0.0; 3],
            },
        ));
        goals.push((5, Goal::CatLieOnBlock));
        goals.push((7, Goal::CatSitOnBlock));
    }
    if sheep {
        goals.push((5, Goal::EatBlock { tick: 0 }));
    }
    if rabbit {
        goals.push((
            5,
            Goal::RabbitRaidGarden {
                target: None,
                next_start: 0,
                try_ticks: 0,
                max_stay: 0,
                can_raid: false,
            },
        ));
    }
    goals.push(stroll_at(5 + shift, 1.0));
    goals.push(look(6 + shift, 6.0));
    goals.push(around(7 + shift));
    (Selector::new(goals), Selector::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduced_delay() {
        assert_eq!(reduced(0), 0);
        assert_eq!(reduced(1), 1);
        assert_eq!(reduced(10), 5);
        assert_eq!(reduced(60), 30);
        assert_eq!(reduced(79), 40);
    }

    #[test]
    fn species_priorities_match_register_goals() {
        let pri = |s: Species| -> Vec<(u8, &'static str)> {
            for_species(s)
                .0
                .goals
                .iter()
                .map(|g| {
                    (
                        g.priority,
                        match g.goal {
                            Goal::Float => "float",
                            Goal::Panic { .. } => "panic",
                            Goal::Breed { .. } => "breed",
                            Goal::Tempt { .. } => "tempt",
                            Goal::FollowParent { .. } => "follow",
                            Goal::EatBlock { .. } => "eat",
                            Goal::RandomStand { .. } => "stand",
                            Goal::FoxEatBerries { .. } => "fox_eat_berries",
                            Goal::FoxSearchForItems { .. } => "fox_search_items",
                            Goal::RabbitRaidGarden { .. } => "rabbit_raid_garden",
                            Goal::SilverfishMerge { .. } => "merge",
                            Goal::Stroll { .. } => "stroll",
                            Goal::LookAtPlayer { .. } => "look",
                            Goal::LookAround { .. } => "around",
                            Goal::Melee(_) => "melee",
                            Goal::Swell { .. } => "swell",
                            Goal::RangedBow(_) => "bow",
                            Goal::RangedCrossbow(_) => "crossbow",
                            Goal::Patrol { .. } => "patrol",
                            Goal::RestrictSun => "restrict_sun",
                            Goal::FleeSun { .. } => "flee_sun",
                            Goal::AvoidPlayer { .. } => "avoid_player",
                            Goal::AvoidKin { kind, .. } => match kind {
                                AvoidKind::Wolf | AvoidKind::WolfAll => "avoid_wolf",
                                AvoidKind::PolarBear => "avoid_polar_bear",
                                AvoidKind::Cat => "avoid_cat",
                                AvoidKind::Ocelot => "avoid_ocelot",
                                AvoidKind::Creaking => "avoid_creaking",
                                AvoidKind::Armadillo => "avoid_armadillo",
                            },
                            Goal::Spellcast => "spellcast",
                            Goal::NearestPrey { .. } => "nearest_prey",
                            Goal::DefendTrusted { .. } => "defend_trusted",
                            Goal::TraderDefend { .. } => "trader_defend",
                            Goal::OcelotAttack { .. } => "ocelot_attack",
                            Goal::GoatRam { .. } => "goat_ram",
                            Goal::GoatLongJump { .. } => "goat_long_jump",
                            Goal::PandaIdle { .. } => "panda_idle",
                            Goal::PandaSneeze => "panda_sneeze",
                            Goal::FrogTongue { .. } => "frog_tongue",
                            Goal::SnifferDig { .. } => "sniffer_dig",
                            Goal::TurtleLayEgg { .. } => "turtle_lay_egg",
                            Goal::TurtleGoWater { .. } => "turtle_go_water",
                            Goal::TurtleGoHome { .. } => "turtle_go_home",
                            Goal::TurtleTravel { .. } => "turtle_travel",
                            Goal::AllayPickup { .. } => "allay_pickup",
                            Goal::AllayDeliver { .. } => "allay_deliver",
                            Goal::AllayFollow { .. } => "allay_follow",
                            Goal::StriderLava { .. } => "strider_lava",
                            Goal::LlamaSpit { .. } => "llama_spit",
                            Goal::LlamaCaravan { .. } => "llama_caravan",
                            Goal::Leap { .. } => "leap",
                            Goal::HoldGround { .. } => "hold_ground",
                            Goal::CatRelax => "cat_relax",
                            Goal::CatSitOnBlock => "cat_sit_on_block",
                            Goal::CatLieOnBlock => "cat_lie_on_block",
                            Goal::CubeFloat => "cube_float",
                            Goal::CubeAttack { .. } => "cube_attack",
                            Goal::CubeRandomDir { .. } => "cube_direction",
                            Goal::CubeKeepJumping => "cube_jump",
                            Goal::SulfurTempt { .. } => "sulfur_tempt",
                            Goal::SulfurSearch { .. } => "sulfur_search",
                            Goal::BreakDoor(_) => "break_door",
                            _ => "?",
                        },
                    )
                })
                .collect()
        };
        assert_eq!(
            pri(Species::Cow),
            [
                (0, "float"),
                (1, "panic"),
                (2, "breed"),
                (3, "tempt"),
                (4, "follow"),
                (5, "stroll"),
                (6, "look"),
                (7, "around")
            ]
        );
        assert_eq!(
            pri(Species::Pig),
            [
                (0, "float"),
                (1, "panic"),
                (3, "breed"),
                (4, "tempt"),
                (5, "follow"),
                (6, "stroll"),
                (7, "look"),
                (8, "around")
            ]
        );
        assert_eq!(
            pri(Species::Sheep),
            [
                (0, "float"),
                (1, "panic"),
                (2, "breed"),
                (3, "tempt"),
                (4, "follow"),
                (5, "eat"),
                (6, "stroll"),
                (7, "look"),
                (8, "around")
            ]
        );
        assert_eq!(
            pri(Species::Ocelot),
            [
                (1, "float"),
                (3, "tempt"),
                (4, "avoid_player"),
                (7, "leap"),
                (8, "ocelot_attack"),
                (9, "breed"),
                (10, "stroll"),
                (11, "look")
            ]
        );
        assert_eq!(
            pri(Species::Fox),
            [
                (0, "float"),
                (2, "panic"),
                (3, "breed"),
                (4, "avoid_player"),
                (4, "avoid_wolf"),
                (4, "avoid_polar_bear"),
                (7, "melee"),
                (8, "follow"),
                (10, "fox_eat_berries"),
                (10, "leap"),
                (11, "stroll"),
                (11, "fox_search_items"),
                (12, "look")
            ]
        );
        assert_eq!(
            pri(Species::Goat),
            [
                (0, "float"),
                (1, "panic"),
                (1, "breed"),
                (2, "tempt"),
                (2, "goat_ram"),
                (2, "goat_long_jump"),
                (3, "follow"),
                (4, "stroll"),
                (5, "look"),
                (6, "around")
            ]
        );
        assert_eq!(
            pri(Species::Panda),
            [
                (0, "float"),
                (2, "panic"),
                (2, "breed"),
                (3, "melee"),
                (4, "tempt"),
                (7, "panda_idle"),
                (8, "panda_sneeze"),
                (9, "look"),
                (10, "around"),
                (13, "follow"),
                (14, "stroll")
            ]
        );
        assert_eq!(
            pri(Species::Frog),
            [
                (0, "float"),
                (1, "panic"),
                (1, "breed"),
                (2, "tempt"),
                (2, "frog_tongue"),
                (4, "follow"),
                (5, "stroll"),
                (6, "around")
            ]
        );
        assert_eq!(
            pri(Species::Sniffer),
            [
                (0, "float"),
                (1, "panic"),
                (1, "breed"),
                (2, "tempt"),
                (2, "sniffer_dig"),
                (3, "follow"),
                (4, "stroll"),
                (5, "look"),
                (6, "around")
            ]
        );
        assert_eq!(
            pri(Species::Strider),
            [
                (1, "panic"),
                (2, "breed"),
                (3, "tempt"),
                (4, "strider_lava"),
                (5, "follow"),
                (7, "stroll"),
                (8, "look"),
                (8, "around")
            ]
        );
        assert_eq!(
            pri(Species::Turtle),
            [
                (0, "panic"),
                (1, "breed"),
                (1, "turtle_lay_egg"),
                (2, "tempt"),
                (3, "turtle_go_water"),
                (4, "turtle_go_home"),
                (5, "follow"),
                (7, "turtle_travel"),
                (8, "look"),
                (9, "stroll")
            ]
        );
        assert_eq!(
            pri(Species::Allay),
            [
                (0, "float"),
                (1, "allay_deliver"),
                (2, "allay_pickup"),
                (3, "allay_follow"),
                (4, "stroll"),
                (5, "look"),
                (6, "around")
            ]
        );
        assert_eq!(
            pri(Species::Tadpole),
            [(1, "panic"), (3, "tempt"), (4, "stroll")]
        );
        assert_eq!(
            pri(Species::Camel),
            [
                (0, "float"),
                (1, "panic"),
                (1, "breed"),
                (2, "tempt"),
                (5, "follow"),
                (6, "stroll"),
                (7, "look"),
                (7, "around")
            ]
        );
        assert_eq!(
            pri(Species::Horse),
            [
                (0, "float"),
                (1, "panic"),
                (2, "breed"),
                (3, "tempt"),
                (4, "follow"),
                (5, "eat"),
                (6, "stroll"),
                (7, "stand"),
                (7, "look"),
                (8, "around")
            ]
        );
        assert_eq!(
            pri(Species::Mule),
            [
                (0, "float"),
                (1, "panic"),
                (3, "tempt"),
                (4, "follow"),
                (5, "eat"),
                (6, "stroll"),
                (7, "stand"),
                (7, "look"),
                (8, "around")
            ]
        );
        assert_eq!(
            pri(Species::SkeletonHorse),
            [
                (4, "follow"),
                (6, "stroll"),
                (7, "stand"),
                (7, "look"),
                (8, "around")
            ]
        );
        assert_eq!(
            pri(Species::Llama),
            [
                (0, "float"),
                (1, "panic"),
                (2, "llama_caravan"),
                (3, "llama_spit"),
                (4, "breed"),
                (5, "tempt"),
                (6, "follow"),
                (7, "stroll"),
                (8, "look"),
                (9, "around")
            ]
        );
        assert_eq!(
            pri(Species::Zombie),
            [
                (1, "break_door"),
                (3, "melee"),
                (7, "stroll"),
                (8, "look"),
                (8, "around")
            ]
        );
        assert_eq!(
            pri(Species::Creeper),
            [
                (1, "float"),
                (2, "swell"),
                (3, "avoid_ocelot"),
                (3, "avoid_cat"),
                (4, "melee"),
                (5, "stroll"),
                (6, "look"),
                (6, "around")
            ]
        );
        assert_eq!(
            pri(Species::Skeleton),
            [
                (2, "restrict_sun"),
                (3, "flee_sun"),
                (3, "avoid_wolf"),
                (4, "bow"),
                (5, "stroll"),
                (6, "look"),
                (6, "around")
            ]
        );
        assert_eq!(
            pri(Species::Spider),
            [
                (1, "float"),
                (2, "avoid_armadillo"),
                (3, "leap"),
                (4, "melee"),
                (5, "stroll"),
                (6, "look"),
                (6, "around")
            ]
        );
        assert_eq!(
            pri(Species::Slime),
            [
                (1, "cube_float"),
                (4, "cube_direction"),
                (5, "cube_jump"),
                (2, "cube_attack")
            ]
        );
        assert_eq!(
            pri(Species::Blaze),
            [(7, "stroll"), (8, "look"), (8, "around")]
        );
        assert_eq!(pri(Species::Ghast), [(5, "stroll")]);
        assert_eq!(
            pri(Species::Guardian),
            [(1, "stroll"), (8, "look"), (9, "around")]
        );
        assert_eq!(
            pri(Species::Silverfish),
            [(1, "float"), (4, "melee"), (5, "merge")]
        );
        assert_eq!(
            pri(Species::Endermite),
            [
                (1, "float"),
                (2, "melee"),
                (3, "stroll"),
                (7, "look"),
                (8, "around")
            ]
        );
    }

    /// Иллюзионист и эвокер: лук, каст, избегание крикинга и цели на игрока,
    /// жителей и железного голема.
    /// Иллюзионист, эвокер, разбойники, пауки и слизни: лук, каст,
    /// избегание крикинга/броненосца и цели на игрока, жителей и големов.
    #[test]
    fn hostile_mob_goals_match_vanilla() {
        let kinds = |s: Species| -> Vec<(u8, PreyKind, bool, bool, i32)> {
            for_species(s)
                .1
                .goals
                .iter()
                .filter_map(|g| match &g.goal {
                    Goal::NearestOfKind {
                        kind,
                        see,
                        day_neutral,
                        tg,
                        ..
                    } => Some((g.priority, *kind, *see, *day_neutral, tg.unseen_memory)),
                    _ => None,
                })
                .collect()
        };
        let avoid = |s: Species, kind: AvoidKind| {
            for_species(s).0.goals.iter().any(|g| {
                matches!(
                    &g.goal,
                    Goal::AvoidKin {
                        kind: k,
                        ..
                    } if *k == kind
                )
            })
        };

        let (ill, ill_targets) = for_species(Species::Illusioner);
        assert!(
            ill.goals
                .iter()
                .any(|g| g.priority == 1 && g.goal == Goal::Spellcast)
        );
        assert!(avoid(Species::Illusioner, AvoidKind::Creaking));
        assert!(ill.goals.iter().any(|g| {
            g.priority == 6
                && matches!(
                    &g.goal,
                    Goal::RangedBow(b) if b.speed == 0.5 && b.fixed_interval == Some(20)
                )
        }));
        assert_eq!(
            kinds(Species::Illusioner),
            vec![
                (2, PreyKind::Player, true, false, 300),
                (3, PreyKind::Villager, false, false, 300),
                (3, PreyKind::IronGolem, false, false, 300),
            ]
        );
        assert!(matches!(ill_targets.goals[0].goal, Goal::HurtBy { .. }));

        let evoker = for_species(Species::Evoker);
        assert!(
            evoker
                .0
                .goals
                .iter()
                .any(|g| g.priority == 0 && matches!(&g.goal, Goal::Float))
        );
        assert!(
            evoker
                .0
                .goals
                .iter()
                .any(|g| g.priority == 1 && matches!(&g.goal, Goal::Spellcast))
        );
        assert!(
            evoker
                .0
                .goals
                .iter()
                .any(|g| g.priority == 2 && matches!(&g.goal, Goal::AvoidPlayer { .. }))
        );
        assert!(avoid(Species::Evoker, AvoidKind::Creaking));
        assert_eq!(
            kinds(Species::Evoker),
            vec![
                (2, PreyKind::Player, true, false, 300),
                (3, PreyKind::Villager, false, false, 300),
                (3, PreyKind::IronGolem, false, false, 60),
            ]
        );

        assert!(avoid(Species::Pillager, AvoidKind::Creaking));
        assert_eq!(
            kinds(Species::Pillager),
            vec![
                (2, PreyKind::Player, true, false, 60),
                (3, PreyKind::Villager, false, false, 60),
                (3, PreyKind::IronGolem, true, false, 60),
            ]
        );
        assert!(avoid(Species::Vindicator, AvoidKind::Creaking));
        assert_eq!(
            kinds(Species::Vindicator),
            vec![
                (2, PreyKind::Player, true, false, 60),
                (3, PreyKind::Villager, true, false, 60),
                (3, PreyKind::IronGolem, true, false, 60),
                (4, PreyKind::Any, true, false, 60),
            ]
        );
        assert_eq!(
            kinds(Species::Ravager),
            vec![
                (3, PreyKind::Player, true, false, 60),
                (4, PreyKind::Villager, true, false, 60),
                (4, PreyKind::IronGolem, true, false, 60),
            ]
        );

        assert!(avoid(Species::Spider, AvoidKind::Armadillo));
        assert!(avoid(Species::CaveSpider, AvoidKind::Armadillo));
        assert_eq!(
            kinds(Species::Spider),
            vec![
                (2, PreyKind::Player, true, true, 60),
                (3, PreyKind::IronGolem, true, true, 60),
            ]
        );
        assert_eq!(
            kinds(Species::Slime),
            vec![
                (1, PreyKind::Player, true, false, 60),
                (3, PreyKind::IronGolem, true, false, 60),
            ]
        );
        assert_eq!(
            kinds(Species::MagmaCube),
            vec![
                (1, PreyKind::Player, true, false, 60),
                (3, PreyKind::IronGolem, true, false, 60),
            ]
        );
        assert_eq!(
            kinds(Species::Piglin),
            vec![(2, PreyKind::Player, true, false, 60)]
        );
        assert_eq!(
            kinds(Species::Shulker),
            vec![(3, PreyKind::Enemy, true, false, 60)]
        );
        assert!(
            for_species(Species::Piglin)
                .1
                .goals
                .iter()
                .any(|g| g.priority == 3 && matches!(&g.goal, Goal::HuntHoglin { .. }))
        );
    }

    #[test]
    fn fox_defends_trusted_player() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Open,
            flags: 0,
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let trusted = 7u128;
        let attacker = 9u128;
        let hurts = [crate::mobs::TrustedHurt {
            trusted,
            attacker: Prey {
                kind: crate::mobs::PreyKind::Other,
                uuid: attacker,
                pos: [2.5, 64.0, 0.5],
                swimming: false,
                gold: false,
                sprinting: false,
            },
            at: 42,
        }];
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        for trusted_ok in [true, false] {
            let mut m = Mob::new(Species::Fox, [0.5, 64.0, 0.5], 1);
            if trusted_ok {
                m.fox_trust(trusted);
            }
            let mut rnd = || 0.0;
            let mut s = Senses {
                nautilus_targets: &[],
                team: None,
                players: &[],
                rand: &mut rnd,
                prey: &[],
                tempters: &[],
                kin: &[],
                items: &[],
                trusted_hurts: &hurts,
                sight: &sight,
                difficulty: 1,
                entity_id: 1,
                bright_outside: true,
                mob_griefing: true,
                jump_boost: None,
            };
            let mut c = Ctx { w: &w, s: &mut s };
            let mut g = Goal::DefendTrusted {
                target: None,
                timestamp: 0,
                tg: TargetState::default(),
            };
            assert_eq!(can_use(&mut g, &mut m, &mut c), trusted_ok);
            if trusted_ok {
                start(&mut g, &mut m, &mut c);
                assert_eq!(m.target, Some(attacker));
                assert!(m.fox_flag(crate::mobs::FOX_DEFENDING));
            }
        }
    }

    #[test]
    fn trader_llama_defends_its_wandering_trader() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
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
        let trader = 7u128;
        let attacker = 9u128;
        let hurts = [crate::mobs::TrustedHurt {
            trusted: trader,
            attacker: Prey {
                kind: crate::mobs::PreyKind::Other,
                uuid: attacker,
                pos: [2.5, 64.0, 0.5],
                swimming: false,
                gold: false,
                sprinting: false,
            },
            at: 42,
        }];
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut rnd = || 0.0;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            items: &[],
            trusted_hurts: &hurts,
            sight: &sight,
            difficulty: 1,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let leashed = |species: Species| {
            let mut m = Mob::new(species, [0.5, 64.0, 0.5], 1);
            m.leash = Some(crate::leash::Leash::to(crate::leash::LeashHolder::Entity(
                uuid::Uuid::from_u128(trader),
            )));
            m
        };
        let mut g = Goal::TraderDefend {
            target: None,
            timestamp: 0,
            tg: TargetState::default(),
        };
        let mut m = leashed(Species::TraderLlama);
        assert!(can_use(&mut g, &mut m, &mut c));
        start(&mut g, &mut m, &mut c);
        assert_eq!(m.target, Some(attacker));
        // Тот же удар повторно цель не включает.
        assert!(!can_use(&mut g, &mut m, &mut c));
        // Без поводка или обычной ламе защита торговца недоступна.
        let mut free = Goal::TraderDefend {
            target: None,
            timestamp: 0,
            tg: TargetState::default(),
        };
        let mut m = Mob::new(Species::TraderLlama, [0.5, 64.0, 0.5], 1);
        assert!(!can_use(&mut free, &mut m, &mut c));
        let mut plain = Goal::TraderDefend {
            target: None,
            timestamp: 0,
            tg: TargetState::default(),
        };
        let mut m = leashed(Species::Llama);
        assert!(!can_use(&mut plain, &mut m, &mut c));
    }

    #[test]
    fn llama_joins_a_caravan_tail_or_a_leashed_head() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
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
        let llama = |id: i32, x: f64, leashed: bool, head: Option<i32>, tail: bool| Kin {
            hunted_recently: false,
            armadillo_scared: false,
            id,
            species: Species::Llama,
            pos: [x, 64.0, 0.5],
            age: 0,
            in_love: false,
            panicking: false,
            tamed: false,
            leashed,
            caravan_head: head,
            caravan_tail: tail,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let run = |kin: &[Kin], leash: bool| {
            let mut m = Mob::new(Species::Llama, [0.5, 64.0, 0.5], 1);
            if leash {
                m.leash = Some(crate::leash::Leash::to(crate::leash::LeashHolder::Knot([
                    0, 64, 0,
                ])));
            }
            let mut rnd = || 0.0;
            let mut s = Senses {
                nautilus_targets: &[],
                team: None,
                players: &[],
                rand: &mut rnd,
                prey: &[],
                tempters: &[],
                kin,
                items: &[],
                trusted_hurts: &[],
                sight: &sight,
                difficulty: 1,
                entity_id: 1,
                bright_outside: true,
                mob_griefing: true,
                jump_boost: None,
            };
            let mut c = Ctx { w: &w, s: &mut s };
            let mut g = Goal::LlamaCaravan {
                speed: 2.1,
                dist_check: 0,
            };
            (can_use(&mut g, &mut m, &mut c), m)
        };
        // Одинокая лама на поводке становится головой каравана.
        let solo = [
            llama(1, 0.5, false, None, false),
            llama(2, 6.5, true, None, false),
        ];
        let (ok, m) = run(&solo, false);
        assert!(ok);
        assert_eq!(m.caravan_head, Some(2));
        assert!(
            m.out
                .iter()
                .any(|o| matches!(o, Out::LlamaJoinCaravan { head: 2 }))
        );
        // Лама на поводке сама в караван не встаёт.
        assert!(!run(&solo, true).0);
        // Второй хвост идёт за первым, а не за головой.
        let chain = [
            llama(1, 0.5, false, None, false),
            llama(2, 6.5, false, Some(3), false),
            llama(3, 12.5, true, None, true),
        ];
        let (ok, m) = run(&chain, false);
        assert!(ok);
        assert_eq!(m.caravan_head, Some(2));
        // Ближе двух блоков караван не образуется.
        let close = [
            llama(1, 0.5, false, None, false),
            llama(2, 1.5, true, None, false),
        ];
        assert!(!run(&close, false).0);
    }

    #[test]
    fn rabbit_raids_carrot_garden() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Open,
            flags: 0,
        };
        let carrot = [0, 64, 2];
        let info = move |p: [i32; 3]| CellInfo {
            carrot_age: (p == carrot).then_some(7),
            ..CellInfo::default()
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: Some(&info),
            min_y: -64,
        };
        let mut m = Mob::new(Species::Rabbit, [0.5, 64.0, 1.9], 1);
        m.more_carrot_ticks = 0;
        let mut rnd = || 0.0;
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
            sight: &|_: [f64; 3], _: [f64; 3]| true,
            difficulty: 1,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::RabbitRaidGarden {
            target: None,
            next_start: 0,
            try_ticks: 0,
            max_stay: 0,
            can_raid: false,
        };
        assert!(can_use(&mut g, &mut m, &mut c));
        start(&mut g, &mut m, &mut c);
        let mut raided = None;
        for _ in 0..20 {
            tick(&mut g, &mut m, &mut c);
            if let Some(Out::RabbitRaid { pos, age }) =
                m.out.iter().find(|o| matches!(o, Out::RabbitRaid { .. }))
            {
                raided = Some((*pos, *age));
                break;
            }
        }
        assert_eq!(raided, Some((carrot, Some(6))));
        assert_eq!(m.more_carrot_ticks, 40);
    }

    #[test]
    fn fox_searches_for_items_with_empty_mouth() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Open,
            flags: 0,
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let items = [crate::mobs::GroundItem {
            id: 7,
            pos: [0.5, 64.0, 3.5],
            item: 1,
            count: 1,
            pickup_delay: 0,
            ominous_banner: false,
            swallowable: false,
        }];
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        for occupied in [false, true] {
            let mut m = Mob::new(Species::Fox, [0.5, 64.0, 0.5], 1);
            if occupied {
                m.equipment[0] = Some(chunkwake_protocol::inventory::Stack::new(1, 1));
            }
            let mut rnd = || 0.0;
            let mut s = Senses {
                nautilus_targets: &[],
                team: None,
                players: &[],
                rand: &mut rnd,
                prey: &[],
                tempters: &[],
                kin: &[],
                items: &items,
                trusted_hurts: &[],
                sight: &sight,
                difficulty: 1,
                entity_id: 1,
                bright_outside: true,
                mob_griefing: true,
                jump_boost: None,
            };
            let mut c = Ctx { w: &w, s: &mut s };
            let mut g = Goal::FoxSearchForItems { target: None };
            assert_eq!(can_use(&mut g, &mut m, &mut c), !occupied);
            if !occupied {
                assert_eq!(g, Goal::FoxSearchForItems { target: Some(7) });
            }
        }
    }

    #[test]
    fn allay_seeks_only_matching_item_while_holding() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Open,
            flags: 0,
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let items = [
            crate::mobs::GroundItem {
                id: 7,
                pos: [0.5, 64.0, 3.5],
                item: 1,
                count: 5,
                pickup_delay: 0,
                ominous_banner: false,
                swallowable: false,
            },
            crate::mobs::GroundItem {
                id: 8,
                pos: [0.5, 64.0, 4.5],
                item: 2,
                count: 5,
                pickup_delay: 0,
                ominous_banner: false,
                swallowable: false,
            },
        ];
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let check = |held: Option<chunkwake_protocol::inventory::Stack>, griefing, dancing| {
            let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
            m.equipment[0] = held;
            m.allay_dancing = dancing;
            let mut rnd = || 0.0;
            let mut s = Senses {
                nautilus_targets: &[],
                team: None,
                players: &[],
                rand: &mut rnd,
                prey: &[],
                tempters: &[],
                kin: &[],
                items: &items,
                trusted_hurts: &[],
                sight: &sight,
                difficulty: 1,
                entity_id: 1,
                bright_outside: true,
                mob_griefing: griefing,
                jump_boost: None,
            };
            let mut c = Ctx { w: &w, s: &mut s };
            let mut g = Goal::AllayPickup {
                target: None,
                to: [0.0; 3],
            };
            let ok = can_use(&mut g, &mut m, &mut c);
            (ok, g)
        };
        let stack = |count| Some(chunkwake_protocol::inventory::Stack::new(1, count));
        assert!(!check(None, true, false).0);
        let (ok, g) = check(stack(1), true, false);
        assert!(ok);
        assert_eq!(
            g,
            Goal::AllayPickup {
                target: Some(7),
                to: [0.5, 64.0, 3.5]
            }
        );
        assert!(!check(stack(64), true, false).0);
        assert!(!check(stack(1), false, false).0);
        assert!(!check(stack(1), true, true).0);
    }

    #[test]
    fn allay_delivers_to_note_block_and_liked_player() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Open,
            flags: 0,
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let run = |m: &mut Mob, players: &[Prey]| {
            let mut rnd = || 0.5;
            let mut s = Senses {
                nautilus_targets: &[],
                team: None,
                players,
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
            let mut c = Ctx { w: &w, s: &mut s };
            let mut g = Goal::AllayDeliver { to: [0.0; 3] };
            let ok = can_use(&mut g, m, &mut c);
            if ok {
                tick(&mut g, m, &mut c);
            }
            (ok, g)
        };
        let stack = |count| Some(chunkwake_protocol::inventory::Stack::new(1, count));
        let player = Prey {
            kind: crate::mobs::PreyKind::Other,
            uuid: 7,
            pos: [3.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
        };

        // `GoAndGiveItemsToTarget`: собранное сверх одного предмета летит
        // в игрока, который дал предмет, если он в 64 блоках.
        let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
        m.equipment[0] = stack(4);
        m.allay_liked = Some(7);
        let (ok, g) = run(&mut m, &[player]);
        assert!(ok);
        assert_eq!(
            g,
            Goal::AllayDeliver {
                to: [3.5, 64.0, 0.5]
            }
        );
        assert_eq!(m.out, vec![Out::AllayThrow([3.5, 64.0, 0.5])]);
        assert_eq!(m.allay_throw_cooldown, 60);

        // Услышанный блок нот важнее игрока и берётся центром блока.
        let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
        m.equipment[0] = stack(3);
        m.allay_liked = Some(7);
        m.allay_note_block = Some([0, 64, 2]);
        m.allay_note_block_until = 600;
        let (ok, g) = run(&mut m, &[player]);
        assert!(ok);
        assert_eq!(
            g,
            Goal::AllayDeliver {
                to: [0.5, 65.0, 2.5]
            }
        );
        assert_eq!(m.out, vec![Out::AllayThrow([0.5, 65.0, 2.5])]);

        // Нет собранного сверх предмета в руке, идёт танец или кулдаун —
        // доставка не начинается.
        let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
        m.equipment[0] = stack(1);
        m.allay_liked = Some(7);
        assert!(!run(&mut m, &[player]).0);
        let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
        m.equipment[0] = stack(3);
        m.allay_liked = Some(7);
        m.allay_dancing = true;
        assert!(!run(&mut m, &[player]).0);
        let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
        m.equipment[0] = stack(3);
        m.allay_liked = Some(7);
        m.allay_throw_cooldown = 1;
        assert!(!run(&mut m, &[player]).0);

        // Просроченный блок нот забыт, а игрок дальше 64 блоков не цель.
        let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
        m.equipment[0] = stack(3);
        m.allay_liked = Some(7);
        m.allay_note_block = Some([0, 64, 2]);
        m.allay_note_block_until = 0;
        assert!(!run(&mut m, &[]).0);
        let far = Prey {
            pos: [80.5, 64.0, 0.5],
            ..player
        };
        let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
        m.equipment[0] = stack(3);
        m.allay_liked = Some(7);
        assert!(!run(&mut m, &[far]).0);
    }

    #[test]
    fn allay_follows_liked_player_beyond_sixteen_blocks() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Open,
            flags: 0,
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let run = |m: &mut Mob, players: &[Prey]| {
            let mut rnd = || 0.5;
            let mut s = Senses {
                nautilus_targets: &[],
                team: None,
                players,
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
            let mut c = Ctx { w: &w, s: &mut s };
            let mut g = Goal::AllayFollow { to: [0.0; 3] };
            (can_use(&mut g, m, &mut c), g)
        };
        let player = Prey {
            kind: crate::mobs::PreyKind::Other,
            uuid: 7,
            pos: [20.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
        };
        let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
        m.allay_liked = Some(7);
        let (ok, g) = run(&mut m, &[player]);
        assert!(ok);
        assert_eq!(g, Goal::AllayFollow { to: player.pos });

        let close = Prey {
            kind: crate::mobs::PreyKind::Other,
            pos: [10.5, 64.0, 0.5],
            ..player
        };
        let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
        m.allay_liked = Some(7);
        assert!(!run(&mut m, &[close]).0);

        let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
        assert!(!run(&mut m, &[player]).0, "no liked player");

        let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
        m.allay_liked = Some(7);
        m.allay_dancing = true;
        assert!(!run(&mut m, &[player]).0, "dancing allay");

        let far = Prey {
            pos: [80.5, 64.0, 0.5],
            ..player
        };
        let mut m = Mob::new(Species::Allay, [0.5, 64.0, 0.5], 1);
        m.allay_liked = Some(7);
        assert!(!run(&mut m, &[far]).0, "player beyond 64 blocks");
    }

    #[test]
    fn horse_eating_grass_sets_the_horse_flag() {
        let shape = |_: [i32; 3]| &[] as &[[f64; 6]];
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Open,
            flags: path::Cell::AIR | path::Cell::LAND,
        };
        let info = |p: [i32; 3]| CellInfo {
            grass_block: p[1] == 63,
            ..CellInfo::default()
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: Some(&info),
            min_y: -64,
        };
        let mut m = Mob::new(Species::Horse, [0.5, 64.0, 0.5], 1);
        let mut rnd = || 0.0;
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
            sight: &|_, _| true,
            difficulty: 1,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::EatBlock { tick: 0 };
        assert!(can_use(&mut g, &mut m, &mut c));
        start(&mut g, &mut m, &mut c);
        assert!(m.horse_eating, "horse did not enter the eating pose");
        stop(&mut g, &mut m, &mut c);
        assert!(!m.horse_eating, "horse stayed in the eating pose");
    }

    #[test]
    fn horse_random_stand_sets_and_clears_the_flag() {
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
        let mut m = Mob::new(Species::Horse, [0.5, 64.0, 0.5], 1);
        m.tamed = true;
        let mut rnd = || 0.0;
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
            sight: &|_, _| true,
            difficulty: 1,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::RandomStand { time: 0 };
        assert!(can_use(&mut g, &mut m, &mut c));
        let Goal::RandomStand { time } = &g else {
            panic!("wrong goal");
        };
        assert!((20..=39).contains(time), "stand duration {time}");
        start(&mut g, &mut m, &mut c);
        assert!(m.horse_standing);
        stop(&mut g, &mut m, &mut c);
        assert!(!m.horse_standing);
    }

    #[test]
    fn strider_lava_goal_finds_nearest_lava() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |p: [i32; 3]| {
            if p == [3, 64, 0] {
                path::Cell {
                    kind: path::PathType::Lava,
                    flags: 0,
                }
            } else {
                path::Cell {
                    kind: path::PathType::Open,
                    flags: path::Cell::AIR | path::Cell::LAND,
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
        let mut m = Mob::new(Species::Strider, [0.5, 64.0, 0.5], 1);
        let mut rnd = || 0.0;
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
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::StriderLava { target: None };
        assert!(can_use(&mut g, &mut m, &mut c));
        assert_eq!(
            g,
            Goal::StriderLava {
                target: Some([3, 64, 0])
            }
        );
    }

    #[test]
    fn sniffer_skips_explored_dig_position() {
        use crate::mobs::goals::CellInfo;
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Blocked,
            flags: path::Cell::SOLID,
        };
        let info = |_: [i32; 3]| CellInfo {
            sniffable: true,
            ..CellInfo::default()
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: Some(&info),
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let run = |explored: bool| {
            let mut m = Mob::new(Species::Sniffer, [0.5, 64.0, 0.5], 1);
            m.on_ground = true;
            if explored {
                m.sniffer_explored.push([0, 63, 0]);
            }
            let mut rnd = || 0.0;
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
            let mut c = Ctx { w: &w, s: &mut s };
            let mut g = Goal::SnifferDig {
                cooldown: 0,
                phase: 0,
                time: 0,
                target: None,
            };
            let ok = can_use(&mut g, &mut m, &mut c);
            (ok, g)
        };
        assert!(!run(true).0, "explored position must not be dug again");
        let (ok, g) = run(false);
        assert!(ok);
        assert_eq!(
            g,
            Goal::SnifferDig {
                cooldown: 0,
                phase: 0,
                time: 0,
                target: Some([0, 63, 0])
            }
        );
    }

    #[test]
    fn llama_spits_after_forty_ticks() {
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
        let player = Prey {
            kind: crate::mobs::PreyKind::Other,
            uuid: 7,
            pos: [3.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
        };
        let mut m = Mob::new(Species::Llama, [0.5, 64.0, 0.5], 1);
        m.target = Some(7);
        m.on_ground = true;
        let mut rnd = || 0.5;
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[player],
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
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::LlamaSpit {
            attack_time: -1,
            see_time: 0,
        };
        assert!(can_use(&mut g, &mut m, &mut c));
        start(&mut g, &mut m, &mut c);
        let mut spat = false;
        for _ in 0..45 {
            tick(&mut g, &mut m, &mut c);
            if m.out.iter().any(|o| matches!(o, Out::LlamaSpit { .. })) {
                spat = true;
                break;
            }
        }
        assert!(spat, "llama did not spit");
    }

    #[test]
    fn turtle_goes_to_water_when_on_land() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |p: [i32; 3]| {
            if p == [3, 64, 0] {
                path::Cell {
                    kind: path::PathType::Water,
                    flags: path::Cell::LAND,
                }
            } else {
                path::Cell {
                    kind: path::PathType::Open,
                    flags: path::Cell::AIR | path::Cell::LAND,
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
        let mut m = Mob::new(Species::Turtle, [0.5, 64.0, 0.5], 1);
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
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::TurtleGoWater { target: None };
        assert!(can_use(&mut g, &mut m, &mut c));
        assert_eq!(
            g,
            Goal::TurtleGoWater {
                target: Some([3, 64, 0])
            }
        );
    }

    #[test]
    fn turtle_goes_home_with_egg() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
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
        let mut m = Mob::new(Species::Turtle, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        m.turtle_home = Some([10, 64, 0]);
        m.turtle_has_egg = true;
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
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::TurtleGoHome {
            target: None,
            tries: 0,
        };
        assert!(can_use(&mut g, &mut m, &mut c));
        assert_eq!(
            g,
            Goal::TurtleGoHome {
                target: Some([10, 64, 0]),
                tries: 0
            }
        );
        m.pos = [10.5, 64.0, 0.5];
        assert!(!can_use(&mut g, &mut m, &mut c));
    }

    #[test]
    fn turtle_travels_only_in_water() {
        let shape = |_: [i32; 3]| &[] as &[[f64; 6]];
        let water = |_: [i32; 3]| true;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Water,
            flags: path::Cell::LAND,
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Turtle, [0.5, 64.0, 0.5], 1);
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
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::TurtleTravel {
            target: None,
            tries: 0,
        };
        assert!(can_use(&mut g, &mut m, &mut c));
        assert!(matches!(
            g,
            Goal::TurtleTravel {
                target: Some(_),
                ..
            }
        ));
        let dry = |_: [i32; 3]| false;
        let w2 = World {
            shape: &shape,
            water: &dry,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let mut c2 = Ctx { w: &w2, s: &mut s };
        let mut g2 = Goal::TurtleTravel {
            target: None,
            tries: 0,
        };
        assert!(!can_use(&mut g2, &mut m, &mut c2));
    }

    #[test]
    fn fox_eats_sweet_berries_after_wait() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Open,
            flags: 0,
        };
        let bush = [0, 64, 2];
        let info = move |p: [i32; 3]| CellInfo {
            sweet_berry_age: (p == bush).then_some(3),
            ..CellInfo::default()
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: Some(&info),
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        for occupied in [false, true] {
            let mut m = Mob::new(Species::Fox, [0.5, 64.0, 1.9], 1);
            if occupied {
                m.equipment[0] = Some(chunkwake_protocol::inventory::Stack::new(1, 1));
            }
            let mut rnd = || 0.5;
            let mut s = Senses {
                nautilus_targets: &[],
                team: None,
                players: &[],
                rand: &mut rnd,
                prey: &[],
                tempters: &[],
                kin: &[],
                sight: &sight,
                difficulty: 1,
                entity_id: 1,
                bright_outside: true,
                mob_griefing: true,
                jump_boost: None,
                items: &[],
                trusted_hurts: &[],
            };
            let mut c = Ctx { w: &w, s: &mut s };
            let mut g = Goal::FoxEatBerries {
                target: None,
                wait: 0,
                next_start: 0,
                try_ticks: 0,
                max_stay: 0,
            };
            assert!(can_use(&mut g, &mut m, &mut c));
            start(&mut g, &mut m, &mut c);
            let mut eaten = None;
            for _ in 0..60 {
                tick(&mut g, &mut m, &mut c);
                if let Some(Out::FoxEatBerries {
                    pos,
                    glow,
                    count,
                    mouth,
                }) = m
                    .out
                    .iter()
                    .find(|o| matches!(o, Out::FoxEatBerries { .. }))
                {
                    eaten = Some((*pos, *glow, *count, *mouth));
                    break;
                }
            }
            assert_eq!(
                eaten,
                Some((bush, false, if occupied { 3 } else { 2 }, !occupied))
            );
        }
    }

    #[test]
    fn fox_avoids_wild_wolf_but_not_tamed() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Open,
            flags: 0,
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        for tamed in [false, true] {
            let mut m = Mob::new(Species::Fox, [0.5, 64.0, 0.5], 1);
            let kin = [Kin {
                hunted_recently: false,
                armadillo_scared: false,
                id: 2,
                species: Species::Wolf,
                pos: [3.5, 64.0, 0.5],
                age: 0,
                in_love: false,
                panicking: false,
                tamed,
                leashed: false,
                caravan_head: None,
                caravan_tail: false,
            }];
            let mut rnd = || 0.25;
            let mut s = Senses {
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
            let mut c = Ctx { w: &w, s: &mut s };
            let mut g = Goal::AvoidKin {
                walk: 1.6,
                sprint: 1.4,
                range: 8.0,
                kind: AvoidKind::Wolf,
                from: [0.0; 3],
                to: [0.0; 3],
            };
            assert_eq!(can_use(&mut g, &mut m, &mut c), !tamed);
        }
    }

    #[test]
    fn guardian_targets_only_prey_outside_three_blocks() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell::AIR_CELL;
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut rnd = || 0.0;
        let prey = [
            Prey {
                uuid: 1,
                pos: [2.5, 64.0, 0.5],
                swimming: false,
                gold: false,
                sprinting: false,
                kind: PreyKind::Player,
            },
            Prey {
                uuid: 2,
                pos: [5.5, 64.0, 0.5],
                swimming: false,
                gold: false,
                sprinting: false,
                kind: PreyKind::Other,
            },
        ];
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
        let mut c = Ctx { w: &w, s: &mut s };
        let mut m = Mob::new(Species::Guardian, [0.5, 64.0, 0.5], 1);
        let mut g = Goal::NearestPlayer {
            interval: 0,
            day_neutral: false,
            found: None,
            tg: TargetState::default(),
        };
        assert!(can_use(&mut g, &mut m, &mut c));
        assert!(matches!(g, Goal::NearestPlayer { found: Some(2), .. }));
        let mut tg = TargetState::default();
        m.target = Some(1);
        assert!(!target_continue(&mut tg, false, &mut m, &mut c));
        m.target = Some(2);
        assert!(target_continue(&mut tg, false, &mut m, &mut c));
        // В цели стража только NearestAttackableTargetGoal(2), без HurtBy.
        let (_, targets) = for_species(Species::Guardian);
        assert_eq!(targets.goals.len(), 1);
        assert!(matches!(targets.goals[0].goal, Goal::NearestPlayer { .. }));
    }

    #[test]
    fn shulker_defense_targets_only_foreign_enemies_on_team() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell::AIR_CELL;
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let member = uuid::Uuid::from_u128(7).to_string();
        let ally = Prey {
            uuid: 8,
            pos: [2.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
            kind: PreyKind::Enemy,
        };
        let foreign = Prey {
            uuid: 9,
            pos: [5.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
            kind: PreyKind::Enemy,
        };
        let prey = [ally, foreign];
        let board = crate::play::commands::team::Board::from_json(Some(&serde_json::json!([
            {
                "name": "defenders",
                "members": [member.clone(), uuid::Uuid::from_u128(8).to_string()]
            }
        ])));
        let team = crate::mobs::TeamView {
            board: &board,
            member: &member,
        };
        let mut rnd = || 0.0;
        let mut m = Mob::new(Species::Shulker, [0.5, 64.0, 0.5], 7);
        let mut goal = Goal::NearestOfKind {
            kind: PreyKind::Enemy,
            interval: 0,
            see: true,
            day_neutral: false,
            tg: TargetState::default(),
        };
        let mut s = Senses {
            nautilus_targets: &[],
            team: Some(team),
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
        let mut c = Ctx { w: &w, s: &mut s };
        assert!(can_use(&mut goal, &mut m, &mut c));
        assert!(matches!(
            goal,
            Goal::NearestOfKind {
                tg: TargetState {
                    target_mob: Some(9),
                    ..
                },
                ..
            }
        ));

        // Цель из своей команды не продолжается; чужая — продолжается.
        let mut tg = TargetState::default();
        m.target = Some(8);
        assert!(!target_continue(&mut tg, true, &mut m, &mut c));
        m.target = Some(9);
        assert!(target_continue(&mut tg, true, &mut m, &mut c));

        // Боковая сторона крепления сужает область поиска до ±4 по X.
        m.shulker_attach = 4;
        m.target = None;
        let mut goal = Goal::NearestOfKind {
            kind: PreyKind::Enemy,
            interval: 0,
            see: true,
            day_neutral: false,
            tg: TargetState::default(),
        };
        assert!(!can_use(&mut goal, &mut m, &mut c));
        m.shulker_attach = 0;

        // Без команды `ShulkerDefenseAttackGoal.canUse` ложна.
        let mut no_team = Senses {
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
        let mut c = Ctx {
            w: &w,
            s: &mut no_team,
        };
        let mut goal = Goal::NearestOfKind {
            kind: PreyKind::Enemy,
            interval: 0,
            see: true,
            day_neutral: false,
            tg: TargetState::default(),
        };
        assert!(!can_use(&mut goal, &mut m, &mut c));

        // Игрок ищется по той же оси крепления (`ShulkerNearestAttackGoal`).
        let player = [Prey {
            uuid: 20,
            pos: [10.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
            kind: PreyKind::Player,
        }];
        let mut with_player = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &player,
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
        let mut c = Ctx {
            w: &w,
            s: &mut with_player,
        };
        m.target = None;
        let mut nearest = Goal::NearestPlayer {
            interval: 0,
            day_neutral: false,
            found: None,
            tg: TargetState::default(),
        };
        assert!(can_use(&mut nearest, &mut m, &mut c));
        m.shulker_attach = 4;
        let mut nearest = Goal::NearestPlayer {
            interval: 0,
            day_neutral: false,
            found: None,
            tg: TargetState::default(),
        };
        assert!(!can_use(&mut nearest, &mut m, &mut c));
    }

    #[test]
    fn ghast_targets_only_players_within_four_vertical_blocks() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell::AIR_CELL;
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut rnd = || 0.0;
        let prey = [
            Prey {
                uuid: 1,
                pos: [0.5, 70.0, 0.5],
                swimming: false,
                gold: false,
                sprinting: false,
                kind: PreyKind::Player,
            },
            Prey {
                uuid: 2,
                pos: [0.5, 67.0, 0.5],
                swimming: false,
                gold: false,
                sprinting: false,
                kind: PreyKind::Player,
            },
        ];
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
        let mut c = Ctx { w: &w, s: &mut s };
        let mut m = Mob::new(Species::Ghast, [0.5, 64.0, 0.5], 1);
        let mut g = Goal::NearestPlayer {
            interval: 0,
            day_neutral: false,
            found: None,
            tg: TargetState::default(),
        };
        assert!(can_use(&mut g, &mut m, &mut c));
        assert!(matches!(g, Goal::NearestPlayer { found: Some(2), .. }));
        // Цель вне высоты ±4 теряется и при продолжении.
        m.target = Some(1);
        let mut tg = TargetState::default();
        assert!(!target_continue(&mut tg, false, &mut m, &mut c));
        m.target = Some(2);
        assert!(target_continue(&mut tg, false, &mut m, &mut c));
    }

    #[test]
    fn sun_goals_skip_mobs_with_head_equipment() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell::AIR_CELL;
        let info = |p: [i32; 3]| {
            let here = p == [0, 64, 0];
            CellInfo {
                sky: here,
                brightness: if here { 0.5 } else { 1.0 },
                ..CellInfo::default()
            }
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: Some(&info),
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut rnd = || 0.0;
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
        let mut c = Ctx { w: &w, s: &mut s };
        let mut m = Mob::new(Species::Skeleton, [0.5, 64.0, 0.5], 1);
        m.on_fire = true;
        let mut restrict = Goal::RestrictSun;
        let mut flee = Goal::FleeSun {
            speed: 1.0,
            to: [0.0; 3],
        };
        assert!(can_use(&mut restrict, &mut m, &mut c));
        assert!(can_use(&mut flee, &mut m, &mut c));
        m.equipment[5] = Some(chunkwake_protocol::inventory::Stack::new(1, 1));
        assert!(!can_use(&mut restrict, &mut m, &mut c));
        assert!(!can_use(&mut flee, &mut m, &mut c));
        m.equipment[5] = None;
        assert!(can_use(&mut restrict, &mut m, &mut c));
        assert!(can_use(&mut flee, &mut m, &mut c));
    }

    #[test]
    fn skeleton_avoids_all_wolves() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Open,
            flags: 0,
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        for tamed in [false, true] {
            let mut m = Mob::new(Species::Skeleton, [0.5, 64.0, 0.5], 1);
            let kin = [Kin {
                hunted_recently: false,
                armadillo_scared: false,
                id: 2,
                species: Species::Wolf,
                pos: [3.5, 64.0, 0.5],
                age: 0,
                in_love: false,
                panicking: false,
                tamed,
                leashed: false,
                caravan_head: None,
                caravan_tail: false,
            }];
            let mut rnd = || 0.25;
            let mut s = Senses {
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
            let mut c = Ctx { w: &w, s: &mut s };
            let mut all = Goal::AvoidKin {
                walk: 1.0,
                sprint: 1.2,
                range: 6.0,
                kind: AvoidKind::WolfAll,
                from: [0.0; 3],
                to: [0.0; 3],
            };
            assert!(can_use(&mut all, &mut m, &mut c));
            let mut wild = Goal::AvoidKin {
                walk: 1.0,
                sprint: 1.2,
                range: 6.0,
                kind: AvoidKind::Wolf,
                from: [0.0; 3],
                to: [0.0; 3],
            };
            assert_eq!(can_use(&mut wild, &mut m, &mut c), !tamed);
        }
    }

    #[test]
    fn creeper_avoids_cat_and_ocelot() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Open,
            flags: 0,
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        for (kind, species) in [
            (AvoidKind::Cat, Species::Cat),
            (AvoidKind::Ocelot, Species::Ocelot),
        ] {
            let mut m = Mob::new(Species::Creeper, [0.5, 64.0, 0.5], 1);
            let kin = [Kin {
                hunted_recently: false,
                armadillo_scared: false,
                id: 2,
                species,
                pos: [3.5, 64.0, 0.5],
                age: 0,
                in_love: false,
                panicking: false,
                tamed: false,
                leashed: false,
                caravan_head: None,
                caravan_tail: false,
            }];
            let mut rnd = || 0.25;
            let mut s = Senses {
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
            let mut c = Ctx { w: &w, s: &mut s };
            let mut g = Goal::AvoidKin {
                walk: 1.0,
                sprint: 1.2,
                range: 6.0,
                kind,
                from: [0.0; 3],
                to: [0.0; 3],
            };
            assert!(
                can_use(&mut g, &mut m, &mut c),
                "{kind:?} не испугал крипера"
            );
        }
    }

    #[test]
    fn goat_long_jump_starts_and_lands() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Open,
            flags: 0,
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut m = Mob::new(Species::Goat, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        let mut rnd = || 0.5;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &sight,
            difficulty: 1,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut g = Goal::GoatLongJump { cooldown: 0 };
        assert!(can_use(&mut g, &mut m, &mut c));
        start(&mut g, &mut m, &mut c);
        assert_eq!(m.pose, crate::mobs::POSE_LONG_JUMPING);
        assert!(m.vel[1] > 0.0);
        m.on_ground = false;
        assert!(can_continue(&mut g, &mut m, &mut c));
        m.on_ground = true;
        assert!(!can_continue(&mut g, &mut m, &mut c));
        stop(&mut g, &mut m, &mut c);
        assert_eq!(m.pose, crate::mobs::POSE_STANDING);
        let Goal::GoatLongJump { cooldown } = g else {
            panic!("не GoatLongJump");
        };
        assert!(cooldown >= 600);
    }

    #[test]
    fn break_door_goal_breaks_wooden_door_on_hard() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |p: [i32; 3]| path::Cell {
            kind: if p == [0, 65, 0] {
                path::PathType::DoorWoodClosed
            } else {
                path::PathType::Open
            },
            flags: 0,
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: None,
            min_y: -64,
        };
        let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
        m.can_break_doors = true;
        m.horizontal_collision = true;
        m.nav.path = Some(path::Path {
            nodes: vec![([0, 64, 0], path::PathType::WalkableDoor)],
            next: 0,
            target: [0, 64, 0],
            reached: false,
            dist_to_target: 0.0,
        });
        let mut goals = Selector::new(vec![(1, Goal::BreakDoor(BreakDoor::new()))]);
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut rnd = || 0.5;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &[],
            tempters: &[],
            kin: &[],
            sight: &sight,
            difficulty: 3,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: true,
            jump_boost: None,
            items: &[],
            trusted_hurts: &[],
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut last = -1;
        let mut broken = false;
        for _ in 0..240 {
            m.out.clear();
            goals.tick(&mut m, &mut c);
            for out in &m.out {
                match out {
                    Out::DoorBreakProgress { progress, .. } => last = *progress,
                    Out::DoorBroken(pos) => broken = *pos == [0, 65, 0],
                    _ => {}
                }
            }
        }
        assert_eq!(last, 10);
        assert!(broken);
        let Goal::BreakDoor(g) = &goals.goals[0].goal else {
            panic!("цель сменилась");
        };
        assert_eq!(g.break_time, 240);
    }

    /// `TemptGoal.canScare`: игрок в 6 блоках не должен сдвинуться больше
    /// 0.1 или повернуть больше 5°; оцелот пугается только без доверия.
    #[test]
    fn tempt_goal_scare_matches_vanilla() {
        fn step(
            g: &mut Goal,
            m: &mut Mob,
            temper: Temper,
            trusting: bool,
            run: impl FnOnce(&mut Goal, &mut Mob, &mut Ctx),
        ) {
            m.ocelot_trusting = trusting;
            let shape = |_: [i32; 3]| crate::mobs::FULL;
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
            let sight = |_: [f64; 3], _: [f64; 3]| true;
            let tempters = [temper];
            let mut rnd = || 0.5;
            let mut s = Senses {
                nautilus_targets: &[],
                team: None,
                players: &[],
                rand: &mut rnd,
                prey: &[],
                tempters: &tempters,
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
            let mut c = Ctx { w: &w, s: &mut s };
            run(g, m, &mut c);
        }
        let temper = Temper {
            pos: [0.5, 64.0, 3.5],
            yaw: 90.0,
            pitch: 0.0,
            kind: 0,
        };
        let make = || Goal::Tempt {
            speed: 1.0,
            calm_down: 0,
            player: None,
            can_scare: true,
            anchor: None,
        };
        // Оцелот без доверия: неподвижный игрок в 3 блоках (dist² = 9 < 36)
        // удерживает цель, сдвиг на 0.2 блока или поворот на 10° — нет.
        let mut m = Mob::new(Species::Ocelot, [0.5, 64.0, 0.5], 1);
        let mut g = make();
        let mut ok = false;
        step(&mut g, &mut m, temper, false, |g, m, c| {
            ok = can_use(g, m, c);
            start(g, m, c);
            let Goal::Tempt { anchor, .. } = g else {
                panic!("цель сменилась");
            };
            assert_eq!(*anchor, Some(temper));
            assert!(can_continue(g, m, c));
        });
        assert!(ok);
        let moved = Temper {
            pos: [0.7, 64.0, 3.5],
            ..temper
        };
        step(&mut g, &mut m, moved, false, |g, m, c| {
            assert!(!can_continue(g, m, c), "сдвиг больше 0.1 пугает");
            stop(g, m, c);
            let Goal::Tempt {
                calm_down,
                player,
                anchor,
                ..
            } = g
            else {
                panic!("цель сменилась");
            };
            assert_eq!(*calm_down, reduced(100));
            assert!(player.is_none());
            assert!(anchor.is_none());
        });
        // Доверенный оцелот и вид без canScare не пугаются.
        for (species, trusting, can_scare) in
            [(Species::Ocelot, true, true), (Species::Cow, false, false)]
        {
            let mut m = Mob::new(species, [0.5, 64.0, 0.5], 1);
            let mut g = Goal::Tempt {
                speed: 1.0,
                calm_down: 0,
                player: None,
                can_scare,
                anchor: None,
            };
            step(&mut g, &mut m, temper, trusting, |g, m, c| {
                assert!(can_use(g, m, c));
                start(g, m, c);
            });
            step(&mut g, &mut m, moved, trusting, |g, m, c| {
                assert!(can_continue(g, m, c), "{species:?}");
            });
        }
        // `CatTemptGoal`: у кошки Tempt с canScare, только пока она не приручена.
        let (cat_goals, _) = for_species(Species::Cat);
        assert!(cat_goals.goals.iter().any(|g| matches!(
            g.goal,
            Goal::Tempt {
                can_scare: true,
                ..
            }
        )));
        let mut cat = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 1);
        let mut cat_tempt = make();
        step(&mut cat_tempt, &mut cat, temper, false, |g, m, c| {
            assert!(can_use(g, m, c));
            start(g, m, c);
        });
        cat.tamed = true;
        step(&mut cat_tempt, &mut cat, temper, false, |g, m, c| {
            assert!(!can_use(g, m, c));
        });
    }

    /// `Raider.HoldGroundAttackGoal`: патрульный вне рейда держит дистанцию
    /// 10 блоков, зовёт союзников в 8 блоках и атакует только вплотную.
    #[test]
    fn raider_hold_ground_goal_matches_vanilla() {
        let (pillager, _) = for_species(Species::Pillager);
        assert!(pillager.goals.iter().any(|g| {
            g.priority == 2
                && matches!(g.goal, Goal::HoldGround { radius_sqr } if (radius_sqr - 100.0).abs() < f64::EPSILON)
        }));
        let (vindicator, _) = for_species(Species::Vindicator);
        assert!(vindicator.goals.iter().any(|g| {
            g.priority == 2
                && matches!(g.goal, Goal::HoldGround { radius_sqr } if (radius_sqr - 100.0).abs() < f64::EPSILON)
        }));

        let player = Prey {
            kind: crate::mobs::PreyKind::Other,
            uuid: 7,
            pos: [0.5, 64.0, 15.5],
            swimming: false,
            gold: false,
            sprinting: false,
        };
        let mut m = Mob::new(Species::Pillager, [0.5, 64.0, 0.5], 1);
        assert!(!hold_ground_eligible(&m, &[player]));
        m.patrolling = true;
        assert!(!hold_ground_eligible(&m, &[player]));
        m.target = Some(7);
        assert!(hold_ground_eligible(&m, &[player]));
        m.raider_raid_id = Some(42);
        assert!(!hold_ground_eligible(&m, &[player]));
        m.raider_raid_id = None;
        m.aggressive = true;
        assert!(!hold_ground_eligible(&m, &[player]));
        m.aggressive = false;
        m.last_hurt_by = Some((7, 1));
        assert!(!hold_ground_eligible(&m, &[player]));
        m.last_hurt_by = Some((99, 1));
        assert!(hold_ground_eligible(&m, &[player]));
        m.last_hurt_by = None;

        fn with_ctx(
            m: &mut Mob,
            g: &mut Goal,
            player: Prey,
            run: impl FnOnce(&mut Mob, &mut Goal, &mut Ctx),
        ) {
            let shape = |_: [i32; 3]| crate::mobs::FULL;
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
            let sight = |_: [f64; 3], _: [f64; 3]| true;
            let players = [player];
            let mut rnd = || 0.0;
            let mut s = Senses {
                nautilus_targets: &[],
                team: None,
                players: &players,
                rand: &mut rnd,
                prey: &players,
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
            let mut c = Ctx { w: &w, s: &mut s };
            run(m, g, &mut c);
        }
        let mut g = Goal::HoldGround { radius_sqr: 100.0 };
        m.no_action = 123;
        with_ctx(&mut m, &mut g, player, |m, g, c| {
            start(g, m, c);
        });
        assert_eq!(m.no_action, 0);
        assert!(m.out.contains(&Out::RaiderShout {
            target: 7,
            attacking: false
        }));
        m.out.clear();
        with_ctx(&mut m, &mut g, player, |m, g, c| {
            super::tick(g, m, c);
        });
        assert!(!m.aggressive);
        assert_eq!(m.out, vec![Out::RaiderAmbient]);

        let close = Prey {
            kind: crate::mobs::PreyKind::Other,
            pos: [0.5, 64.0, 5.5],
            ..player
        };
        m.out.clear();
        with_ctx(&mut m, &mut g, close, |m, g, c| {
            super::tick(g, m, c);
            assert!(m.aggressive);
            stop(g, m, c);
        });
        assert_eq!(
            m.out,
            vec![Out::RaiderShout {
                target: 7,
                attacking: true
            }]
        );
    }

    /// Рейдовые цели разбойников: знамя капитана, путь к рейду, обход домов
    /// и празднование поражения с флагом `IS_CELEBRATING`.
    #[test]
    fn raider_raid_goals_match_vanilla() {
        for species in [
            Species::Pillager,
            Species::Vindicator,
            Species::Evoker,
            Species::Illusioner,
            Species::Witch,
            Species::Ravager,
        ] {
            let (goals, _) = for_species(species);
            for (prio, name) in [
                (1, "banner"),
                (3, "pathfind"),
                (4, "village"),
                (5, "celebrate"),
            ] {
                assert!(
                    goals.goals.iter().any(|g| {
                        g.priority == prio
                            && matches!(
                                (name, &g.goal),
                                ("banner", Goal::ObtainBanner { .. })
                                    | ("pathfind", Goal::RaidPathfind { .. })
                                    | ("village", Goal::RaidMoveVillage { .. })
                                    | ("celebrate", Goal::RaidCelebration)
                            )
                    }),
                    "{species:?}: нет цели {name} на приоритете {prio}"
                );
            }
        }

        let items = [
            crate::mobs::GroundItem {
                id: 7,
                pos: [0.5, 64.0, 2.5],
                item: 1,
                count: 1,
                pickup_delay: 0,
                ominous_banner: false,
                swallowable: false,
            },
            crate::mobs::GroundItem {
                id: 8,
                pos: [0.5, 64.0, 3.5],
                item: 2,
                count: 1,
                pickup_delay: 0,
                ominous_banner: true,
                swallowable: false,
            },
        ];
        let homes = [[10, 64, 0], [11, 64, 0]];
        fn with_ctx(
            m: &mut Mob,
            items: &[crate::mobs::GroundItem],
            homes: &[[i32; 3]],
            run: impl FnOnce(&mut Mob, &mut Ctx),
        ) {
            let shape = |_: [i32; 3]| crate::mobs::FULL;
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
            let sight = |_: [f64; 3], _: [f64; 3]| true;
            let mut rnd = || 0.0;
            let mut s = Senses {
                nautilus_targets: &[],
                team: None,
                players: &[],
                rand: &mut rnd,
                prey: &[],
                tempters: &[],
                kin: &[],
                items,
                trusted_hurts: &[],
                sight: &sight,
                difficulty: 1,
                entity_id: 1,
                bright_outside: true,
                mob_griefing: true,
                jump_boost: None,
            };
            let mut c = Ctx { w: &w, s: &mut s };
            let _ = homes;
            run(m, &mut c);
        }

        // `PathfindToRaidGoal`: зов раз в 20 тиков и путь даже с целью.
        let mut m = Mob::new(Species::Pillager, [0.5, 64.0, 0.5], 1);
        m.raider_raid_calling = true;
        m.raider_raid_center = Some([0.0, 64.0, 0.0]);
        let mut g = Goal::RaidPathfind {
            speed: 1.0,
            next_recruit: 0,
        };
        with_ctx(&mut m, &items, &homes, |m, c| {
            assert!(can_use(&mut g, m, c));
            start(&mut g, m, c);
            tick(&mut g, m, c);
        });
        assert!(m.out.contains(&Out::RaidRecruit));
        assert_eq!(
            g,
            Goal::RaidPathfind {
                speed: 1.0,
                next_recruit: 20
            }
        );
        m.target = Some(7);
        with_ctx(&mut m, &items, &homes, |m, c| {
            assert!(can_continue(&mut g, m, c), "Pathfind идёт и с целью");
        });
        m.raider_raid_calling = false;
        with_ctx(&mut m, &items, &homes, |m, c| {
            assert!(!can_continue(&mut g, m, c));
        });

        // `RaiderMoveThroughVillageGoal`: дом в 48 блоках, посещённые не
        // выбираются, сброс poi на остановке рядом с домом.
        let mut m = Mob::new(Species::Vindicator, [0.5, 64.0, 0.5], 1);
        m.raider_raid_ongoing = true;
        m.raid_homes = homes.to_vec();
        let mut g = Goal::RaidMoveVillage {
            speed: 1.05,
            poi: None,
            visited: Vec::new(),
            stuck: false,
        };
        with_ctx(&mut m, &items, &homes, |m, c| {
            assert!(can_use(&mut g, m, c));
        });
        assert!(matches!(
            g,
            Goal::RaidMoveVillage {
                poi: Some([10, 64, 0]),
                ..
            }
        ));
        m.pos = [10.5, 64.0, 0.5];
        with_ctx(&mut m, &items, &homes, |m, c| {
            start(&mut g, m, c);
            stop(&mut g, m, c);
        });
        assert!(matches!(
            &g,
            Goal::RaidMoveVillage {
                poi: None,
                visited,
                ..
            } if visited == &vec![[10, 64, 0]]
        ));
        m.pos = [0.5, 64.0, 0.5];
        with_ctx(&mut m, &items, &homes, |m, c| {
            assert!(can_use(&mut g, m, c));
        });
        assert!(matches!(
            g,
            Goal::RaidMoveVillage {
                poi: Some([11, 64, 0]),
                ..
            }
        ));

        // `ObtainRaidLeaderBannerGoal`: берёт только зловещее знамя и только
        // при активном рейде без капитана.
        let mut m = Mob::new(Species::Pillager, [0.5, 64.0, 0.5], 1);
        m.raider_raid_ongoing = true;
        let mut g = Goal::ObtainBanner { item: None };
        with_ctx(&mut m, &items, &homes, |m, c| {
            assert!(can_use(&mut g, m, c));
            start(&mut g, m, c);
        });
        assert_eq!(g, Goal::ObtainBanner { item: Some(8) });
        m.raider_raid_has_leader = true;
        let mut blocked = Goal::ObtainBanner { item: None };
        with_ctx(&mut m, &items, &homes, |m, c| {
            assert!(!can_use(&mut blocked, m, c));
        });
        m.raider_raid_has_leader = false;
        let mut banner = chunkwake_protocol::inventory::Stack::new(1, 1);
        banner.extra =
            chunkwake_protocol::components::intern(chunkwake_protocol::components::Extra {
                custom_name: Some(r#"{"translate":"block.minecraft.ominous_banner"}"#.to_owned()),
                ..Default::default()
            });
        m.equipment[5] = Some(banner);
        assert!(cannot_pick_up_banner(&m));
        m.equipment[5] = None;
        m.pos = [0.5, 64.0, 3.2];
        m.out.clear();
        with_ctx(&mut m, &items, &homes, |m, c| {
            tick(&mut g, m, c);
        });
        assert!(m.out.contains(&Out::RaidBannerPickup(8)));
        with_ctx(&mut m, &items, &homes, |m, c| {
            stop(&mut g, m, c);
        });
        assert_eq!(g, Goal::ObtainBanner { item: None });

        // `RaiderCelebration`: флаг метаданных, прыжок и звук.
        let mut m = Mob::new(Species::Pillager, [0.5, 64.0, 0.5], 1);
        let mut g = Goal::RaidCelebration;
        with_ctx(&mut m, &items, &homes, |m, c| {
            assert!(!can_use(&mut g, m, c));
        });
        m.raider_raid_lost = true;
        m.out.clear();
        with_ctx(&mut m, &items, &homes, |m, c| {
            assert!(can_use(&mut g, m, c));
            start(&mut g, m, c);
            assert!(m.raider_celebrating);
            tick(&mut g, m, c);
        });
        assert!(m.jump);
        assert!(m.out.contains(&Out::RaiderCelebrate));
        with_ctx(&mut m, &items, &homes, |m, c| {
            stop(&mut g, m, c);
        });
        assert!(!m.raider_celebrating);
    }

    /// `CatRelaxOnOwnerGoal` и `CatAvoidEntityGoal`: неприрученная кошка
    /// избегает игрока, прирученная отдыхает и ложится у спящего владельца.
    #[test]
    fn cat_relax_and_stray_avoid_match_vanilla() {
        let (goals, _) = for_species(Species::Cat);
        assert!(
            goals
                .goals
                .iter()
                .any(|g| { g.priority == 3 && matches!(g.goal, Goal::CatRelax) })
        );
        assert!(
            goals
                .goals
                .iter()
                .any(|g| { g.priority == 4 && matches!(g.goal, Goal::AvoidPlayer { .. }) })
        );
        assert!(
            goals
                .goals
                .iter()
                .any(|g| { g.priority == 5 && matches!(g.goal, Goal::CatLieOnBlock) })
        );
        assert!(
            goals
                .goals
                .iter()
                .any(|g| { g.priority == 7 && matches!(g.goal, Goal::CatSitOnBlock) })
        );

        let player = Prey {
            kind: crate::mobs::PreyKind::Other,
            uuid: 7,
            pos: [0.5, 64.0, 5.5],
            swimming: false,
            gold: false,
            sprinting: false,
        };
        fn with_ctx(m: &mut Mob, player: Prey, run: impl FnOnce(&mut Mob, &mut Ctx)) {
            let shape = |_: [i32; 3]| crate::mobs::FULL;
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
            let sight = |_: [f64; 3], _: [f64; 3]| true;
            let players = [player];
            let mut rnd = || 0.0;
            let mut s = Senses {
                nautilus_targets: &[],
                team: None,
                players: &players,
                rand: &mut rnd,
                prey: &players,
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
            let mut c = Ctx { w: &w, s: &mut s };
            run(m, &mut c);
        }

        let mut cat = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 1);
        let mut avoid = Goal::AvoidPlayer {
            walk: 0.8,
            sprint: 1.33,
            range: 16.0,
            from: [0.0; 3],
            to: [0.0; 3],
        };
        with_ctx(&mut cat, player, |m, c| {
            assert!(can_use(&mut avoid, m, c));
        });
        cat.tamed = true;
        with_ctx(&mut cat, player, |m, c| {
            assert!(!can_use(&mut avoid, m, c));
        });

        let mut relax = Goal::CatRelax;
        with_ctx(&mut cat, player, |m, _| {
            m.cat_relax_target = Some([0, 64, 0]);
            m.cat_relax_owner_pos = Some([0.5, 64.0, 0.5]);
        });
        with_ctx(&mut cat, player, |m, c| {
            assert!(can_use(&mut relax, m, c));
        });
        for _ in 0..16 {
            with_ctx(&mut cat, player, |m, c| {
                cat_relax_tick(m, c);
            });
        }
        assert!(cat.cat_relaxed);
        assert!(!cat.cat_lying);
        with_ctx(&mut cat, player, |m, c| {
            cat_relax_tick(m, c);
        });
        assert!(cat.cat_lying);
        assert!(!cat.cat_relaxed);
        with_ctx(&mut cat, player, |m, c| {
            stop(&mut relax, m, c);
        });
        assert!(!cat.cat_lying);
        assert!(!cat.cat_relaxed);
        assert_eq!(cat.cat_relax_ticks, 0);
        assert!(cat.out.is_empty());

        // Владелец проспал полные 100 тиков — на остановке подарок.
        cat.cat_relax_owner_slept = true;
        with_ctx(&mut cat, player, |m, c| {
            stop(&mut relax, m, c);
        });
        assert!(!cat.cat_relax_owner_slept);
        assert!(cat.out.iter().any(|o| matches!(o, Out::CatMorningGift)));

        // `CatSitOnBlockGoal`: дошла до блока — села, цель сброшена.
        let mut sit_goal = Goal::CatSitOnBlock;
        let mut sit_cat = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 2);
        sit_cat.tamed = true;
        with_ctx(&mut sit_cat, player, |m, _| {
            m.cat_sit_target = Some([0, 64, 0]);
        });
        with_ctx(&mut sit_cat, player, |m, c| {
            assert!(can_use(&mut sit_goal, m, c));
            start(&mut sit_goal, m, c);
            cat_sit_tick(m, c);
        });
        assert!(sit_cat.sitting);
        assert!(sit_cat.cat_sit_target.is_none());
        with_ctx(&mut sit_cat, player, |m, c| {
            stop(&mut sit_goal, m, c);
        });
        assert!(!sit_cat.sitting);

        // `CatLieOnBlockGoal`: дошла до блока — легла; stop снимает лежание.
        let mut lie_goal = Goal::CatLieOnBlock;
        let mut lie_cat = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 3);
        lie_cat.tamed = true;
        with_ctx(&mut lie_cat, player, |m, _| {
            m.cat_lie_target = Some([0, 64, 0]);
        });
        with_ctx(&mut lie_cat, player, |m, c| {
            assert!(can_use(&mut lie_goal, m, c));
            start(&mut lie_goal, m, c);
            cat_lie_tick(m, c);
        });
        assert!(lie_cat.cat_lying);
        with_ctx(&mut lie_cat, player, |m, c| {
            assert!(can_continue(&mut lie_goal, m, c));
            stop(&mut lie_goal, m, c);
        });
        assert!(!lie_cat.cat_lying);
    }

    #[test]
    fn turtle_walk_value_prefers_water_and_sand() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell {
            kind: path::PathType::Open,
            flags: path::Cell::AIR | path::Cell::LAND,
        };
        let water_cell = [1, 64, 1];
        let sand_cell = [2, 64, 1];
        let info = move |p: [i32; 3]| CellInfo {
            water: p == water_cell,
            sand_below: p == sand_cell,
            ..CellInfo::default()
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: Some(&info),
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut rnd = || 0.0;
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
        let mut c = Ctx { w: &w, s: &mut s };
        let mut m = Mob::new(Species::Turtle, [0.5, 64.0, 0.5], 1);
        assert_eq!(walk_value(&m, &c, [3, 64, 1]), 0.0);
        assert_eq!(walk_value(&m, &c, water_cell), 10.0);
        assert_eq!(walk_value(&m, &c, sand_cell), 10.0);
        m.turtle_has_egg = true;
        assert_eq!(walk_value(&m, &c, water_cell), 0.0);
        assert_eq!(walk_value(&m, &c, sand_cell), 10.0);
        let _ = &mut c;
    }

    #[test]
    fn silverfish_merge_goal_hides_in_adjacent_host_block() {
        let shape = |_: [i32; 3]| crate::mobs::FULL;
        let water = |_: [i32; 3]| false;
        let cell = |_: [i32; 3]| path::Cell::AIR_CELL;
        let info = |p: [i32; 3]| CellInfo {
            silverfish_host: p == [0, 63, 0],
            ..CellInfo::default()
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: Some(&cell),
            info: Some(&info),
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut rnd = || 0.0;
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
        let mut c = Ctx { w: &w, s: &mut s };
        let mut m = Mob::new(Species::Silverfish, [0.5, 64.0, 0.5], 1);
        assert_eq!(walk_value(&m, &c, [0, 64, 0]), 10.0);
        assert_eq!(walk_value(&m, &c, [1, 64, 0]), 0.0);
        let mut g = Goal::SilverfishMerge {
            pos: None,
            to: [0.0; 3],
        };
        assert!(can_use(&mut g, &mut m, &mut c));
        assert!(matches!(
            g,
            Goal::SilverfishMerge {
                pos: Some([0, 63, 0]),
                ..
            }
        ));
        start(&mut g, &mut m, &mut c);
        assert!(m.discard);
        assert!(
            m.out
                .iter()
                .any(|o| matches!(o, Out::SilverfishMerge { pos: [0, 63, 0] }))
        );
        assert!(!can_continue(&mut g, &mut m, &mut c));

        // Цель с целью атаки не начинает слияние.
        let mut m = Mob::new(Species::Silverfish, [0.5, 64.0, 0.5], 1);
        m.target = Some(7);
        let mut g = Goal::SilverfishMerge {
            pos: Some([0, 63, 0]),
            to: [0.0; 3],
        };
        assert!(!can_use(&mut g, &mut m, &mut c));
        assert!(matches!(g, Goal::SilverfishMerge { pos: None, .. }));
    }

    /// `PhantomAttackPlayerTargetGoal`: сначала ждёт `nextScanTick`, затем
    /// берёт самого высокого видимого игрока в области `inflate(16, 64, 16)`.
    #[test]
    fn phantom_target_scans_highest_player_on_cooldown() {
        let shape = |p: [i32; 3]| {
            if p[1] < 64 {
                crate::mobs::FULL
            } else {
                &[][..]
            }
        };
        let water = |_: [i32; 3]| false;
        let info = |p: [i32; 3]| CellInfo {
            sky: p[1] > 63,
            air: p[1] > 63,
            sea_level: 63,
            ..CellInfo::default()
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: None,
            info: Some(&info),
            min_y: -64,
        };
        let player = |uuid, pos| Prey {
            kind: PreyKind::Player,
            uuid,
            pos,
            swimming: false,
            gold: false,
            sprinting: false,
        };
        let prey = [
            player(10, [10.5, 64.0, 0.5]),
            player(11, [0.5, 66.0, 0.5]),
            // Слишком высоко и далеко — вне `inflate(16, 64, 16)`/64 блоков.
            player(12, [70.5, 70.0, 0.5]),
        ];
        let visible = |_: [f64; 3], _: [f64; 3]| true;
        let mut rnd = || 0.5;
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
            sight: &visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: false,
            jump_boost: None,
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut m = Mob::new(Species::Phantom, [0.5, 70.0, 0.5], 1);
        assert_eq!(m.targets.goals.len(), 1);
        assert_eq!(m.targets.goals[0].priority, 1);
        let mut g = Goal::PhantomTarget {
            next_scan: 1,
            found: None,
        };
        assert!(!can_use(&mut g, &mut m, &mut c));
        assert!(matches!(g, Goal::PhantomTarget { next_scan: 0, .. }));
        assert!(can_use(&mut g, &mut m, &mut c));
        assert!(matches!(
            g,
            Goal::PhantomTarget {
                found: Some(11),
                next_scan: 30
            }
        ));
        start(&mut g, &mut m, &mut c);
        assert_eq!(m.target, Some(11));
        assert!(can_continue(&mut g, &mut m, &mut c));
        // `stop` не сбрасывает выбранную цель (как в ванили).
        stop(&mut g, &mut m, &mut c);
        assert_eq!(m.target, Some(11));

        // Без линии видимости canContinueToUse ложна.
        let hidden = |_: [f64; 3], _: [f64; 3]| false;
        let mut s_hidden = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd,
            prey: &prey,
            tempters: &[],
            kin: &[],
            items: &[],
            trusted_hurts: &[],
            sight: &hidden,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: false,
            jump_boost: None,
        };
        let mut c_hidden = Ctx {
            w: &w,
            s: &mut s_hidden,
        };
        assert!(!can_continue(&mut g, &mut m, &mut c_hidden));
    }

    /// Полный цикл фантома: цель → CIRCLE → SWOOP → укус → CIRCLE и
    /// возврат якоря на высотную карту после потери цели.
    #[test]
    fn phantom_swoops_hits_and_updates_anchor() {
        let shape = |p: [i32; 3]| {
            if p[1] < 64 {
                crate::mobs::FULL
            } else {
                &[][..]
            }
        };
        let water = |_: [i32; 3]| false;
        let info = |p: [i32; 3]| CellInfo {
            sky: p[1] > 63,
            air: p[1] > 63,
            sea_level: 63,
            ..CellInfo::default()
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: None,
            info: Some(&info),
            min_y: -64,
        };
        let player = Prey {
            kind: PreyKind::Player,
            uuid: 7,
            pos: [0.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
        };
        let prey = [player];
        let visible = |_: [f64; 3], _: [f64; 3]| true;
        let mut rnd = || 0.9;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &prey,
            rand: &mut rnd,
            prey: &prey,
            tempters: &[],
            kin: &[],
            items: &[],
            trusted_hurts: &[],
            sight: &visible,
            difficulty: 2,
            entity_id: 1,
            bright_outside: false,
            mob_griefing: false,
            jump_boost: None,
        };
        let mut m = Mob::new(Species::Phantom, [0.5, 82.0, 0.5], 1);
        m.on_ground = false;
        m.set_phantom_size(2);
        let mut saw_swoop = false;
        let mut hit = false;
        let mut hit_pos = None;
        for _ in 0..300 {
            crate::mobs::tick(&mut m, &w, &mut s);
            if m.out.iter().any(|o| matches!(o, Out::PhantomSwoop)) {
                saw_swoop = true;
            }
            if m.strike == Some(7) {
                hit = true;
                hit_pos = Some(m.pos);
                assert_eq!(m.phantom_phase, crate::mobs::PHANTOM_CIRCLE);
                assert!(m.out.iter().any(|o| matches!(o, Out::PhantomBite)));
                break;
            }
        }
        assert!(saw_swoop, "фантом не перешёл в SWOOP");
        assert!(hit, "фантом не укусил игрока");
        let hit_pos = hit_pos.unwrap();
        assert!(hit_pos[1] < 70.0, "фантом не спикировал: {hit_pos:?}");
        // После укуса цель сбрасывается, якорь уходит на высотную карту.
        for _ in 0..40 {
            crate::mobs::tick(&mut m, &w, &mut s);
        }
        assert_eq!(m.target, None);
        let anchor = m.phantom_anchor.expect("якорь");
        assert!(
            (74..=93).contains(&anchor[1]),
            "якорь не на высотной карте: {anchor:?}"
        );
        assert!((m.attack_damage() - 8.0).abs() < 1e-6);
    }

    /// `PhantomSweepAttackGoal`: кошка в 16 блоках шипит и сбрасывает
    /// пикирование (`stop` очищает цель и возвращает CIRCLE).
    #[test]
    fn phantom_sweep_is_scared_by_cat() {
        let shape = |_: [i32; 3]| &[][..];
        let water = |_: [i32; 3]| false;
        let w = World {
            shape: &shape,
            water: &water,
            cell: None,
            info: None,
            min_y: -64,
        };
        let player = Prey {
            kind: PreyKind::Player,
            uuid: 7,
            pos: [0.5, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
        };
        let prey = [player];
        let cat = Kin {
            id: 42,
            species: Species::Cat,
            pos: [8.5, 64.0, 0.5],
            age: 0,
            in_love: false,
            panicking: false,
            tamed: false,
            leashed: false,
            caravan_head: None,
            caravan_tail: false,
            armadillo_scared: false,
            hunted_recently: false,
        };
        let kin = [cat];
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut rnd = || 0.5;
        let mut s = Senses {
            nautilus_targets: &[],
            team: None,
            players: &prey,
            rand: &mut rnd,
            prey: &prey,
            tempters: &[],
            kin: &kin,
            items: &[],
            trusted_hurts: &[],
            sight: &sight,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: false,
            jump_boost: None,
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut m = Mob::new(Species::Phantom, [0.5, 66.0, 0.5], 1);
        m.target = Some(7);
        m.phantom_phase = crate::mobs::PHANTOM_SWOOP;
        m.tick_count = 10;
        let mut g = Goal::PhantomSweepAttack {
            cat_search_tick: 0,
            scared: false,
        };
        assert!(!can_continue(&mut g, &mut m, &mut c));
        assert!(m.out.iter().any(|o| matches!(o, Out::CatHiss(42))));
        stop(&mut g, &mut m, &mut c);
        assert_eq!(m.target, None);
        assert_eq!(m.phantom_phase, crate::mobs::PHANTOM_CIRCLE);
    }

    /// `PhantomCircleAroundAnchorGoal`: старт задаёт радиус/высоту/направление
    /// и точку на окружности, препятствия поднимают/опускают высоту.
    #[test]
    fn phantom_circle_around_anchor_and_block_avoidance() {
        let shape = |_: [i32; 3]| &[][..];
        let water = |_: [i32; 3]| false;
        // Всё не воздух: под и над фантомом есть блоки.
        let info = |_: [i32; 3]| CellInfo {
            air: false,
            sky: true,
            sea_level: 63,
            ..CellInfo::default()
        };
        let w = World {
            shape: &shape,
            water: &water,
            cell: None,
            info: Some(&info),
            min_y: -64,
        };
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
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: false,
            jump_boost: None,
        };
        let mut c = Ctx { w: &w, s: &mut s };
        let mut m = Mob::new(Species::Phantom, [0.5, 70.0, 0.5], 1);
        let mut g = Goal::PhantomCircleAroundAnchor {
            angle: 0.0,
            distance: 0.0,
            height: 0.0,
            clockwise: 0.0,
        };
        assert!(can_use(&mut g, &mut m, &mut c));
        start(&mut g, &mut m, &mut c);
        assert_eq!(m.phantom_anchor, Some([0, 70, 0]));
        let (distance, height) = match &g {
            Goal::PhantomCircleAroundAnchor {
                distance, height, ..
            } => (*distance, *height),
            _ => unreachable!(),
        };
        assert!((distance - 10.0).abs() < 1e-6);
        assert!((height - 0.5).abs() < 1e-6);
        let target = m.phantom_move_target;
        assert!((target[1] - 66.5).abs() < 1e-5, "{target:?}");
        let dx = target[0] - f64::from(m.phantom_anchor.unwrap()[0]);
        let dz = target[2] - f64::from(m.phantom_anchor.unwrap()[2]);
        assert!(((dx * dx + dz * dz).sqrt() - 10.0).abs() < 0.05);

        // Без случайных срабатываний (`rnd = 0.99`): точка ниже фантома и
        // под ним не воздух — высота поднимается до 1.0.
        let mut rnd2 = || 0.99;
        let mut s2 = Senses {
            nautilus_targets: &[],
            team: None,
            players: &[],
            rand: &mut rnd2,
            prey: &[],
            tempters: &[],
            kin: &[],
            items: &[],
            trusted_hurts: &[],
            sight: &sight,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: false,
            jump_boost: None,
        };
        let mut c2 = Ctx { w: &w, s: &mut s2 };
        m.phantom_move_target = [0.5, 66.0, 0.5];
        tick(&mut g, &mut m, &mut c2);
        let height = match &g {
            Goal::PhantomCircleAroundAnchor { height, .. } => *height,
            _ => unreachable!(),
        };
        assert!((height - 1.0).abs() < 1e-6, "height={height}");
        assert!((m.phantom_move_target[1] - 67.0).abs() < 1e-5);
        // Точка выше фантома и над ним не воздух — высота опускается к -1.
        m.phantom_move_target = [0.5, 72.0, 0.5];
        tick(&mut g, &mut m, &mut c2);
        let height = match &g {
            Goal::PhantomCircleAroundAnchor { height, .. } => *height,
            _ => unreachable!(),
        };
        assert!((height + 1.0).abs() < 1e-6, "height={height}");
        assert!((m.phantom_move_target[1] - 65.0).abs() < 1e-5);
    }
}
