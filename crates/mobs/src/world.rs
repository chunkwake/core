//! Что моб видит вокруг за тик.

use super::*;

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
    /// Чем блок действует на движение; `None` — все обычные ([`Surface::PLAIN`]).
    pub surface: Option<&'a dyn Fn([i32; 3]) -> Surface>,
    /// Нижняя граница мира.
    pub min_y: i32,
}

/// Как блок смягчает падение (`Block.fallOn`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landing {
    /// Доля высоты (`getFallDistanceReduction`): кровать — 0.5.
    pub height: f64,
    /// Множитель урона: сено и мёд — 0.2, слизь — 0.
    pub harm: f32,
    /// Остриё сталагмита: +2.5 блока высоты и урон `stalagmite`.
    pub spike: bool,
}

/// Свойства блока для движения: трение, скорость, отскок, падение, вязкость.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    /// `Block.getFriction`.
    pub friction: f32,
    /// `Block.getSpeedFactor`.
    pub speed: f32,
    /// `Block.getBounceRestitution`: слизь 1, кровать 0.75.
    pub bounce: f32,
    pub fall: Landing,
    pub grip: Grip,
}

/// Что блок делает с тем, кто внутри него или на нём.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    None,
    /// `makeStuckInBlock`: паутина, куст ягод, рыхлый снег.
    Web,
    Berries,
    Snow,
    /// `HoneyBlock.doSlideMovement`.
    Honey,
    /// `SlimeBlock.stepOn`.
    Slime,
    /// Столб пузырей: вниз (`drag`) или вверх.
    Bubbles {
        drag: bool,
    },
}

impl Landing {
    pub const HARD: Self = Self {
        height: 1.0,
        harm: 1.0,
        spike: false,
    };
    /// `SpeleothemBlock.fallOnDamage`.
    pub const SPIKE: Self = Self {
        height: 1.0,
        harm: 2.0,
        spike: true,
    };

    /// Тип урона от падения сюда.
    pub fn damage_type(self) -> &'static str {
        if self.spike {
            "minecraft:stalagmite"
        } else {
            "minecraft:fall"
        }
    }
}

#[chunkwake_units::own_unit]
impl Surface {
    pub const PLAIN: Self = Self {
        friction: 0.6,
        speed: 1.0,
        bounce: 0.0,
        fall: Landing::HARD,
        grip: Grip::None,
    };
}

/// `Entity.onInsideBubbleColumn`, а у поверхности (`above`) —
/// `onAboveBubbleColumn`: новая вертикальная скорость.
pub fn bubble_push(vy: f64, drag: bool, above: bool) -> f64 {
    match (above, drag) {
        (true, true) => (vy - 0.03).max(-0.9),
        (true, false) => (vy + 0.1).min(1.8),
        (false, true) => (vy - 0.03).max(-0.3),
        (false, false) => (vy + 0.06).min(0.7),
    }
}

/// Полный куб.
pub const FULL: &[[f64; 6]] = &[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];

/// `maxUpStep` сухопутных мобов.
pub(super) const STEP: f64 = 0.6;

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
    /// `#minecraft:piglin_loved`.
    pub loved: bool,
}

/// `Fox.DefendTrustedTargetGoal`: доверенный игрок и его недавний обидчик.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrustedHurt {
    pub trusted: u128,
    pub attacker: Prey,
    pub at: i64,
    /// Наоборот: это доверенный ударил `attacker` (`getLastHurtMob`).
    pub dealt: bool,
    /// `attacker` — приручённый зверь или лошадь, и чей он.
    pub tame: bool,
    pub owner: Option<u128>,
}

