//! Инвентарь игрока и выживание: здоровье, урон от падения и пустоты, смерть.
//! Логика без сети: сессия применяет результат и шлёт пакеты.

use chunkwake_data::tools::Tool;
use chunkwake_protocol::inventory::{Slot, Stack};
use std::collections::HashMap;

/// Слоты окна инвентаря игрока: 0 — результат крафта, 1–4 — сетка, 5–8 — броня,
/// 9–35 — основной, 36–44 — хотбар, 45 — вторая рука.
pub const SLOTS: usize = 46;
pub const HOTBAR: usize = 36;
/// Слот шлема в окне инвентаря игрока.
/// `PlayerEnderChestContainer.SLOTS`.
pub const ENDER_SLOTS: usize = 27;

pub const HEAD: usize = 5;
/// Нагрудник: элитры носят здесь.
pub const CHEST: usize = 6;
pub const LEGS: usize = 7;
pub const FEET: usize = 8;
pub const OFFHAND: usize = 45;
const MAIN: usize = 9;

#[derive(Clone, Debug)]
pub struct Inventory {
    pub slots: [Slot; SLOTS],
    pub carried: Slot,
    /// Выбранная ячейка хотбара 0..9.
    pub selected: usize,
    /// `stateId` окна: растёт при каждом изменении со стороны сервера.
    pub state: i32,
    /// Перетаскивание по слотам (между пакетами клика).
    pub drag: crate::click::Drag,
}

impl Default for Inventory {
    fn default() -> Self {
        Self {
            slots: [None; SLOTS],
            carried: None,
            selected: 0,
            state: 0,
            drag: Default::default(),
        }
    }
}

#[chunkwake_units::own_unit]
impl Inventory {
    pub fn held_slot(&self) -> usize {
        HOTBAR + self.selected
    }

    pub fn held(&self) -> Slot {
        self.slots[self.held_slot()]
    }

    /// Средняя кнопка: выбрать такой предмет или, в креативе, положить один в руку.
    /// `None` — предмета нет и создавать его не нужно. Пустой список — сменилась только ячейка.
    pub fn pick(&mut self, item: i32, creative: bool) -> Option<Vec<usize>> {
        self.pick_stack(Stack::new(item, 1), creative)
    }

    /// `tryPickItem`: такой же предмет (с компонентами и износом) в поясе
    /// выбирается, из рюкзака переходит в руку, а нет его — в креативе
    /// появляется в поясе.
    pub fn pick_stack(&mut self, mut wanted: Stack, creative: bool) -> Option<Vec<usize>> {
        wanted.count = wanted.count.max(1);
        let same =
            Self::storage_order().find(|&i| self.slots[i].is_some_and(|s| s.same_kind(&wanted)));
        match same {
            Some(i) if i >= HOTBAR => {
                self.selected = i - HOTBAR;
                Some(Vec::new())
            }
            Some(i) => {
                self.selected = self.suitable_slot();
                let held = self.held_slot();
                self.slots.swap(i, held);
                Some(vec![i, held])
            }
            None if creative => {
                self.selected = self.suitable_slot();
                let held = self.held_slot();
                let mut changed = vec![held];
                if let Some(old) = self.slots[held]
                    && let Some(free) = Self::storage_order().find(|&i| self.slots[i].is_none())
                {
                    self.slots[free] = Some(old);
                    changed.push(free);
                }
                self.slots[held] = Some(wanted);
                Some(changed)
            }
            None => None,
        }
    }

    /// `Inventory.getSuitableHotbarSlot`: от выбранной ячейки по кругу первая
    /// пустая, затем первая без чар.
    fn suitable_slot(&self) -> usize {
        let around = || (0..9).map(|i| (self.selected + i) % 9);
        let plain = |i: &usize| {
            self.slots[HOTBAR + i].is_none_or(|s| {
                s.extra == 0
                    || chunkwake_protocol::components::get(s.extra)
                        .enchantments
                        .is_empty()
            })
        };
        around()
            .find(|i| self.slots[HOTBAR + i].is_none())
            .or_else(|| around().find(plain))
            .unwrap_or(self.selected)
    }

    /// Порядок заполнения как в ванилле: хотбар, затем основной инвентарь.
    pub fn storage_order() -> impl Iterator<Item = usize> {
        (HOTBAR..HOTBAR + 9).chain(MAIN..HOTBAR)
    }

    /// Кладёт предметы: сначала доливает такие же стопки, потом в пустые
    /// слоты. Возвращает изменённые слоты; не влезшее теряется.
    /// Кладёт предметы в инвентарь: изменённые слоты и сколько не влезло.
    pub fn add(&mut self, item: i32, mut count: i32, max_stack: i32) -> (Vec<usize>, i32) {
        let mut changed = Vec::new();
        for i in Self::storage_order() {
            if count == 0 {
                break;
            }
            if let Some(s) = &mut self.slots[i]
                && s.item == item
                && s.damage == 0
                && s.extra == 0
                && s.count < max_stack
            {
                let n = count.min(max_stack - s.count);
                s.count += n;
                count -= n;
                changed.push(i);
            }
        }
        for i in Self::storage_order() {
            if count == 0 {
                break;
            }
            if self.slots[i].is_none() {
                let n = count.min(max_stack);
                self.slots[i] = Some(Stack {
                    item,
                    count: n,
                    damage: 0,
                    extra: 0,
                });
                count -= n;
                changed.push(i);
            }
        }
        (changed, count)
    }

    /// Как [`add`], но стопки с износом или компонентами сливаются только с такими же.
    pub fn add_components(
        &mut self,
        item: i32,
        mut count: i32,
        max_stack: i32,
        extra: u32,
        damage: i32,
    ) -> (Vec<usize>, i32) {
        if extra == 0 && damage == 0 {
            return self.add(item, count, max_stack);
        }
        let max_stack = max_stack.max(1);
        let mut changed = Vec::new();
        for i in Self::storage_order() {
            if count == 0 {
                break;
            }
            if let Some(stack) = &mut self.slots[i]
                && stack.item == item
                && stack.damage == damage
                && stack.extra == extra
                && stack.count < max_stack
            {
                let n = count.min(max_stack - stack.count);
                stack.count += n;
                count -= n;
                changed.push(i);
            }
        }
        for i in Self::storage_order() {
            if count == 0 {
                break;
            }
            if self.slots[i].is_none() {
                let n = count.min(max_stack);
                self.slots[i] = Some(Stack {
                    item,
                    count: n,
                    damage,
                    extra,
                });
                count -= n;
                changed.push(i);
            }
        }
        (changed, count)
    }

    /// Снимает стопки, прошедшие фильтр `/clear`, из слотов и курсора.
    pub fn take_selected(&mut self, wanted: &dyn Fn(&Stack) -> bool, max: i32) -> i32 {
        // Слот 0 — результат крафта 2×2: ваниль считает только сетку.
        let from_slots = take_selected_slots(&mut self.slots[1..], wanted, max);
        let left = max.max(0) - from_slots;
        from_slots + take_selected_slots(std::slice::from_mut(&mut self.carried), wanted, left)
    }

    /// Кладёт стопку как есть (с износом и компонентами): такая — только в пустой слот.
    /// Возвращает не влезшее.
    pub fn add_stack(&mut self, s: Stack, max_stack: i32) -> Option<Stack> {
        let max_stack = chunkwake_protocol::components::max_stack(s.extra, max_stack);
        if s.damage == 0 && s.extra == 0 {
            let (_, left) = self.add(s.item, s.count, max_stack);
            return (left > 0).then_some(Stack { count: left, ..s });
        }
        match Self::storage_order().find(|&i| self.slots[i].is_none()) {
            Some(i) => {
                self.slots[i] = Some(s);
                None
            }
            None => Some(s),
        }
    }

    /// Тратит один предмет из слота; `false` — слот пуст.
    pub fn consume_at(&mut self, slot: usize) -> bool {
        let Some(s) = self.slots.get_mut(slot).and_then(|s| s.as_mut()) else {
            return false;
        };
        s.count -= 1;
        if s.count <= 0 {
            self.slots[slot] = None;
        }
        true
    }

    /// Снимает до `max` штук `item` (`None` — любые) из слотов и курсора.
    pub fn take_matching(&mut self, item: Option<i32>, max: i32) -> i32 {
        let mut left = max.max(0);
        let from_slots = take_slots(&mut self.slots, item, left);
        left -= from_slots;
        from_slots + take_slots(std::slice::from_mut(&mut self.carried), item, left)
    }

    /// Тратит один предмет из руки; `false` — рука пуста.
    pub fn consume_held(&mut self) -> bool {
        let slot = &mut self.slots[HOTBAR + self.selected];
        match slot {
            Some(s) => {
                s.count -= 1;
                if s.count <= 0 {
                    *slot = None;
                }
                true
            }
            None => false,
        }
    }

    pub fn set(&mut self, slot: i16, stack: Slot) -> bool {
        if (0..SLOTS as i16).contains(&slot) {
            self.slots[slot as usize] = stack;
            true
        } else {
            false
        }
    }

    pub fn next_state(&mut self) -> i32 {
        self.state = (self.state + 1) & 0x7fff;
        self.state
    }
}

pub const MAX_HEALTH: f32 = 20.0;
pub const MAX_FOOD: i32 = 20;
pub const START_SATURATION: f32 = 5.0;
/// `Attributes.MAX_ABSORPTION`: предел жёлтых сердец.
pub const MAX_ABSORPTION: f32 = 2048.0;

