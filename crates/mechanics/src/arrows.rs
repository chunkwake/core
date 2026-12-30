//! Стрелы 26.3 (`AbstractArrow`): выстрел из раздатчика (`Projectile.shoot`),
//! полёт с сопротивлением и гравитацией, втыкание в блок, попадание в игрока.

use chunkwake_protocol::inventory::Stack;

/// Гравитация за тик (`getDefaultGravity`).
pub const GRAVITY: f64 = 0.05;
/// Сопротивление воздуха и воды (`getWaterInertia`).
pub const DRAG: f64 = 0.99f32 as f64;
pub const WATER_DRAG: f64 = 0.6f32 as f64;
/// `ThrownTrident.getWaterInertia`.
pub const TRIDENT_WATER_DRAG: f64 = 0.99f32 as f64;
/// Воткнутая стрела исчезает через минуту (`tickDespawn`).
pub const DESPAWN: u32 = 1200;
/// `Arrow.EXPOSED_POTION_DECAY_TIME`: столько зелье держится на воткнутой стреле.
pub const POTION_DECAY: u32 = 600;

/// `AbstractArrow.doKnockback`: 0.6 по горизонтали полёта за уровень
/// «Откидывания» и 0.1 вверх. Устойчивость цели считает вызывающий.
pub fn punch_kick(level: i32, vel: [f64; 3]) -> Option<[f64; 3]> {
    let len = vel[0].hypot(vel[2]);
    if level <= 0 || len < 1.0e-5 {
        return None;
    }
    let power = f64::from(level) * 0.6;
    Some([vel[0] / len * power, 0.1, vel[2] / len * power])
}
/// Базовый урон (`baseDamage`).
pub const BASE_DAMAGE: f64 = 2.0;
/// Сила и разброс выстрела раздатчика (`ProjectileDispenseBehavior`: 1.1, 6).
pub const DISPENSE_POWER: f64 = 1.1;
pub const DISPENSE_SPREAD: f64 = 6.0;
/// Полный натяг лука (`BowItem`: сила × 3, разброс 1).
pub const BOW_SPEED: f64 = 3.0;
pub const BOW_SPREAD: f64 = 1.0;
/// Арбалет: стрела 3.15, ракета 1.6.
pub const CROSSBOW_ARROW: f64 = 3.15;
pub const CROSSBOW_ROCKET: f64 = 1.6;
/// Тройной выстрел: центр и ±10°.
/// `FireworkRocketEntity(Level, x, y, z, ItemStack)`: `10 × (1 + полёт) +
/// nextInt(6) + nextInt(7)` тиков.
pub fn rocket_lifetime(flight: i32, r6: u32, r7: u32) -> u16 {
    (10 * (1 + flight.max(0)) + (r6 % 6) as i32 + (r7 % 7) as i32).clamp(0, u16::MAX as i32) as u16
}
/// `IceBall.getDamage`: скорость × 1.3 с округлением вверх.
pub fn ice_ball_damage(vel: [f64; 3]) -> f32 {
    let speed = (vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2]).sqrt() as f32;
    (speed * 1.3).ceil()
}