pub struct Senses<'a> {
    pub players: &'a [Prey],
    /// Игроки, которых нельзя бить (`Player.canBeSeenAsEnemy`): творческий
    /// режим и наблюдатель.
    pub untouchable: &'a [u128],
    pub rand: &'a mut dyn FnMut() -> f64,
    pub prey: &'a [Prey],
    /// Мобы и жители, которым кто-то мстит: сами они не добыча, но
    /// `HurtByTargetGoal` берёт в цели любого обидчика.
    pub grudges: &'a [Prey],
    /// Все живые мобы и жители мира: на них смотрят разбойники и за ними
    /// летают попугаи. Пуст, если таких мобов рядом нет.
    pub crowd: &'a [Prey],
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
    /// Время, правила и деревня.
    pub level: &'a LevelView,
}

impl Senses<'_> {
    /// Живая цель по uuid: добыча вида или обидчик.
    pub fn victim(&self, uuid: u128) -> Option<Prey> {
        self.prey
            .iter()
            .chain(self.grudges)
            .find(|p| p.uuid == uuid)
            .copied()
    }
}

/// Снимок команды для `ShulkerDefenseAttackGoal`: имя моба в таблице команд —
/// его UUID строкой (`Entity.getScoreboardName`).
#[derive(Clone, Copy, Debug)]
pub struct TeamView<'a> {
    pub board: &'a chunkwake_mechanics::team::Board,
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

/// Вид цели в списке `Senses::prey`: `NearestOfKind` фильтрует по нему.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreyKind {
    Player,
    Villager,
    IronGolem,
    Hoglin,
    /// `AbstractSkeleton` — добыча волка.
    Skeleton,
    /// Эндермит — добыча эндермена.
    Endermite,
    /// Аксолотль — добыча утопленника.
    Axolotl,
    Other,
    /// `Vindicator` Johnnny: любая живая цель.
    Any,
    /// `AbstractPiglin` — враги скелета-иссушителя.
    Piglin,
    /// Детёныш черепахи на суше.
    Turtle,
    /// Волк — добыча кролика-убийцы.
    Wolf,
    /// Синяя овца в `Senses::crowd`: её перекрашивает эвокер.
    BlueSheep,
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
    /// `Entity.isDiscrete`: крадётся, лиса такого не пугается.
    pub sneaking: bool,
    /// Кто это: игрок, житель, железный голем или прочий моб.
    pub kind: PreyKind,
    /// Вид моба; у игроков и жителей — `None`.
    pub species: Option<Species>,
    /// `LivingEntity.isBaby`.
    pub baby: bool,
    pub body: Body,
}

/// Размер цели (`EntityDimensions`): для взгляда, досягаемости и ударов.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub width: f64,
    pub height: f64,
    pub eye: f64,
    /// Куда смотрит голова (`getYHeadRot`).
    pub yaw: f32,
}

#[chunkwake_units::own_unit]
impl Body {
    pub const PLAYER: Self = Self {
        width: PLAYER_SIZE.0,
        height: PLAYER_SIZE.1,
        eye: PLAYER_EYE,
        yaw: 0.0,
    };
    pub const VILLAGER: Self = Self {
        width: 0.6,
        height: 1.95,
        eye: 1.62,
        yaw: 0.0,
    };
    /// `Villager.BABY_DIMENSIONS`.
    pub const BABY_VILLAGER: Self = Self {
        width: 0.49,
        height: 0.98,
        eye: 0.63,
        yaw: 0.0,
    };
}

/// Номер предмета `minecraft:crossbow` в реестре сервера (`-1` — неизвестен):
/// целям нужно отличать арбалет в руке от другого оружия.
pub(super) static CROSSBOW_ITEM: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);

pub fn set_crossbow_item(id: Option<i32>) {
    CROSSBOW_ITEM.store(id.unwrap_or(-1), std::sync::atomic::Ordering::Relaxed);
}

/// То же для `minecraft:bow`.
static BOW_ITEM: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

pub fn set_bow_item(id: Option<i32>) {
    BOW_ITEM.store(id.unwrap_or(-1), std::sync::atomic::Ordering::Relaxed);
}

/// `#minecraft:panda_eats_from_ground`.
static PANDA_FOOD: std::sync::OnceLock<Vec<i32>> = std::sync::OnceLock::new();