/// Ниже этой глубины под миром — урон пустотой.
pub const VOID_DEPTH: f64 = 64.0;
pub const VOID_DAMAGE: f32 = 4.0;
/// Урон пустотой — не чаще раза в 10 тиков.
pub const VOID_INTERVAL_TICKS: u64 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    Fall,
    Void,
    Starve,
    /// Смерть без урона (`Player.setHealth(0)` плагином).
    Generic,
    /// Отравление (`minecraft:magic`, здоровье не падает до нуля).
    Poison,
    /// Иссушение (`minecraft:wither`).
    Wither,
    /// Мгновенный урон (`minecraft:magic`).
    Magic,
    /// Стрела (`minecraft:arrow`).
    Arrow,
    Explosion,
    /// Якорь возрождения или кровать не в том измерении
    /// (`minecraft:bad_respawn_point`).
    BadRespawnPoint,
    Fire,
    Lava,
    Drown,
    Cactus,
    Berry,
    Freeze,
    Magma,
    Campfire,
    /// За границей мира (`minecraft:outside_border`).
    OutsideBorder,
    /// Удар моба (`minecraft:mob_attack`); внутри — ключ вида (`minecraft:zombie`).
    Mob(&'static str),
    /// Стрела моба (`minecraft:arrow` с владельцем): внутри — ключ вида стрелка.
    MobArrow(&'static str),
    /// Взрыв моба (`minecraft:player_explosion`): внутри — ключ вида (крипер).
    MobExplosion(&'static str),
    /// Удар игрока (`minecraft:player_attack`): имя атакующего.
    Player(&'static str),
    /// Звуковой удар стража (minecraft:sonic_boom): имя источника.
    SonicBoom(&'static str),
    /// Взрыв фейерверка (`minecraft:fireworks`): имя другого игрока, если
    /// ракета была его; у своей ракеты `None` (`death.attack.fireworks`).
    Fireworks(Option<&'static str>),
    /// Огненный шар раздатчика (`minecraft:unattributed_fireball`).
    Fireball,
    /// Ветряной заряд (`minecraft:wind_charge`): имя владельца, если был.
    WindCharge(Option<&'static str>),
    /// Давка (`minecraft:cramming`): слишком много толкаемых сущностей в хитбоксе.
    Cramming,
    /// Песок, гравий и блоки плагинов (`minecraft:falling_block`).
    FallingBlock,
    /// Наковальня (`minecraft:falling_anvil`).
    FallingAnvil,
    /// Сталактит (`minecraft:falling_stalactite`).
    FallingStalactite,
    /// Остальные типы реестра `damage_type`: полный ключ.
    Typed(&'static str),
}

/// Имя игрока для `death.attack.player`: одна аллокация на имя.
pub fn intern_name(name: &str) -> &'static str {
    static NAMES: std::sync::OnceLock<std::sync::Mutex<HashMap<String, &'static str>>> =
        std::sync::OnceLock::new();
    let names = NAMES.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    let mut names = names.lock().unwrap();
    if let Some(&s) = names.get(name) {
        return s;
    }
    let s: &'static str = Box::leak(name.to_owned().into_boxed_str());
    names.insert(name.to_owned(), s);
    s
}

/// Тег `#no_knockback`: такой урон не толкает и не кренит камеру.
pub fn no_knockback(kind: &str) -> bool {
    matches!(
        kind.strip_prefix("minecraft:").unwrap_or(kind),
        "explosion"
            | "player_explosion"
            | "bad_respawn_point"
            | "in_fire"
            | "lightning_bolt"
            | "on_fire"
            | "lava"
            | "hot_floor"
            | "sulfur_cube_hot"
            | "in_wall"
            | "cramming"
            | "drown"
            | "starve"
            | "cactus"
            | "fall"
            | "ender_pearl"
            | "fly_into_wall"
            | "out_of_world"
            | "generic"
            | "magic"
            | "wither"
            | "dragon_breath"
            | "dry_out"
            | "sweet_berry_bush"
            | "freeze"
            | "stalagmite"
            | "outside_border"
            | "generic_kill"
            | "campfire"
            | "spear"
    )
}

/// Виновник урона (`DamageSource.getEntity` и `getDirectEntity`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Blame {
    /// UUID игрока или моба, который отвечает за урон.
    pub by: Option<u128>,
    /// Сущность, которая задела цель сама (снаряд, динамит), если это не `by`.
    pub direct: Option<(i32, &'static str)>,
    pub crit: bool,
    /// Разящий удар (`ENTITY_SWEEP_ATTACK`).
    pub sweep: bool,
    /// Урон плагина (`damage(amount, source)`): чары после удара не срабатывают.
    pub quiet: bool,
    /// Полёт снаряда: куда он толкнёт (`dealDefaultKnockback`).
    pub flight: Option<Flight>,
}

/// Снаряд толкает по своему полёту (`calculateHorizontalHurtKnockbackDirection`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    pub dir: [f64; 2],
    /// Уровень «Откидывания» лука.
    pub punch: i32,
    /// Чем звучит удар по телу (`AbstractArrow.soundEvent`).
    pub sound: Option<&'static str>,
}

#[chunkwake_units::own_unit]
impl Flight {
    /// Скорость раненого: 0.4 по полёту, «Откидывание» — ещё 0.6 за уровень
    /// (`AbstractArrow.doKnockback`). `yields` — доля после устойчивости.
    pub fn push(self, yields: f64, on_ground: bool) -> Option<[f64; 3]> {
        let len = self.dir[0].hypot(self.dir[1]);
        let yields = yields.clamp(0.0, 1.0);
        if len < 1.0e-6 || yields <= 0.0 {
            return None;
        }
        let punch = f64::from(self.punch);
        let power = (0.4 + punch * 0.6) * yields;
        let lift = if on_ground { 0.4 * yields } else { 0.0 };
        let kick = if self.punch > 0 { 0.1 } else { 0.0 };
        Some([
            self.dir[0] / len * power,
            lift + kick,
            self.dir[1] / len * power,
        ])
    }
}

#[chunkwake_units::own_unit]
impl Blame {
    pub const NONE: Self = Self {
        by: None,
        direct: None,
        crit: false,
        sweep: false,
        quiet: false,
        flight: None,
    };

    pub fn by(uuid: u128) -> Self {
        Self {
            by: Some(uuid),
            ..Self::NONE
        }
    }

    pub fn owner(uuid: Option<u128>) -> Self {
        Self {
            by: uuid,
            ..Self::NONE
        }
    }

    pub fn via(self, id: i32, name: &'static str) -> Self {
        Self {
            direct: Some((id, name)),
            ..self
        }
    }
}

#[chunkwake_units::own_unit]
impl Cause {
    /// Тип урона из `/damage … <type>`: остальные — по ключу реестра.
    pub fn from_damage_type(name: &str) -> Self {
        match name.strip_prefix("minecraft:").unwrap_or(name) {
            "fall" => Cause::Fall,
            "out_of_world" => Cause::Void,
            "starve" => Cause::Starve,
            "magic" => Cause::Magic,
            "wither" => Cause::Wither,
            "arrow" => Cause::Arrow,
            "explosion" => Cause::Explosion,
            "bad_respawn_point" => Cause::BadRespawnPoint,
            "on_fire" => Cause::Fire,
            "lava" => Cause::Lava,
            "drown" => Cause::Drown,
            "cactus" => Cause::Cactus,
            "sweet_berry_bush" => Cause::Berry,
            "freeze" => Cause::Freeze,
            "hot_floor" => Cause::Magma,
            "campfire" => Cause::Campfire,
            "outside_border" => Cause::OutsideBorder,
            "cramming" => Cause::Cramming,
            "falling_block" => Cause::FallingBlock,
            "falling_anvil" => Cause::FallingAnvil,
            "falling_stalactite" => Cause::FallingStalactite,
            "" | "generic" | "player_attack" => Cause::Generic,
            other => Cause::Typed(intern_name(&format!("minecraft:{other}"))),
        }
    }

    /// Ключ сообщения о смерти и тип урона в реестре `damage_type`.
    pub fn death_key(self) -> &'static str {
        match self {
            Cause::Fall => "death.attack.fall",
            Cause::Void => "death.attack.outOfWorld",
            Cause::Starve => "death.attack.starve",
            Cause::Generic => "death.attack.generic",
            Cause::Poison | Cause::Magic => "death.attack.magic",
            Cause::Wither => "death.attack.wither",
            Cause::Arrow => "death.attack.arrow",
            Cause::Explosion => "death.attack.explosion",
            Cause::BadRespawnPoint => "death.attack.badRespawnPoint.message",
            Cause::Fire => "death.attack.onFire",
            Cause::Lava => "death.attack.lava",
            Cause::Drown => "death.attack.drown",
            Cause::Cactus => "death.attack.cactus",
            Cause::Berry => "death.attack.sweetBerryBush",
            Cause::Freeze => "death.attack.freeze",
            Cause::Magma => "death.attack.hotFloor",
            Cause::Campfire => "death.attack.inFire",
            Cause::OutsideBorder => "death.attack.outsideBorder",
            Cause::Mob(_) => "death.attack.mob",
            Cause::MobArrow(_) => "death.attack.arrow",
            Cause::MobExplosion(_) => "death.attack.explosion.player",
            Cause::Player(_) => "death.attack.player",
            Cause::SonicBoom(_) => "death.attack.sonic_boom",
            Cause::Fireworks(Some(_)) => "death.attack.fireworks.player",
            Cause::Fireworks(None) => "death.attack.fireworks",
            Cause::Fireball => "death.attack.onFire",
            Cause::WindCharge(Some(_)) => "death.attack.mob",
            Cause::WindCharge(None) => "death.attack.generic",
            Cause::Cramming => "death.attack.cramming",
            Cause::FallingBlock => "death.attack.fallingBlock",
            Cause::FallingAnvil => "death.attack.anvil",
            Cause::FallingStalactite => "death.attack.fallingStalactite",
            Cause::Typed(key) => typed_message(key),
        }
    }

    /// `EntityDamageEvent.DamageCause` Bukkit.
    pub fn bukkit(self) -> &'static str {
        match self {
            Cause::Fall => "FALL",
            Cause::Void => "VOID",
            Cause::Starve => "STARVATION",
            Cause::Generic => "CUSTOM",
            Cause::Poison => "POISON",
            Cause::Wither => "WITHER",
            Cause::Magic => "MAGIC",
            Cause::Arrow => "PROJECTILE",
            Cause::Explosion | Cause::BadRespawnPoint => "BLOCK_EXPLOSION",
            Cause::Fire => "FIRE_TICK",
            Cause::Lava => "LAVA",
            Cause::Drown => "DROWNING",
            Cause::Cactus => "CONTACT",
            Cause::Berry => "CONTACT",
            Cause::Freeze => "FREEZE",
            Cause::Magma => "HOT_FLOOR",
            Cause::Campfire => "CAMPFIRE",
            Cause::OutsideBorder => "WORLD_BORDER",
            Cause::Mob(_) => "ENTITY_ATTACK",
            Cause::MobArrow(_) => "PROJECTILE",
            Cause::MobExplosion(_) => "ENTITY_EXPLOSION",
            Cause::Player(_) => "ENTITY_ATTACK",
            Cause::SonicBoom(_) => "SONIC_BOOM",
            Cause::Fireworks(_) => "ENTITY_EXPLOSION",
            Cause::Fireball => "PROJECTILE",
            Cause::WindCharge(_) => "PROJECTILE",
            Cause::Cramming => "CRAMMING",
            Cause::FallingBlock | Cause::FallingAnvil | Cause::FallingStalactite => "FALLING_BLOCK",
            Cause::Typed(key) => crate::cause::bukkit_cause(key, true),
        }
    }

    /// Ключ в реестре `damage_type`.
    pub fn damage_type(self) -> &'static str {
        match self {
            Cause::Fall => "minecraft:fall",
            Cause::Void => "minecraft:out_of_world",
            Cause::Starve => "minecraft:starve",
            Cause::Generic => "minecraft:generic",
            Cause::Poison | Cause::Magic => "minecraft:magic",
            Cause::Wither => "minecraft:wither",
            Cause::Arrow => "minecraft:arrow",
            Cause::Explosion => "minecraft:explosion",
            Cause::BadRespawnPoint => "minecraft:bad_respawn_point",
            Cause::Fire => "minecraft:on_fire",
            Cause::Lava => "minecraft:lava",
            Cause::Drown => "minecraft:drown",
            Cause::Cactus => "minecraft:cactus",
            Cause::Berry => "minecraft:sweet_berry_bush",
            Cause::Freeze => "minecraft:freeze",
            Cause::Magma => "minecraft:hot_floor",
            Cause::Campfire => "minecraft:campfire",
            Cause::OutsideBorder => "minecraft:outside_border",
            Cause::Mob(_) => "minecraft:mob_attack",
            Cause::MobArrow(_) => "minecraft:arrow",
            Cause::MobExplosion(_) => "minecraft:player_explosion",
            Cause::Player(_) => "minecraft:player_attack",
            Cause::SonicBoom(_) => "minecraft:sonic_boom",
            Cause::Fireworks(_) => "minecraft:fireworks",
            Cause::Fireball => "minecraft:unattributed_fireball",
            Cause::WindCharge(_) => "minecraft:wind_charge",
            Cause::Cramming => "minecraft:cramming",
            Cause::FallingBlock => "minecraft:falling_block",
            Cause::FallingAnvil => "minecraft:falling_anvil",
            Cause::FallingStalactite => "minecraft:falling_stalactite",
            Cause::Typed(key) => key,
        }
    }

    /// Тег `minecraft:is_fire`: от такого урона защищает Огнестойкость.
    pub fn is_fire(self) -> bool {
        matches!(
            self,
            Cause::Fire
                | Cause::Lava
                | Cause::Magma
                | Cause::Campfire
                | Cause::Fireball
                | Cause::Typed(
                    "minecraft:in_fire" | "minecraft:sulfur_cube_hot" | "minecraft:fireball"
                )
        )
    }

    /// Сопротивление не помогает от `#bypasses_resistance` (пустота, `/kill`)
    /// и `#bypasses_effects` (голод).
    pub fn bypasses_resistance(self) -> bool {
        matches!(
            self,
            Cause::Void | Cause::Starve | Cause::Typed("minecraft:generic_kill")
        )
    }

    /// `#minecraft:bypasses_armor`: падение, магия, удушье и прочее мимо брони.
    pub fn bypasses_armor(self) -> bool {
        crate::attributes::bypasses_armor(self.damage_type())
    }

    /// `#minecraft:damages_helmet`: шлем гасит четверть и изнашивается.
    pub fn damages_helmet(self) -> bool {
        matches!(
            self,
            Cause::FallingBlock | Cause::FallingAnvil | Cause::FallingStalactite
        )
    }

    /// `#bypasses_enchantments` и `#bypasses_effects`: чары брони не помогают.
    pub fn bypasses_enchantments(self) -> bool {
        matches!(
            self,
            Cause::Starve | Cause::SonicBoom(_) | Cause::Typed("minecraft:sonic_boom")
        )
    }
}

/// `message_id` типа урона, которому не нужен свой [`Cause`].
fn typed_message(key: &str) -> &'static str {
    match key.strip_prefix("minecraft:").unwrap_or(key) {
        "thorns" => "death.attack.thorns",
        "indirect_magic" => "death.attack.indirectMagic",
        "in_fire" => "death.attack.inFire",
        "trident" => "death.attack.trident",
        "mob_attack" | "mob_projectile" | "mob_attack_no_aggro" | "spit" => "death.attack.mob",
        "thrown" => "death.attack.thrown",
        "dragon_breath" => "death.attack.dragonBreath",
        "dry_out" => "death.attack.dryout",
        "ender_pearl" => "death.attack.fall",
        "fireball" => "death.attack.fireball",
        "fly_into_wall" => "death.attack.flyIntoWall",
        "generic_kill" => "death.attack.genericKill",
        "in_wall" => "death.attack.inWall",
        "lightning_bolt" => "death.attack.lightningBolt",
        "mace_smash" => "death.attack.mace_smash",
        "spear" => "death.attack.spear",
        "stalagmite" => "death.attack.stalagmite",
        "sting" => "death.attack.sting",
        "sulfur_cube_hot" => "death.attack.sulfurCubeHot",
        "wither_skull" => "death.attack.witherSkull",
        "sonic_boom" => "death.attack.sonic_boom",
        "player_explosion" => "death.attack.explosion.player",
        "fireworks" => "death.attack.fireworks",
        "unattributed_fireball" => "death.attack.onFire",
        "wind_charge" => "death.attack.mob",
        _ => "death.attack.generic",
    }
}

/// Годится ли предмет для дропа блока (`Player.hasCorrectToolForDrops`).
pub fn correct_tool(requires_tool: bool, tool: Option<&Tool>, block: &str) -> bool {
    !requires_tool || tool.is_some_and(|t| t.correct_for_drops(block))
}

/// Атрибуты, от которых зависит ломка блока.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DigAttributes {
    /// `mining_efficiency`: чары Эффективности дают lvl²+1.
    pub efficiency: f32,
    /// `block_break_speed`.
    pub break_speed: f32,
    /// `submerged_mining_speed`: Подводник на шлеме снимает штраф.
    pub submerged: f32,
}

