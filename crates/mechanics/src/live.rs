//! Состояние игрока для плагинов: зеркало, которое сессия обновляет каждый тик,
//! и команды управления от плагинов (`Player.setHealth`, `getInventory().setItem`…).
//!
//! Формат обмена с JVM — текст: строки через `\n`, поля через пробел.

use crate::survival::{OFFHAND, SLOTS};
use chunkwake_protocol::inventory::{Slot, Stack};

/// Размер `PlayerInventory` Bukkit: хотбар, основной, броня, вторая рука.
pub const BUKKIT_SLOTS: usize = 41;

/// Индекс Bukkit (`PlayerInventory`) → слот окна игрока (`InventoryMenu`).
/// 0–8 хотбар, 9–35 основной, 36–39 ботинки..шлем, 40 вторая рука.
pub fn bukkit_to_window(i: usize) -> Option<usize> {
    match i {
        0..=8 => Some(36 + i),
        9..=35 => Some(i),
        36..=39 => Some(8 - (i - 36)),
        40 => Some(OFFHAND),
        _ => None,
    }
}

/// Снимок игрока для плагинов.
#[derive(Clone, Debug, PartialEq)]
pub struct Live {
    pub health: f32,
    pub food: i32,
    pub saturation: f32,
    pub exhaustion: f32,
    pub game_mode: u8,
    pub selected: usize,
    pub slots: [Slot; SLOTS],
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub effects: Vec<crate::survival::Effect>,
    pub xp: crate::xp::Experience,
    /// Приседает (`Player.isSneaking`): меняется от `player_input`, без тика.
    pub sneaking: bool,
    /// Спринт (`Player.isSprinting`): для `Player.isSwimming()`.
    pub sprinting: bool,
    /// Измерение игрока (`Player.getWorld`): меняется переходом и респавном.
    pub dimension: crate::dimension::Dimension,
    /// `LivingEntity.getLastHurtByMob`: кто последним ударил игрока.
    pub last_hurt_by: Option<u128>,
    /// `LivingEntity.getLastHurtByMobTimestamp` (тики игры).
    pub last_hurt_by_at: i64,
    /// `LivingEntity.getLastHurtMob` и метка времени: кого ударил игрок.
    pub last_hurt: Option<(u128, i64)>,
    pub extra: Extra,
}

/// `Extra::flags`: полёт разрешён и игрок летит.
pub const MAY_FLY_FLAG: u8 = 2;
pub const FLYING_FLAG: u8 = 4;
pub const FLIGHT_FLAGS: u8 = MAY_FLY_FLAG | FLYING_FLAG;

/// Поля снимка только для геттеров плагинов (вторая половина первой строки).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extra {
    pub on_ground: bool,
    pub fire_ticks: u32,
    pub air: i32,
    pub frozen: u32,
    pub fall: f32,
    pub absorption: f32,
    pub no_damage: u8,
    pub last_damage: f32,
    pub gliding: bool,
    /// Тики сна; -1 — не спит.
    pub sleep_ticks: i32,
    /// Изголовье занятой кровати (имеет смысл при `sleep_ticks >= 0`).
    pub bed: [i32; 3],
    pub view_distance: u8,
    pub entity_id: i32,
    /// Биты `Entity.setInvulnerable`/`setGlowing`/`setInvisible`: 1, 0x40, 0x20;
    /// `MAY_FLY_FLAG` и `FLYING_FLAG`.
    pub flags: u8,
    /// Предмет на курсоре (`containerMenu.getCarried`).
    pub cursor: Slot,
    pub max_health: f32,
    /// Действующий уровень Скорости души.
    pub soul_speed: i32,
    /// `Entity.getPose`: порядковый номер позы.
    pub pose: u8,
    /// Тик, с которого копится заряд удара. В снимок не входит: плагин
    /// спрашивает его отдельно.
    pub attack_from: i64,
    /// Тик, с которого снова подбирается опыт (`takeXpDelay`).
    pub xp_ready_at: i64,
    /// `FoodData.tickTimer`.
    pub food_timer: u32,
}

impl Default for Extra {
    fn default() -> Self {
        Self {
            on_ground: true,
            fire_ticks: 0,
            air: crate::environment::MAX_AIR,
            frozen: 0,
            fall: 0.0,
            absorption: 0.0,
            no_damage: 0,
            last_damage: 0.0,
            gliding: false,
            sleep_ticks: -1,
            bed: [0; 3],
            view_distance: 10,
            entity_id: 0,
            flags: 0,
            cursor: None,
            max_health: crate::survival::MAX_HEALTH,
            soul_speed: 0,
            pose: 0,
            attack_from: 0,
            xp_ready_at: 0,
            food_timer: 0,
        }
    }
}

/// Хеш отпечатка: умножение в 128 бит со сложением половин.
///
/// Отпечаток считается на каждый геттер игрока у плагинов, и `SipHash` тут
/// дорог. `FxHasher` не годится: у круглых `f64` значащи только старшие биты,
/// умножение по модулю 2^64 их вниз не переносит, и телепорт, меняющий сразу
/// x и z, мог бы совпасть отпечатком с прежним местом.
struct Fold(u64);

impl std::hash::Hasher for Fold {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b.into());
        }
    }
    fn write_u8(&mut self, v: u8) {
        self.write_u64(v.into());
    }
    fn write_u32(&mut self, v: u32) {
        self.write_u64(v.into());
    }
    fn write_u64(&mut self, v: u64) {
        let m = u128::from(self.0 ^ v) * 0xD6E8_FEB8_6659_FD93;
        // Сложение с входом: ноль в состоянии не должен залипать.
        self.0 = (m as u64 ^ (m >> 64) as u64).wrapping_add(v ^ 0xA076_1D64_78BD_642F);
    }
    fn write_usize(&mut self, v: usize) {
        self.write_u64(v as u64);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

#[chunkwake_units::own_unit]
impl Live {
    /// Отпечаток состояния: всё, что попадает в [`Self::render`].
    ///
    /// Кэш текста снимка сверяет отпечаток, а не счётчик изменений: счётчик
    /// надо поднимать в каждом месте, где правится зеркало, и одна забытая
    /// строчка молча отдала бы плагину устаревшее состояние. Отпечаток
    /// считается по самим полям, поэтому промахнуться невозможно.
    pub fn fingerprint(&self) -> u64 {
        let mut h = Fold(0x9E37_79B9_7F4A_7C15);
        use std::hash::{Hash, Hasher};
        self.health.to_bits().hash(&mut h);
        self.food.hash(&mut h);
        self.saturation.to_bits().hash(&mut h);
        self.exhaustion.to_bits().hash(&mut h);
        self.game_mode.hash(&mut h);
        self.selected.hash(&mut h);
        for v in self.pos {
            v.to_bits().hash(&mut h);
        }
        self.yaw.to_bits().hash(&mut h);
        self.pitch.to_bits().hash(&mut h);
        self.xp.level.hash(&mut h);
        self.xp.progress.to_bits().hash(&mut h);
        self.xp.total.hash(&mut h);
        self.xp.score.hash(&mut h);
        self.sneaking.hash(&mut h);
        self.sprinting.hash(&mut h);
        self.dimension.hash(&mut h);
        let x = &self.extra;
        (x.on_ground, x.fire_ticks, x.air, x.frozen, x.gliding).hash(&mut h);
        (
            x.fall.to_bits(),
            x.absorption.to_bits(),
            x.last_damage.to_bits(),
            x.max_health.to_bits(),
        )
            .hash(&mut h);
        (
            x.no_damage,
            x.sleep_ticks,
            x.bed,
            x.view_distance,
            x.entity_id,
            x.flags,
            x.pose,
            x.xp_ready_at,
            self.xp.seed,
        )
            .hash(&mut h);
        // Слоты: `Option<Stack>` — сравнивается всё, что печатается в строку.
        for s in &self.slots {
            match s {
                Some(s) => {
                    s.item.hash(&mut h);
                    s.count.hash(&mut h);
                    s.damage.hash(&mut h);
                    s.extra.hash(&mut h);
                }
                None => 0u8.hash(&mut h),
            }
        }
        x.cursor.hash(&mut h);
        for e in &self.effects {
            e.id.hash(&mut h);
            e.amplifier.hash(&mut h);
            e.duration.hash(&mut h);
            e.particles.hash(&mut h);
            e.ambient.hash(&mut h);
            e.show_icon.hash(&mut h);
        }
        h.finish()
    }

    /// Первая строка — `health food saturation exhaustion mode selected x y z yaw pitch
    /// уровень полоска всего_опыта приседает(0/1)`, затем
    /// [`BUKKIT_SLOTS`] строк `item count` (или `-`) в порядке Bukkit, затем эффекты
    /// строками `e имя усиление тики частицы фон значок` (0/1).
    pub fn render<'a>(
        &'a self,
        item_name: impl Fn(i32) -> Option<&'a str>,
        effect_name: impl Fn(i32) -> Option<&'a str>,
    ) -> String {
        let [x, y, z] = self.pos;
        let mut out = format!(
            "{} {} {} {} {} {} {x} {y} {z} {} {} {} {} {} {} {}",
            self.health,
            self.food,
            self.saturation,
            self.exhaustion,
            self.game_mode,
            self.selected,
            self.yaw,
            self.pitch,
            self.xp.level,
            self.xp.progress,
            self.xp.total,
            u8::from(self.sneaking),
            self.dimension.key()
        );
        let e = &self.extra;
        let [bx, by, bz] = e.bed;
        out += &format!(
            " {} {} {} {} {} {} {} {} {} {} {bx},{by},{bz} {} {} {} {} {} {} {} {}",
            u8::from(e.on_ground),
            e.fire_ticks,
            e.air,
            e.frozen,
            e.fall,
            e.absorption,
            e.no_damage,
            e.last_damage,
            u8::from(e.gliding),
            e.sleep_ticks,
            e.view_distance,
            e.entity_id,
            e.flags,
            u8::from(self.sprinting),
            e.max_health,
            e.pose,
            e.xp_ready_at,
            self.xp.seed,
        );
        for i in 0..BUKKIT_SLOTS {
            out.push('\n');
            let stack = bukkit_to_window(i).and_then(|w| self.slots[w]);
            match stack.and_then(|s| item_name(s.item).map(|n| (n, s))) {
                Some((name, s)) => out += &crate::stack_nbt::to_line(s, name),
                None => out.push('-'),
            }
        }
        for e in &self.effects {
            if let Some(name) = effect_name(e.id) {
                out += &format!(
                    "\ne {name} {} {} {} {} {}",
                    e.amplifier,
                    e.duration,
                    u8::from(e.particles),
                    u8::from(e.ambient),
                    u8::from(e.show_icon)
                );
            }
        }
        // Курсор почти всегда пуст, поэтому строка есть только с предметом.
        if let Some(s) = self.extra.cursor
            && let Some(name) = item_name(s.item)
        {
            out += "\nc ";
            out += &crate::stack_nbt::to_line(s, name);
        }
        out
    }
}