pub fn set_panda_food(items: impl FnOnce() -> Vec<i32>) {
    PANDA_FOOD.get_or_init(items);
}

/// Ест ли панда этот предмет с земли: бамбук или торт.
pub fn panda_eats(item: i32) -> bool {
    PANDA_FOOD.get().is_some_and(|f| f.contains(&item))
}

/// Предметы с `minecraft:kinetic_weapon` и `computeDamageUseDuration` каждого.
static KINETIC: std::sync::OnceLock<Vec<(i32, i32)>> = std::sync::OnceLock::new();

pub fn set_kinetic_items(items: impl FnOnce() -> Vec<(i32, i32)>) {
    KINETIC.get_or_init(items);
}

/// Копьё в главной руке: сколько тиков его держат опущенным.
pub fn kinetic_use(m: &Mob) -> Option<i32> {
    let held = m.equipment[0]?.item;
    let all = KINETIC.get()?;
    all.iter().find(|(id, _)| *id == held).map(|(_, t)| *t)
}

/// `ProjectileUtil.getWeaponHoldingHand(mob, Items.BOW)`: лук хоть в одной
/// руке. Пока номер лука неизвестен, стрелок считается с луком.
pub fn holds_bow(m: &Mob) -> bool {
    let id = BOW_ITEM.load(std::sync::atomic::Ordering::Relaxed);
    id < 0 || m.equipment[..2].iter().flatten().any(|s| s.item == id)
}

/// `Mob.isHolding(Items.CROSSBOW)` (главная рука).
pub fn holds_crossbow(m: &Mob) -> bool {
    let id = CROSSBOW_ITEM.load(std::sync::atomic::Ordering::Relaxed);
    id >= 0 && m.equipment[0].is_some_and(|s| s.item == id)
}

#[chunkwake_units::own_unit]
impl Prey {
    /// Моб как цель вида `kind`.
    pub fn of(m: &Mob, kind: PreyKind) -> Self {
        let (width, height) = m.size();
        Self {
            uuid: m.uuid,
            pos: m.pos,
            swimming: false,
            gold: false,
            sprinting: false,
            sneaking: false,
            kind,
            species: Some(m.species),
            baby: m.is_baby(),
            body: Body {
                width,
                height,
                eye: m.eye_height(),
                yaw: m.head_yaw,
            },
        }
    }

    pub fn villager(uuid: u128, pos: [f64; 3], baby: bool, kind: PreyKind) -> Self {
        Self {
            uuid,
            pos,
            swimming: false,
            gold: false,
            sprinting: false,
            sneaking: false,
            kind,
            species: None,
            baby,
            body: if baby {
                Body::BABY_VILLAGER
            } else {
                Body::VILLAGER
            },
        }
    }

    pub fn eye(&self) -> [f64; 3] {
        [self.pos[0], self.pos[1] + self.body.eye, self.pos[2]]
    }
}

/// Видно всё: мирным мобам луч не нужен.
pub fn always_visible(_: [f64; 3], _: [f64; 3]) -> bool {
    true
}

/// Рамка моба, раздутая на досягаемость, задевает рамку игрока
/// (`Mob.isWithinMeleeAttackRange`: `getAttackBoundingBox().intersects(getHitbox())`).
pub fn in_reach(m: &Mob, p: &Prey) -> bool {
    let (own, h) = m.size();
    // Верхом рамка удара шириной не меньше скакуна.
    let w = m.steed.as_ref().map_or(own, |s| own.max(s.walker.width));
    let half = w / 2.0 + ATTACK_REACH;
    let ph = p.body.width / 2.0;
    (m.pos[0] - p.pos[0]).abs() < half + ph
        && (m.pos[2] - p.pos[2]).abs() < half + ph
        && m.pos[1] < p.pos[1] + p.body.height
        && p.pos[1] < m.pos[1] + h
}