impl Default for DigAttributes {
    fn default() -> Self {
        Self {
            efficiency: 0.0,
            break_speed: 1.0,
            submerged: 0.2,
        }
    }
}

/// Прогресс ломки за тик (`BlockBehaviour.getDestroyProgress` и
/// `Player.getDestroySpeed`; `dig` — множитель эффектов, `attrs` — атрибуты
/// ломающего): ≥ 1 — блок ломается сразу.
#[allow(clippy::too_many_arguments)]
pub fn destroy_progress(
    hardness: f32,
    requires_tool: bool,
    tool: Option<&Tool>,
    block: &str,
    in_water: bool,
    on_ground: bool,
    dig: f32,
    attrs: DigAttributes,
) -> f32 {
    if hardness == -1.0 {
        return 0.0;
    }
    let mut speed = tool.map_or(1.0, |t| t.speed(block));
    // Эффективность: только если инструмент вообще ускоряет.
    if speed > 1.0 {
        speed += attrs.efficiency;
    }
    speed *= dig;
    speed *= attrs.break_speed;
    if in_water {
        speed *= attrs.submerged;
    }
    // В воздухе — в 5 раз медленнее.
    if !on_ground {
        speed /= 5.0;
    }
    let divisor = if correct_tool(requires_tool, tool, block) {
        30.0
    } else {
        100.0
    };
    speed / hardness / divisor
}

/// Сложность (`difficulty` в `server.properties`): от неё зависит голод.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Difficulty {
    Peaceful,
    Easy,
    Normal,
    Hard,
}

#[chunkwake_units::own_unit]
impl Difficulty {
    pub const fn id(self) -> u8 {
        match self {
            Self::Peaceful => 0,
            Self::Easy => 1,
            Self::Normal => 2,
            Self::Hard => 3,
        }
    }

    pub const fn from_id(id: u8) -> Self {
        match id {
            0 => Self::Peaceful,
            1 => Self::Easy,
            3 => Self::Hard,
            _ => Self::Normal,
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "peaceful" | "0" => Self::Peaceful,
            "easy" | "1" => Self::Easy,
            "normal" | "2" => Self::Normal,
            "hard" | "3" => Self::Hard,
            _ => return None,
        })
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Peaceful => "peaceful",
            Self::Easy => "easy",
            Self::Normal => "normal",
            Self::Hard => "hard",
        }
    }
}

/// Истощение (как в ванилле): за метр спринта, прыжок, прыжок со спринтом,
/// ломку блока, восстановление единицы здоровья.
pub const EXHAUSTION_SPRINT: f32 = 0.1;
pub const EXHAUSTION_JUMP: f32 = 0.05;
pub const EXHAUSTION_SPRINT_JUMP: f32 = 0.2;
pub const EXHAUSTION_BREAK: f32 = 0.005;
const EXHAUSTION_HEAL: f32 = 6.0;
/// Каждые 4 единицы истощения — минус насыщение, а без него — минус еда.
const EXHAUSTION_STEP: f32 = 4.0;

/// Итог тика голода.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FoodTick {
    /// Здоровье, еда или насыщение изменились: отправить `set_health`.
    pub changed: bool,
    /// Урон от голода.
    pub starve: Option<f32>,
}

/// Активный эффект (`MobEffectInstance`): ID в `mob_effect`, усиление,
/// оставшиеся тики (-1 — бесконечный), фон маяка, частицы и значок.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effect {
    pub id: i32,
    pub amplifier: u8,
    pub duration: i32,
    pub ambient: bool,
    pub particles: bool,
    pub show_icon: bool,
    /// Тики с наложения: для бесконечных интервал считается отсюда, на диск не пишется.
    pub age: u32,
}

#[chunkwake_units::own_unit]
impl Effect {
    /// Обычное наложение: частицы и значок, без фона маяка.
    pub fn plain(id: i32, amplifier: u8, duration: i32) -> Self {
        Self {
            id,
            amplifier,
            duration,
            ambient: false,
            particles: true,
            show_icon: true,
            age: 0,
        }
    }

    /// `OminousBottleItem`: Bad Omen на 120000 тиков, уровень 0..=4, без частиц.
    pub fn ominous_bottle(id: i32, amplifier: i32) -> Self {
        Self {
            id,
            amplifier: amplifier.clamp(0, 4) as u8,
            duration: 120_000,
            ambient: false,
            particles: false,
            show_icon: true,
            age: 0,
        }
    }

    /// Флаги пакета `update_mob_effect`: 1 — фон, 2 — частицы, 4 — значок.
    pub fn flags(&self) -> u8 {
        let mut f = 0;
        if self.ambient {
            f |= 1;
        }
        if self.particles {
            f |= 2;
        }
        if self.show_icon {
            f |= 4;
        }
        f
    }
}

/// Скорость движения игрока без модификаторов (`Player.createAttributes`).
pub const BASE_MOVEMENT_SPEED: f64 = 0.1_f32 as f64;

/// Модификаторы `movement_speed`: бег и эффекты Скорость/Замедление
/// (`MobEffects`: +20% и −15% от итога за уровень).
pub fn speed_modifiers(
    sprinting: bool,
    speed: Option<u8>,
    slowness: Option<u8>,
) -> Vec<(String, f64, i32)> {
    let mut out = Vec::new();
    if sprinting {
        out.push(("minecraft:sprinting".to_owned(), 0.3, 2));
    }
    if let Some(a) = speed {
        out.push((
            "minecraft:effect.speed".to_owned(),
            0.2 * (a as f64 + 1.0),
            2,
        ));
    }
    if let Some(a) = slowness {
        out.push((
            "minecraft:effect.slowness".to_owned(),
            -0.15 * (a as f64 + 1.0),
            2,
        ));
    }
    out
}

/// Множитель скорости ломки от эффектов (`Player.getDestroySpeed`):
/// `haste` — сильнейшее из Спешки и Силы источника, `fatigue` — Утомление.
pub fn dig_multiplier(haste: Option<u8>, fatigue: Option<u8>) -> f32 {
    let mut m = haste.map_or(1.0, |a| 1.0 + (a as f32 + 1.0) * 0.2);
    if let Some(a) = fatigue {
        m *= match a {
            0 => 0.3,
            1 => 0.09,
            2 => 0.0027,
            _ => 8.1e-4,
        };
    }
    m
}

/// Стартовая скорость прыжка (`Attributes.JUMP_STRENGTH` игрока).
pub const BASE_JUMP_STRENGTH: f64 = 0.42;
/// База `safe_fall_distance`.
pub const BASE_SAFE_FALL: f64 = 3.0;
/// Гравитация игрока без эффектов.
pub const BASE_GRAVITY: f64 = 0.08;

/// `MobEffects.JUMP_BOOST`: `safe_fall_distance` +1 за уровень, add.
/// Сам прыжок в 26.3 даёт `LivingEntity.getJumpBoostPower` на клиенте.
pub fn safe_fall_modifiers(jump: Option<u8>) -> Vec<(String, f64, i32)> {
    jump.map(|a| vec![("minecraft:effect.jump_boost".to_owned(), a as f64 + 1.0, 0)])
        .unwrap_or_default()
}

/// `MobEffect.getColor` для `minecraft:entity_effect`.
pub fn effect_color(name: &str) -> Option<i32> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    Some(match name {
        "speed" => 0x33EBFF,
        "slowness" => 0x8BAFE0,
        "haste" => 0xD9C043,
        "mining_fatigue" => 0x4A4217,
        "strength" => 0xFFC700,
        "instant_health" => 0xF82423,
        "instant_damage" => 0xA9656A,
        "jump_boost" => 0xFDFF84,
        "nausea" => 0x551D4A,
        "regeneration" => 0xCD5CAB,
        "resistance" => 0x9146F0,
        "fire_resistance" => 0xFF9900,
        "water_breathing" => 0x98DAC0,
        "invisibility" => 0xF6F6F6,
        "blindness" => 0x1F1F23,
        "night_vision" => 0xC2FF66,
        "hunger" => 0x587653,
        "weakness" => 0x484D48,
        "poison" => 0x87A363,
        "wither" => 0x736156,
        "health_boost" => 0xF87D23,
        "absorption" => 0x2552A5,
        "saturation" => 0xF82423,
        "glowing" => 0x94A061,
        "levitation" => 0xCEFFFF,
        "luck" => 0x59C106,
        "unluck" => 0xC0A44D,
        "slow_falling" => 0xF3CFB9,
        "conduit_power" => 0x1DC2D1,
        "dolphins_grace" => 0x88A3BE,
        "bad_omen" => 0x0B6138,
        "hero_of_the_village" => 0x44FF44,
        "darkness" => 0x292721,
        "trial_omen" => 0x16A6A6,
        "raid_omen" => 0xDE4058,
        "wind_charged" => 0xBDC9FF,
        "weaving" => 0x78695A,
        "oozing" => 0x99FFA3,
        "infested" => 0x8C9B8C,
        "freezing" => 0x9EEEEE,
        "breath_of_the_nautilus" => 0x00FFEE,
        _ => return None,
    })
}