/// `facing`: точка и, если смотрим на сущность, её номер и «в глаза».
pub type Look = ([f64; 3], Option<(i32, bool)>);

/// Перенос командой `/tp`: итоговая точка и то, что клиенту надо прибавить,
/// а не присвоить (`Relative`), чтобы не сбить ему бег и взгляд.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shift {
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    /// Биты `Relative`.
    pub relatives: i32,
    /// Где и как стоял игрок до переноса: от этого считается прибавка.
    pub from: Option<([f64; 3], f32, f32)>,
    /// Куда повернуть взгляд после переноса.
    pub look: Option<Look>,
}

/// Команда сессии игрока от плагина.
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    /// Внутреннее: штатно завершить сессию при остановке сервера.
    Shutdown,
    /// `/tp`: перенос с относительными полями и взглядом на точку.
    Shift(Shift),
    /// Пустое поручение: сессия делает виток и забирает у переводчика и канала
    /// плагинов то, что они отправили сами.
    Wake,
    Health(f32),
    /// `/kill`: смерть от `generic_kill` в обход брони и неуязвимости.
    Kill,
    Food(i32),
    Saturation(f32),
    Exhaustion(f32),
    /// Режим без события (плагин уже вызвал `PlayerGameModeChangeEvent`).
    GameMode(u8),
    /// Слот окна и стопка.
    Slot(usize, Slot),
    /// Предмет на курсоре (`HumanEntity.setItemOnCursor`).
    Cursor(Slot),
    /// Слот открытого станка (`getOpenInventory().getTopInventory().setItem`).
    Top(usize, Slot),
    Selected(usize),
    /// Переслать игроку актуальный инвентарь (`Player.updateInventory`).
    Inventory,
    /// `Player.attack(Entity)`: удар плагина тем же путём, что и клиента.
    Attack(i32),
    /// Задать скорость игрока (`Player.setVelocity`): `set_entity_motion`.
    Velocity([f64; 3]),
    /// Добавить к скорости игрока толчок взрыва: `add_entity_motion`; второе —
    /// толкнул заряд ветра (`setIgnoreFallDamageFromCurrentImpulse`).
    Impulse([f64; 3], bool),
    /// Разрешить/запретить полёт (`Player.setAllowFlight`).
    AllowFlight(bool),
    /// Включить/выключить полёт (`Player.setFlying`).
    Flying(bool),
    /// `Player.setSneaking`/`setSprinting`.
    Sneaking(bool),
    Sprinting(bool),
    /// `Player.chat`: сообщение от имени игрока без события клиента.
    Chat(String),
    /// `Player.setHealthScale`; `None` — без масштаба.
    HealthScale(Option<f32>),
    /// `Player.resetCooldown`: заряд удара с нуля.
    ResetAttack,
    /// Плагин скрыл или показал сущность этому игроку.
    Visibility {
        id: i32,
        on: bool,
        hide: bool,
        seq: u64,
        player: Option<uuid::Uuid>,
    },
    /// `Player.breakBlock`: как `ServerPlayerGameMode.destroyBlock`.
    BreakBlock([i32; 3]),
    /// `Player.setViewDistance`; `None` — как просит клиент.
    ViewDistance(Option<u8>),
    /// Транспорт с этим номером исчез из-под игрока.
    StepOff(i32),
    /// Игрока посадили на этот транспорт (`/ride`, `addPassenger`).
    Aboard(i32),
    /// Телепорт: позиция, поворот.
    Teleport([f64; 3], f32, f32),
    /// Переход в другое измерение: `respawn` клиенту и новый поток чанков.
    DimensionChange(crate::dimension::Dimension, [f64; 3], (f32, f32)),
    /// `ServerPlayer.showEndCredits`: титры при первом выходе из Края.
    Credits,
    /// Очистить инвентарь игрока (`/clear`).
    Clear,
    /// Снять до `max` штук, подходящих под предикат (`/clear` с пределом или
    /// фильтром).
    ClearItem {
        /// Предикат предмета текстом: сессия проверит им и курсор. `None` — любой.
        wanted: Option<std::sync::Arc<str>>,
        /// Подходящие стопки зеркала на момент команды.
        stacks: Vec<Stack>,
        max: i32,
    },
    /// Выдать предмет: id, количество, компоненты, износ и размер стопки.
    Give {
        item: i32,
        count: i32,
        extra: u32,
        damage: i32,
        max: i32,
        /// `/give`: звук подбора, излишек падает под ноги.
        shown: bool,
    },
    /// Внутреннее: урон извне сессии (стрела из раздатчика). Последнее поле —
    /// уровень `minecraft:breach` у оружия атакующего (0 — без Breach).
    Hurt(
        f32,
        crate::survival::Cause,
        Option<[f64; 3]>,
        f32,
        i32,
        crate::survival::Blame,
    ),
    /// Внутреннее: поджечь игрока на N тиков (`Entity.igniteForSeconds`).
    Ignite(u32),
    /// Внутреннее: последствие стрелы (огонь, зелье) — только если её удар
    /// ранил (`AbstractArrow.onHitEntity`). Число — id стрелы.
    AfterShot(i32, Box<Control>),
    /// Мгновенное лечение от взрывного зелья с силой по расстоянию.
    Heal(f32),
    /// Внутреннее (не от плагинов): содержимое сундука изменил другой игрок.
    ContainerChanged([i32; 3]),
    /// Внутреннее: тик печи — свойства окна и сменились ли предметы.
    Furnace([i32; 3], [i32; 4], bool),
    Brewing([i32; 3], [i32; 2], bool),
    /// Наложить эффект. `command` — сессия вызовет событие с причиной COMMAND.
    Effect {
        effect: crate::survival::Effect,
        force: bool,
        command: bool,
    },
    /// Снять эффект (`None` — все). `command` — событие COMMAND.
    ClearEffect {
        id: Option<i32>,
        command: bool,
    },
    /// Опыт: `xp points|levels|level|setpoints|progress|total <число>`.
    Xp(crate::xp::XpChange),
    /// Открыть окно плагина: `open <id> <заголовок JSON>`.
    OpenPlugin(i32, String),
    /// Окно станка или контейнера от плагина (`openWorkbench`,
    /// `openInventory(chest)`): номер окна, вид, место, заголовок.
    OpenStation {
        id: i32,
        kind: String,
        pos: [i32; 3],
        title: String,
    },
    /// `HumanEntity.openMerchant`: окно, торговец (меньше нуля — торговец
    /// плагина), уровень, заголовок.
    OpenMerchant {
        id: i32,
        merchant: i32,
        level: i32,
        title: String,
    },
    /// Сообщение канала плагина клиенту: `payload <канал> <hex>`.
    Payload(String, Vec<u8>),
    /// Закрыть открытое окно (`closewin`).
    CloseWindow,
    /// Отключить игрока с причиной (JSON-компонент): `/kick`, бан, `Player.kick`.
    Kick(String),
    /// Переслать на другой сервер (`/transfer`).
    Transfer(String, u16),
    /// Поле сущности от плагина: `var <имя> <число>`.
    Var(Var, f32),
    /// `HumanEntity.setEnchantmentSeed`: `enchseed <число>` (в `f32` не влезает).
    EnchantSeed(i32),
    /// `Player.retrieveCookie`: `cookiereq <ключ>`.
    CookieRequest(String),
    /// `Player.saveData`: снимок сессии и запрос записи.
    SaveData,
}

/// Что меняет [`Control::Var`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Var {
    Fire,
    Air,
    Freeze,
    Fall,
    Absorption,
    NoDamage,
    LastDamage,
    Invulnerable,
    Glowing,
    Swimming,
    VisualFire,
    Invisible,
    Gliding,
    MaxAir,
    FreezeLock,
    MaxNoDamage,
    SaturatedRate,
    UnsaturatedRate,
    StarvationRate,
    ExpCooldown,
    NoPickup,
    Riptiding,
    /// Порядковый номер позы, меньше нуля — снять фиксацию.
    Pose,
    /// Прервать использование предмета (`clearActiveItem`).
    ClearUse,
    /// Осталось тиков еды или питья; 0 — доесть сейчас.
    UseRemaining,
}