/// Событие сущности `explode`: клиент показывает взрыв ракеты.
pub const EVENT_FIREWORK_EXPLODE: u8 = 17;
/// `ProjectileWeaponItem.shoot`: поворот `i`-го снаряда залпа из `n` при
/// разбросе 10 градусов: сначала средний, потом попеременно влево и вправо.
pub fn volley_yaw(i: usize, n: usize) -> f64 {
    if n <= 1 {
        return 0.0;
    }
    let step = 20.0 / (n - 1) as f64;
    let start = ((n - 1) % 2) as f64 * step / 2.0;
    let side = if i.is_multiple_of(2) { 1.0 } else { -1.0 };
    start + side * i.div_ceil(2) as f64 * step
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThrownKind {
    Snowball,
    /// `IceBall`: урон зависит от скорости.
    IceBall,
    Egg,
    Pearl,
    Potion,
    Lingering,
    /// `ThrownExperienceBottle` (`minecraft:experience_bottle`).
    Experience,
    /// `SmallFireball` из раздатчика (огненный заряд): ускоряется вперёд.
    SmallFireball,
    /// `LargeFireball` гаста: ускоряется и взрывается.
    LargeFireball,
    /// `DragonFireball`: летит как прочие огненные шары, оставляет облако.
    DragonFireball,
    /// `WitherSkull`: 8 урона, иссушение и взрыв; синий (`dangerous`) медленнее.
    WitherSkull,
    /// `ShulkerBullet`: самонаводится на цель и накладывает левитацию.
    ShulkerBullet,
    /// `WindCharge`: без гравитации и трения, взрыв-порыв при попадании.
    WindCharge,
    /// `LlamaSpit`: снаряд ламы, 1 урон, гаснет в воде и о блоках.
    LlamaSpit,
    /// `EvokerFangs`: статичная сущность-клык, бьёт `magic` через warmup.
    Fangs,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrow {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub stuck: bool,
    /// Уже втыкалась в блок: дальше звучит как обычная (`setSoundEvent(ARROW_HIT)`).
    pub landed: bool,
    /// Тиков в блоке.
    pub age: u32,
    /// Снежок или яйцо (`ThrowableProjectile`): гравитация 0.03, без урона, бьётся о блок.
    pub thrown: bool,
    pub thrown_kind: Option<ThrownKind>,
    /// `Entity.tickCount`: от него зависит запас попадания ([`Arrow::margin`]).
    pub ticks: u32,
    pub potion_extra: u32,
    /// Ракета с арбалета: без гравитации и урона, гаснет по таймеру.
    pub firework: bool,
    pub life: u16,
    /// Ракета на элитрах (`DATA_ATTACHED_TO_TARGET`): держится у игрока, а
    /// разгон считает клиент этого игрока.
    pub attached: Option<uuid::Uuid>,
    /// Срок ракеты в тиках (`FireworkRocketEntity.lifetime`).
    pub lifetime: u16,
    /// `ShotAtAngle`: ракета арбалета или раздатчика летит ровно, остальные
    /// разгоняются вверх.
    pub angled: bool,
    /// Взрывов в компоненте `fireworks`: без них ракета гаснет молча и не ранит.
    pub explosions: u8,
    pub owner: Option<uuid::Uuid>,
    /// Стрелок уже снаружи хитбокса — дальше по нему можно попасть.
    pub left_owner: bool,
    pub base_damage: f64,
    pub crit: bool,
    pub punch: i32,
    /// Сколько целей ещё пробить, не останавливаясь (`piercing`).
    pub pierce: i32,
    pierced: [u128; 8],
    pierced_n: u8,
    /// Попадание в сущность закончило полёт.
    pub stopped: bool,
    /// `PickupStatus.CREATIVE_ONLY`: стрела Бесконечности или креатива — не подбирается.
    pub creative_only: bool,
    /// `PickupStatus.DISALLOWED`: стрела без стрелка-игрока.
    pub unclaimed: bool,
    /// `firedFromWeapon`: оружие, из которого выпущена стрела (для
    /// `killed_by_arrow.fired_from_weapon`).
    pub weapon: Option<Stack>,
    /// `piercedAndKilledEntities`: жертвы, убитые этой стрелой.
    pub killed: [Option<&'static str>; 8],
    pub killed_n: u8,
    /// `ThrownTrident`: урон 8, отскок от сущности и возврат по `loyalty`.
    pub trident: bool,
    pub loyalty: u8,
    pub dealt_damage: bool,
    /// Предмет для подбора/возврата (`pickupItemStack`).
    pub trident_item: Option<Stack>,
    /// `FireworkRocketEntity.DATA_ID_FIREWORKS_ITEM`: стек ракеты, по нему
    /// клиент рисует звёзды взрыва.
    pub firework_item: Option<Stack>,
    /// Явный вид (`spectral_arrow`/`tipped_arrow`); `None` — обычная стрела.
    pub entity: Option<&'static str>,
    /// Что останется в мире/инвентаре после подбора (`pickupItemStack`).
    /// `None` — обычная стрела.
    pub pickup_item: Option<Stack>,
    /// Блок-источник (раздатчик), если стрелу выпустил не Entity.
    pub owner_block: Option<[i32; 3]>,
    /// `AbstractArrow.hasBeenShot`: `/summon` даёт `false`, выстрел — `true`.
    pub has_been_shot: bool,
    /// Ждёт ответа плагинов о выстреле: в мире есть, но не летит и не виден.
    pub held: bool,
    /// `ShulkerBullet.finalTarget`: игрок, за которым снаряд летит.
    pub homing: Option<uuid::Uuid>,
    /// `ShulkerBullet.targetDeltaX/Y/Z`.
    pub target_delta: [f64; 3],
    /// `ShulkerBullet.flightSteps`.
    pub flight_steps: i32,
    /// Ось текущего движения `ShulkerBullet` (0 X, 1 Y, 2 Z).
    pub move_axis: u8,
    /// `tipped_arrow` моба: эффект при попадании `(id, amplifier, тики)`.
    pub arrow_effect: Option<(i32, i32, i32)>,
    /// `Entity.remainingFireTicks`: горящая стрела поджигает цель, костёр и ТНТ.
    pub fire_ticks: u32,
    /// `Entity.isNoGravity`.
    pub no_gravity: bool,
    /// `yRot` и `xRot`: снаряд доворачивается к скорости постепенно.
    /// `None` — ещё не летел, смотрит ровно вдоль скорости.
    pub rot: Option<(f32, f32)>,
    /// Мощность и огонь взрыва, заданные плагином (`Explosive`); `None` — свои у вида.
    pub blast: Option<(f32, bool)>,
    /// `AbstractHurtingProjectile.accelerationPower` из NBT; `None` — свой у
    /// вида: 0.1, у брошенного ветра 0.
    pub accel: Option<f64>,
    /// `WitherSkull.isDangerous`: синий череп.
    pub dangerous: bool,
}

/// `AbstractHurtingProjectile.INITAL_ACCELERATION_POWER`.
pub const ACCEL: f64 = 0.1;

#[chunkwake_units::own_unit]
impl Arrow {
    /// Шар или заряд ветра: `AbstractHurtingProjectile`.
    /// Заряд со своим `onHit`: бьёт и толкает не как стрела.
    pub fn special(&self) -> bool {
        matches!(
            self.thrown_kind,
            Some(
                ThrownKind::SmallFireball
                    | ThrownKind::LargeFireball
                    | ThrownKind::DragonFireball
                    | ThrownKind::WitherSkull
                    | ThrownKind::WindCharge
                    | ThrownKind::ShulkerBullet
            )
        )
    }

    /// Разбивается о блок, как снежок или зелье. Заряд ветра и огненный шар из
    /// руки или от моба тоже «брошены», но у них свой `onHitBlock`.
    pub fn shatters(&self) -> bool {
        self.thrown && !self.special()
    }

    pub fn accelerates(&self) -> bool {
        matches!(
            self.thrown_kind,
            Some(
                ThrownKind::SmallFireball
                    | ThrownKind::LargeFireball
                    | ThrownKind::DragonFireball
                    | ThrownKind::WitherSkull
                    | ThrownKind::WindCharge
            )
        )
    }

    pub fn acceleration(&self) -> f64 {
        let wind = self.thrown_kind == Some(ThrownKind::WindCharge);
        self.accel.unwrap_or(if wind { 0.0 } else { ACCEL })
    }

    /// `AbstractHurtingProjectile.applyInertia`: разгон вдоль полёта и трение
    /// 0.95 (в воде 0.8). Идёт до движения. Ветер сам не разгоняется
    /// (`accelerationPower = 0`) и не тормозит.
    fn apply_inertia(&mut self, liquid: bool) {
        let wind = self.thrown_kind == Some(ThrownKind::WindCharge);
        let inertia = match (wind, liquid) {
            (true, _) => 1.0,
            (_, true) => f64::from(0.8f32),
            _ if self.dangerous => f64::from(0.73f32),
            _ => f64::from(0.95f32),
        };
        let l = len(self.vel);
        let push = if l < 1.0e-5 {
            0.0
        } else {
            self.acceleration() / l
        };
        self.vel = self.vel.map(|v| (v + v * push) * inertia);
    }

    /// Тип сущности для `@e[type=…]` и `/summon` (`Projectile.getType`).
    /// У зельевой стрелы своего вида нет: это `minecraft:arrow` с зельем.
    /// Зельевая стрела пролежала в блоке [`POTION_DECAY`] тиков.
    pub fn fades(&self) -> bool {
        self.stuck && self.age >= POTION_DECAY && self.entity == Some("minecraft:tipped_arrow")
    }

    /// `Arrow.tick`: `setPickupItemStack(new ItemStack(Items.ARROW))`.
    pub fn fade(&mut self) {
        self.entity = None;
        self.pickup_item = None;
        self.arrow_effect = None;
    }

    pub fn entity_name(&self) -> &'static str {
        if self.entity == Some("minecraft:tipped_arrow") {
            return "minecraft:arrow";
        }
        if let Some(name) = self.entity {
            return name;
        }
        if self.firework {
            return "minecraft:firework_rocket";
        }
        if self.trident {
            return "minecraft:trident";
        }
        match self.thrown_kind {
            Some(ThrownKind::Snowball) => "minecraft:snowball",
            Some(ThrownKind::IceBall) => "minecraft:ice_ball",
            Some(ThrownKind::Egg) => "minecraft:egg",
            Some(ThrownKind::Pearl) => "minecraft:ender_pearl",
            Some(ThrownKind::Potion) => "minecraft:splash_potion",
            Some(ThrownKind::Lingering) => "minecraft:lingering_potion",
            Some(ThrownKind::Experience) => "minecraft:experience_bottle",
            Some(ThrownKind::SmallFireball) => "minecraft:small_fireball",
            Some(ThrownKind::LargeFireball) => "minecraft:fireball",
            Some(ThrownKind::DragonFireball) => "minecraft:dragon_fireball",
            Some(ThrownKind::WitherSkull) => "minecraft:wither_skull",
            Some(ThrownKind::ShulkerBullet) => "minecraft:shulker_bullet",
            Some(ThrownKind::WindCharge) => "minecraft:wind_charge",
            Some(ThrownKind::LlamaSpit) => "minecraft:llama_spit",
            Some(ThrownKind::Fangs) => "minecraft:evoker_fangs",
            None => "minecraft:arrow",
        }
    }

    /// Вид для плагинов: зельевая стрела отличается от обычной.
    pub fn plugin_kind(&self) -> &'static str {
        self.entity.unwrap_or_else(|| self.entity_name())
    }

    /// `AbstractArrow.pickup` числом, как в NBT.
    pub fn pickup(&self) -> i8 {
        match (self.creative_only, self.unclaimed) {
            (true, _) => 2,
            (_, true) => 0,
            _ => 1,
        }
    }

    /// `AbstractArrow.soundEvent`: чем звучит удар. Болт арбалета и трезубец
    /// отличаются, пока ни разу не втыкались.
    pub fn hit_sound(&self, crossbow: bool) -> &'static str {
        match () {
            () if self.landed || self.stuck => "minecraft:entity.arrow.hit",
            () if self.trident => "minecraft:item.trident.hit_ground",
            () if crossbow => "minecraft:item.crossbow.hit",
            () => "minecraft:entity.arrow.hit",
        }
    }

    pub fn set_pickup(&mut self, status: i64) {
        self.creative_only = status == 2;
        self.unclaimed = status == 0;
    }

    pub fn flight(pos: [f64; 3], vel: [f64; 3], thrown: bool) -> Self {
        Self {
            pos,
            vel,
            stuck: false,
            landed: false,
            age: 0,
            thrown,
            thrown_kind: None,
            ticks: 0,
            potion_extra: 0,
            firework: false,
            life: 0,
            attached: None,
            lifetime: 0,
            angled: false,
            explosions: 0,
            owner: None,
            left_owner: true,
            base_damage: if thrown { 0.0 } else { BASE_DAMAGE },
            crit: false,
            punch: 0,
            pierce: 0,
            pierced: [0; 8],
            pierced_n: 0,
            stopped: false,
            creative_only: false,
            unclaimed: false,
            weapon: None,
            killed: [None; 8],
            killed_n: 0,
            trident: false,
            loyalty: 0,
            dealt_damage: false,
            trident_item: None,
            firework_item: None,
            entity: None,
            pickup_item: None,
            homing: None,
            target_delta: [0.0; 3],
            flight_steps: 0,
            move_axis: 1,
            arrow_effect: None,
            blast: None,
            accel: None,
            dangerous: false,
            rot: None,
            owner_block: None,
            has_been_shot: false,
            held: false,
            fire_ticks: 0,
            no_gravity: false,
        }
    }

    /// Куда повёрнут снаряд: рысканье и тангаж в градусах.
    pub fn facing(&self) -> (f32, f32) {
        self.rot.unwrap_or_else(|| self.heading())
    }

    /// Поворот вдоль скорости: у шаров, пуль и ветра
    /// (`ProjectileUtil.rotateTowardsMovement`) оси зеркальны стреле.
    fn heading(&self) -> (f32, f32) {
        if !self.accelerates() && self.thrown_kind != Some(ThrownKind::ShulkerBullet) {
            return rotation(self.vel);
        }
        let v = self.vel;
        let h = (v[0] * v[0] + v[2] * v[2]).sqrt();
        let deg = |y, x| (crate::mth::atan2(y, x) * crate::mth::DEGREES) as f32;
        (deg(v[2], v[0]) + 90.0, deg(h, v[1]) - 90.0)
    }

    /// `ProjectileDeflection.REVERSE`: разворот на 170–190°.
    fn reverse(&mut self) {
        let (yaw, pitch) = self.facing();
        self.rot = Some((yaw + 170.0 + rand::random::<f32>() * 20.0, pitch));
    }

    fn turn(&mut self, part: f32) {
        let ((yaw, pitch), to) = (self.facing(), self.heading());
        self.rot = Some((
            lerp_rotation(yaw, to.0, part),
            lerp_rotation(pitch, to.1, part),
        ));
    }

    /// `ProjectileUtil.computeMargin`: рамки целей растут на 0.05 за тик
    /// полёта, до 0.3.
    fn margin(&self) -> f64 {
        f64::from(((self.ticks as f32 - 2.0) / 20.0).clamp(0.0, 0.3))
    }

    /// Доля пути, на которой снаряд задевает коробку. Стрела сперва ищет
    /// саму коробку, остальные — сразу раздутую; начавший внутри раздутой
    /// её не задевает (`AABB.clip`).
    fn meets(&self, lo: [f64; 3], hi: [f64; 3]) -> Option<f64> {
        let grown = |by: f64| entry(self.pos, self.vel, lo.map(|v| v - by), hi.map(|v| v + by));
        if !self.thrown && self.thrown_kind.is_none() {
            if (0..3).all(|i| self.pos[i] >= lo[i] && self.pos[i] < hi[i]) {
                return Some(0.0);
            }
            if let Some(t) = grown(0.0) {
                return Some(t);
            }
        }
        grown(self.margin())
    }

    /// Шар огня, заряд ветра и пуля шалкера: свои правила движения.
    fn own_motion(&self) -> bool {
        matches!(
            self.thrown_kind,
            Some(
                ThrownKind::SmallFireball
                    | ThrownKind::LargeFireball
                    | ThrownKind::DragonFireball
                    | ThrownKind::WitherSkull
                    | ThrownKind::ShulkerBullet
                    | ThrownKind::WindCharge
                    | ThrownKind::LlamaSpit
            )
        )
    }

    /// `getDefaultGravity` брошенного предмета.
    fn thrown_gravity(&self) -> f64 {
        match self.thrown_kind {
            Some(ThrownKind::Potion | ThrownKind::Lingering) => 0.05,
            Some(ThrownKind::Experience) => 0.07,
            _ => THROWN_GRAVITY,
        }
    }

    pub fn on_fire(&self) -> bool {
        self.fire_ticks > 0
    }
}