/// Частица эффекта, если она своя, а не цветной `entity_effect`.
pub fn effect_own_particle(name: &str) -> Option<&'static str> {
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "trial_omen" => "minecraft:trial_omen",
        "raid_omen" => "minecraft:raid_omen",
        "wind_charged" => "minecraft:small_gust",
        "weaving" => "minecraft:item_cobweb",
        "oozing" => "minecraft:item_slime",
        "infested" => "minecraft:infested",
        "freezing" => "minecraft:freezing",
        _ => return None,
    })
}

/// `MobEffect.withSoundOnAdded`: звук появления эффекта.
pub fn effect_sound(name: &str) -> Option<&'static str> {
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "bad_omen" => "minecraft:event.mob_effect.bad_omen",
        "trial_omen" => "minecraft:event.mob_effect.trial_omen",
        "raid_omen" => "minecraft:event.mob_effect.raid_omen",
        "freezing" => "minecraft:event.mob_effect.freezing",
        _ => return None,
    })
}

/// `ARGB.color(alpha, color)`: у скрытых (ambient) эффектов альфа 38.
pub fn effect_particle_argb(color: i32, ambient: bool) -> i32 {
    let alpha = if ambient { 38 } else { 255 };
    (alpha << 24) | (color & 0x00FF_FFFF)
}

/// Интервал тика (`shouldApplyEffectTickThisTick`): `base >> amplifier`,
/// а если сдвиг обнулил число — каждый тик.
pub fn effect_interval(base: i32, amplifier: u8) -> i32 {
    let i = base >> i32::from(amplifier.min(31));
    if i > 0 { i } else { 1 }
}

/// Пора ли пульсировать. Конечная длительность — по оставшимся тикам,
/// бесконечная (`-1`) — по `age` с момента наложения.
pub fn effect_due(duration: i32, age: u32, base: i32, amplifier: u8) -> bool {
    let i = effect_interval(base, amplifier);
    if duration < 0 {
        age.is_multiple_of(i as u32)
    } else {
        duration > 0 && duration % i == 0
    }
}

/// Мгновенный эффект в момент наложения (иконка потом просто тикает).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Instant {
    None,
    Heal(f32),
    Harm(f32),
    /// Еда и сытость. Ванильный `FoodData.eat(уровень, 1)` добавляет сытость `уровень * 2`.
    Eat(i32, f32),
}

/// `MobEffect.isInstantaneous`: у мгновенных эффектов длительность в секундах
/// не переводится в тики.
pub fn is_instant_effect(name: &str) -> bool {
    matches!(
        name,
        "minecraft:instant_health" | "minecraft:instant_damage" | "minecraft:saturation"
    )
}

pub fn instant_effect(name: &str, amplifier: u8) -> Instant {
    // `4 << amplifier` / `6 << amplifier`; сдвиг ограничен, чтобы не переполнить `u32`.
    let shift = u32::from(amplifier.min(20));
    let scaled = |base: u32| (base << shift) as f32;
    match name {
        "minecraft:instant_health" => Instant::Heal(scaled(4)),
        "minecraft:instant_damage" => Instant::Harm(scaled(6)),
        "minecraft:saturation" => {
            let n = i32::from(amplifier) + 1;
            Instant::Eat(n, (n * 2) as f32)
        }
        _ => Instant::None,
    }
}

/// `CombatRules.getDamageAfterAbsorb`: броня и toughness до чар защиты.
pub fn after_armor(amount: f32, armor: f32, toughness: f32) -> f32 {
    after_armor_effective(amount, armor, toughness, 1.0)
}

/// То же с `armor_effectiveness` (Breach): доля брони, которая срабатывает.
/// Ваниль умножает долю брони на `1 − 0.15 × уровень` и зажимает в 0..1.
pub fn after_armor_effective(amount: f32, armor: f32, toughness: f32, effectiveness: f32) -> f32 {
    let f = 2.0 + toughness / 4.0;
    let g = (armor - amount / f).clamp(armor * 0.2, 20.0);
    let ratio = (g / 25.0 * effectiveness).clamp(0.0, 1.0);
    amount * (1.0 - ratio)
}

/// `Breach`: `Enchantment.effects.armor_effectiveness` — `−0.15` за уровень.
pub fn breach_effectiveness(level: i32) -> f32 {
    (1.0 - 0.15 * level.max(0) as f32).clamp(0.0, 1.0)
}

/// Урон моба по игроку со сложностью (`Player.hurtServer`, `scalesWithDifficulty`):
/// мирная — 0, лёгкая — `min(урон / 2 + 1, урон)`, сложная — ×1.5.
pub fn mob_damage_for(difficulty: Difficulty, amount: f32) -> f32 {
    match difficulty {
        Difficulty::Peaceful => 0.0,
        Difficulty::Easy => (amount / 2.0 + 1.0).min(amount),
        Difficulty::Normal => amount,
        Difficulty::Hard => amount * 3.0 / 2.0,
    }
}

/// Сопротивление: `урон * max(0, 1 − 0.2 * (уровень))`. `bypass` — пустота и голод.
pub fn resisted(amount: f32, amplifier: Option<u8>, bypass: bool) -> f32 {
    if bypass {
        return amount;
    }
    match amplifier {
        Some(a) => amount * (1.0 - 0.2 * (f32::from(a) + 1.0)).max(0.0),
        None => amount,
    }
}

/// Отравление бьёт на 1, только пока здоровье строго больше 1, и не опускает его ниже 1.
pub fn poison_hit(health: f32) -> Option<f32> {
    (health > 1.0).then(|| (health - 1.0).min(1.0))
}

/// `MobEffectInstance.update`: сильнее заменяет, равный по силе продлевает.
/// `force` — заменить в любом случае (`addPotionEffect(effect, true)`).
/// `false` — не применён.
pub fn will_apply(effects: &[Effect], e: Effect, force: bool) -> bool {
    match effects.iter().find(|x| x.id == e.id) {
        Some(x) => {
            let longer = x.duration != -1 && (e.duration == -1 || e.duration > x.duration);
            force || e.amplifier > x.amplifier || (e.amplifier == x.amplifier && longer)
        }
        None => true,
    }
}

pub fn add_effect(effects: &mut Vec<Effect>, e: Effect, force: bool) -> bool {
    if !will_apply(effects, e, force) {
        return false;
    }
    if let Some(x) = effects.iter_mut().find(|x| x.id == e.id) {
        *x = e;
    } else {
        effects.push(e);
    }
    true
}

/// Какие эффекты из реестра дают периодический тик.
#[derive(Clone, Copy, Debug, Default)]
pub struct EffectKinds {
    pub regeneration: Option<i32>,
    pub poison: Option<i32>,
    pub wither: Option<i32>,
    pub hunger: Option<i32>,
    /// `Speed`, `Slowness`, `Weakness` для мобов.
    pub speed: Option<i32>,
    pub slowness: Option<i32>,
    pub weakness: Option<i32>,
    pub strength: Option<i32>,
    pub levitation: Option<i32>,
    pub slow_falling: Option<i32>,
    pub absorption: Option<i32>,
    pub freezing: Option<i32>,
}

/// Итог тика эффектов: лечение, флаги урона, истощение и истёкшие.
#[derive(Clone, Debug, Default)]
pub struct EffectTick {
    pub expired: Vec<Effect>,
    pub heal: f32,
    pub poison: bool,
    pub wither: bool,
    pub exhaustion: f32,
}

#[derive(Clone, Debug)]
pub struct Vitals {
    pub health: f32,
    /// Атрибут `max_health` со снаряжением и эффектами.
    pub max_health: f32,
    /// `CraftPlayer.healthScale`: сколько здоровья показывать полным.
    pub health_scale: Option<f32>,
    pub food: i32,
    pub saturation: f32,
    /// `LivingEntity.absorptionAmount`: запас жёлтых сердец, которые
    /// урон снимает раньше здоровья (`Attributes.MAX_ABSORPTION` — 2048).
    pub absorption: f32,
    /// Пройденное вниз расстояние в текущем падении.
    /// Высота падения, урон от которого считается сейчас (`CombatEntry.fallDistance`).
    pub fallen: f64,
    /// `autoSpinAttackTicks`: тиков вращения после рывка Тягуна.
    pub spin: u8,
    /// `currentImpulseImpactPos.y`: где игрока подбросил заряд ветра.
    impulse: Option<f64>,
    /// `currentImpulseContextResetGraceTime`: тиков, пока касание земли
    /// толчок не забывает.
    impulse_grace: u8,
    /// Уровень Скорости души, пока игрок на песке душ; 0 — не действует.
    pub soul_speed: i32,
    /// Уровень, с которым атрибуты уже ушли клиенту.
    pub soul_sent: i32,
    /// `ticksFrozen`, с которым атрибуты уже ушли клиенту.
    pub frost_sent: u32,
    fall: f64,
    /// `Attributes.SAFE_FALL_DISTANCE` с модификатором Прыгучести.
    pub safe_fall: f64,
    last_pos: Option<[f64; 3]>,
    on_ground: bool,
    pub sprinting: bool,
    pub exhaustion: f32,
    /// Счётчик тиков регенерации или голодания.
    food_timer: u32,
    /// `FoodData.saturatedRegenRate`, `unsaturatedRegenRate`, `starvationRate`.
    pub saturated_regen_rate: u32,
    pub unsaturated_regen_rate: u32,
    pub starvation_rate: u32,
    /// `LivingEntity.invulnerableDuration` (`setMaximumNoDamageTicks`).
    pub invulnerable_duration: i32,
    /// Игровой тик, с которого снова подбирается опыт (`takeXpDelay`).
    pub xp_ready_at: i64,
    /// `HumanEntity.setCanPickupItems(false)`.
    pub no_pickup: bool,
    /// `Entity.tickCount` игрока: такты мирной регенерации.
    tick_count: u32,
    pub dead: bool,
    pub effects: Vec<Effect>,
    /// `Player.attackStrengthTicker`: тики с последнего удара или взмаха.
    attack_ticker: u32,
    /// Item ID в основной руке на прошлом тике (`lastItemInMainHand`).
    attack_item: Option<i32>,
    /// `LivingEntity.useItem` щита: слот, предмет и начало удержания.
    pub block_use: Option<(usize, i32, std::time::Instant)>,
    /// `LivingEntity.invulnerableTime` и `lastHurt`.
    invulnerable: u8,
    last_damage: f32,
    /// `Entity.remainingFireTicks`: тики горения от огненного шара.
    pub fire_ticks: u32,
    /// `Player.getCooldowns` щита после удара топором.
    pub block_disabled_until: Option<std::time::Instant>,
    /// Воздух и заморозка из `environment::State` — для снимка плагинов.
    pub air: i32,
    pub frozen: u32,
    /// `Entity.setInvulnerable` от плагина.
    pub immune: bool,
}