#[chunkwake_units::own_unit]
impl Var {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "fire" => Var::Fire,
            "air" => Var::Air,
            "freeze" => Var::Freeze,
            "fall" => Var::Fall,
            "absorption" => Var::Absorption,
            "nodamage" => Var::NoDamage,
            "lastdamage" => Var::LastDamage,
            "invulnerable" => Var::Invulnerable,
            "glowing" => Var::Glowing,
            "swimming" => Var::Swimming,
            "visualfire" => Var::VisualFire,
            "invisible" => Var::Invisible,
            "gliding" => Var::Gliding,
            "maxair" => Var::MaxAir,
            "freezelock" => Var::FreezeLock,
            "maxnodamage" => Var::MaxNoDamage,
            "satrate" => Var::SaturatedRate,
            "unsatrate" => Var::UnsaturatedRate,
            "starverate" => Var::StarvationRate,
            "expcooldown" => Var::ExpCooldown,
            "nopickup" => Var::NoPickup,
            "riptiding" => Var::Riptiding,
            "pose" => Var::Pose,
            "clearuse" => Var::ClearUse,
            "useremaining" => Var::UseRemaining,
            _ => return None,
        })
    }

    /// Зеркало меняется сразу: плагин читает записанное без ожидания тика.
    fn apply(self, x: &mut Extra, v: f32) {
        let bit = |f: &mut u8, mask: u8| *f = if v != 0.0 { *f | mask } else { *f & !mask };
        match self {
            Var::Fire => x.fire_ticks = v.max(0.0) as u32,
            Var::Air => x.air = v as i32,
            Var::Freeze => x.frozen = v.max(0.0) as u32,
            Var::Fall => x.fall = v.max(0.0),
            Var::Absorption => x.absorption = v.max(0.0),
            Var::NoDamage => x.no_damage = v.clamp(0.0, 255.0) as u8,
            Var::LastDamage => x.last_damage = v,
            Var::Invulnerable => bit(&mut x.flags, 1),
            Var::Glowing => bit(&mut x.flags, 0x40),
            Var::Swimming => bit(&mut x.flags, 0x10),
            Var::VisualFire => bit(&mut x.flags, 0x01),
            Var::Invisible => bit(&mut x.flags, 0x20),
            Var::Gliding => x.gliding = v != 0.0,
            // Остальное видит только сессия: снимок догонит на следующем тике.
            _ => {}
        }
    }
}

#[chunkwake_units::own_unit]
impl Control {
    #[cfg(test)]
    fn parse_t(line: &str, item_id: impl Fn(&str) -> Option<i32>) -> Option<Self> {
        Self::parse(line, item_id, |n| (n == "minecraft:haste").then_some(2))
    }

    /// Разбор строки от JVM: `health 10`, `food 20`, `mode 1`,
    /// `slot <bukkit> <item> <count>` или `slot <bukkit> -`, `held 3`,
    /// `effect <имя> <усиление> <тики> <частицы> [фон] [значок] [force]`, `uneffect <имя>|*`.
    pub fn parse(
        line: &str,
        item_id: impl Fn(&str) -> Option<i32>,
        effect_id: impl Fn(&str) -> Option<i32>,
    ) -> Option<Self> {
        let mut it = line.split_whitespace();
        let f = |s: Option<&str>| {
            s.and_then(|s| s.parse::<f32>().ok())
                .filter(|v| v.is_finite())
        };
        Some(match it.next()? {
            "wake" => Control::Wake,
            "health" => Control::Health(f(it.next())?.max(0.0)),
            "food" => Control::Food(it.next()?.parse::<i32>().ok()?.clamp(0, 20)),
            "saturation" => Control::Saturation(f(it.next())?.max(0.0)),
            "exhaustion" => Control::Exhaustion(f(it.next())?.max(0.0)),
            "mode" => Control::GameMode(it.next()?.parse::<u8>().ok().filter(|&m| m <= 3)?),
            "tp" => {
                let mut n = || {
                    it.next()
                        .and_then(|s| s.parse::<f64>().ok())
                        .filter(|v| v.is_finite())
                };
                let pos = [n()?, n()?, n()?];
                Control::Teleport(pos, n()? as f32, n()? as f32)
            }
            "effect" => {
                let id = effect_id(it.next()?)?;
                let amplifier = it.next()?.parse::<u8>().ok()?;
                let duration = it
                    .next()?
                    .parse::<i32>()
                    .ok()
                    .filter(|&d| d == -1 || d > 0)?;
                let particles = it.next().is_none_or(|p| p != "0");
                let ambient = it.next().is_some_and(|p| p == "1");
                let show_icon = it.next().is_none_or(|p| p != "0");
                let force = it.next().is_some_and(|p| p == "1");
                Control::Effect {
                    effect: crate::survival::Effect {
                        id,
                        amplifier,
                        duration,
                        ambient,
                        particles,
                        show_icon,
                        age: 0,
                    },
                    force,
                    command: false,
                }
            }
            "xp" => {
                use crate::xp::XpChange as X;
                let kind = it.next()?;
                let v = it.next()?;
                let int = || v.parse::<i32>().ok();
                Control::Xp(match kind {
                    "points" => X::Points(int()?),
                    "levels" => X::Levels(int()?),
                    "level" => X::SetLevel(int()?),
                    "setpoints" => X::SetPoints(int()?),
                    "progress" => X::SetProgress(v.parse::<f32>().ok().filter(|p| p.is_finite())?),
                    "total" => X::SetTotal(int()?),
                    _ => return None,
                })
            }
            "uneffect" => {
                let id = match it.next()? {
                    "*" => None,
                    name => Some(effect_id(name)?),
                };
                Control::ClearEffect { id, command: false }
            }
            "open" => {
                let id = it.next()?.parse::<i32>().ok()?;
                let title = line
                    .trim_start()
                    .splitn(3, char::is_whitespace)
                    .nth(2)?
                    .trim();
                Control::OpenPlugin(id, title.to_owned())
            }
            "station" => {
                let mut p = line.trim_start().splitn(7, ' ').skip(1);
                let id = p.next()?.parse().ok()?;
                let kind = p.next()?.to_owned();
                let mut n = || p.next()?.parse::<i32>().ok();
                let pos = [n()?, n()?, n()?];
                Control::OpenStation {
                    id,
                    kind,
                    pos,
                    title: p.next()?.to_owned(),
                }
            }
            "merchant" => {
                let mut p = line.trim_start().splitn(5, ' ').skip(1);
                let mut n = || p.next()?.parse::<i32>().ok();
                let (id, merchant, level) = (n()?, n()?, n()?);
                Control::OpenMerchant {
                    id,
                    merchant,
                    level,
                    title: p.next()?.to_owned(),
                }
            }
            "closewin" => Control::CloseWindow,
            "var" => Control::Var(Var::parse(it.next()?)?, f(it.next())?),
            "enchseed" => Control::EnchantSeed(it.next()?.parse().ok()?),
            "cookiereq" => Control::CookieRequest(it.next()?.to_owned()),
            "savedata" => Control::SaveData,
            // `Damageable.damage`: обычный урон с его событием и неуязвимостью.
            "damage" => {
                let amount = f(it.next())?.max(0.0);
                let (cause, mut blame) = api_blame(&mut it);
                blame.quiet = true;
                Control::Hurt(amount, cause, None, 0.0, 0, blame)
            }
            "attack" => Control::Attack(it.next()?.parse().ok()?),
            // `Player.kick`: событие плагин уже вызвал, здесь только причина.
            "kick" => Control::Kick(
                line.trim_start()
                    .split_once(char::is_whitespace)
                    .map_or("", |(_, rest)| rest.trim())
                    .to_owned(),
            ),
            "payload" => {
                let channel = it.next()?.to_owned();
                let data = crate::payload::from_hex(it.next().unwrap_or(""))?;
                if data.len() > crate::payload::MAX_CLIENTBOUND {
                    return None;
                }
                Control::Payload(channel, data)
            }
            "held" => Control::Selected(it.next()?.parse::<usize>().ok().filter(|&s| s <= 8)?),
            "inventory" => Control::Inventory,
            "velocity" => {
                let mut n = || {
                    it.next()
                        .and_then(|s| s.parse::<f64>().ok())
                        .filter(|v| v.is_finite())
                };
                Control::Velocity([n()?, n()?, n()?])
            }
            "allowflight" => Control::AllowFlight(it.next()? != "0"),
            "flying" => Control::Flying(it.next()? != "0"),
            "transfer" => {
                let port = it.next()?.parse().ok()?;
                Control::Transfer(it.next()?.to_owned(), port)
            }
            "healthscale" => Control::HealthScale(f(it.next()).filter(|v| *v > 0.0)),
            "resetattack" => Control::ResetAttack,
            "break" => {
                let mut n = || it.next().and_then(|s| s.parse::<i32>().ok());
                Control::BreakBlock([n()?, n()?, n()?])
            }
            "viewdistance" => Control::ViewDistance(it.next().and_then(|s| s.parse().ok())),
            "sneak" => Control::Sneaking(it.next()? != "0"),
            "sprint" => Control::Sprinting(it.next()? != "0"),
            "chat" => Control::Chat(line.strip_prefix("chat ")?.to_owned()),
            "slot" => {
                let window = bukkit_to_window(it.next()?.parse().ok()?)?;
                // Остаток строки после номера — стопка (`-` — пусто).
                let rest = line
                    .trim_start()
                    .splitn(3, char::is_whitespace)
                    .nth(2)?
                    .trim();
                let stack = match rest {
                    "-" => None,
                    l => Some(crate::stack_nbt::from_line(l, &item_id)?),
                };
                Control::Slot(window, stack)
            }
            "top" => {
                let rest = line.trim_start().splitn(3, ' ').collect::<Vec<_>>();
                let [_, slot, stack] = rest[..] else {
                    return None;
                };
                let stack = match stack.trim() {
                    "-" => None,
                    l => Some(crate::stack_nbt::from_line(l, &item_id)?),
                };
                Control::Top(slot.parse().ok()?, stack)
            }
            "cursor" => Control::Cursor(match line.trim_start().split_once(' ')?.1.trim() {
                "-" => None,
                l => Some(crate::stack_nbt::from_line(l, &item_id)?),
            }),
            _ => return None,
        })
    }

