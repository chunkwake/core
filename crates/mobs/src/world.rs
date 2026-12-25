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
    /// Нижняя граница мира.
    pub min_y: i32,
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
pub(super) static CROSSBOW_ITEM: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(-1);

pub fn set_crossbow_item(id: Option<i32>) {
    CROSSBOW_ITEM.store(id.unwrap_or(-1), std::sync::atomic::Ordering::Relaxed);
}

/// `Mob.isHolding(Items.CROSSBOW)` (главная рука).
pub fn holds_crossbow(m: &Mob) -> bool {
    let id = CROSSBOW_ITEM.load(std::sync::atomic::Ordering::Relaxed);
    id >= 0 && m.equipment[0].is_some_and(|s| s.item == id)
}

#[chunkwake_units::own_unit]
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