impl Default for Vitals {
    fn default() -> Self {
        Self {
            health: MAX_HEALTH,
            max_health: MAX_HEALTH,
            health_scale: None,
            food: MAX_FOOD,
            saturation: START_SATURATION,
            absorption: 0.0,
            fall: 0.0,
            fallen: 0.0,
            spin: 0,
            impulse: None,
            impulse_grace: 0,
            soul_speed: 0,
            soul_sent: 0,
            frost_sent: 0,
            safe_fall: BASE_SAFE_FALL,
            last_pos: None,
            on_ground: true,
            sprinting: false,
            exhaustion: 0.0,
            food_timer: 0,
            saturated_regen_rate: 10,
            unsaturated_regen_rate: 80,
            starvation_rate: 80,
            invulnerable_duration: 20,
            xp_ready_at: 0,
            no_pickup: false,
            tick_count: 0,
            dead: false,
            effects: Vec::new(),
            attack_ticker: 0,
            attack_item: None,
            block_use: None,
            invulnerable: 0,
            last_damage: 0.0,
            fire_ticks: 0,
            block_disabled_until: None,
            air: crate::environment::MAX_AIR,
            frozen: 0,
            immune: false,
        }
    }
}

#[chunkwake_units::own_unit]
impl Vitals {
    /// `LivingEntity.startUsingItem` для щита.
    pub fn start_blocking(&mut self, slot: usize, item: i32) {
        self.block_use = Some((slot, item, std::time::Instant::now()));
    }

    /// `stopUsingItem`: `true`, если щит был поднят.
    pub fn stop_blocking(&mut self) -> bool {
        self.block_use.take().is_some()
    }

    /// `getCooldowns().isOnCooldown(щит)`.
    pub fn blocking_disabled(&self) -> bool {
        self.block_disabled_until
            .is_some_and(|until| std::time::Instant::now() < until)
    }

    /// `LivingEntity.hurt`: неуязвимость 20 тиков; более сильный удар
    /// добирает разницу (`damage - lastHurt`).
    pub fn damage_cooldown(&mut self, amount: f32) -> Option<f32> {
        if i32::from(self.invulnerable) > self.invulnerable_duration / 2 {
            if amount <= self.last_damage {
                return None;
            }
            let dealt = amount - self.last_damage;
            self.last_damage = amount;
            Some(dealt)
        } else {
            self.invulnerable = self.invulnerable_ticks();
            self.last_damage = amount;
            Some(amount)
        }
    }

    fn invulnerable_ticks(&self) -> u8 {
        self.invulnerable_duration.clamp(0, 255) as u8
    }

    /// Полностью заблокированный удар: тикер неуязвимости всё равно идёт.
    pub fn mark_blocked_hit(&mut self) {
        self.invulnerable = self.invulnerable_ticks();
        self.last_damage = 0.0;
    }

    /// `Player.tick`: `++attackStrengthTicker`; смена предмета в руке сбрасывает
    /// заряд (`resetAttackStrengthTicker`).
    pub fn tick_attack(&mut self, held_item: Option<i32>) {
        self.invulnerable = self.invulnerable.saturating_sub(1);
        if held_item == self.attack_item {
            self.attack_ticker = self.attack_ticker.saturating_add(1);
        } else {
            self.attack_item = held_item;
            self.attack_ticker = 0;
        }
    }

    /// `Player.resetAttackStrengthTicker`.
    pub fn reset_attack(&mut self) {
        self.attack_ticker = 0;
    }

    /// Отменённый сброс заряда (`PlayerAttackEntityCooldownResetEvent`).
    pub fn set_attack_ticks(&mut self, ticks: u32) {
        self.attack_ticker = ticks;
    }

    pub fn attack_ticks(&self) -> u32 {
        self.attack_ticker
    }

    /// `Player.getAttackStrengthScale(0.5)`: `(тики + 0.5) / (20 / скорость)`.
    pub fn attack_scale(&self, attack_speed: f32) -> f32 {
        let delay = 20.0 / attack_speed.max(1e-4);
        ((self.attack_ticker as f32 + 0.5) / delay).clamp(0.0, 1.0)
    }

    /// `FoodData.tickTimer`.
    pub fn food_timer(&self) -> u32 {
        self.food_timer
    }

    /// `LivingEntity.invulnerableTime` и `lastHurt` для API плагинов.
    pub fn no_damage(&self) -> (u8, f32) {
        (self.invulnerable, self.last_damage)
    }

    pub fn set_no_damage_ticks(&mut self, ticks: u8) {
        self.invulnerable = ticks;
    }

    pub fn set_last_damage(&mut self, amount: f32) {
        self.last_damage = amount;
    }

    pub fn set_fall(&mut self, distance: f64) {
        self.fall = distance.max(0.0);
    }

    /// Текущая высота падения (`LivingEntity.fallDistance`).
    pub fn fall_distance(&self) -> f64 {
        self.fall
    }

    /// Distance accumulated at the next landing, before `on_move` clears it.
    pub fn landing_fall(&self, pos: Option<[f64; 3]>, on_ground: bool) -> Option<f64> {
        if self.on_ground || !on_ground {
            return None;
        }
        let extra = match (self.last_pos, pos) {
            (Some(last), Some(next)) => (last[1] - next[1]).max(0.0),
            _ => 0.0,
        };
        Some(self.fall + extra)
    }

    /// Движение игрока: падение и истощение от спринта и прыжков. Возвращает
    /// при приземлении пройденную высоту: урон из неё считает блок под
    /// ногами. Плавное падение её обнуляет.
    pub fn on_move(
        &mut self,
        pos: Option<[f64; 3]>,
        on_ground: bool,
        takes_damage: bool,
        slow_falling: bool,
    ) -> Option<f64> {
        if let Some(p) = pos {
            if let Some(last) = self.last_pos {
                if p[1] < last[1] {
                    self.fall += last[1] - p[1];
                }
                if self.sprinting {
                    let (dx, dz) = (p[0] - last[0], p[2] - last[2]);
                    self.exhaust(EXHAUSTION_SPRINT * (dx * dx + dz * dz).sqrt() as f32);
                }
                // Прыжок: оторвались от земли, двигаясь вверх.
                if self.on_ground && !on_ground && p[1] > last[1] {
                    self.exhaust(if self.sprinting {
                        EXHAUSTION_SPRINT_JUMP
                    } else {
                        EXHAUSTION_JUMP
                    });
                }
            }
            self.last_pos = Some(p);
        }
        self.on_ground = on_ground;
        if !on_ground {
            return None;
        }
        let fall = std::mem::take(&mut self.fall);
        (takes_damage && !slow_falling && fall > 0.0).then_some(fall)
    }

    /// `setIgnoreFallDamageFromCurrentImpulse`: высота толчка зарядом ветра или
    /// `None` для прочих взрывов — те лишь снимают отсрочку.
    pub fn wind_impulse(&mut self, at: Option<f64>) {
        match at {
            Some(y) => {
                self.impulse_grace = self.impulse_grace.max(40);
                self.impulse = Some(y);
            }
            None => self.impulse_grace = 0,
        }
    }

    /// `tryResetCurrentImpulseContext`: земля, лестница, жидкость, элитры.
    pub fn settle_impulse(&mut self) {
        if self.impulse_grace == 0 {
            self.impulse = None;
        }
    }

    pub fn tick_impulse(&mut self) {
        self.impulse_grace = self.impulse_grace.saturating_sub(1);
    }

    /// `LivingEntity.causeFallDamage`: падение после порыва считается не выше
    /// места, где подбросило. `y` — где приземлился.
    pub fn eased_fall(&mut self, fall: f64, y: f64) -> f64 {
        let Some(from) = self.impulse else {
            return fall;
        };
        let eased = fall.min(from - y);
        if eased <= 0.0 {
            self.impulse_grace = 0;
        }
        self.settle_impulse();
        eased.max(0.0)
    }

    /// Применяет урон; `true` — игрок умер.
    pub fn on_ground(&self) -> bool {
        self.on_ground
    }

    pub fn damage(&mut self, amount: f32) -> bool {
        if self.dead {
            return false;
        }
        self.health = (self.health - amount).max(0.0);
        self.dead = self.health <= 0.0;
        self.dead
    }

    /// `AbsorptionMobEffect.onEffectStarted`: `+(amp + 1) * 4` к сердцам,
    /// но не больше `MAX_ABSORPTION` (2048).
    pub fn add_absorption(&mut self, amplifier: u8) {
        let add = (f32::from(amplifier) + 1.0) * 4.0;
        self.absorption = (self.absorption + add).min(MAX_ABSORPTION);
    }

    /// `LivingEntity.actuallyHurt`: поглощение списывается раньше здоровья;
    /// возвращает остаток удара, который идёт в тело.
    pub fn absorb(&mut self, amount: f32) -> f32 {
        let absorbed = amount.min(self.absorption.max(0.0));
        self.absorption -= absorbed;
        amount - absorbed
    }

    pub fn exhaust(&mut self, amount: f32) {
        self.exhaustion = (self.exhaustion + amount).min(40.0);
    }