    /// Применяет команду к зеркалу (чтобы плагин сразу видел своё изменение).
    pub fn apply(&self, live: &mut Live) {
        match *self {
            Control::Health(h) => live.health = h,
            Control::Kill => live.health = 0.0,
            Control::Heal(amount) => {
                live.health = (live.health + amount).min(live.extra.max_health)
            }
            Control::Food(f) => live.food = f,
            Control::Saturation(s) => live.saturation = s,
            Control::Exhaustion(e) => live.exhaustion = e,
            Control::GameMode(m) => live.game_mode = m,
            Control::Slot(w, s) => live.slots[w] = s,
            Control::Cursor(s) => live.extra.cursor = s,
            Control::Selected(s) => live.selected = s,
            Control::Inventory | Control::Top(..) => {}
            Control::Velocity(_) | Control::Impulse(..) | Control::Attack(_) => {}
            Control::Ignite(_) | Control::AfterShot(..) => {}
            Control::Var(var, v) => var.apply(&mut live.extra, v),
            Control::EnchantSeed(seed) => live.xp.seed = seed,
            Control::CookieRequest(_) | Control::SaveData => {}
            Control::AllowFlight(v) => {
                let on = if v { MAY_FLY_FLAG } else { 0 };
                let keep = if v { !0 } else { !FLIGHT_FLAGS };
                live.extra.flags = live.extra.flags & keep | on;
            }
            Control::Flying(v) => {
                let on = if v { FLYING_FLAG } else { 0 };
                live.extra.flags = live.extra.flags & !FLYING_FLAG | on;
            }
            Control::Sneaking(v) => live.sneaking = v,
            Control::Sprinting(v) => live.sprinting = v,
            Control::Chat(_)
            | Control::HealthScale(_)
            | Control::ResetAttack
            | Control::Visibility { .. }
            | Control::BreakBlock(_)
            | Control::StepOff(_)
            | Control::Aboard(_)
            | Control::ViewDistance(_) => {}
            Control::Teleport(p, yaw, pitch)
            | Control::Shift(Shift {
                pos: p, yaw, pitch, ..
            }) => {
                live.pos = p;
                live.yaw = yaw;
                live.pitch = pitch;
            }
            Control::DimensionChange(dim, p, (yaw, pitch)) => {
                live.dimension = dim;
                live.pos = p;
                live.yaw = yaw;
                live.pitch = pitch;
            }
            Control::Credits => {}
            Control::Effect { effect, force, .. } => {
                crate::survival::add_effect(&mut live.effects, effect, force);
            }
            Control::ClearEffect { id, .. } => {
                live.effects.retain(|e| id.is_some_and(|w| w != e.id))
            }
            Control::Clear => live.slots = [None; SLOTS],
            Control::ClearItem {
                ref stacks, max, ..
            } => {
                let wanted = |stack: &Stack| stacks.contains(stack);
                crate::survival::take_selected_slots(&mut live.slots[1..], &wanted, max);
            }
            Control::Give {
                item,
                count,
                extra,
                damage,
                max,
                ..
            } => {
                let mut inv = crate::survival::Inventory {
                    slots: live.slots,
                    carried: None,
                    selected: live.selected,
                    state: 0,
                    drag: Default::default(),
                };
                inv.add_components(item, count, max, extra, damage);
                live.slots = inv.slots;
            }
            Control::Xp(c) => {
                live.xp.apply(c);
            }
            Control::ContainerChanged(_)
            | Control::OpenPlugin(..)
            | Control::OpenStation { .. }
            | Control::OpenMerchant { .. }
            | Control::Payload(..)
            | Control::CloseWindow
            | Control::Kick(_)
            | Control::Transfer(..)
            | Control::Furnace(..)
            | Control::Brewing(..)
            | Control::Shutdown
            | Control::Wake
            | Control::Hurt(..) => {}
        }
    }
}