/// `EnchantmentEffectComponents.PROJECTILE_SPAWNED` у Пламени: `ignite`
/// на 100 секунд.
pub const FLAME_FIRE_TICKS: u32 = 100 * 20;
/// `AbstractArrow.onHitEntity`: `igniteForSeconds(5)`.
pub const HIT_FIRE_TICKS: u32 = 5 * 20;

/// Гравитация и сопротивление воды брошенного (`ThrowableItemProjectile`).
pub const THROWN_GRAVITY: f64 = 0.03;
pub const THROWN_WATER_DRAG: f64 = 0.8f32 as f64;
/// `EntityEvent`: снежок или яйцо разбились — частицы предмета.
pub const EVENT_BREAK: u8 = 3;
/// `LevelEvent.DISPENSER_LAUNCH`: звук запуска снаряда раздатчиком.
pub const EVENT_LAUNCH: i32 = 1002;

/// Что случилось за тик. За один тик пронзающая стрела может задеть нескольких.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    /// Воткнулась в блок. Клетка — твёрдый блок шага (`None` — вода или край
    /// мира). Второе число — длина скорости в момент удара.
    Block(Option<[i32; 3]>, f64),
    /// Отскочила от границы мира.
    Border,
    /// Опору убрали: воткнутая снова полетела.
    Loose,
    /// Ракета кончилась или брошенный снаряд разбился.
    Pop,
    /// Попала в игрока `i`. Скорость — на момент удара, для отдачи.
    Player(usize, f32, [f64; 3]),
    /// Попала в моба `i`.
    Mob(usize, f32, [f64; 3]),
    /// Задела неживую мишень `i`: урон и скорость удара.
    Fixture(usize, f32, [f64; 3]),
}

/// Неживая мишень: рамка, картина, стойка, лодка (`Entity.isPickable`).
#[derive(Clone, Debug, PartialEq)]
pub struct Fixture {
    pub id: i32,
    pub bounds: [[f64; 3]; 2],
    /// Кто на ней сидит: свой транспорт снаряд не задевает, пока не вылетит.
    pub riders: Vec<uuid::Uuid>,
    /// `hurtServer` ответит отказом: стрела отскочит.
    pub refuses: bool,
    /// То же, если стрелял моб (`mob_griefing` выключен).
    pub refuses_mobs: bool,
}

/// `BowItem.getPowerForTime`: ниже 0.1 выстрела нет.
pub fn bow_power(ticks: u32) -> f64 {
    let t = ticks as f64 / 20.0;
    ((t * t + t * 2.0) / 3.0).min(1.0)
}

/// Тики зарядки арбалета: 25 − 5 × Быстрая перезарядка (0…3).
pub fn crossbow_charge(quick: i32) -> u32 {
    25u32.saturating_sub(5 * quick.clamp(0, 3) as u32)
}

/// Взгляд игрока с добавкой к рысканью (градусы). `x = −sin yaw · cos pitch`.
///
/// `veer` — поворот снаряда залпа вокруг «верха» стрелка (`getUpVector`), влево
/// с плюсом: при взгляде под ноги боковые стрелы расходятся так же широко.
pub fn aim(yaw: f64, pitch: f64, veer: f64) -> [f64; 3] {
    let (y, p, v) = (yaw.to_radians(), pitch.to_radians(), veer.to_radians());
    let ahead = [-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos()];
    let left = [y.cos(), 0.0, y.sin()];
    std::array::from_fn(|i| ahead[i] * v.cos() + left[i] * v.sin())
}

/// `Projectile.shootFromRotation` с `yOffset`: добавка меняет только высоту,
/// длина по горизонтали остаётся от самого взгляда.
pub fn aim_lifted(yaw: f64, pitch: f64, y_offset: f64) -> [f64; 3] {
    let flat = aim(yaw, pitch, 0.0);
    [flat[0], -(pitch + y_offset).to_radians().sin(), flat[2]]
}

/// `FireworkRocketEntity.dealExplosionDamage`: `f · √((5 − d) / 5)`.
pub fn firework_damage(base: f32, distance: f64) -> f32 {
    base * (((5.0 - distance) / 5.0).max(0.0)).sqrt() as f32
}

/// `AbstractArrow`: ⌈|v| × урон⌉, критический добавляет `0 .. ⌈урон/2⌉+1`.
pub fn arrow_damage(speed: f64, base: f64, crit_roll: Option<u32>) -> f32 {
    let d = (speed * base).clamp(0.0, i32::MAX as f64).ceil() as i32;
    let extra = crit_roll.map_or(0, |roll| {
        let span = (d / 2 + 2).max(1) as u32;
        (roll % span) as i32
    });
    (d.max(0) + extra) as f32
}