    /// Тик эффектов: пульс регенерации, яда, иссушения и голода, затем минус тик.
    /// Истёкшие отдаются с длительностью 1 — их можно вернуть, если событие отменено.
    pub fn tick_effects(&mut self, kinds: EffectKinds) -> EffectTick {
        let mut out = EffectTick::default();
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
            if kinds.hunger == Some(e.id) {
                out.exhaustion += 0.005 * (f32::from(e.amplifier) + 1.0);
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
        out.expired = gone;
        out
    }

    /// Новый эффект (`MobEffectInstance.update`): сильнее заменяет, равный продлевает.
    /// `force` заменяет даже более слабый. `false` — не применён.
    pub fn add_effect(&mut self, e: Effect, force: bool) -> bool {
        add_effect(&mut self.effects, e, force)
    }

    pub fn effect(&self, id: i32) -> Option<&Effect> {
        self.effects.iter().find(|e| e.id == id)
    }

    /// `ServerPlayer.tickRegeneration` и `FoodData.tick` за один тик игрока.
    /// `natural_regen` — правило `natural_health_regeneration`.
    pub fn tick(&mut self, difficulty: Difficulty, natural_regen: bool) -> FoodTick {
        let mut out = FoodTick::default();
        if self.dead {
            return out;
        }
        self.tick_count = self.tick_count.wrapping_add(1);
        // Мирная: раз в 20 тиков +1 здоровья и +1 насыщения (до 20), раз в
        // 10 тиков +1 еды.
        if difficulty == Difficulty::Peaceful && natural_regen {
            if self.tick_count.is_multiple_of(20) {
                if self.health < self.max_health {
                    self.heal(1.0);
                    out.changed = true;
                }
                if self.saturation < 20.0 {
                    out.changed |= self.saturation == 0.0;
                    self.saturation += 1.0;
                }
            }
            if self.tick_count.is_multiple_of(10) && self.food < MAX_FOOD {
                self.food += 1;
                out.changed = true;
            }
        }
        if self.exhaustion > EXHAUSTION_STEP {
            self.exhaustion -= EXHAUSTION_STEP;
            if self.saturation > 0.0 {
                self.saturation = (self.saturation - 1.0).max(0.0);
                // `ServerPlayer.doTick`: клиент узнаёт о насыщении, когда
                // оно кончилось; каждое убавление ему не шлют.
                out.changed |= self.saturation == 0.0;
            } else if difficulty != Difficulty::Peaceful {
                self.food = (self.food - 1).max(0);
                out.changed = true;
            }
        }
        let hurt = self.health < self.max_health;
        if natural_regen && hurt && self.saturation > 0.0 && self.food >= MAX_FOOD {
            // Быстрая регенерация при полной еде: раз в 10 тиков, за счёт насыщения.
            self.food_timer += 1;
            if self.food_timer >= self.saturated_regen_rate {
                let amount = self.saturation.min(EXHAUSTION_HEAL);
                self.heal(amount / EXHAUSTION_HEAL);
                self.exhaust(amount);
                self.food_timer = 0;
                out.changed = true;
            }
        } else if natural_regen && hurt && self.food >= 18 {
            self.food_timer += 1;
            if self.food_timer >= self.unsaturated_regen_rate {
                self.heal(1.0);
                self.exhaust(EXHAUSTION_HEAL);
                self.food_timer = 0;
                out.changed = true;
            }
        } else if self.food <= 0 {
            self.food_timer += 1;
            if self.food_timer >= self.starvation_rate {
                let starves = match difficulty {
                    Difficulty::Hard => true,
                    Difficulty::Normal => self.health > 1.0,
                    _ => self.health > 10.0,
                };
                if starves {
                    out.starve = Some(1.0);
                }
                self.food_timer = 0;
            }
        } else {
            self.food_timer = 0;
        }
        out
    }

    /// Съеденная еда (`FoodData.eat`): насыщение не выше уровня еды.
    pub fn eat(&mut self, nutrition: i32, saturation: f32) {
        self.food = (self.food + nutrition).clamp(0, MAX_FOOD);
        self.saturation = (self.saturation + saturation).clamp(0.0, self.food as f32);
    }

    pub fn heal(&mut self, amount: f32) {
        self.health = (self.health + amount).min(self.max_health);
    }

    pub fn respawn(&mut self) {
        *self = Self::default();
    }

    /// Телепорт (вход, респаун): падение с прежней высоты не считается.
    pub fn clear_fall(&mut self) {
        self.fall = 0.0;
    }

    pub fn reset_fall(&mut self, pos: [f64; 3]) {
        self.fall = 0.0;
        self.last_pos = Some(pos);
        self.on_ground = true;
    }
}

/// Снимает до `max` штук. `item == None` — любые слоты. Возвращает, сколько снято.
pub fn take_slots(slots: &mut [Slot], item: Option<i32>, mut max: i32) -> i32 {
    if max <= 0 {
        return 0;
    }
    let mut removed = 0;
    for slot in slots {
        if max == 0 {
            break;
        }
        let Some(mut stack) = *slot else { continue };
        if item.is_some_and(|id| stack.item != id) {
            continue;
        }
        let n = stack.count.min(max);
        stack.count -= n;
        max -= n;
        removed += n;
        *slot = (stack.count > 0).then_some(stack);
    }
    removed
}

/// Снимает до `max` штук из стопок, прошедших фильтр.
pub fn take_selected_slots(
    slots: &mut [Slot],
    wanted: &dyn Fn(&Stack) -> bool,
    mut max: i32,
) -> i32 {
    if max <= 0 {
        return 0;
    }
    let mut removed = 0;
    for slot in slots {
        if max == 0 {
            break;
        }
        let Some(mut stack) = *slot else { continue };
        if !wanted(&stack) {
            continue;
        }
        let n = stack.count.min(max);
        stack.count -= n;
        max -= n;
        removed += n;
        *slot = (stack.count > 0).then_some(stack);
    }
    removed
}

/// Заданные компоненты есть у стопки. Пустой `want` не ограничивает компоненты.
pub fn components_satisfy(have: u32, want: u32) -> bool {
    if want == 0 {
        return true;
    }
    let want = chunkwake_protocol::components::get(want);
    let have = chunkwake_protocol::components::get(have);
    if !want.enchantments.is_empty()
        && want
            .enchantments
            .iter()
            .any(|enchant| !have.enchantments.contains(enchant))
    {
        return false;
    }
    if !want.stored.is_empty()
        && want
            .stored
            .iter()
            .any(|enchant| !have.stored.contains(enchant))
    {
        return false;
    }
    if want.custom_name.is_some() && want.custom_name != have.custom_name {
        return false;
    }
    if !want.lore.is_empty() && want.lore != have.lore {
        return false;
    }
    if want.custom_data.is_some() && want.custom_data != have.custom_data {
        return false;
    }
    if want.rest.is_some() && want.rest != have.rest {
        return false;
    }
    if !want.charged.is_empty() && want.charged != have.charged {
        return false;
    }
    true
}

/// Сколько снимет [`take_slots`], не меняя слоты.
pub fn matching_count(slots: &[Slot], item: Option<i32>, max: i32) -> i32 {
    let mut left = max.max(0);
    let mut removed = 0;
    for slot in slots {
        if left == 0 {
            break;
        }
        let Some(stack) = slot else { continue };
        if item.is_some_and(|id| stack.item != id) {
            continue;
        }
        let n = stack.count.min(left);
        removed += n;
        left -= n;
    }
    removed
}

/// Сохранённое состояние игрока (`playerdata`): слоты — индексы окна игрока.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerSave {
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub health: f32,
    pub food: i32,
    pub saturation: f32,
    pub exhaustion: f32,
    pub selected: usize,
    pub slots: Vec<(usize, Stack)>,
    /// `EnderItems`: личный эндер-сундук (27 слотов, только занятые).
    pub ender: Vec<(usize, Stack)>,
    /// Режим игры (`GameType`); `None` — режим сервера.
    pub game_mode: Option<u8>,
    /// Активные эффекты (`active_effects`).
    pub effects: Vec<Effect>,
    pub xp: crate::xp::Experience,
    /// Точка возрождения (`SpawnX`/`SpawnY`/`SpawnZ`); `None` — спавн мира.
    pub spawn: Option<[i32; 3]>,
    /// `SpawnForced`: команда назначает принудительную точку, кровать — нет.
    pub spawn_forced: bool,
    /// Измерение точки возрождения (`respawn.dimension`); `None` — оверворлд.
    pub spawn_dimension: Option<String>,
    /// Взгляд в точке возрождения (`respawn.yaw`/`pitch`).
    pub spawn_angle: [f32; 2],
    /// `LastDeathLocation`: измерение и блок последней смерти.
    pub last_death: Option<(String, [i32; 3])>,
    /// `seenCredits`: титры Края уже показаны.
    pub seen_credits: bool,
    /// `raid_omen_position`: где игрок принёс знамение в деревню.
    pub raid_omen_position: Option<[i32; 3]>,
    /// `warden_spawn_tracker`: тики с последнего предупреждения, уровень и
    /// остывание.
    pub warden_tracker: [i32; 3],
    /// `Dimension`: ключ измерения игрока; `None` — оверворлд.
    pub dimension: Option<String>,
    /// `BukkitValues`: PDC плагинов, как у CraftBukkit.
    pub bukkit_values: Option<chunkwake_world::nbt::Compound>,
    /// `RootVehicle`: транспорт, ушедший с игроком при выходе (`Attach`, `Entity`).
    pub root_vehicle: Option<chunkwake_world::nbt::Compound>,
    /// `ShoulderEntityLeft` и `ShoulderEntityRight`.
    pub shoulders: [Option<chunkwake_world::nbt::Compound>; 2],
    /// `abilities`: скорости и полёт.
    pub abilities: Option<crate::abilities::Abilities>,
    /// `attributes`: базы и постоянные модификаторы игрока.
    pub attributes: Vec<(String, crate::attributes::AttrState)>,
    pub stats: Vec<((String, String), i32)>,
    /// Достижения: id → (критерий → время получения).
    pub advancements: Vec<(String, Vec<(String, i64)>)>,
    /// `recipeBook.recipes`: выданные рецепты.
    pub recipes: Vec<String>,
    /// `recipeBook.toBeDisplayed`: подсвеченные рецепты.
    pub recipes_highlight: Vec<String>,
    /// `recipeBook`: настройки книги (open, filtering) × 4.
    pub recipe_book_settings: [[bool; 2]; 4],
}

/// Живое состояние игрока в сессии: инвентарь и здоровье.
#[derive(Default)]
pub struct PlayerState {
    pub inv: Inventory,
    /// `EnderItems`: личный эндер-сундук, 27 слотов.
    pub ender: Vec<Slot>,
    pub vitals: Vitals,
    pub game_mode: Option<u8>,
    pub xp: crate::xp::Experience,
}

#[chunkwake_units::own_unit]
impl PlayerState {
    pub fn restore(s: &PlayerSave) -> Self {
        let mut st = Self::default();
        for &(i, stack) in &s.slots {
            if i < SLOTS && stack.count > 0 {
                st.inv.slots[i] = Some(stack);
            }
        }
        st.inv.selected = s.selected.min(8);
        st.ender = vec![None; ENDER_SLOTS];
        for &(i, stack) in &s.ender {
            if i < ENDER_SLOTS && stack.count > 0 {
                st.ender[i] = Some(stack);
            }
        }
        st.game_mode = s.game_mode.filter(|&m| m <= 3);
        // Максимум со снаряжением и эффектами уточнит первый тик сессии, поэтому
        // здоровье из файла здесь не срезается.
        st.vitals.health = s.health.max(0.0);
        st.vitals.max_health = st.vitals.health.max(MAX_HEALTH);
        st.vitals.food = s.food.clamp(0, MAX_FOOD);
        st.vitals.saturation = s.saturation.clamp(0.0, st.vitals.food as f32);
        st.vitals.exhaustion = s.exhaustion.clamp(0.0, 40.0);
        st.vitals.effects = s.effects.clone();
        st.xp = s.xp;
        st
    }