/// События для плагинов (`PluginHooks::event`); номера совпадают с
/// `dev.chunkwake.bridge.Bridge.EVENT_*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Event {
    /// `EntityDamageEvent`: `<CAUSE> <amount>` → `c` (отмена) или `d <amount>`.
    Damage = 1,
    /// `PlayerDeathEvent`: `<damage_type> <опыт>\n<message json>\n<item count>…` →
    /// `<keepInventory> <keepLevel> <опыт> <newLevel> <newExp> <newTotalExp>\n<message json или пусто>\n<item count>…`.
    Death = 2,
    /// `PlayerDropItemEvent`: `<item> <count>` → `c` или пусто.
    Drop = 3,
    /// `EntityPickupItemEvent`: `<item> <count> <remaining>` → `c` или пусто.
    Pickup = 4,
    /// `PlayerGameModeChangeEvent`: `<mode> <CAUSE>` → `c` или пусто.
    GameMode = 5,
    /// `AsyncChatEvent`/`AsyncPlayerChatEvent`: текст → `c` или JSON сообщения для всех.
    Chat = 6,
    /// `PlayerCommandPreprocessEvent`: строка без `/` → `c`, `m <новая строка>` или пусто.
    CommandPreprocess = 7,
    /// Таб-комплит команд плагинов: строка без `/` → варианты через `\n`.
    TabComplete = 8,
    /// `BlockPlaceEvent`: `x y z block ax ay az hand` → `c` или пусто.
    Place = 9,
    /// `PlayerMoveEvent`: `from(x y z yaw pitch) to(x y z yaw pitch)` →
    /// `c`, `t x y z yaw pitch` (новая цель) или пусто.
    Move = 10,
    /// `PlayerInteractEvent`: `ACTION x y z FACE hand` (`~` вместо координат без блока) → `c` или пусто.
    Interact = 11,
    /// `EntityPotionEffectEvent` от сервера (`/effect`, конец таймера):
    /// `CAUSE ACTION [ключ усиление тики фон частицы значок …]` → `c` или пусто.
    Potion = 12,
    /// `PrepareItemEnchantEvent`: `x y z полки\nпредмет\nцена чары уровень`×3 →
    /// `c`, пусто или три новые строки `цена чары уровень` (`-` — нет).
    PrepareEnchant = 13,
    /// `EnchantItemEvent`: `x y z цена кнопка подсказка уровень\nпредмет\nчары уровень…` →
    /// `c`, пусто или `цена\nчары уровень…`.
    Enchant = 14,
    /// `PlayerPickupExperienceEvent`: `величина x y z` → `c` или пусто.
    PickupXp = 15,
    /// `PlayerItemMendEvent`: `слот починка опыт предмет` → `c`, пусто или новая починка.
    Mend = 16,
    /// `PlayerExpChangeEvent`: `очки` → пусто или новые очки.
    ExpChange = 17,
    /// `BlockRedstoneEvent`: `x y z старый новый` → пусто или новая сила.
    Redstone = 18,
    /// `BlockPistonExtendEvent`/`BlockPistonRetractEvent`:
    /// `x y z грань 1|0 x,y,z;…` → `c` или пусто.
    Piston = 19,
    /// `InventoryMoveItemEvent`: `откуда x y z тип куда x y z тип 1|0 предмет` → `c`, пусто или `i предмет`.
    MoveItem = 20,
    /// `InventoryPickupItemEvent` (воронка берёт с земли): `x y z предмет` → `c` или пусто.
    HopperPickup = 21,
    /// `BlockDispenseEvent`: `x y z vx vy vz предмет` → `c` или пусто.
    Dispense = 22,
    /// `PlayerBucketEmptyEvent`/`PlayerBucketFillEvent`:
    /// `EMPTY|FILL x y z FACE ведро hand` (x y z — блок под взглядом) → `c` или пусто.
    Bucket = 23,
    /// `PlayerPickupArrowEvent`: `x y z` воткнутой стрелы → `c` или пусто.
    PickupArrow = 24,
    /// `EntityShootBowEvent`: `оружие снаряд сила рука тратить(1|0)` → `c`, пусто
    /// или `1`/`0` — плагин сменил `setConsumeItem`.
    ShootBow = 25,
    /// `InventoryClickEvent`: `тип окно размер слот кнопка режим\nтекущий\nкурсор`
    /// (окно — id инвентаря плагина или -1, стопки — строки или `-`) → `c` или пусто.
    InventoryClick = 26,
    /// `InventoryCloseEvent` окна: `id` (без ответа).
    InventoryClose = 27,
    /// `InventoryOpenEvent` ванильного контейнера: `ТИП id размер <json title>`
    /// → `c` или пусто.
    InventoryOpen = 53,
    /// `EntityDamageByEntityEvent` (игрок бьёт моба): `id вид урон крит(1|0)` → `c`, пусто или `d урон`.
    MobDamage = 28,
    /// `EntityDeathEvent` моба: `id вид x y z опыт\nпредмет…` → пусто или `опыт\nпредмет…`.
    MobDeath = 29,
    /// `PlayerInteractEntityEvent`: `id вид рука` → `c` или пусто.
    InteractEntity = 30,
    /// `CreatureSpawnEvent`: `id вид x y z ПРИЧИНА` → `c` или пусто.
    CreatureSpawn = 31,
    /// `EntityBreedEvent`: `детёныш мать отец опыт` → `c`, пусто или новый опыт.
    Breed = 32,
    /// `PlayerShearEntityEvent`: `id рука` → `c` или пусто.
    Shear = 33,
    /// `CampfireStartEvent`: `x y z\nid опыт время\nрезультат\nисходная стопка` → время готовки.
    CampfireStart = 34,
    /// `BlockCookEvent`: `x y z\nid опыт время\nсырьё\nрезультат` → `c`, `e` (пустой результат),
    /// `i стопка` или пусто.
    Cook = 35,
    /// `PrepareGrindstoneEvent`: `x y z\nвход\nвход\nрезультат` → пусто, `e` или `i стопка`.
    PrepareGrindstone = 36,
    /// Сообщение канала плагина от клиента: `<канал> <hex>`, ответ не нужен.
    /// `minecraft:register` из configuration приходит этим же событием после входа.
    PluginMessage = 37,
    /// `AsyncPlayerPreLoginEvent` (и `PlayerPreLoginEvent`) после авторизации,
    /// вне потока плагинов: `имя uuid ip порт\nсвойство значение [подпись]…` →
    /// `k <json причины>` (отказ) или пусто.
    PreLogin = 38,
    /// `PlayerConnectionValidateLoginEvent` и `PlayerLoginEvent` после проверки
    /// бана/белого списка/мест:
    /// `имя uuid ip порт\n[KICK_BANNED|KICK_WHITELIST|KICK_FULL <json>]\nсвойство значение [подпись]…` →
    /// `a` (пустить), `k <json причины>` или пусто (решение ванили).
    Login = 39,
    /// `PlayerKickEvent`: `ПРИЧИНА\n<json причины>` → `c` (отмена), пусто или
    /// `<json причины>` (новая). Сообщение о выходе остаётся в Java до `quit`.
    Kick = 40,
    /// `PlayerRespawnEvent`: `x y z yaw pitch кровать(1|0) якорь(1|0) ПРИЧИНА` →
    /// пусто или новая точка `x y z yaw pitch`.
    Respawn = 41,
    /// `PlayerTeleportEvent` от сервера (команды, жемчуг):
    /// `ПРИЧИНА fx fy fz fyaw fpitch tx ty tz tyaw tpitch` → `c`, пусто или
    /// `t x y z yaw pitch` (новая цель).
    Teleport = 42,
    /// `PlayerItemHeldEvent`: `старый новый` слот хотбара → `c` или пусто.
    ItemHeld = 43,
    /// `PlayerToggleSneakEvent`: `1|0` → `c` или пусто.
    ToggleSneak = 44,
    /// `PlayerToggleSprintEvent`: `1|0` → `c` или пусто.
    ToggleSprint = 45,
    /// `PlayerChangedWorldEvent` после перехода: `<ключ прежнего мира>`, ответ не нужен.
    ChangedWorld = 46,
    /// `UncheckedSignChangeEvent` до проверок: `x y z FRONT|BACK` и четыре
    /// строки JSON-строками по строке → `c` или пусто.
    SignUnchecked = 47,
    /// `SignChangeEvent`: `x y z FRONT|BACK` и четыре компонента JSON по
    /// строке → `c`, пусто или четыре новых компонента.
    SignChange = 48,
    /// `PlayerOpenSignEvent` (и `PlayerSignOpenEvent`): `x y z FRONT|BACK ПРИЧИНА` → `c` или пусто.
    OpenSign = 49,
    /// `PlayerEditBookEvent`: `слот(0–8 или -1) подпись(1|0)`, затем строками
    /// прежняя и новая стопка
    /// → `c` (отмена), пусто или `s|w <стопка>` (подписать ли и итоговая мета).
    EditBook = 50,
    /// `SlimeSplitEvent` умершего слизня (он ещё в мире): `id вид детей` →
    /// `c` (без деления), пусто или новое число детей.
    SlimeSplit = 51,
    /// `ChunkLoadEvent`: `<измерение> <x> <z> <isNew>`; без игрока,
    /// событие вызывается на тике сервера (squaremap обновляет карту).
    ChunkLoad = 52,
    /// `PlayerResourcePackStatusEvent`: `<uuid> <action>`; `action` — ordinal
    /// `ServerboundResourcePackPacket.Action` (0..7), ответ не нужен.
    ResourcePack = 54,
    /// `PlayerSwapHandItemsEvent`: строки стопок для основной и второй руки
    /// (`-` — пусто) → `c`, пусто или `i` и две новые строки.
    SwapHands = 55,
    /// `PlayerItemConsumeEvent`: `HAND|OFF_HAND` и строка стопки → `c` или пусто.
    Consume = 56,
    /// `FoodLevelChangeEvent`: `уровень [предмет]` → `c`, пусто или новый уровень.
    FoodLevel = 57,
    /// `WeatherChangeEvent`: `1|0 ПРИЧИНА` (дождь начнётся или кончится) → `c` или пусто.
    WeatherChange = 58,
    /// `ThunderChangeEvent`: `1|0 ПРИЧИНА` → `c` или пусто.
    ThunderChange = 59,
    /// `BlockIgniteEvent`: `x y z ПРИЧИНА [sx sy sz|-] [uuid|-]` → `c` или пусто.
    Ignite = 60,
    /// `BlockBurnEvent`: `x y z sx sy sz` (блок и огонь) → `c` или пусто.
    Burn = 61,
    /// `ProjectileLaunchEvent` брошенного игроком предмета (второе слово маски):
    /// `ТИП x y z vx vy vz`, строкой ниже стопка → `c` или пусто.
    ProjectileLaunch = 62,
    /// `PlayerBedEnterEvent`: `x y z РЕЗУЛЬТАТ` (`OK`, `TOO_FAR_AWAY`, `NOT_SAFE`…) →
    /// `c` (отмена), `a` (`ALLOW`: спать вопреки ванили), `d` (`DENY`) или пусто.
    BedEnter = 63,
    /// `LeavesDecayEvent`: `x y z` → `c` или пусто.
    LeavesDecay = 64,
    /// `ProjectileHitEvent` снаряда игрока (уведомление, ответ не ждём):
    /// `ТИП x y z`, строкой ниже цель `B x y z`, `P uuid`, `M id вид` или `-`.
    ProjectileHit = 65,
    /// `VehicleEnterEvent` (лодка, вагонетка): `ТИП id x y z` → `c` или пусто.
    VehicleEnter = 66,
    /// `VehicleExitEvent` по шифту: `ТИП id x y z` → `c` или пусто.
    VehicleExit = 67,
    /// `HangingPlaceEvent` (рамка, картина): `ТИП x y z ГРАНЬ` → `c` или пусто.
    HangingPlace = 68,
    /// `HangingBreakByEntityEvent` от игрока: `ТИП id x y z` → `c` или пусто.
    HangingBreak = 69,
    /// `EntityTargetEvent` пачкой: строка `id вид ЦЕЛЬ` (`P uuid`, `M id вид`, `-`)
    /// на смену цели → строка на каждую: `c` (вернуть прежнюю) или пусто.
    EntityTarget = 70,
    /// `VillagerReplenishTradeEvent` на сделку при пополнении:
    /// `<измерение>\n<id> <uuid> <вид> <x> <y> <z> <yaw>\n`
    /// `<uses> <maxUses> <xp> <priceMultiplier> <demand> <specialPrice> <rewardExp 0|1> <ignoreDiscounts 0|1>\n`
    /// `<цена A>\n<цена B|->\n<результат>` → `c` (не сбрасывать `uses`) или пусто.
    VillagerReplenish = 72,
    /// `PhantomPreSpawnEvent` (`PhantomSpawner`): `<измерение> <x> <y> <z>
    /// <uuid игрока>` → `c` (пропустить фантома), `a` (отменить и прервать
    /// группу) или пусто.
    PhantomPreSpawn = 73,

    // --- 100–169: игрок, окна, сервер (`PlayerEventTable.java`) ---
    /// `PlayerJumpEvent`: `fx fy fz fyaw fpitch tx ty tz tyaw tpitch` →
    /// `t x y z yaw pitch` (отмена: вернуть сюда) или пусто.
    PlayerJump = 100,
    /// `ip порт протокол`, `хост порт`, MOTD (JSON), `max online`, версия, строки `uuid имя` → `c`, пусто или новый набор (`протокол max online скрыть`, версия, MOTD, значок|-, игроки).
    ServerListPing = 101,
    /// команда консоли → `c`, `m <команда>` или пусто.
    ServerCommand = 102,
    /// имена корней дерева команд через пробел → убранные плагинами.
    PlayerCommandSend = 103,
    /// `1|0`.
    WhitelistToggle = 104,
    /// `имя uuid включён пускать оп` → `a`, `d <json>` или пусто.
    ProfileWhitelistVerify = 105,
    /// `было стало`.
    PlayerLevelChange = 106,
    /// `СЛОТ`, старая и новая стопка.
    PlayerArmorChange = 107,
    /// слоты через пробел, затем пары стопок.
    EntityEquipmentChanged = 108,
    /// `слот`, старая и новая стопка.
    PlayerInventorySlotChange = 109,
    /// пусто → `c`.
    PlayerDeepSleep = 110,
    /// `LEFT|RIGHT`.
    PlayerChangedMainHand = 111,
    /// язык.
    PlayerLocaleChange = 112,
    /// `дальность чат цвета кожа рука фильтр список частицы`, язык.
    PlayerClientOptionsChange = 113,
    /// новый запас воздуха → `c`, пусто или другой.
    EntityAirChange = 114,
    /// биты `player_input`.
    PlayerInput = 115,
    /// `HAND|OFF_HAND` → `c` или пусто.
    PlayerArmSwing = 116,
    /// `сущность будет(1|0)` → `c` или пусто.
    PrePlayerAttackEntity = 117,
    /// `сущность HAND|OFF_HAND x y z` → `c` или пусто.
    PlayerInteractAtEntity = 118,
    /// `урон исходный`, стопка → `c`, пусто или новый урон.
    PlayerItemDamage = 119,
    /// пустая строка, стопка.
    PlayerItemBreak = 120,
    /// `задержка ПРИЧИНА` → новая или пусто.
    PlayerExpCooldownChange = 121,
    /// `1|0` → `c` или пусто.
    PlayerToggleFlight = 122,
    /// `1|0` → `c` или пусто.
    EntityToggleGlide = 123,
    /// `HAND|OFF_HAND|-` → `c` или `a` (воскресить).
    EntityResurrect = 124,
    /// `vx vy vz`, стопка → `c` или пусто.
    PlayerRiptide = 125,
    /// `HAND|OFF_HAND фейерверк`, стопка → `c`, `k` (не тратить) или пусто.
    PlayerElytraBoost = 126,
    /// `x y z yaw pitch кровать якорь нет_блока ПРИЧИНА`.
    PlayerPostRespawn = 127,
    /// `x y z ставить_точку` → `c` или пусто.
    PlayerBedLeave = 128,
    /// `ПРИЧИНА x y z yaw forced notify` → `c`, пусто или `x y z yaw forced notify`.
    PlayerSetSpawn = 129,
    /// `тип значение было стало` → `c` или пусто.
    PlayerStatisticIncrement = 130,
    /// `id`, сообщение (JSON|-) → пусто, `n` или `m <json>`.
    PlayerAdvancementDone = 131,
    /// `id`, критерий → `c` или пусто.
    PlayerAdvancementCriterionGrant = 132,
    /// `id notify` → `c` или пусто.
    PlayerRecipeDiscover = 133,
    /// `id всё` → `c`, пусто или новые `id всё`.
    PlayerRecipeBookClick = 134,
    /// `ТИП открыта фильтр`.
    PlayerRecipeBookSettingsChange = 135,
    /// `предмет число остаток` → `c` или пусто.
    PlayerAttemptPickupItem = 136,
    /// `тиков`, стопка.
    PlayerStopUsingItem = 137,
    /// `x y z с_данными откуда куда`, стопка → `c`, пусто или `откуда куда`.
    PlayerPickBlock = 138,
    /// `сущность с_данными откуда куда`, стопка → как у блока.
    PlayerPickEntity = 139,
    /// `сущность` → `c` или пусто.
    PlayerStartSpectatingEntity = 140,
    /// `прежняя_сущность` → `c` или пусто.
    PlayerStopSpectatingEntity = 141,
    /// `сколько ПРИЧИНА` → `c`, пусто или другое.
    EntityRegainHealth = 142,
    /// `x y z` → `c`, пусто или новые `x y z`.
    PlayerVelocity = 143,
    /// `x z` чанка.
    PlayerChunkLoad = 145,
    /// `x z` чанка.
    PlayerChunkUnload = 146,
    /// `размер рецепт ремонт`, результат и матрица → пусто или `i <стопка>`.
    PrepareItemCraft = 150,
    /// `цена имя`, два входа и результат → пусто или `цена`, стопка.
    PrepareAnvil = 151,
    /// пустая строка, три входа и результат → пусто или `i <стопка>`.
    PrepareSmithing = 152,
    /// `слот`, стопка → `c`, пусто или `i <стопка>`.
    InventoryCreative = 153,
    /// `номер` → `c` или пусто.
    TradeSelect = 154,
    /// `x y z предмет число опыт` → новый опыт или пусто.
    FurnaceExtract = 155,
    /// `id`, вход и результат → `c` или пусто.
    PlayerStonecutterRecipeSelect = 156,
    /// `узор`, слоты → `c` или пусто.
    PlayerLoomPatternSelect = 157,
    /// `сущность`, имя (JSON) → `c`, пусто или `1|0`, имя.
    PlayerNameEntity = 159,
    /// `сущность РУКА СЛОТ`, вещь игрока и стойки → `c` или пусто.
    PlayerArmorStandManipulate = 160,
    // --- 170–239: сущности (`EntityEventTable.java`) ---
    // Формат аргумента и ответа — у обработчика того же номера в Java.
    EntityKnockback = 170,
    EntityPushedByEntityAttack = 171,
    MobRegainHealth = 172,
    EntityCombust = 173,
    ExplosionPrime = 174,
    EntityExplode = 175,
    EntityChangeBlock = 176,
    EntitySpawn = 177,
    ItemSpawn = 178,
    ItemDespawn = 179,
    ItemMerge = 180,
    EntityPlace = 181,
    EntityTeleport = 182,
    EntityTame = 183,
    EntityTransform = 184,
    EntityUnleash = 185,
    PlayerLeashEntity = 186,
    PlayerUnleashEntity = 187,
    EntityEnterLoveMode = 188,
    EntityMount = 189,
    EntityDismount = 190,
    EntityAddToWorld = 191,
    EntityRemoveFromWorld = 192,
    EntityRemove = 193,
    PotionSplash = 194,
    LingeringPotionSplash = 195,
    AreaEffectCloudApply = 196,
    WaterBottleSplash = 197,
    FireworkExplode = 198,
    ExpBottle = 199,
    ThrownEgg = 200,
    EntitySpellCast = 201,
    CreeperPower = 202,
    CreeperIgnite = 203,
    EnderDragonChangePhase = 204,
    SheepDyeWool = 205,
    SheepRegrowWool = 206,
    PiglinBarter = 207,
    PigZombieAnger = 208,
    EntityInteract = 209,
    MobShootBow = 210,
    MobPickup = 211,
    EntityDropItem = 212,
    PlayerBucketEntity = 213,
    SpawnerSpawn = 214,
    PreSpawnerSpawn = 215,
    PreCreatureSpawn = 216,
    EntityBreakDoor = 217,
    StriderTemperature = 218,
    EntityMove = 219,
    WitchThrowPotion = 220,
    SkeletonHorseTrap = 221,
    ElderGuardianAppearance = 222,
    WardenAngerChange = 223,
    PufferFishState = 224,
    ShulkerDuplicate = 225,
    MobEquipmentChanged = 226,
    ExperienceOrbMerge = 227,
    TameableDeathMessage = 228,
    // --- 240–309: блоки, мир, транспорт (`WorldEventTable.java`) ---
    // Форматы аргументов и ответов описаны у обработчиков в Java.
    BlockPhysics = 240,
    BlockFade = 241,
    BlockForm = 242,
    BlockSpread = 243,
    BlockGrow = 244,
    MoistureChange = 246,
    FluidLevel = 247,
    BlockFromTo = 248,
    CauldronLevel = 249,
    BlockDamage = 251,
    BlockDamageAbort = 252,
    BlockCanBuild = 253,
    BlockMultiPlace = 254,
    BlockDropItem = 255,
    BlockFertilize = 256,
    StructureGrow = 257,
    NotePlay = 258,
    BellRing = 259,
    TargetHit = 261,
    BlockDestroy = 263,
    BlockBreakBlock = 264,
    SculkBloom = 266,
    BlockReceiveGame = 267,
    GenericGame = 268,
    FurnaceBurn = 270,
    FurnaceSmelt = 271,
    FurnaceStartSmelt = 272,
    Brew = 273,
    BrewingStandFuel = 274,
    CrafterCraft = 275,
    DispenseArmor = 276,
    PreDispense = 277,
    FailedDispense = 278,
    BeaconActivated = 279,
    BeaconDeactivated = 280,
    BeaconEffect = 281,
    VehicleCreate = 285,
    VehicleDamage = 286,
    VehicleDestroy = 287,
    VehicleMove = 288,
    VehicleUpdate = 289,
    HangingPhysics = 292,
    ChunkUnload = 295,
    ChunkPopulate = 296,
    WorldSave = 299,
    TimeSkip = 300,
    PortalCreate = 301,
    LightningWeather = 302,
    MapInitialize = 303,
    SpawnChange = 304,
    Difficulty = 305,
    GameRule = 306,
    SpongeAbsorb = 307,
    HarvestBlock = 308,
    CompostItem = 309,
    FlowerPot = 310,
    ShearBlock = 311,
    /// `PlayerFishEvent`: `состояние РУКА|- опыт крючок пойманное|-` →
    /// `c` или опыт.
    PlayerFish = 312,
    /// `RaidTriggerEvent`: строка рейда → `c`.
    RaidTrigger = 313,
    /// Рейд (уведомление): `WAVE|FINISH|STOP причина|- ` и строка рейда ниже.
    Raid = 314,
    /// `LootGenerateEvent`: `таблица B x y z|токен` и стопки → `c`, пусто или
    /// `i` с новыми стопками.
    LootGenerate = 315,
    /// `HorseJumpEvent`: `токен сила` → `c`.
    HorseJump = 316,
    /// `EntityPortalEnterEvent`: `токен вид x y z` → `c`.
    EntityPortalEnter = 317,
    /// `VillagerCareerChangeEvent`: `токен профессия причина` → `c` или профессия.
    VillagerCareer = 318,
    /// `VillagerAcquireTradeEvent`: `токен` и сделка → `c`, пусто или сделка.
    VillagerAcquireTrade = 319,
    /// `PlayerTradeEvent`: `токен` и сделка → `c` или `uses(1|0) опыт(1|0)`.
    PlayerTrade = 320,
    /// `UnknownCommandEvent`: команда и сообщение JSON → `-`, пусто или JSON.
    UnknownCommand = 321,
    /// Настройка моба плагином до его появления: `метка id вид`.
    SpawnInit = 322,
    /// `EntityPortalEvent`: `токен вид x y z рыскание тангаж мир поиск`.
    EntityPortal = 323,
    /// `EntityTeleportEvent` и `EntityPortalExitEvent` при переходе.
    EntityPortalExit = 324,
    /// `EntityPortalReadyEvent`: `токен вид мир` → пусто, `c` или мир.
    EntityPortalReady = 325,
    /// Сущности ушли в другой мир: `мир id…` (для обёрток плагинов).
    EntityMoved = 326,
    /// `EntityToggleSwimEvent`: `плывёт`.
    EntityToggleSwim = 327,
    /// `EntityPoseChangeEvent`: `поза`.
    EntityPoseChange = 328,
    /// `PlayerTrackEntityEvent`: `токен`.
    PlayerTrackEntity = 329,
    /// `PlayerUntrackEntityEvent`: `токен`.
    PlayerUntrackEntity = 330,
    /// `PlayerClientLoadedWorldEvent`: `по таймеру`.
    PlayerClientLoadedWorld = 331,
    /// `TNTPrimeEvent`: `x y z причина токен x y z` (последние три — или `-`).
    TntPrime = 332,
    /// `WorldBorderBoundsChangeEvent`: `мир было стало тики` → `c` или `стало тики`.
    BorderBoundsChange = 333,
    /// `WorldBorderBoundsChangeFinishEvent`: `мир было стало тики`.
    BorderBoundsFinish = 334,
    /// `WorldBorderCenterChangeEvent`: `мир x z x z` → `c` или `x z`.
    BorderCenterChange = 335,
    /// `WhitelistStateUpdateEvent`: `имя ADDED|REMOVED uuid`.
    WhitelistStateUpdate = 336,
    /// `PlayerLecternPageChangeEvent`: `x y z LEFT|RIGHT было стало` → `c` или страница.
    LecternPageChange = 337,
    /// `PlayerTakeLecternBookEvent`: `x y z`.
    TakeLecternBook = 338,
    /// `PlayerInsertLecternBookEvent`: `x y z`, стопка → `c` или стопка.
    InsertLecternBook = 339,
    /// `PlayerItemFrameChangeEvent`: `токен действие`, стопка → `c` или стопка.
    ItemFrameChange = 340,
    /// `PlayerShieldDisableEvent`: `токен тики` → `c` или тики.
    ShieldDisable = 341,
    /// `PlayerItemCooldownEvent`: `предмет группа тики` → `c` или тики.
    ItemCooldown = 342,
    /// `EntityExhaustionEvent`: `причина расход` → `c` или расход.
    EntityExhaustion = 343,
    /// `FishHookStateChangeEvent`: `токен состояние`.
    FishHookState = 344,
    /// `PlayerPurchaseEvent`: строки сделки торговца плагина → `c` или `1|0 1|0`.
    PlayerPurchase = 345,
    /// `ArrowBodyCountChangeEvent`: `токен было стало сброс` → `c` или число.
    ArrowBodyCountChange = 346,
    /// `EntityCollideWithEntityEvent`: `кого кто` → `c`.
    EntityCollideWithEntity = 347,
    /// `PlayerLaunchProjectileEvent`: `токен снаряда`, предмет → `c` или `k`
    /// (предмет не тратить).
    PlayerLaunchProjectile = 348,
    /// `VehicleBlockCollisionEvent`: `повозка x y z vx vy vz`.
    VehicleBlockCollision = 349,
    /// `VehicleEntityCollisionEvent`: `повозка кто` → `c` (не толкать) и `p`
    /// (не подбирать).
    VehicleEntityCollision = 350,
    /// `EntitiesUnloadEvent`: строки `x z токен…`.
    EntitiesUnload = 351,
    /// `BrewingStartEvent`: `x y z срок` и ингредиент → `осталось весь срок`.
    BrewingStart = 352,
    /// `ExperienceOrbMergeEvent`: `куда что` → `c`.
    OrbMerge = 353,
    /// `AsyncPlayerSpawnLocationEvent`: `мир x y z yaw pitch новичок` → то же место.
    InitialSpawn = 354,

    // --- 360–399: поведение мобов (`MobEventTable.java`, `play/mob_events.rs`) ---
    // Форматы аргументов и ответов — у обработчиков того же номера в Java.
    EntityDye = 360,
    EntityToggleSit = 361,
    ToggleAgeLock = 362,
    FertilizeEgg = 363,
    TurtleGoHome = 364,
    TurtleStartDigging = 365,
    TurtleLayEgg = 366,
    EntityJump = 367,
    EntityPathfind = 368,
    SlimeWander = 369,
    SlimeSwim = 370,
    SlimeTarget = 371,
    SlimeChangeDirection = 372,
    WitchReadyPotion = 373,
    WitchConsumePotion = 374,
    EntityConstruct = 375,
    DragonEggForm = 376,
    EntityZap = 380,
    DragonFlame = 381,
    EntityIgnite = 383,
    EntityEffectTick = 384,
    EntityEnterBlock = 386,
    TeleportEndGateway = 387,
    TransportValidate = 388,
    SmashAttack = 390,
    SpinAttack = 391,
    EntityLunge = 392,
    LoadCrossbow = 393,
    SulfurSwallow = 395,
    // Мелкие механики (`SmallEventTable.java`).
    BatToggleSleep = 396,
    BellResonate = 398,
    BellRevealRaider = 399,
    EndermanAttackPlayer = 400,
    EndermanEscape = 401,
    DragonShootFireball = 402,
    DragonFireballHit = 403,
    MobItemDamage = 404,
    BlockLockCheck = 406,
    BlockShearEntity = 407,
    HopperInventorySearch = 408,
    PlayerNaturallySpawn = 410,

    // --- 420–459: соединение, чат, действия игрока (`ConnectionEvents.java`) ---
    /// `AsyncPlayerSendSuggestionsEvent`: `начало длина\nбуфер\nвариант…` →
    /// пусто, `c` или `начало длина\nвариант…`.
    SendSuggestions = 420,
    /// `PlayerSignCommandPreprocessEvent`: `x y z FRONT|BACK\nкоманда` → `c` или `m <команда>`.
    SignCommand = 421,
    /// `AsyncChatCommandDecorateEvent`: текст → пусто или JSON.
    CommandDecorate = 422,
    /// `ItemCraftedEvent`: `\nстопка`.
    ItemCrafted = 423,
    /// `ClientTickEndEvent`.
    ClientTickEnd = 424,
    /// `PlayerFailMoveEvent`: `откуда куда` → `<разрешить> <писать>`.
    FailMove = 425,
    /// `PlayerUseUnknownEntityEvent`: `id атака рука x y z`.
    UseUnknownEntity = 426,
    /// `PlayerBedFailEnterEvent`: `ПРИЧИНА x y z взрыв\nсообщение` → `c` или `взрыв\nсообщение`.
    BedFail = 427,
    /// `PlayerChangeBeaconEffectEvent`: `x y z первичный вторичный`.
    BeaconChange = 428,
    /// `PlayerMapFilledEvent`: `\nбыла\nстала` → пусто или новая стопка.
    MapFilled = 429,
    /// `PlayerSwapWithEquipmentSlotEvent`: `СЛОТ\nв руке\nв слоте` → `c`.
    SwapEquipment = 430,
    /// `PlayerReadyArrowEvent`: `\nоружие\nстрела` → `c`.
    ReadyArrow = 431,
    /// `PlayerAttackEntityCooldownResetEvent`: `цель заряд` → `c`.
    CooldownReset = 432,
    /// `PlayerBundleItemSelectEvent`: `слот прежний новый размер\nмешок\nбыл\nстал`.
    BundleSelect = 434,
    /// `AnvilDamagedEvent`: `СОСТОЯНИЕ\nданные блока` → `c` или `s СОСТОЯНИЕ`.
    AnvilDamaged = 435,
    /// `BlockBreakProgressUpdateEvent`: `x y z доля ломающий`.
    BreakProgress = 436,
    /// `ServerResourcesReloadedEvent`: причина.
    ResourcesReloaded = 437,
    /// `PlayerHandshakeEvent`: `ip\nхост` → пусто, `f <json>` или `s <ip|-> <uuid|->\nсвойства…`.
    Handshake = 438,
    /// `RemoteServerCommandEvent`: `ip порт\nкоманда` → `c`, `m <команда>` или пусто.
    RemoteServerCommand = 440,
    /// Не событие: команда плагина от имени RCON. `ip порт\nкоманда` →
    /// `0` — такой нет, иначе `1` и всё, что она ответила.
    RemoteCommand = 441,
    /// Список плагинов и `GS4QueryEvent`: `FULL|BASIC ip игроков мест порт`,
    /// строки motd, версия, мир, адрес, имена через пробел → те же поля ответа.
    Query = 442,
    /// `TrialSpawnerSpawnEvent`: `токен x y z` → `c`.
    TrialSpawnerSpawn = 445,
    /// `VaultChangeStateEvent`: `x y z uuid|- было станет` → `c`.
    VaultChangeState = 446,
    /// `VaultDisplayItemEvent`: `x y z`, ниже стопка → `c` или `i` со стопкой.
    VaultDisplayItem = 447,
    /// `BlockDispenseLootEvent`: `x y z uuid|- таблица`, ниже стопки → `c`
    /// или `i` со стопками.
    BlockDispenseLoot = 448,
    /// Фаза configuration. Аргумент всех: `имя ip порт хост порт перенесён
    /// язык обзор скин рука фильтр список\nbrand\nсвойства`, ниже — своё.
    /// `PlayerConnectionInitialConfigureEvent`.
    InitialConfigure = 460,
    /// `AsyncPlayerConnectionConfigureEvent` (вне потока плагинов).
    AsyncConfigure = 461,
    /// `PlayerLinksSendEvent`: ниже ссылки → `=` и ссылки.
    LinksSend = 462,
    /// `PlayerCodeOfConductSendEvent`: ниже текст → `=` и текст.
    CodeOfConductSend = 463,
    /// `PlayerConnectionReconfigureEvent`.
    Reconfigure = 464,
    /// `PlayerCustomClickEvent` в configuration: id и SNBT.
    ConfigurationClick = 465,
    /// Ответ на `cookie_request`: ключ и hex (`-` — нет).
    ConfigurationCookie = 466,
    /// Соединение вышло из configuration (без аргумента).
    ConfigurationClosed = 467,
    /// Ответ клиента о ресурс-паке в configuration: `пак действие`.
    ConfigurationPack = 468,
    /// Ответ клиента на `Player.retrieveCookie`: `ключ hex|-`.
    CookieResponse = 500,
    /// `EntityInsideBlockEvent`: `<сущность> x y z` -> `c` или пусто.
    EntityInsideBlock = 501,
    /// `StructuresLocateEvent`: `x y z <структура>` -> пусто, `c`, `f x y z` или `s имена`.
    StructuresLocate = 502,
    /// `PrepareHopperTransferEvent`: два контейнера и кто начал -> маска запрещённых слотов.
    HopperPrepare = 503,
}