fn len(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// `Projectile.shoot`: направление, разброс `triangle(0, 0.0172275 × spread)`, сила.
pub fn shoot(dir: [f64; 3], power: f64, spread: f64, r: [f64; 3]) -> [f64; 3] {
    let l = len(dir).max(1e-9);
    let s = 0.0172275 * spread;
    let mut v = [0.0; 3];
    for a in 0..3 {
        v[a] = (dir[a] / l + (r[a] - 0.5) * 2.0 * s) * power;
    }
    v
}

/// `AABB.clip`: доля отрезка `from + dir`, где он входит в коробку снаружи.
fn entry(from: [f64; 3], dir: [f64; 3], lo: [f64; 3], hi: [f64; 3]) -> Option<f64> {
    let (mut near, mut far) = (f64::NEG_INFINITY, f64::INFINITY);
    for i in 0..3 {
        if dir[i].abs() < 1.0e-7 {
            if from[i] < lo[i] || from[i] > hi[i] {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo[i] - from[i]) / dir[i], (hi[i] - from[i]) / dir[i]);
        near = near.max(a.min(b));
        far = far.min(a.max(b));
    }
    (near <= far && (0.0..=1.0).contains(&near)).then_some(near)
}

/// `Projectile.lerpRotation`: на долю `part` к цели, кратчайшей дугой.
fn lerp_rotation(from: f32, to: f32, part: f32) -> f32 {
    let mut from = from;
    while to - from < -180.0 {
        from -= 360.0;
    }
    while to - from >= 180.0 {
        from += 360.0;
    }
    from + part * (to - from)
}

/// Поворот сущности по скорости (`yRot`, `xRot` в градусах) для спавна у клиента.
pub fn rotation(v: [f64; 3]) -> (f32, f32) {
    let h = (v[0] * v[0] + v[2] * v[2]).sqrt();
    let yaw = (crate::mth::atan2(v[0], v[2]) * crate::mth::DEGREES) as f32;
    let pitch = (crate::mth::atan2(v[1], h) * crate::mth::DEGREES) as f32;
    (yaw, pitch)
}

/// Чьё тело на пути снаряда: номер в списке.
#[derive(Clone, Copy)]
enum Body {
    Player(usize),
    Mob(usize),
    Fixture(usize),
}

fn body_box(feet: [f64; 3], (width, height): (f64, f64)) -> ([f64; 3], [f64; 3]) {
    let r = width / 2.0;
    (
        [feet[0] - r, feet[1], feet[2] - r],
        [feet[0] + r, feet[1] + height, feet[2] + r],
    )
}

/// Попадает ли точка в рамку игрока (0.6 × 1.8), расширенную на 0.3 (`inflate`).
fn touches(feet: [f64; 3], p: [f64; 3]) -> bool {
    (p[0] - feet[0]).abs() <= 0.6
        && (p[2] - feet[2]).abs() <= 0.6
        && p[1] >= feet[1] - 0.3
        && p[1] <= feet[1] + 2.1
}

fn remembers(a: &Arrow, id: uuid::Uuid) -> bool {
    let n = a.pierced_n as usize;
    a.pierced[..n].contains(&id.as_u128())
}

fn remember(a: &mut Arrow, id: uuid::Uuid) {
    if (a.pierced_n as usize) < a.pierced.len() {
        a.pierced[a.pierced_n as usize] = id.as_u128();
        a.pierced_n += 1;
    }
}

/// `ShulkerBullet.selectNextMoveDirection`: направление по осям, отличным
/// от текущей, к блоку цели; пустая клетка проверяется через `solid`.
fn shulker_select(a: &mut Arrow, target: [f64; 3], solid: &impl Fn([i32; 3]) -> bool) {
    let bp = a.pos.map(|c| c.floor() as i32);
    let tb = target.map(|c| c.floor() as i32);
    let mut candidates: Vec<[i8; 3]> = Vec::new();
    for axis in 0..3 {
        if axis == a.move_axis as usize {
            continue;
        }
        let step = if tb[axis] > bp[axis] {
            1
        } else if tb[axis] < bp[axis] {
            -1
        } else {
            continue;
        };
        let mut d = [0i8; 3];
        d[axis] = step;
        let p = [
            bp[0] + i32::from(d[0]),
            bp[1] + i32::from(d[1]),
            bp[2] + i32::from(d[2]),
        ];
        if !solid(p) {
            candidates.push(d);
        }
    }
    let dirs: [[i8; 3]; 6] = [
        [0, 1, 0],
        [0, -1, 0],
        [0, 0, 1],
        [0, 0, -1],
        [1, 0, 0],
        [-1, 0, 0],
    ];
    let dir = if candidates.is_empty() {
        let mut chosen = dirs[(rand::random::<u32>() % 6) as usize];
        for _ in 0..5 {
            let p = [
                bp[0] + i32::from(chosen[0]),
                bp[1] + i32::from(chosen[1]),
                bp[2] + i32::from(chosen[2]),
            ];
            if !solid(p) {
                break;
            }
            chosen = dirs[(rand::random::<u32>() % 6) as usize];
        }
        chosen
    } else {
        candidates[(rand::random::<u32>() as usize) % candidates.len()]
    };
    a.move_axis = if dir[0] != 0 {
        0
    } else if dir[1] != 0 {
        1
    } else {
        2
    };
    let next = [
        a.pos[0] + f64::from(dir[0]),
        a.pos[1] + f64::from(dir[1]),
        a.pos[2] + f64::from(dir[2]),
    ];
    let d = [next[0] - a.pos[0], next[1] - a.pos[1], next[2] - a.pos[2]];
    let l = len(d);
    a.target_delta = if l > 1e-9 {
        [d[0] / l * 0.15, d[1] / l * 0.15, d[2] / l * 0.15]
    } else {
        [0.0; 3]
    };
    a.flight_steps = 10 + (rand::random::<i32>().rem_euclid(5)) * 10;
}

/// Тик летящей стрелы: первый твёрдый блок или игрок на пути останавливают её.
/// `solid` — есть ли коллизия у клетки, `water` — в воде ли.
/// `border` ограничивает подшаг лучом границы мира. Стрелок пропускается,
/// пока снаряд внутри его хитбокса.
pub fn step(
    a: &mut Arrow,
    players: &[(uuid::Uuid, [f64; 3])],
    mobs: &[(u128, [f64; 3], (f64, f64))],
    can_harm: impl Fn(uuid::Uuid, uuid::Uuid) -> bool,
    solid: impl Fn([i32; 3]) -> bool,
    water: impl Fn([i32; 3]) -> bool,
    border: impl Fn([f64; 3], [f64; 3]) -> [f64; 3],
) -> Vec<Hit> {
    const FULL: &[[f64; 6]] = &[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
    let boxes = |c| if solid(c) { FULL } else { &[] };
    step_fixtures(a, players, mobs, &[], can_harm, boxes, water, border)
}

/// [`step`] с неживыми мишенями (рамки, картины, стойки, лодки, вагонетки) и
/// настоящей формой блоков: `boxes` — коробки столкновения клетки.
#[allow(clippy::too_many_arguments)]
pub fn step_fixtures<'s>(
    a: &mut Arrow,
    players: &[(uuid::Uuid, [f64; 3])],
    mobs: &[(u128, [f64; 3], (f64, f64))],
    fixtures: &[Fixture],
    can_harm: impl Fn(uuid::Uuid, uuid::Uuid) -> bool,
    boxes: impl Fn([i32; 3]) -> &'s [[f64; 6]],
    water: impl Fn([i32; 3]) -> bool,
    border: impl Fn([f64; 3], [f64; 3]) -> [f64; 3],
) -> Vec<Hit> {
    a.ticks = a.ticks.saturating_add(1);
    // `Entity.baseTick`: огонь тает по тику, вода его гасит.
    a.fire_ticks = a.fire_ticks.saturating_sub(1);
    if a.fire_ticks > 0 && water(a.pos.map(|c| c.floor() as i32)) {
        a.fire_ticks = 0;
    }
    if a.stuck {
        // `AbstractArrow.shouldFall`: опору убрали — летит дальше.
        if crate::ray::is_free(a.pos, 0.06, &boxes) {
            a.stuck = false;
            a.age = 0;
            a.life = 0;
            a.vel = a.vel.map(|v| v * f64::from(rand::random::<f32>() * 0.2));
            return vec![Hit::Loose];
        }
        a.age += 1;
        // `AbstractArrow.tickDespawn`.
        a.life = a.life.saturating_add(1);
        // Срок проверяется до прибавки (`inGroundTime > 4` прошлого тика).
        if a.trident && a.age > 5 {
            a.dealt_damage = true;
        }
        return Vec::new();
    }
    if a.accelerates() {
        a.apply_inertia(water(a.pos.map(|c| c.floor() as i32)));
        a.turn(0.2);
    }
    // `FireworkRocketEntity.tick` с `attachedToEntity`: ракета стоит на месте
    // игрока, столкновений своих не ищет, а `life > lifetime` — взрыв.
    if let Some(owner) = a.attached {
        if let Some((_, feet)) = players.iter().find(|(id, _)| *id == owner) {
            a.pos = *feet;
        }
        a.life = a.life.saturating_add(1);
        return if a.life > a.lifetime {
            vec![Hit::Pop]
        } else {
            Vec::new()
        };
    }
    // `ShulkerBullet.tick`: `targetDelta *= 1.025`, скорость тянется к нему
    // на 0.2; раз в 10–50 тиков направление выбирается заново.
    let mut guided = false;
    if a.thrown_kind == Some(ThrownKind::ShulkerBullet)
        && let Some(target) = a.homing
    {
        // `ShulkerBullet`: цель — игрок или моб (командная защита шалкера).
        let goal = players
            .iter()
            .find(|(id, _)| *id == target)
            .map(|(_, feet)| [feet[0], feet[1] + 0.9, feet[2]])
            .or_else(|| {
                mobs.iter()
                    .find(|(id, _, _)| *id == target.as_u128())
                    .map(|(_, feet, (_, height))| [feet[0], feet[1] + height / 2.0, feet[2]])
            });
        if let Some(goal) = goal {
            guided = true;
            if a.flight_steps > 0 {
                a.flight_steps -= 1;
                if a.flight_steps == 0 {
                    shulker_select(a, goal, &|c| !boxes(c).is_empty());
                }
            }
            a.target_delta = [
                (a.target_delta[0] * 1.025).clamp(-1.0, 1.0),
                (a.target_delta[1] * 1.025).clamp(-1.0, 1.0),
                (a.target_delta[2] * 1.025).clamp(-1.0, 1.0),
            ];
            a.vel = [
                a.vel[0] + (a.target_delta[0] - a.vel[0]) * 0.2,
                a.vel[1] + (a.target_delta[1] - a.vel[1]) * 0.2,
                a.vel[2] + (a.target_delta[2] - a.vel[2]) * 0.2,
            ];
        }
    }
    if a.thrown_kind == Some(ThrownKind::ShulkerBullet) && !guided && !a.no_gravity {
        // Цели нет: `applyGravity` до движения, `getDefaultGravity` 0.04.
        a.vel[1] -= 0.04;
    }
    a.has_been_shot = true;
    if a.firework && !a.angled {
        // `FireworkRocketEntity.tick`: разгон до движения.
        a.vel = [a.vel[0] * 1.15, a.vel[1] + 0.04, a.vel[2] * 1.15];
    }
    // `isInWater` считает прошлый тик, то есть место до движения.
    let wet = water(a.pos.map(|c| c.floor() as i32));
    let ballistic = !a.firework && !a.own_motion();
    if ballistic && a.thrown {
        // `ThrowableProjectile.tick`: тяжесть и трение раньше движения.
        if !a.no_gravity {
            a.vel[1] -= a.thrown_gravity();
        }
        let drag = if wet { THROWN_WATER_DRAG } else { DRAG };
        a.vel = a.vel.map(|v| v * drag);
    } else if ballistic && wet {
        // `AbstractArrow.tick`: в воде трение тоже раньше.
        let drag = if a.trident {
            TRIDENT_WATER_DRAG
        } else {
            WATER_DRAG
        };
        a.vel = a.vel.map(|v| v * drag);
    }
    if ballistic || a.thrown_kind == Some(ThrownKind::LlamaSpit) {
        a.turn(0.2);
    } else if a.thrown_kind == Some(ThrownKind::ShulkerBullet) {
        a.turn(0.5);
    }
    // Встречи с телами на пути этого тика, ближайшие первыми.
    let mut meets: Vec<(f64, Body)> = Vec::new();
    if !(a.trident && a.dealt_damage) {
        let mut add = |body, lo, hi| {
            if let Some(t) = a.meets(lo, hi) {
                meets.push((t, body));
            }
        };
        for (k, (_, f)) in players.iter().enumerate() {
            let (lo, hi) = body_box(*f, (0.6, 1.8));
            add(Body::Player(k), lo, hi);
        }
        for (k, (_, f, size)) in mobs.iter().enumerate() {
            let (lo, hi) = body_box(*f, *size);
            add(Body::Mob(k), lo, hi);
        }
        for (k, f) in fixtures.iter().enumerate() {
            let [lo, hi] = f.bounds;
            // `leftOwner`: из-под своего транспорта снаряд ещё не вылетел.
            let own = a.owner.is_some_and(|owner| f.riders.contains(&owner));
            if own && (0..3).all(|i| a.pos[i] > lo[i] - 1.0 && a.pos[i] < hi[i] + 1.0) {
                continue;
            }
            add(Body::Fixture(k), lo, hi);
        }
        meets.sort_by(|x, y| x.0.total_cmp(&y.0));
    }
    let speed = len(a.vel);
    let n = (speed / 0.1).ceil().max(1.0) as usize;
    let start = a.pos;
    let mut prev = start;
    let mut hits = Vec::new();
    // `ProjectileUtil.getHitResultOnMoveVector`: по форме блоков, не по клеткам.
    let wall = crate::ray::clip(start, a.vel, &boxes);
    for i in 1..=n {
        let t = i as f64 / n as f64;
        let p = [
            start[0] + a.vel[0] * t,
            start[1] + a.vel[1] * t,
            start[2] + a.vel[2] * t,
        ];
        let clipped = border(prev, p);
        if clipped != p {
            a.pos = clipped;
            if a.firework {
                hits.push(Hit::Pop);
            } else if a.thrown {
                hits.push(Hit::Block(None, len(a.vel)));
            } else {
                // `ProjectileDeflection.REVERSE`: -0.5 × border power 0.2.
                a.vel = a.vel.map(|v| v * -0.1);
                a.reverse();
                hits.push(Hit::Border);
            }
            return hits;
        }
        while let Some(&(at, body)) = meets.first()
            && at <= t
            && wall.is_none_or(|w| at <= w.t)
        {
            meets.remove(0);
            let own = |id: uuid::Uuid| !a.left_owner && a.owner == Some(id);
            let id = match body {
                Body::Player(k) => players[k].0,
                Body::Mob(k) => uuid::Uuid::from_u128(mobs[k].0),
                Body::Fixture(k) => uuid::Uuid::from_u128(u128::from(fixtures[k].id as u32)),
            };
            if own(id) || remembers(a, id) {
                continue;
            }
            if matches!(body, Body::Player(_)) && a.owner.is_some_and(|owner| !can_harm(owner, id))
            {
                continue;
            }
            if a.firework {
                a.pos = std::array::from_fn(|i| start[i] + a.vel[i] * at);
                a.stopped = true;
                hits.push(Hit::Pop);
                return hits;
            }
            if let Body::Fixture(k) = body {
                let by_mob = || {
                    let owner = a.owner.map(|owner| owner.as_u128());
                    owner.is_some_and(|owner| mobs.iter().any(|m| m.0 == owner))
                };
                let refused = fixtures[k].refuses || fixtures[k].refuses_mobs && by_mob();
                if refused && !a.thrown && !a.special() {
                    // `onHitEntity`, урон не прошёл: `ProjectileDeflection.REVERSE`
                    // (−0.5) и пятая часть скорости.
                    a.pos = std::array::from_fn(|i| start[i] + a.vel[i] * at);
                    a.vel = a.vel.map(|v| v * -0.1);
                    a.reverse();
                    hits.push(Hit::Border);
                    return hits;
                }
            }
            let roll = a.crit.then(rand::random::<u32>);
            let dmg = if a.trident {
                a.base_damage as f32
            } else if a.thrown_kind == Some(ThrownKind::LlamaSpit) {
                1.0
            } else if a.thrown {
                0.0
            } else {
                arrow_damage(speed, a.base_damage, roll)
            };
            a.pos = std::array::from_fn(|i| start[i] + a.vel[i] * at);
            hits.push(match body {
                Body::Player(k) => Hit::Player(k, dmg, a.vel),
                Body::Mob(k) => Hit::Mob(k, dmg, a.vel),
                Body::Fixture(k) => Hit::Fixture(k, dmg, a.vel),
            });
            if a.trident {
                // `onHitEntity` → `deflect(REVERSE, power 0.02/0.2/0.02)`.
                a.dealt_damage = true;
                a.vel = [a.vel[0] * -0.01, a.vel[1] * -0.1, a.vel[2] * -0.01];
                a.reverse();
                return hits;
            }
            // `piercingIgnoreEntityIds.size() < pierceLevel + 1`, только
            // при `pierceLevel > 0`.
            if a.pierce > 0 && (a.pierced_n as usize) < a.pierce as usize + 1 {
                remember(a, id);
                continue;
            }
            a.stopped = true;
            return hits;
        }
        if let Some(wall) = wall.filter(|w| w.t <= t) {
            let cell = wall.cell;
            let speed = len(a.vel);
            let hit: [f64; 3] = std::array::from_fn(|i| start[i] + a.vel[i] * wall.t);
            a.pos = hit;
            // `AbstractWindCharge.onHitBlock`: порыв — в четверти блока от грани.
            if a.thrown_kind == Some(ThrownKind::WindCharge) {
                a.pos[wall.axis] -= a.vel[wall.axis].signum() * 0.25;
            }
            if a.firework {
                hits.push(Hit::Pop);
            } else if a.thrown || a.special() {
                hits.push(Hit::Block(Some(cell), speed));
            } else {
                // `AbstractArrow.onHitBlock`: от точки входа в блок назад на
                // 0.05 по каждой оси.
                a.pos = std::array::from_fn(|i| {
                    let back = if a.vel[i] == 0.0 {
                        0.0
                    } else {
                        a.vel[i].signum()
                    };
                    hit[i] - back * f64::from(0.05f32)
                });
                a.vel = [0.0; 3];
                a.stuck = true;
                a.crit = false;
                a.pierce = 0;
                a.pierced_n = 0;
                hits.push(Hit::Block(Some(cell), speed));
            }
            return hits;
        }
        if !a.left_owner
            && let Some(owner) = a.owner
            && players
                .iter()
                .find(|(id, _)| *id == owner)
                .is_none_or(|(_, f)| !touches(*f, p))
            // Стрелок-моб (скелет): стрела рождается в его рамке.
            && !mobs.iter().any(|(id, feet, (width, height))| {
                *id == owner.as_u128()
                    && (p[0] - feet[0]).abs() <= width / 2.0 + 0.3
                    && (p[2] - feet[2]).abs() <= width / 2.0 + 0.3
                    && p[1] >= feet[1] - 0.3
                    && p[1] <= feet[1] + height + 0.3
            })
        {
            a.left_owner = true;
        }
        prev = p;
    }
    a.pos = prev;
    if a.firework {
        a.life = a.life.saturating_add(1);
        if a.life > a.lifetime {
            hits.push(Hit::Pop);
        }
        return hits;
    }
    let liquid = water(a.pos.map(|c| c.floor() as i32));
    if a.accelerates() {
        // Разгон и трение — в начале тика (`apply_inertia`).
        return hits;
    }
    if a.thrown_kind == Some(ThrownKind::ShulkerBullet) {
        // Наведение и тяжесть посчитаны до движения.
        return hits;
    }
    if a.thrown_kind == Some(ThrownKind::LlamaSpit) {
        // `LlamaSpit`: гравитация 0.06, трение 0.99, в воде исчезает.
        if liquid {
            hits.push(Hit::Block(None, len(a.vel)));
            return hits;
        }
        a.vel = a.vel.map(|v| v * DRAG);
        a.vel[1] -= 0.06;
        return hits;
    }
    if a.thrown {
        return hits;
    }
    if !wet {
        a.vel = a.vel.map(|v| v * DRAG);
    }
    if !a.no_gravity {
        a.vel[1] -= GRAVITY;
    }
    hits
}

/// Слот брони игрока (окно игрока: 5 шлем, 6 нагрудник, 7 поножи, 8 ботинки) для предмета.
pub fn armor_slot(item: &str) -> Option<usize> {
    let p = item.strip_prefix("minecraft:").unwrap_or(item);
    if p.ends_with("_helmet")
        || p == "carved_pumpkin"
        || p.ends_with("_head")
        || p.ends_with("_skull")
    {
        Some(5)
    } else if p.ends_with("_chestplate") || p == "elytra" {
        Some(6)
    } else if p.ends_with("_leggings") {
        Some(7)
    } else if p.ends_with("_boots") {
        Some(8)
    } else {
        None
    }
}

/// Стоит ли игрок (ноги `feet`) в клетке `cell` (`AABB(blockPos)` пересекает рамку игрока).
pub fn in_cell(feet: [f64; 3], cell: [i32; 3]) -> bool {
    let c = cell.map(f64::from);
    feet[0] + 0.3 > c[0]
        && feet[0] - 0.3 < c[0] + 1.0
        && feet[2] + 0.3 > c[2]
        && feet[2] - 0.3 < c[2] + 1.0
        && feet[1] + 1.8 > c[1]
        && feet[1] < c[1] + 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ice_ball_hits_harder_when_faster() {
        // Из руки 1.5, от обмороженного 1.6, из раздатчика 1.1 — после трения.
        assert_eq!(ice_ball_damage([1.5 * DRAG, 0.0, 0.0]), 2.0);
        assert_eq!(ice_ball_damage([0.0, 0.0, 1.6 * DRAG]), 3.0);
        assert_eq!(ice_ball_damage([0.0, -1.1, 0.0]), 2.0);
        assert_eq!(ice_ball_damage([0.0; 3]), 0.0);
    }

    #[test]
    fn flame_arrow_burns_down_and_water_puts_it_out() {
        let mut dry = Arrow::flight([0.0, 64.0, 0.0], [0.5, 0.0, 0.0], false);
        dry.fire_ticks = FLAME_FIRE_TICKS;
        step(
            &mut dry,
            &[],
            &[],
            |_, _| true,
            |_| false,
            |_| false,
            |_, to| to,
        );
        assert_eq!(dry.fire_ticks, FLAME_FIRE_TICKS - 1);
        assert!(dry.on_fire());

        let mut wet = Arrow::flight([0.0, 64.0, 0.0], [0.5, 0.0, 0.0], false);
        wet.fire_ticks = FLAME_FIRE_TICKS;
        step(
            &mut wet,
            &[],
            &[],
            |_, _| true,
            |_| false,
            |_| true,
            |_, to| to,
        );
        assert!(!wet.on_fire());
    }

    #[test]
    fn llama_spit_hits_for_one_and_dies_in_water() {
        let target = [(uuid::Uuid::nil(), [3.0, 64.0, 0.0])];
        let mut spit = Arrow::flight([0.0, 64.0, 0.0], [3.0, 0.0, 0.0], true);
        spit.thrown_kind = Some(ThrownKind::LlamaSpit);
        let hits = step(
            &mut spit,
            &target,
            &[],
            |_, _| true,
            |_| false,
            |_| false,
            |_, to| to,
        );
        assert!(
            matches!(hits.as_slice(), [Hit::Player(_, dmg, _)] if (*dmg - 1.0).abs() < 1e-6),
            "{hits:?}"
        );
        let mut wet = Arrow::flight([0.0, 64.0, 0.0], [3.0, 0.0, 0.0], true);
        wet.thrown_kind = Some(ThrownKind::LlamaSpit);
        assert_eq!(
            step(
                &mut wet,
                &[],
                &[],
                |_, _| true,
                |_| false,
                |_| true,
                |_, to| to
            ),
            vec![Hit::Block(None, 3.0)]
        );
    }

    /// `tipped_arrow` хранит эффект с амплификатором: `(id, amplifier, тики)`.
    #[test]
    fn tipped_arrow_effect_carries_amplifier() {
        let mut arrow = Arrow::flight([0.0; 3], [0.0; 3], false);
        arrow.arrow_effect = Some((7, 2, 200));
        assert_eq!(arrow.arrow_effect, Some((7, 2, 200)));
    }

    /// `Arrow.tick`: через 600 тиков в земле зелье выдыхается.
    #[test]
    fn potion_fades_from_a_stuck_arrow() {
        let mut arrow = Arrow::flight([0.0; 3], [0.0; 3], false);
        arrow.entity = Some("minecraft:tipped_arrow");
        arrow.arrow_effect = Some((7, 0, 200));
        arrow.stuck = true;
        arrow.age = POTION_DECAY - 1;
        assert!(!arrow.fades());
        arrow.age += 1;
        assert!(arrow.fades());
        arrow.fade();
        assert!(!arrow.fades());
        assert_eq!((arrow.entity, arrow.arrow_effect), (None, None));
        arrow.entity = Some("minecraft:spectral_arrow");
        assert!(!arrow.fades());
    }

    /// `AbstractArrow.doKnockback`: по горизонтали полёта, вертикаль — 0.1.
    #[test]
    fn punch_kicks_along_the_flight() {
        assert_eq!(punch_kick(0, [3.0, 0.0, 0.0]), None);
        assert_eq!(punch_kick(1, [0.0, -2.0, 0.0]), None);
        assert_eq!(punch_kick(1, [3.0, -1.0, 0.0]), Some([0.6, 0.1, 0.0]));
        assert_eq!(punch_kick(2, [0.0, 0.5, -2.0]), Some([0.0, 0.1, -1.2]));
    }

    #[test]
    fn tipped_arrow_is_arrow_for_selectors_but_tipped_for_plugins() {
        let mut tipped = Arrow::flight([0.0; 3], [0.0; 3], false);
        tipped.entity = Some("minecraft:tipped_arrow");
        assert_eq!(tipped.entity_name(), "minecraft:arrow");
        assert_eq!(tipped.plugin_kind(), "minecraft:tipped_arrow");

        let mut spectral = Arrow::flight([0.0; 3], [0.0; 3], false);
        spectral.entity = Some("minecraft:spectral_arrow");
        assert_eq!(spectral.entity_name(), "minecraft:spectral_arrow");
        assert_eq!(spectral.plugin_kind(), "minecraft:spectral_arrow");
    }

    #[test]
    fn firework_damage_falls_off_with_distance() {
        assert!((firework_damage(7.0, 0.0) - 7.0).abs() < 1e-6);
        assert!(firework_damage(7.0, 5.0).abs() < 1e-6);
        assert!((firework_damage(7.0, 1.25) - 7.0 * 0.75f64.sqrt() as f32).abs() < 1e-6);
    }

    #[test]
    fn frame_hit_stops_the_arrow() {
        // Рамка на блоке [2, 64, 0], лицом на запад (box 0.0625 × 0.75).
        let frame = Fixture {
            id: 7,
            bounds: [[1.46875, 64.125, 0.125], [1.53125, 64.875, 0.875]],
            riders: Vec::new(),
            refuses: false,
            refuses_mobs: false,
        };
        let shoot = |a: &mut Arrow, target: &Fixture| {
            step_fixtures(
                a,
                &[],
                &[],
                std::slice::from_ref(target),
                |_, _| true,
                |_| &[][..],
                |_| false,
                |_, to| to,
            )
        };
        let mut a = Arrow::flight([0.5, 64.5, 0.5], [1.1, 0.0, 0.0], false);
        let hits = shoot(&mut a, &frame);
        assert!(
            matches!(hits[..], [Hit::Fixture(0, d, _)] if d > 0.0),
            "{hits:?}"
        );
        assert!(a.stopped);

        // Закреплённую рамку `hurtServer` не ломает: стрела отскакивает.
        let fixed = Fixture {
            refuses: true,
            ..frame.clone()
        };
        let mut a = Arrow::flight([0.5, 64.5, 0.5], [1.1, 0.0, 0.0], false);
        assert_eq!(shoot(&mut a, &fixed), vec![Hit::Border]);
        assert!(!a.stopped && a.vel[0] < 0.0, "{:?}", a.vel);

        // Своя лодка стрелку не мешает, чужая — мешает.
        let owner = uuid::Uuid::from_u128(5);
        let boat = Fixture {
            riders: vec![owner],
            ..frame
        };
        let mut a = Arrow::flight([0.5, 64.5, 0.5], [1.1, 0.0, 0.0], false);
        a.owner = Some(owner);
        assert_eq!(shoot(&mut a, &boat), vec![]);
        a = Arrow::flight([0.5, 64.5, 0.5], [1.1, 0.0, 0.0], false);
        a.owner = Some(uuid::Uuid::from_u128(6));
        assert_eq!(shoot(&mut a, &boat).len(), 1);
    }

    #[test]
    fn projectiles_hit_world_border_before_targets_beyond_it() {
        let border = crate::border::WorldBorder {
            from: 4.0,
            to: 4.0,
            ..Default::default()
        };
        let clip = |from, to| border.clip_projectile(0, from, to);
        let target = [(uuid::Uuid::nil(), [3.0, 64.0, 0.0])];
        let mut arrow = Arrow::flight([0.0, 64.0, 0.0], [3.0, 0.3, 0.6], false);
        assert_eq!(
            step(
                &mut arrow,
                &target,
                &[],
                |_, _| true,
                |_| false,
                |_| false,
                clip
            ),
            vec![Hit::Border]
        );
        let edge = 2.0 - 1e-5_f32 as f64;
        assert_eq!(arrow.pos[0], edge);
        assert!(arrow.pos[1] > 64.0 && arrow.pos[2] > 0.0);
        assert!((arrow.vel[0] + 0.3).abs() < 1e-12);
        assert!((arrow.vel[1] + 0.03).abs() < 1e-12);
        assert!((arrow.vel[2] + 0.06).abs() < 1e-12);
        assert!(!arrow.stuck);
        assert!(
            step(
                &mut arrow,
                &[],
                &[],
                |_, _| true,
                |_| false,
                |_| false,
                clip
            )
            .is_empty()
        );
        assert!(arrow.pos[0] < edge);

        let mut snowball = Arrow::flight([0.0, 64.0, 0.0], [3.0, 0.0, 0.0], true);
        assert_eq!(
            step(
                &mut snowball,
                &target,
                &[],
                |_, _| true,
                |_| false,
                |_| false,
                clip
            ),
            vec![Hit::Block(None, len([3.0 * DRAG, -0.03 * DRAG, 0.0]))]
        );
        assert_eq!(snowball.pos[0], edge);
    }

    #[test]
    fn flies_sticks_and_hits() {
        let v = shoot([1.0, 0.1, 0.0], DISPENSE_POWER, DISPENSE_SPREAD, [0.5; 3]);
        assert!((len(v) - 1.1).abs() < 1e-9);
        let mut a = Arrow::flight([0.5, 10.5, 0.5], v, false);
        // Стена на x = 5.
        let mut hit = Vec::new();
        for _ in 0..20 {
            hit = step(
                &mut a,
                &[],
                &[],
                |_, _| true,
                |p| p[0] >= 5,
                |_| false,
                |_, to| to,
            );
            if !hit.is_empty() {
                break;
            }
        }
        assert!(matches!(hit.as_slice(), [Hit::Block(Some(p), _)] if p[0] >= 5));
        assert!(a.stuck && a.pos[0] < 5.0 && a.pos[0] > 4.8);
        let mut b = Arrow::flight([0.5, 1.5, 0.5], [1.1, 0.0, 0.0], false);
        assert_eq!(
            step(
                &mut b,
                &[(uuid::Uuid::nil(), [1.2, 1.0, 0.5])],
                &[],
                |_, _| true,
                |_| false,
                |_| false,
                |_, to| to,
            ),
            vec![Hit::Player(0, 3.0, [1.1, 0.0, 0.0])]
        );
        assert_eq!(armor_slot("minecraft:iron_boots"), Some(8));
        assert!(in_cell([2.5, 64.0, 0.5], [2, 64, 0]) && !in_cell([3.9, 64.0, 0.5], [2, 64, 0]));
    }

    /// `ProjectileUtil.computeMargin`: рамки растут с третьего тика до 0.3.
    #[test]
    fn hit_margin_grows_with_flight_time() {
        let mut a = Arrow::flight([0.0; 3], [1.0, 0.0, 0.0], false);
        for (ticks, margin) in [(1, 0.0), (2, 0.0), (4, 0.1), (8, 0.3), (100, 0.3)] {
            a.ticks = ticks;
            assert!((a.margin() - margin).abs() < 1e-6, "тик {ticks}");
        }
    }

    /// Пронзающая стрела задевает мобов по порядку пути, а не списка.
    #[test]
    fn piercing_arrow_hits_mobs_in_path_order() {
        let mut a = Arrow::flight([0.0, 1.0, 0.5], [3.0, 0.0, 0.0], false);
        a.pierce = 2;
        let size = (0.6, 1.8);
        let hits = step(
            &mut a,
            &[],
            &[(2, [2.4, 0.0, 0.5], size), (1, [1.0, 0.0, 0.5], size)],
            |_, _| true,
            |_| false,
            |_| false,
            |_, to| to,
        );
        let order: Vec<usize> = hits
            .iter()
            .filter_map(|h| match h {
                Hit::Mob(i, ..) => Some(*i),
                _ => None,
            })
            .collect();
        assert_eq!(order, [1, 0]);
    }

    /// `inGroundTime > 4`: трезубец считается ударившим с шестого тика в земле.
    #[test]
    fn stuck_trident_spends_its_hit_after_five_ticks() {
        let mut a = Arrow::flight([0.5, 1.0, 0.5], [0.0; 3], false);
        a.trident = true;
        a.stuck = true;
        let mut spent = Vec::new();
        for _ in 0..7 {
            step(
                &mut a,
                &[],
                &[],
                |_, _| true,
                |_| true,
                |_| false,
                |_, to| to,
            );
            spent.push(a.dealt_damage);
        }
        assert_eq!(spent, [false, false, false, false, false, true, true]);
    }

    #[test]
    fn bow_and_crossbow_shots() {
        assert!(bow_power(0) < 0.1);
        assert!((bow_power(20) - 1.0).abs() < 1e-9);
        let mid = bow_power(10);
        assert!(mid > 0.1 && mid < 1.0);
        assert_eq!(crossbow_charge(0), 25);
        assert_eq!(crossbow_charge(1), 20);
        assert_eq!(crossbow_charge(3), 10);
        assert_eq!(crossbow_charge(9), 10);
        let full = shoot(aim(0.0, 0.0, 0.0), BOW_SPEED, BOW_SPREAD, [0.5; 3]);
        assert!((len(full) - BOW_SPEED).abs() < 1e-9);
        let bolt = shoot([0.0, 0.0, 1.0], CROSSBOW_ARROW, 0.0, [0.5; 3]);
        assert!((len(bolt) - CROSSBOW_ARROW).abs() < 1e-9);
        let rocket = shoot([0.0, 0.0, 1.0], CROSSBOW_ROCKET, 0.0, [0.5; 3]);
        assert!((len(rocket) - CROSSBOW_ROCKET).abs() < 1e-9);
        assert!((arrow_damage(3.0, 2.0, None) - 6.0).abs() < 1e-6);
        // Сила I: 2 + 0.5 + 0.5.
        assert!((arrow_damage(3.0, 3.0, None) - 9.0).abs() < 1e-6);
        assert_eq!([0, 1, 2].map(|i| volley_yaw(i, 3)), [0.0, -10.0, 10.0]);
        assert_eq!(volley_yaw(0, 1), 0.0);
        // Взгляд под 60 градусов вниз: вбок уходит полный синус угла.
        let down = aim(0.0, 60.0, volley_yaw(2, 3));
        assert!((down[0] - 10f64.to_radians().sin()).abs() < 1e-9);
        let side = aim(0.0, 0.0, volley_yaw(1, 3));
        assert!(side[0].abs() > 0.1);

        let shooter = uuid::Uuid::from_u128(7);
        let mut own = Arrow::flight([0.5, 64.5, 0.5], [0.0, 0.0, 0.0], false);
        own.owner = Some(shooter);
        own.left_owner = false;
        let inside = step(
            &mut own,
            &[(shooter, [0.5, 64.0, 0.5])],
            &[],
            |_, _| true,
            |_| false,
            |_| false,
            |_, to| to,
        );
        assert!(inside.is_empty(), "{inside:?}");

        let mut pierce = Arrow::flight([0.5, 1.5, 0.5], [1.1, 0.0, 0.0], false);
        pierce.pierce = 1;
        let hits = step(
            &mut pierce,
            &[(uuid::Uuid::from_u128(1), [1.2, 1.0, 0.5])],
            &[],
            |_, _| true,
            |_| false,
            |_| false,
            |_, to| to,
        );
        assert_eq!(hits.len(), 1);
        // Пронзание не тратит уровень: бюджет - `pierce + 1` цель.
        assert!(!pierce.stopped && !pierce.stuck && pierce.pierce == 1);
        assert_eq!(pierce.pierced_n, 1);

        let mut snowball = Arrow::flight([0.5, 1.5, 0.5], [1.1, 0.0, 0.0], true);
        let chicken = (9, [1.2, 1.0, 0.5], (0.4, 0.7));
        assert_eq!(
            step(
                &mut snowball,
                &[],
                &[chicken],
                |_, _| true,
                |_| false,
                |_| false,
                |_, to| to
            ),
            vec![Hit::Mob(0, 0.0, [1.1 * DRAG, -0.03 * DRAG, 0.0])]
        );
    }

    #[test]
    fn rocket_lifetime_matches_vanilla_range() {
        // Полёт 1: 20..=31 тик, полёт 3: 40..=51.
        assert_eq!(rocket_lifetime(1, 0, 0), 20);
        assert_eq!(rocket_lifetime(1, 5, 6), 31);
        assert_eq!(rocket_lifetime(3, 11, 13), 40 + 5 + 6);
    }

    #[test]
    fn only_upright_rockets_speed_up() {
        let flown = |angled: bool| {
            let mut r = Arrow::flight([0.0, 64.0, 0.0], [0.1, 0.05, 0.0], false);
            r.firework = true;
            r.angled = angled;
            r.lifetime = 20;
            for _ in 0..3 {
                step(
                    &mut r,
                    &[],
                    &[],
                    |_, _| false,
                    |_| true,
                    |_| false,
                    |_, to| to,
                );
            }
            r.vel
        };
        let (up, shot) = (flown(false), flown(true));
        assert!(up[0] > 0.14 && up[1] > 0.16, "{up:?}");
        assert!(
            (shot[0] - 0.1).abs() < 1e-9 && (shot[1] - 0.05).abs() < 1e-9,
            "{shot:?}"
        );
    }

    #[test]
    fn attached_rocket_follows_its_player_and_pops_after_lifetime() {
        let owner = uuid::Uuid::from_u128(7);
        let mut r = Arrow::flight([0.0, 64.0, 0.0], [0.0; 3], false);
        r.firework = true;
        r.attached = Some(owner);
        r.lifetime = 2;
        // Твёрдый блок вокруг не мешает: прицепленная ракета столкновений не ищет.
        for x in [5.0, 6.0] {
            assert!(
                step(
                    &mut r,
                    &[(owner, [x, 80.0, 1.0])],
                    &[],
                    |_, _| true,
                    |_| true,
                    |_| false,
                    |_, to| to
                )
                .is_empty()
            );
            assert_eq!(r.pos, [x, 80.0, 1.0]);
        }
        assert_eq!(
            step(
                &mut r,
                &[(owner, [7.0, 80.0, 1.0])],
                &[],
                |_, _| true,
                |_| true,
                |_| false,
                |_, to| to
            ),
            vec![Hit::Pop]
        );
    }

    #[test]
    fn teammate_arrow_does_not_hit() {
        let owner = uuid::Uuid::from_u128(1);
        let friend = uuid::Uuid::from_u128(2);
        let players = [(owner, [0.0, 70.0, 0.0]), (friend, [0.5, 64.0, 0.0])];
        let arrow = || {
            let mut a = Arrow::flight([0.0, 64.0, 0.0], [1.0, 0.0, 0.0], false);
            a.owner = Some(owner);
            a.left_owner = true;
            a
        };
        // `Projectile.canHitEntity`: союзник без friendly fire — насквозь.
        let mut a = arrow();
        let hits = step(
            &mut a,
            &players,
            &[],
            |_, _| false,
            |_| false,
            |_| false,
            |_, to| to,
        );
        assert!(hits.is_empty(), "союзник получил стрелу: {hits:?}");
        assert!(a.pos[0] > 0.5);
        // С разрешённым friendly fire стрела попадает.
        let mut b = arrow();
        let hits = step(
            &mut b,
            &players,
            &[],
            |_, _| true,
            |_| false,
            |_| false,
            |_, to| to,
        );
        assert!(
            matches!(hits.as_slice(), [Hit::Player(1, _, _)]),
            "стрела не попала в союзника: {hits:?}"
        );
    }

    fn fireball(kind: ThrownKind) -> Arrow {
        let mut a = Arrow::flight([0.0, 64.0, 0.0], [1.0, 0.0, 0.0], true);
        a.thrown_kind = Some(kind);
        a
    }

    #[test]
    fn small_fireball_accelerates_without_gravity() {
        let mut a = fireball(ThrownKind::SmallFireball);
        let hits = step(
            &mut a,
            &[],
            &[],
            |_, _| true,
            |_| false,
            |_| false,
            |_, to| to,
        );
        assert!(hits.is_empty());
        // `(v + normalize(v)·0.1) · 0.95`.
        assert!((a.vel[0] - 1.045).abs() < 1e-6, "{:?}", a.vel);
        assert_eq!(a.vel[1], 0.0);
        assert_eq!(a.pos[1], 64.0);
        assert!(a.pos[0] > 0.0);
    }

    #[test]
    fn large_fireball_accelerates_without_gravity() {
        let mut a = fireball(ThrownKind::LargeFireball);
        assert_eq!(a.entity_name(), "minecraft:fireball");
        let hits = step(
            &mut a,
            &[],
            &[],
            |_, _| true,
            |_| false,
            |_| false,
            |_, to| to,
        );
        assert!(hits.is_empty());
        assert!((a.vel[0] - 1.045).abs() < 1e-6, "{:?}", a.vel);
        assert_eq!(a.vel[1], 0.0);
        assert_eq!(a.pos[1], 64.0);
    }

    #[test]
    fn shulker_bullet_homes_without_gravity() {
        let target = uuid::Uuid::from_u128(7);
        let mut a = Arrow::flight([0.0, 64.0, 0.0], [0.0; 3], true);
        a.thrown_kind = Some(ThrownKind::ShulkerBullet);
        a.homing = Some(target);
        a.target_delta = [0.15, 0.0, 0.0];
        a.flight_steps = 10;
        let hits = step(
            &mut a,
            &[(target, [10.0, 63.1, 0.0])],
            &[],
            |_, _| true,
            |_| false,
            |_| false,
            |_, to| to,
        );
        assert!(hits.is_empty());
        assert!(a.vel[0] > 0.0, "{:?}", a.vel);
        assert_eq!(a.vel[1], 0.0);
        assert!(a.pos[0] > 0.0);
    }

    #[test]
    fn shulker_bullet_homes_to_mob_target() {
        let target = uuid::Uuid::from_u128(9);
        let mut a = Arrow::flight([0.0, 64.5, 0.0], [0.0; 3], true);
        a.thrown_kind = Some(ThrownKind::ShulkerBullet);
        a.homing = Some(target);
        a.target_delta = [0.15, 0.0, 0.0];
        a.flight_steps = 10;
        let hits = step(
            &mut a,
            &[],
            &[(9, [10.0, 64.0, 0.0], (0.6, 1.95))],
            |_, _| true,
            |_| false,
            |_| false,
            |_, to| to,
        );
        assert!(hits.is_empty());
        assert!(a.vel[0] > 0.0, "{:?}", a.vel);
        assert_eq!(a.vel[1], 0.0);
        assert!(a.pos[0] > 0.0);
    }

    #[test]
    fn shulker_bullet_without_target_falls_on_the_floor() {
        let mut a = Arrow::flight([0.5, 65.0, 0.5], [0.0; 3], true);
        a.thrown_kind = Some(ThrownKind::ShulkerBullet);
        let mut ticks = 0;
        let hit = loop {
            ticks += 1;
            let hits = step(
                &mut a,
                &[],
                &[],
                |_, _| true,
                |c| c[1] < 64,
                |_| false,
                |_, to| to,
            );
            if !hits.is_empty() || ticks > 40 {
                break hits;
            }
        };
        // `applyGravity` 0.04 до движения: 0.04 * (1 + 2 + … + 7) = 1.12.
        assert_eq!(ticks, 7);
        assert!(matches!(hit[..], [Hit::Block(Some([0, 63, 0]), _)]));
        assert_eq!(a.pos[1], 64.0);
    }

    #[test]
    fn shulker_select_aims_perpendicular_to_attach_axis() {
        let mut a = Arrow::flight([0.5, 64.5, 0.5], [0.0; 3], true);
        a.thrown_kind = Some(ThrownKind::ShulkerBullet);
        a.move_axis = 1;
        shulker_select(&mut a, [10.5, 64.5, 0.5], &|_| false);
        assert!(a.target_delta[0] > 0.0, "{:?}", a.target_delta);
        assert_eq!(a.target_delta[1], 0.0);
        assert!((10..=50).contains(&a.flight_steps));
        assert_eq!(a.move_axis, 0);
    }

    #[test]
    fn wind_charge_flies_straight() {
        let mut a = fireball(ThrownKind::WindCharge);
        let before = a.vel;
        let hits = step(
            &mut a,
            &[],
            &[],
            |_, _| true,
            |_| false,
            |_| false,
            |_, to| to,
        );
        assert!(hits.is_empty());
        assert_eq!(
            a.vel, before,
            "у ветряного заряда нет ни трения, ни гравитации"
        );
        assert_eq!(a.pos[1], 64.0);
    }

    #[test]
    fn wind_charge_from_hand_bursts_near_the_block() {
        for thrown in [true, false] {
            let mut a = Arrow::flight([0.5, 65.0, 0.5], [0.0, -1.5, 0.0], thrown);
            a.thrown_kind = Some(ThrownKind::WindCharge);
            assert!(!a.shatters(), "порыв, а не осколки");
            let hits = step(
                &mut a,
                &[],
                &[],
                |_, _| true,
                |p| p[1] < 64,
                |_| false,
                |_, to| to,
            );
            assert!(matches!(hits[..], [Hit::Block(Some([0, 63, 0]), _)]));
            assert!((a.pos[1] - 64.25).abs() < 1.0e-9, "{:?}", a.pos);
        }
        let mut egg = Arrow::flight([0.5, 65.0, 0.5], [0.0, -1.5, 0.0], true);
        egg.thrown_kind = Some(ThrownKind::Egg);
        assert!(egg.shatters());
    }

    /// Воткнувшаяся стрела стоит в 0.05 от точки входа и сохраняет наклон
    /// полёта; на полублоке она останавливается на его высоте.
    #[test]
    fn stuck_arrow_keeps_its_slant() {
        const SLAB: &[[f64; 6]] = &[[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]];
        let mut a = Arrow::flight([0.5, 66.0, 0.5], [0.8, -0.9, 0.0], false);
        for _ in 0..40 {
            step_fixtures(
                &mut a,
                &[],
                &[],
                &[],
                |_, _| true,
                |p| if p[1] < 65 { SLAB } else { &[][..] },
                |_| false,
                |_, to| to,
            );
            if a.stuck {
                break;
            }
        }
        assert!(a.stuck);
        assert!((a.pos[1] - 64.55).abs() < 1.0e-6, "{:?}", a.pos);
        let (yaw, pitch) = a.facing();
        assert!((yaw - 90.0).abs() < 1.0, "{yaw}");
        assert!((-60.0..-40.0).contains(&pitch), "{pitch}");
    }
}