    pub fn save(&self, pos: [f64; 3], yaw: f32, pitch: f32) -> PlayerSave {
        let v = &self.vitals;
        PlayerSave {
            pos,
            yaw,
            pitch,
            health: v.health,
            food: v.food,
            saturation: v.saturation,
            exhaustion: v.exhaustion,
            selected: self.inv.selected,
            ender: self
                .ender
                .iter()
                .enumerate()
                .filter_map(|(i, s)| s.map(|stack| (i, stack)))
                .collect(),
            game_mode: self.game_mode,
            effects: v.effects.clone(),
            xp: self.xp,
            spawn: None,
            spawn_forced: true,
            spawn_dimension: None,
            spawn_angle: [0.0; 2],
            last_death: None,
            seen_credits: false,
            raid_omen_position: None,
            warden_tracker: [0; 3],
            bukkit_values: None,
            shoulders: [None, None],
            root_vehicle: None,
            abilities: None,
            attributes: Vec::new(),
            stats: Vec::new(),
            advancements: Vec::new(),
            recipes: Vec::new(),
            recipes_highlight: Vec::new(),
            recipe_book_settings: [[false; 2]; 4],
            dimension: None,
            slots: (0..SLOTS)
                .filter_map(|i| self.inv.slots[i].map(|s| (i, s)))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Время ломки в тиках, как у ванилы: прогресс копится до 1.
    fn ticks(p: f32) -> u32 {
        (1.0 / p).ceil() as u32
    }

    #[test]
    fn ominous_bottle_effect_hides_particles() {
        let omen = Effect::ominous_bottle(7, 2);
        assert_eq!(
            (
                omen.id,
                omen.amplifier,
                omen.duration,
                omen.particles,
                omen.show_icon
            ),
            (7, 2, 120_000, false, true)
        );
        assert_eq!(Effect::ominous_bottle(7, 9).amplifier, 4);
        assert_eq!(Effect::ominous_bottle(7, -3).amplifier, 0);
    }

    #[test]
    fn destroy_times_match_vanilla() {
        use chunkwake_data::tools::ToolRule;
        use std::sync::Arc;
        const PLAIN: DigAttributes = DigAttributes {
            efficiency: 0.0,
            break_speed: 1.0,
            submerged: 0.2,
        };
        // Эффективность V: lvl² + 1.
        const SHARP: DigAttributes = DigAttributes {
            efficiency: 26.0,
            ..PLAIN
        };
        let pickaxe = Tool {
            damage_per_block: 1,
            creative: true,
            default_speed: 1.0,
            rules: vec![ToolRule {
                blocks: Arc::new(["minecraft:stone".to_owned()].into()),
                speed: Some(2.0),
                correct_for_drops: Some(true),
            }],
        };
        let stone = |tool, water, ground| {
            destroy_progress(
                1.5,
                true,
                tool,
                "minecraft:stone",
                water,
                ground,
                1.0,
                PLAIN,
            )
        };
        // Камень рукой — 7.5 с, деревянной киркой — 1.15 с (23 тика).
        assert_eq!(ticks(stone(None, false, true)), 150);
        assert_eq!(ticks(stone(Some(&pickaxe), false, true)), 23);
        // Эффективность V: 2 + 26 = 28 — два тика; рукой не действует.
        let eff =
            |tool| destroy_progress(1.5, true, tool, "minecraft:stone", false, true, 1.0, SHARP);
        assert_eq!(ticks(eff(Some(&pickaxe))), 2);
        assert_eq!(ticks(eff(None)), 150);
        // Под водой и в прыжке — в 5 раз медленнее каждое.
        assert_eq!(ticks(stone(Some(&pickaxe), true, true)), 113);
        assert_eq!(ticks(stone(Some(&pickaxe), false, false)), 113);
        // Земля рукой (инструмент не нужен) — 0.75 с; трава — мгновенно; бедрок — никогда.
        assert_eq!(
            ticks(destroy_progress(
                0.5,
                false,
                None,
                "minecraft:dirt",
                false,
                true,
                1.0,
                PLAIN
            )),
            15
        );
        assert!(
            destroy_progress(
                0.0,
                false,
                None,
                "minecraft:short_grass",
                false,
                true,
                1.0,
                PLAIN
            ) >= 1.0
        );
        // Спешка II — ×1.4, Утомление I — ×0.3.
        assert!((dig_multiplier(Some(1), None) - 1.4).abs() < 1e-6);
        assert!((dig_multiplier(None, Some(0)) - 0.3).abs() < 1e-6);
        assert_eq!(
            destroy_progress(
                -1.0,
                false,
                None,
                "minecraft:bedrock",
                false,
                true,
                1.0,
                PLAIN
            ),
            0.0
        );
        assert!(!correct_tool(true, None, "minecraft:stone"));
        assert!(correct_tool(true, Some(&pickaxe), "minecraft:stone"));
        assert!(correct_tool(false, None, "minecraft:dirt"));
        // `block_break_speed`: 7.5 с становятся одним тиком; Подводник снимает
        // штраф воды.
        let fast = DigAttributes {
            break_speed: 1024.0,
            ..PLAIN
        };
        let rock = |water, attrs| {
            destroy_progress(1.5, true, None, "minecraft:stone", water, true, 1.0, attrs)
        };
        assert!(rock(false, fast) >= 1.0);
        let diver = DigAttributes {
            submerged: 1.0,
            ..PLAIN
        };
        assert_eq!(rock(true, diver), rock(false, PLAIN));
    }

    #[test]
    fn pick_selects_existing_or_gives_one_in_creative() {
        let mut inv = Inventory::default();
        assert_eq!(inv.pick(5, true), Some(vec![HOTBAR]));
        assert_eq!(inv.selected, 0);
        assert_eq!(inv.held(), Some(Stack::new(5, 1)));
        inv.selected = 3;
        assert_eq!(inv.pick(5, true), Some(vec![]));
        assert_eq!(inv.selected, 0);

        let mut inv = Inventory::default();
        inv.slots[MAIN] = Some(Stack::new(8, 2));
        assert_eq!(inv.pick(8, false), Some(vec![MAIN, HOTBAR]));
        assert_eq!(inv.held(), Some(Stack::new(8, 2)));
        assert!(inv.slots[MAIN].is_none());
        assert!(inv.pick(9, false).is_none());
    }

    #[test]
    fn pick_matches_components_and_copies_them_in_creative() {
        let mut inv = Inventory::default();
        let wanted = Stack {
            item: 5,
            count: 1,
            damage: 2,
            extra: 17,
        };
        inv.slots[HOTBAR] = Some(Stack::new(5, 1));
        inv.slots[MAIN] = Some(wanted);
        // Рука занята: предмет приходит в ближайшую пустую ячейку пояса.
        assert_eq!(inv.pick_stack(wanted, false), Some(vec![MAIN, HOTBAR + 1]));
        assert_eq!(inv.selected, 1);
        assert_eq!(inv.held(), Some(wanted));

        let mut inv = Inventory::default();
        inv.slots[HOTBAR] = Some(Stack::new(5, 1));
        inv.selected = 1;
        assert_eq!(inv.pick_stack(wanted, true), Some(vec![HOTBAR + 1]));
        assert_eq!(inv.held(), Some(wanted));
    }

    #[test]
    fn add_merges_then_fills_hotbar_first() {
        let mut inv = Inventory::default();
        inv.slots[MAIN] = Some(Stack {
            item: 1,
            count: 60,
            damage: 0,
            extra: 0,
        });
        let changed = inv.add(1, 10, 64);
        assert_eq!(changed, (vec![MAIN, HOTBAR], 0));
        assert_eq!(inv.slots[MAIN].unwrap().count, 64);
        assert_eq!(
            inv.slots[HOTBAR],
            Some(Stack {
                item: 1,
                count: 6,
                damage: 0,
                extra: 0
            })
        );
        // Неполные стопки (макс. 1): каждая в свой слот.
        let changed = inv.add(2, 2, 1);
        assert_eq!(changed, (vec![HOTBAR + 1, HOTBAR + 2], 0));
    }

    #[test]
    fn consume_held_empties_slot() {
        let mut inv = Inventory {
            selected: 2,
            ..Default::default()
        };
        inv.slots[HOTBAR + 2] = Some(Stack {
            item: 5,
            count: 1,
            damage: 0,
            extra: 0,
        });
        assert!(inv.consume_held());
        assert_eq!(inv.held(), None);
        assert!(!inv.consume_held());
    }

    #[test]
    fn fall_damage_on_landing() {
        let mut v = Vitals::default();
        let at = |y| Some([0.0, y, 0.0]);
        v.reset_fall([0.0, 100.0, 0.0]);
        assert_eq!(v.on_move(at(95.0), false, true, false), None);
        assert_eq!(v.on_move(at(90.0), false, true, false), None);
        // Вся высота: безопасные три блока вычтет блок под ногами.
        assert_eq!(v.on_move(at(90.0), true, true, false), Some(10.0));
        // Падение сбросилось.
        assert_eq!(v.on_move(at(90.0), true, true, false), None);
        // В креативе урона нет.
        v.on_move(at(87.0), true, true, false);
        v.on_move(at(80.0), false, false, false);
        assert_eq!(v.on_move(at(70.0), true, false, false), None);
        // Плавное падение: высота та же, урона нет.
        v.on_move(at(80.0), true, true, false);
        v.on_move(at(70.0), false, true, true);
        assert_eq!(v.on_move(at(70.0), true, true, true), None);
    }

    #[test]
    fn effect_particles_use_vanilla_colors() {
        assert_eq!(effect_color("minecraft:speed"), Some(0x33EBFF));
        assert_eq!(effect_color("minecraft:jump_boost"), Some(0xFDFF84));
        assert_eq!(effect_color("minecraft:unknown"), None);
        assert_eq!(effect_particle_argb(0x33EBFF, false), 0xFF33EBFFu32 as i32);
        assert_eq!(effect_particle_argb(0x33EBFF, true), 0x2633EBFF);
    }

    #[test]
    fn projectiles_push_along_their_flight() {
        let hit = |punch| Flight {
            dir: [-3.0, 0.0],
            punch,
            sound: None,
        };
        assert_eq!(hit(0).push(1.0, true), Some([-0.4, 0.4, 0.0]));
        assert_eq!(hit(0).push(1.0, false), Some([-0.4, 0.0, 0.0]));
        assert_eq!(hit(1).push(1.0, true), Some([-1.0, 0.5, 0.0]));
        assert_eq!(hit(1).push(0.0, true), None);
        let still = Flight {
            dir: [0.0; 2],
            punch: 0,
            sound: None,
        };
        assert_eq!(still.push(1.0, true), None);
    }

    #[test]
    fn damage_cooldown_matches_vanilla() {
        let mut v = Vitals::default();
        assert_eq!(v.damage_cooldown(5.0), Some(5.0));
        // В окне неуязвимости слабый удар игнорируется, сильный добирает разницу.
        assert_eq!(v.damage_cooldown(4.0), None);
        assert_eq!(v.damage_cooldown(8.0), Some(3.0));
        for _ in 0..11 {
            v.tick_attack(None);
        }
        assert_eq!(v.damage_cooldown(6.0), Some(6.0));
        // Полностью заблокированный удар всё равно ставит тикер.
        v.mark_blocked_hit();
        assert_eq!(v.damage_cooldown(9.0), Some(9.0));
    }

    /// Приземление отдаёт всю высоту: безопасную часть вычитает блок под
    /// ногами (сосулька и сено считают её по-своему).
    #[test]
    fn landing_returns_the_whole_height() {
        let mut v = Vitals::default();
        let at = |y| Some([0.0, y, 0.0]);
        v.reset_fall([0.0, 100.0, 0.0]);
        v.on_move(at(95.0), false, true, false);
        assert_eq!(v.on_move(at(90.0), true, true, false), Some(10.0));
        // Плавное падение высоту обнуляет.
        v.on_move(at(80.0), false, true, true);
        assert_eq!(v.on_move(at(70.0), true, true, true), None);
        assert_eq!(v.on_move(at(70.0), true, true, false), None);
    }

    #[test]
    fn wind_charge_jump_forgives_the_way_down() {
        let mut v = Vitals::default();
        assert_eq!(v.eased_fall(9.0, 64.0), 9.0);
        v.wind_impulse(Some(64.0));
        assert_eq!(v.eased_fall(9.0, 64.0), 0.0, "вернулся на высоту толчка");
        assert_eq!(v.eased_fall(9.0, 64.0), 9.0, "и толчок забыт");
        v.wind_impulse(Some(64.0));
        assert_eq!(
            v.eased_fall(14.0, 59.0),
            5.0,
            "считается только ниже толчка"
        );
        v.settle_impulse();
        assert_eq!(v.eased_fall(14.0, 59.0), 5.0, "отсрочка ещё идёт");
        for _ in 0..40 {
            v.tick_impulse();
        }
        v.settle_impulse();
        assert_eq!(v.eased_fall(14.0, 59.0), 14.0);
        // Обычный взрыв снимает отсрочку, но не сам толчок.
        v.wind_impulse(Some(64.0));
        v.wind_impulse(None);
        assert_eq!(v.eased_fall(14.0, 59.0), 5.0);
        assert_eq!(v.eased_fall(14.0, 59.0), 14.0);
    }

    #[test]
    fn landing_reports_distance_before_fall_resets() {
        let mut v = Vitals::default();
        v.reset_fall([0.0, 80.0, 0.0]);
        v.on_move(Some([0.0, 79.0, 0.0]), false, true, false);
        assert_eq!(v.landing_fall(Some([0.0, 78.5, 0.0]), true), Some(1.5));
        v.on_move(Some([0.0, 78.5, 0.0]), true, true, false);
        assert_eq!(v.landing_fall(Some([0.0, 78.5, 0.0]), true), None);
    }

    #[test]
    fn attack_strength_scale_matches_vanilla() {
        let mut v = Vitals::default();
        // Меч: скорость 1.6, задержка 12.5 тиков.
        for _ in 0..11 {
            v.tick_attack(Some(42));
        }
        assert!(v.attack_scale(1.6) < 1.0);
        // Первый тик с предметом только запоминает руку; 12 тиков заряда
        // (13-й вызов) дают 12.5/12.5.
        v.tick_attack(Some(42));
        v.tick_attack(Some(42));
        assert_eq!(v.attack_scale(1.6), 1.0);
        // Смена предмета в руке сбрасывает заряд.
        v.tick_attack(Some(43));
        assert!(v.attack_scale(1.6) < 0.1);
        v.reset_attack();
        assert_eq!(v.attack_scale(1.6), 0.04);
        // Без предмета скорость 4.0: задержка 5 тиков.
        for _ in 0..5 {
            v.tick_attack(None);
        }
        assert_eq!(v.attack_scale(4.0), 0.9);
    }

    #[test]
    fn death_and_respawn() {
        let mut v = Vitals::default();
        assert!(!v.damage(19.0));
        assert!(v.damage(5.0));
        assert_eq!(v.health, 0.0);
        assert!(!v.damage(1.0));
        v.respawn();
        assert_eq!(v.health, MAX_HEALTH);
        assert!(!v.dead);
    }

    #[test]
    fn sprinting_burns_saturation_then_food() {
        let mut v = Vitals::default();
        v.reset_fall([0.0, 0.0, 0.0]);
        v.sprinting = true;
        // 100 м спринта = 10 истощения: 2 единицы насыщения.
        for x in 1..=100 {
            v.on_move(Some([x as f64, 0.0, 0.0]), true, true, false);
            v.tick(Difficulty::Normal, true);
        }
        assert_eq!(v.saturation, START_SATURATION - 2.0);
        assert_eq!(v.food, MAX_FOOD);
        v.saturation = 0.0;
        v.exhaust(4.5);
        assert!(v.tick(Difficulty::Normal, true).changed);
        assert_eq!(v.food, MAX_FOOD - 1);
    }

    #[test]
    fn regenerates_when_fed() {
        let mut v = Vitals {
            health: 10.0,
            food: 18,
            saturation: 0.0,
            ..Default::default()
        };
        let healed = (0..80)
            .filter(|_| v.tick(Difficulty::Easy, true).changed)
            .count();
        assert_eq!(healed, 1);
        assert_eq!(v.health, 11.0);
    }

    #[test]
    fn starvation_depends_on_difficulty() {
        let starve = |difficulty, health| {
            let mut v = Vitals {
                health,
                food: 0,
                saturation: 0.0,
                ..Default::default()
            };
            (0..80)
                .filter_map(|_| v.tick(difficulty, true).starve)
                .count()
        };
        assert_eq!(starve(Difficulty::Easy, 10.0), 0);
        assert_eq!(starve(Difficulty::Easy, 11.0), 1);
        assert_eq!(starve(Difficulty::Normal, 1.0), 0);
        assert_eq!(starve(Difficulty::Hard, 1.0), 1);
    }

    #[test]
    fn peaceful_regeneration_and_gamerule() {
        // `ServerPlayer.tickRegeneration`: +1 здоровья раз в 20 тиков, +1 еды раз в 10.
        let mut v = Vitals {
            health: 10.0,
            food: 10,
            saturation: 0.0,
            ..Default::default()
        };
        for _ in 0..20 {
            v.tick(Difficulty::Peaceful, true);
        }
        assert_eq!(v.health, 11.0);
        assert_eq!(v.food, 12);
        assert_eq!(v.saturation, 1.0);
        // Правило выключено: ни мирной, ни сытой регенерации.
        let mut off = Vitals {
            health: 10.0,
            ..Default::default()
        };
        for _ in 0..200 {
            off.tick(Difficulty::Peaceful, false);
            off.tick(Difficulty::Normal, false);
        }
        assert_eq!(off.health, 10.0);
    }

    #[test]
    fn eating_caps_saturation_at_food() {
        let mut v = Vitals {
            food: 10,
            saturation: 0.0,
            ..Default::default()
        };
        v.eat(5, 6.0);
        assert_eq!((v.food, v.saturation), (15, 6.0));
        v.eat(8, 12.8);
        assert_eq!((v.food, v.saturation), (20, 18.8));
        v.food = 2;
        v.saturation = 0.0;
        v.eat(1, 9.6);
        assert_eq!((v.food, v.saturation), (3, 3.0));
    }

    #[test]
    fn save_round_trip() {
        let mut st = PlayerState::default();
        st.inv.slots[HOTBAR + 2] = Some(Stack {
            item: 7,
            count: 3,
            damage: 0,
            extra: 0,
        });
        st.inv.slots[OFFHAND] = Some(Stack {
            item: 9,
            count: 1,
            damage: 0,
            extra: 0,
        });
        st.inv.selected = 2;
        st.vitals.health = 7.5;
        st.vitals.food = 12;
        st.game_mode = Some(1);
        st.ender = vec![None; ENDER_SLOTS];
        st.ender[4] = Some(Stack::new(5, 2));
        let s = st.save([1.0, 2.0, 3.0], 90.0, -10.0);
        assert_eq!(s.slots.len(), 2);
        assert_eq!(s.ender, vec![(4, Stack::new(5, 2))]);
        let back = PlayerState::restore(&s);
        assert_eq!(back.ender[4], Some(Stack::new(5, 2)));
        assert_eq!(back.save([1.0, 2.0, 3.0], 90.0, -10.0), s);
    }

    #[test]
    fn regeneration_heals_every_fifty_ticks_and_poison_stops_at_one() {
        let kinds = EffectKinds {
            regeneration: Some(1),
            poison: Some(2),
            ..EffectKinds::default()
        };
        let mut v = Vitals {
            health: 10.0,
            ..Vitals::default()
        };
        v.effects.push(Effect::plain(1, 0, 100));
        let mut heals = 0;
        for _ in 0..100 {
            let t = v.tick_effects(kinds);
            if t.heal > 0.0 {
                v.heal(t.heal);
                heals += 1;
            }
        }
        // 100 и 50 — два пульса, затем эффект кончился.
        assert_eq!(heals, 2);
        assert_eq!(v.health, 12.0);
        assert!(v.effects.is_empty());

        let mut v = Vitals {
            health: 1.5,
            ..Vitals::default()
        };
        v.effects.push(Effect::plain(2, 0, 25));
        let mut hit = false;
        for _ in 0..25 {
            let t = v.tick_effects(kinds);
            if t.poison {
                hit = true;
                if let Some(d) = poison_hit(v.health) {
                    assert!(!v.damage(d));
                }
            }
        }
        assert!(hit);
        assert_eq!(v.health, 1.0);
        assert!(poison_hit(1.0).is_none());
        assert!(!v.dead);
    }

    #[test]
    fn wither_can_kill_and_hunger_adds_exhaustion() {
        let kinds = EffectKinds {
            wither: Some(3),
            hunger: Some(4),
            ..EffectKinds::default()
        };
        let mut v = Vitals {
            health: 1.0,
            ..Vitals::default()
        };
        v.effects.push(Effect::plain(3, 0, 40));
        let mut struck = false;
        for _ in 0..40 {
            if v.tick_effects(kinds).wither {
                struck = true;
                assert!(v.damage(1.0));
            }
        }
        assert!(struck && v.dead);

        let mut v = Vitals::default();
        v.effects.push(Effect::plain(4, 1, 2));
        let t = v.tick_effects(kinds);
        assert!((t.exhaustion - 0.01).abs() < 1e-6);
    }

    #[test]
    fn resistance_instant_and_jump() {
        assert!((resisted(10.0, Some(0), false) - 8.0).abs() < 1e-5);
        assert_eq!(resisted(10.0, Some(4), false), 0.0);
        assert_eq!(resisted(10.0, Some(0), true), 10.0);
        assert_eq!(
            instant_effect("minecraft:instant_health", 0),
            Instant::Heal(4.0)
        );
        assert_eq!(
            instant_effect("minecraft:instant_health", 1),
            Instant::Heal(8.0)
        );
        assert_eq!(
            instant_effect("minecraft:instant_damage", 0),
            Instant::Harm(6.0)
        );
        assert_eq!(
            instant_effect("minecraft:saturation", 0),
            Instant::Eat(1, 2.0)
        );
        assert_eq!(
            safe_fall_modifiers(Some(1)),
            vec![("minecraft:effect.jump_boost".to_owned(), 2.0, 0)]
        );
        assert_eq!(Effect::plain(1, 0, 20).flags(), 2 | 4);
        let mut beacon = Effect::plain(1, 0, 20);
        beacon.ambient = true;
        beacon.particles = false;
        beacon.show_icon = false;
        assert_eq!(beacon.flags(), 1);
    }

    #[test]
    fn armor_absorbs_before_enchants() {
        // Алмазный нагрудник: 8 брони, 2 toughness. 4 урона → 2.976.
        let left = after_armor(4.0, 8.0, 2.0);
        assert!((left - 2.976).abs() < 0.001, "{left}");
        assert_eq!(after_armor(4.0, 0.0, 0.0), 4.0);
        // Breach 4: эффективность брони ×0.4, урон 3.5904 вместо 2.976.
        let breach = after_armor_effective(4.0, 8.0, 2.0, breach_effectiveness(4));
        assert!((breach - 3.5904).abs() < 0.001, "{breach}");
        assert_eq!(breach_effectiveness(0), 1.0);
        assert!((breach_effectiveness(1) - 0.85).abs() < 0.001);
        assert!((breach_effectiveness(4) - 0.4).abs() < 0.001);
        assert_eq!(breach_effectiveness(7), 0.0);
        assert!(Cause::Magic.bypasses_armor());
        assert!(Cause::Poison.bypasses_armor());
        assert!(Cause::Fall.bypasses_armor());
        assert!(Cause::Wither.bypasses_armor() && Cause::Cramming.bypasses_armor());
        assert!(!Cause::Arrow.bypasses_armor());
    }

    #[test]
    fn sonic_boom_matches_vanilla_damage_type() {
        let cause = Cause::SonicBoom("minecraft:warden");
        assert!(cause.bypasses_armor());
        assert!(!cause.bypasses_resistance());
        assert_eq!(cause.damage_type(), "minecraft:sonic_boom");
        assert_eq!(cause.death_key(), "death.attack.sonic_boom");
    }

    #[test]
    fn bad_respawn_point_has_own_damage_type() {
        let cause = Cause::BadRespawnPoint;
        assert_eq!(cause.damage_type(), "minecraft:bad_respawn_point");
        assert_eq!(cause.death_key(), "death.attack.badRespawnPoint.message");
        assert_eq!(cause.bukkit(), "BLOCK_EXPLOSION");
        assert_eq!(
            Cause::from_damage_type("minecraft:bad_respawn_point"),
            Cause::BadRespawnPoint
        );
    }

    #[test]
    fn absorption_takes_damage_before_health() {
        let mut v = Vitals::default();
        v.add_absorption(0); // (0 + 1) * 4
        assert_eq!(v.absorption, 4.0);
        // 3 урона целиком уходят в сердца.
        assert_eq!(v.absorb(3.0), 0.0);
        assert_eq!(v.absorption, 1.0);
        assert_eq!(v.health, MAX_HEALTH);
        // 1 уходит в поглощение, 4 — в здоровье.
        assert_eq!(v.absorb(5.0), 4.0);
        assert_eq!(v.absorption, 0.0);
        v.damage(4.0);
        assert_eq!(v.health, MAX_HEALTH - 4.0);
        // Смерть и респаун обнуляют жёлтые сердца.
        v.add_absorption(1); // (1 + 1) * 4
        v.respawn();
        assert_eq!(v.absorption, 0.0);
    }

    #[test]
    fn absorption_effect_stacks_but_caps_at_max() {
        let mut v = Vitals::default();
        v.add_absorption(1);
        v.add_absorption(0);
        assert_eq!(v.absorption, 12.0);
        v.add_absorption(255);
        v.add_absorption(255);
        assert_eq!(v.absorption, MAX_ABSORPTION);
    }
}