#[chunkwake_units::own_unit]
impl Event {
    /// Слово и бит в маске слушателей: события 0–61 — слово 0
    /// (`4 << n`, младшие биты — `LISTEN_*`), дальше по 64 события на слово
    /// (`1 << ((n - 62) % 64)`). Раскладка та же в `EventTable.java`.
    pub fn listener_bit(self) -> (usize, u64) {
        let n = self as u32;
        if n < 62 {
            (0, 4 << n)
        } else {
            let n = n - 62;
            (1 + (n / 64) as usize, 1 << (n % 64))
        }
    }
}

/// Стопки из строк `item count` (имена неизвестных предметов пропускаются).
pub fn parse_stacks<'a>(
    lines: impl Iterator<Item = &'a str>,
    item_id: impl Fn(&str) -> Option<i32>,
) -> Vec<Stack> {
    lines
        .filter_map(|l| crate::stack_nbt::from_line(l, &item_id))
        .collect()
}

/// `Damageable.damage(amount, source)`: `P uuid имя`, `M uuid вид` или `E id вид`.
/// Причина — как в `CraftLivingEntity.damage`: удар игрока, моба или общая.
/// Перед виновником может стоять `S тип` — урон с готовым `DamageSource`.
pub fn api_blame<'a>(
    f: &mut impl Iterator<Item = &'a str>,
) -> (crate::survival::Cause, crate::survival::Blame) {
    use crate::survival::{Blame, Cause, intern_name};
    let mut first = f.next();
    let mut typed = None;
    if first == Some("S") {
        typed = f.next();
        first = f.next();
    }
    let blamed = match (first, f.next(), f.next()) {
        (Some(kind), Some(id), Some(name)) => {
            let owner = || Blame::owner(id.parse::<uuid::Uuid>().ok().map(|u| u.as_u128()));
            match kind {
                "P" => (Cause::Player(intern_name(name)), owner()),
                "M" => (Cause::Mob(intern_name(name)), owner()),
                _ => (
                    Cause::Generic,
                    id.parse()
                        .map_or(Blame::NONE, |id| Blame::NONE.via(id, intern_name(name))),
                ),
            }
        }
        _ => (Cause::Generic, Blame::NONE),
    };
    let Some(typed) = typed else {
        return blamed;
    };
    let cause = match (typed, blamed.0) {
        ("minecraft:player_attack", by @ Cause::Player(_))
        | ("minecraft:mob_attack", by @ Cause::Mob(_)) => by,
        ("minecraft:arrow", Cause::Mob(kind)) => Cause::MobArrow(kind),
        ("minecraft:player_attack", _) => Cause::Typed("minecraft:player_attack"),
        _ => Cause::from_damage_type(typed),
    };
    (cause, blamed.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_damage_keeps_the_source_type() {
        use crate::survival::{Blame, Cause};
        let ask = |line: &str| api_blame(&mut line.split(' '));
        assert_eq!(ask(""), (Cause::Generic, Blame::NONE));
        assert_eq!(
            ask("S minecraft:thorns"),
            (Cause::Typed("minecraft:thorns"), Blame::NONE)
        );
        let u = "00000000-0000-0000-0000-000000000007";
        assert_eq!(
            ask(&format!("S minecraft:mob_attack M {u} minecraft:zombie")),
            (Cause::Mob("minecraft:zombie"), Blame::by(7))
        );
        assert_eq!(
            ask(&format!("S minecraft:magic P {u} Bob")),
            (Cause::Magic, Blame::by(7))
        );
        assert_eq!(
            ask("S minecraft:mob_attack").0.damage_type(),
            "minecraft:mob_attack"
        );
    }

    #[test]
    fn listener_bits_split_into_two_words() {
        // Младшие два бита первого слова — `LISTEN_JOIN`/`LISTEN_QUIT`.
        assert_eq!(Event::Damage.listener_bit(), (0, 4 << 1));
        assert_eq!(Event::Burn.listener_bit(), (0, 1 << 63));
        assert_eq!(Event::ProjectileLaunch.listener_bit(), (1, 1));
        assert_eq!(Event::VillagerReplenish.listener_bit(), (1, 1 << 10));
        assert_eq!(Event::PhantomPreSpawn.listener_bit(), (1, 1 << 11));
        assert_eq!(Event::PlayerJump.listener_bit(), (1, 1 << 38));
    }

    fn ids(name: &str) -> Option<i32> {
        match name {
            "minecraft:stone" => Some(1),
            "minecraft:bread" => Some(2),
            _ => None,
        }
    }

    #[test]
    fn var_control_updates_the_mirror() {
        let mut x = Extra::default();
        for line in [
            "var fire 100",
            "var air -5",
            "var glowing 1",
            "var invulnerable 1",
            "var glowing 0",
        ] {
            let Some(Control::Var(var, v)) = Control::parse_t(line, ids) else {
                panic!("{line}");
            };
            var.apply(&mut x, v);
        }
        assert_eq!((x.fire_ticks, x.air, x.flags), (100, -5, 1));
        assert!(Control::parse_t("var nothing 1", ids).is_none());
    }

    #[test]
    fn round_coordinates_do_not_collide() {
        use std::hash::Hasher;
        // Круглые координаты: у таких `f64` младшие биты нулевые.
        let mut seen = std::collections::HashSet::new();
        for x in -400..400 {
            for z in -400..400 {
                let mut h = Fold(1);
                for v in [f64::from(x) * 16.0, 64.0, f64::from(z) * 16.0] {
                    h.write_u64(v.to_bits());
                }
                assert!(seen.insert(h.finish()), "{x} {z}");
            }
        }
    }

    #[test]
    fn slot_mapping_matches_inventory_menu() {
        assert_eq!(bukkit_to_window(0), Some(36));
        assert_eq!(bukkit_to_window(8), Some(44));
        assert_eq!(bukkit_to_window(9), Some(9));
        assert_eq!(bukkit_to_window(35), Some(35));
        // Ботинки (36) → слот 8, шлем (39) → 5.
        assert_eq!(bukkit_to_window(36), Some(8));
        assert_eq!(bukkit_to_window(39), Some(5));
        assert_eq!(bukkit_to_window(40), Some(OFFHAND));
        assert_eq!(bukkit_to_window(41), None);
    }

    #[test]
    fn render_and_control() {
        let mut live = Live {
            health: 20.0,
            food: 20,
            saturation: 5.0,
            exhaustion: 0.0,
            game_mode: 0,
            selected: 0,
            slots: [None; SLOTS],
            pos: [1.0, 64.0, -2.5],
            yaw: 90.0,
            pitch: 0.0,
            effects: Vec::new(),
            xp: Default::default(),
            sneaking: false,
            sprinting: false,
            dimension: crate::dimension::Dimension::Overworld,
            last_hurt_by: None,
            last_hurt_by_at: 0,
            last_hurt: None,
            extra: Default::default(),
        };
        let c = Control::parse_t("slot 0 minecraft:bread 3", ids).unwrap();
        assert_eq!(
            c,
            Control::Slot(
                36,
                Some(Stack {
                    item: 2,
                    count: 3,
                    damage: 0,
                    extra: 0
                })
            )
        );
        c.apply(&mut live);
        Control::parse_t("health 7.5", ids)
            .unwrap()
            .apply(&mut live);
        let text = live.render(
            |id| match id {
                2 => Some("minecraft:bread"),
                _ => None,
            },
            |_| None,
        );
        // Эффекты: наложить в зеркало, снять все.
        Control::parse_t("effect minecraft:haste 1 200 0", ids)
            .unwrap()
            .apply(&mut live);
        assert_eq!(
            live.effects,
            vec![crate::survival::Effect {
                id: 2,
                amplifier: 1,
                duration: 200,
                ambient: false,
                particles: false,
                show_icon: true,
                age: 0,
            }]
        );
        assert!(
            live.render(
                |id| match id {
                    2 => Some("minecraft:bread"),
                    _ => None,
                },
                |_| Some("minecraft:haste")
            )
            .ends_with(
                "
e minecraft:haste 1 200 0 0 1"
            )
        );
        Control::parse_t("uneffect *", ids)
            .unwrap()
            .apply(&mut live);
        assert!(live.effects.is_empty());
        assert_eq!(Control::parse_t("effect minecraft:nope 0 20", ids), None);
        let mut lines = text.lines();
        assert_eq!(
            lines.next(),
            Some(
                "7.5 20 5 0 0 0 1 64 -2.5 90 0 0 0 0 0 minecraft:overworld \
                 1 0 300 0 0 0 0 0 0 -1 0,0,0 10 0 0 0 20 0 0 0"
            ),
            "первая строка: присед (0/1), ключ измерения, затем поля `Extra`"
        );
        assert_eq!(lines.next(), Some("minecraft:bread 3"));
        assert_eq!(text.lines().count(), 1 + BUKKIT_SLOTS);
        assert_eq!(
            Control::parse_t("slot 3 -", ids),
            Some(Control::Slot(39, None))
        );
        // Курсор: строка появляется только с предметом и снова исчезает.
        Control::parse_t("cursor minecraft:bread 2", ids)
            .unwrap()
            .apply(&mut live);
        let text = |l: &Live| l.render(|id| (id == 2).then_some("minecraft:bread"), |_| None);
        assert!(text(&live).ends_with("\nc minecraft:bread 2"));
        let held = live.fingerprint();
        Control::parse_t("cursor -", ids).unwrap().apply(&mut live);
        assert!(!text(&live).contains("\nc "));
        assert_ne!(held, live.fingerprint());
        assert_eq!(Control::parse_t("mode 9", ids), None);
        assert_eq!(
            Control::parse_t("tp 1 2.5 3 90 -10", ids),
            Some(Control::Teleport([1.0, 2.5, 3.0], 90.0, -10.0))
        );
        assert_eq!(Control::parse_t("tp 1 NaN 3 0 0", ids), None);
        assert_eq!(Control::parse_t("slot 0 minecraft:nope 1", ids), None);
    }

    #[test]
    fn stacks_from_lines() {
        let s = parse_stacks("minecraft:stone 5\nbad\nminecraft:nope 1\n".lines(), ids);
        assert_eq!(
            s,
            vec![Stack {
                item: 1,
                count: 5,
                damage: 0,
                extra: 0
            }]
        );
    }
}
