//! Клики в окнах (`AbstractContainerMenu.doClick`): итог считает сервер, а
//! присланное клиентом только сверяется с ним.

use chunkwake_protocol::inventory::{Slot, Stack};

/// `ContainerInput`.
pub const PICKUP: i32 = 0;
pub const QUICK_MOVE: i32 = 1;
pub const SWAP: i32 = 2;
pub const CLONE: i32 = 3;
pub const THROW: i32 = 4;
pub const QUICK_CRAFT: i32 = 5;
pub const PICKUP_ALL: i32 = 6;
/// Клик за окном.
pub const OUTSIDE: i16 = -999;

/// Раскладка окна: в конце любого окна — 27 слотов основного инвентаря и 9 хотбара.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `InventoryMenu`: 0 результат, 1–4 сетка, 5–8 броня, 9–35, 36–44, 45 вторая рука.
    Player,
    /// Контейнер из `n` слотов и инвентарь (`ChestMenu`, `HopperMenu`, `DispenserMenu`).
    Chest(usize),
    /// Эндер-сундук: 27 слотов, содержимое личное у игрока.
    EnderChest,
    /// `CraftingMenu`: 0 результат, 1–9 сетка, 10–36, 37–45.
    Crafting,
    /// `AbstractFurnaceMenu`: 0 сырьё, 1 топливо, 2 результат, 3–29, 30–38.
    Furnace,
    /// `EnchantmentMenu`: 0 предмет, 1 лазурит, 2–28, 29–37.
    Enchanting,
    /// `GrindstoneMenu`: 0 и 1 входы, 2 результат, 3–29, 30–38.
    Grindstone,
    /// `AnvilMenu`: два входа, результат и инвентарь.
    Anvil,
    /// `SmithingMenu`: шаблон, основа, добавка, результат, инвентарь.
    Smithing,
    /// `LoomMenu`: знамя, краситель, шаблон, результат, инвентарь.
    Loom,
    /// `LecternMenu`: одна книга, без инвентаря игрока.
    Lectern,
    /// `StonecutterMenu`: 0 вход, 1 результат, 2–28, 29–37.
    Stonecutter,
    /// `BrewingStandMenu`: 0–2 бутылки, 3 реагент, 4 топливо.
    Brewing,
    /// `CartographyTableMenu`: 0 карта, 1 бумага/карта/стекло, 2 результат, 3–29, 30–38.
    Cartography,
    /// `BeaconMenu`: 0 оплата, 1–36 инвентарь, 37–45 хотбар.
    Beacon,
    /// `CrafterMenu`: 0–8 сетка, 9–44 инвентарь, 45 результат (только показ).
    /// Бит `i` — слот `i` выключен (`CrafterSlot.mayPlace`).
    Crafter(u16),
    /// `MerchantMenu`: 0-1 покупка, 2 результат, 3-38 инвентарь.
    Merchant,
    /// `HorseInventoryMenu`: 0 седло, 1 броня, затем `columns*3` слотов
    /// сундука (`AbstractChestedHorse.getInventoryColumns()`), потом инвентарь.
    Mount(usize),
}

#[chunkwake_units::own_unit]
impl Kind {
    pub fn size(self) -> usize {
        match self {
            Kind::Player => 46,
            Kind::Lectern => 1,
            Kind::Chest(n) => n + 36,
            Kind::Mount(columns) => 2 + columns * 3 + 36,
            Kind::EnderChest => 27 + 36,
            Kind::Crafting | Kind::Crafter(_) => 46,
            Kind::Furnace | Kind::Grindstone | Kind::Anvil | Kind::Cartography | Kind::Merchant => {
                39
            }
            Kind::Brewing => 41,
            Kind::Smithing | Kind::Loom => 40,
            Kind::Enchanting | Kind::Stonecutter => 38,
            Kind::Beacon => 37,
        }
    }

    /// Начало основного инвентаря игрока в окне.
    pub fn inventory_start(self) -> usize {
        match self {
            Kind::Player => 9,
            Kind::Lectern => 1,
            Kind::Chest(n) => n,
            Kind::Mount(columns) => 2 + columns * 3,
            Kind::EnderChest => 27,
            Kind::Crafting => 10,
            Kind::Crafter(_) => 9,
            Kind::Furnace | Kind::Grindstone | Kind::Anvil | Kind::Cartography | Kind::Merchant => {
                3
            }
            Kind::Brewing => 5,
            Kind::Smithing | Kind::Loom => 4,
            Kind::Enchanting | Kind::Stonecutter => 2,
            Kind::Beacon => 1,
        }
    }

    /// Слот, куда класть нельзя (результат).
    fn output(self) -> Option<usize> {
        match self {
            Kind::Player | Kind::Crafting => Some(0),
            Kind::Furnace | Kind::Grindstone | Kind::Anvil | Kind::Cartography | Kind::Merchant => {
                Some(2)
            }
            Kind::Smithing | Kind::Loom => Some(3),
            Kind::Stonecutter => Some(1),
            Kind::Crafter(_) => Some(45),
            Kind::Chest(_)
            | Kind::Mount(_)
            | Kind::EnderChest
            | Kind::Enchanting
            | Kind::Lectern
            | Kind::Brewing
            | Kind::Beacon => None,
        }
    }

    /// Результат крафта или точила: забирается целиком и пересчитывается.
    fn craft_output(self) -> Option<usize> {
        match self {
            Kind::Player | Kind::Crafting => Some(0),
            Kind::Grindstone | Kind::Anvil | Kind::Cartography | Kind::Merchant => Some(2),
            Kind::Smithing | Kind::Loom => Some(3),
            Kind::Stonecutter => Some(1),
            _ => None,
        }
    }

    /// Слот брони и её `EquipmentSlot`.
    fn armor(self, slot: usize) -> Option<&'static str> {
        match (self, slot) {
            (Kind::Player, 5) => Some("head"),
            (Kind::Player, 6) => Some("chest"),
            (Kind::Player, 7) => Some("legs"),
            (Kind::Player, 8) => Some("feet"),
            _ => None,
        }
    }

    /// Слот хотбара `n` (0..9) в окне.
    fn hotbar(self, n: usize) -> usize {
        self.inventory_start() + 27 + n
    }
}

/// Свойства предметов, нужные кликам.
pub struct Rules<'a> {
    pub max_stack: &'a dyn Fn(i32) -> i32,
    /// `HorseInventoryMenu` слот седла (0): предмет должен быть седлом.
    pub mount_saddle: Option<i32>,
    /// `HorseInventoryMenu` слот брони (1): лошадиная броня или ковёр ламы.
    pub mount_armor: Option<&'a dyn Fn(i32) -> bool>,
    pub equip: &'a dyn Fn(i32, u32) -> Option<&'static str>,
    /// Для печи: есть ли рецепт и топливо ли это (`isFuel`), ведро ли.
    pub smeltable: &'a dyn Fn(i32) -> bool,
    pub fuel: &'a dyn Fn(i32) -> bool,
    pub bucket: Option<i32>,
    /// Лазурит — единственное, что кладётся во второй слот стола.
    pub lapis: Option<i32>,
    /// Точило: изнашиваемый предмет или стопка с чарами, без сырого патча.
    pub grindable: &'a dyn Fn(&Stack) -> bool,
    pub creative: bool,
    pub can_take_output: bool,
    pub smithing_accept: &'a dyn Fn(usize, i32) -> bool,
    pub loom_accept: &'a dyn Fn(usize, i32) -> bool,
    pub brewing_accept: &'a dyn Fn(usize, i32) -> bool,
    /// Стол картографа: 0 — заполненная карта, 1 — бумага, пустая карта, стекло.
    pub cartography_accept: &'a dyn Fn(usize, &Stack) -> bool,
    /// `#minecraft:beacon_payment_items` для слота оплаты маяка.
    pub beacon_payment: &'a dyn Fn(i32) -> bool,
}

/// Перетаскивание (`QUICK_CRAFT`) между пакетами.
#[derive(Clone, Debug, Default)]
pub struct Drag {
    kind: Option<i8>,
    slots: Vec<usize>,
}

#[chunkwake_units::own_unit]
impl Drag {
    /// Идущее перетаскивание: тип (0 поровну, 1 по одному, 2 клон) и сырые
    /// слоты в порядке добавления. Для `InventoryDragEvent` до отпускания.
    pub fn pending(&self) -> Option<(i8, &[usize])> {
        self.kind
            .filter(|_| !self.slots.is_empty())
            .map(|k| (k, self.slots.as_slice()))
    }
}

/// Окно на время клика. `craft` вызывается, когда игрок забрал результат: он
/// списывает ингредиенты и кладёт новый результат в слот 0.
pub struct Menu<'a> {
    pub kind: Kind,
    pub slots: &'a mut [Slot],
    pub carried: &'a mut Slot,
    pub drag: &'a mut Drag,
    pub rules: &'a Rules<'a>,
    pub craft: &'a mut dyn FnMut(&mut [Slot]),
    /// Что забрали из слота результата (для `crafted`).
    pub taken: Vec<Stack>,
}

fn same(a: &Stack, b: &Stack) -> bool {
    a.same_kind(b)
}

/// Забирает `n` из слота.
fn split(slot: &mut Slot, n: i32) -> Slot {
    let s = slot.as_mut()?;
    let n = n.min(s.count);
    s.count -= n;
    let out = Stack { count: n, ..*s };
    if s.count <= 0 {
        *slot = None;
    }
    (n > 0).then_some(out)
}

impl Menu<'_> {
    fn max(&self, stack: &Stack) -> i32 {
        let base = (self.rules.max_stack)(stack.item);
        chunkwake_protocol::components::max_stack(stack.extra, base).max(1)
    }

    fn slot_max(&self, slot: usize, stack: &Stack) -> i32 {
        let item = stack.item;
        let bucket_fuel =
            self.kind == Kind::Furnace && slot == 1 && Some(item) == self.rules.bucket;
        let enchant_item = self.kind == Kind::Enchanting && slot == 0;
        let grind_input = self.kind == Kind::Grindstone && slot < 2;
        if self.kind.armor(slot).is_some()
            || matches!(self.kind, Kind::Mount(_)) && slot < 2
            || bucket_fuel
            || enchant_item
            || grind_input
            || self.kind == Kind::Brewing && slot < 3
            || self.kind == Kind::Beacon && slot == 0
        {
            1
        } else {
            self.max(stack)
        }
    }

    fn may_place(&self, slot: usize, s: &Stack) -> bool {
        if self.kind.output() == Some(slot) {
            return false;
        }
        // `HorseInventoryMenu`: слот 0 — только седло, слот 1 — броня тела
        // (`#minecraft:can_wear_horse_armor`) или ковёр ламы.
        if matches!(self.kind, Kind::Mount(_)) && slot < 2 {
            return match slot {
                0 => self.rules.mount_saddle == Some(s.item),
                _ => self.rules.mount_armor.is_some_and(|ok| ok(s.item)),
            };
        }
        if self.kind == Kind::Stonecutter && slot == 0 {
            return (self.rules.smeltable)(s.item);
        }
        if let Kind::Crafter(off) = self.kind
            && slot < 9
        {
            return off & (1 << slot) == 0;
        }
        if self.kind == Kind::Smithing && slot < 3 {
            return (self.rules.smithing_accept)(slot, s.item);
        }
        if self.kind == Kind::Loom && slot < 3 {
            return (self.rules.loom_accept)(slot, s.item);
        }
        if self.kind == Kind::Cartography && slot < 2 {
            return (self.rules.cartography_accept)(slot, s);
        }
        if self.kind == Kind::Brewing && slot < 5 {
            return (self.rules.brewing_accept)(slot, s.item);
        }
        if self.kind == Kind::Enchanting && slot == 1 {
            return Some(s.item) == self.rules.lapis;
        }
        if self.kind == Kind::Beacon && slot == 0 {
            return (self.rules.beacon_payment)(s.item);
        }
        if self.kind == Kind::Grindstone && slot < 2 {
            return (self.rules.grindable)(s);
        }
        if self.kind == Kind::Furnace && slot == 1 {
            // `FurnaceFuelSlot`: топливо или пустое ведро.
            return (self.rules.fuel)(s.item) || Some(s.item) == self.rules.bucket;
        }
        match self.kind.armor(slot) {
            Some(want) => (self.rules.equip)(s.item, s.extra) == Some(want),
            None => true,
        }
    }

    /// Выполняет клик; возвращает выброшенное (Q, клик за окном).
    pub fn click(&mut self, slot: i16, button: i8, mode: i32) -> Vec<Stack> {
        let mut thrown = Vec::new();
        if self.kind == Kind::Lectern {
            return thrown;
        }
        let size = self.slots.len();
        // Блок под открытым окном заменили (сундук → воронка): слотов стало
        // меньше, чем у вида окна, и индексы хотбара вышли бы за границы.
        if size < self.kind.size() {
            return thrown;
        }
        let index = (slot >= 0 && (slot as usize) < size).then_some(slot as usize);
        // Результат крафтера (`NonInteractiveResultSlot`): ни взять, ни положить.
        if matches!(self.kind, Kind::Crafter(_)) && index == Some(45) && mode != QUICK_CRAFT {
            return thrown;
        }
        if mode == QUICK_CRAFT {
            self.quick_craft(index, button);
            return thrown;
        }
        if self.drag.kind.is_some() {
            *self.drag = Drag::default();
            return thrown;
        }
        match mode {
            PICKUP | QUICK_MOVE if button == 0 || button == 1 => {
                if slot == OUTSIDE {
                    let n = if button == 0 { i32::MAX } else { 1 };
                    thrown.extend(split(self.carried, n));
                } else if let Some(i) = index {
                    if mode == QUICK_MOVE {
                        self.quick_move(i);
                    } else {
                        self.pickup(i, button == 0);
                    }
                }
            }
            SWAP => {
                if let Some(i) = index {
                    self.swap(i, button);
                }
            }
            CLONE if self.rules.creative && self.carried.is_none() => {
                if let Some(s) = index.and_then(|i| self.slots[i]) {
                    *self.carried = Some(Stack {
                        count: self.max(&s),
                        ..s
                    });
                }
            }
            THROW if self.carried.is_none() => {
                if let Some(i) = index {
                    if self.kind.craft_output() == Some(i) {
                        thrown.extend(self.take_output());
                    } else {
                        let n = if button == 0 { 1 } else { i32::MAX };
                        thrown.extend(split(&mut self.slots[i], n));
                    }
                }
            }
            PICKUP_ALL => {
                if let Some(i) = index {
                    self.pickup_all(i, button);
                }
            }
            _ => {}
        }
        thrown
    }

    /// Забирает результат крафта или точила целиком и пересчитывает его.
    fn take_output(&mut self) -> Slot {
        if !self.rules.can_take_output {
            return None;
        }
        let i = self.kind.craft_output()?;
        let out = self.slots.get_mut(i)?.take()?;
        (self.craft)(self.slots);
        self.taken.push(out);
        Some(out)
    }

    fn pickup(&mut self, i: usize, left: bool) {
        if self.kind.craft_output() == Some(i) {
            if !self.rules.can_take_output {
                return;
            }
            let Some(result) = self.slots[i] else { return };
            match *self.carried {
                None => *self.carried = self.take_output(),
                Some(c) if same(&c, &result) && c.count + result.count <= self.max(&c) => {
                    *self.carried = Some(Stack {
                        count: c.count + result.count,
                        ..c
                    });
                    self.take_output();
                }
                _ => {}
            }
            return;
        }
        match (self.slots[i], *self.carried) {
            (None, None) => {}
            (Some(s), None) => {
                let n = if left { s.count } else { (s.count + 1) / 2 };
                *self.carried = split(&mut self.slots[i], n);
            }
            (None, Some(c)) => {
                if self.may_place(i, &c) {
                    let n = if left { c.count } else { 1 }.min(self.slot_max(i, &c));
                    self.slots[i] = split(self.carried, n);
                }
            }
            (Some(s), Some(c)) => {
                if same(&s, &c) {
                    if self.may_place(i, &c) {
                        let room = self.slot_max(i, &c) - s.count;
                        let n = if left { c.count } else { 1 }.min(room.max(0));
                        if let (Some(dst), Some(_)) =
                            (self.slots[i].as_mut(), split(self.carried, n))
                        {
                            dst.count += n;
                        }
                    }
                } else if self.may_place(i, &c) && c.count <= self.slot_max(i, &c) {
                    self.slots[i] = Some(c);
                    *self.carried = Some(s);
                }
            }
        }
    }

    /// `moveItemStackTo`: доливает такие же стопки, затем первая подходящая пустая ячейка.
    fn move_to(&mut self, stack: &mut Stack, range: std::ops::Range<usize>, reverse: bool) -> bool {
        let order: Vec<usize> = if reverse {
            range.rev().collect()
        } else {
            range.collect()
        };
        let mut moved = false;
        if self.max(stack) > 1 {
            for &j in &order {
                if stack.count == 0 {
                    break;
                }
                let max = self.slot_max(j, stack);
                if let Some(dst) = self.slots[j].as_mut()
                    && same(dst, stack)
                    && dst.count < max
                {
                    let n = stack.count.min(max - dst.count);
                    dst.count += n;
                    stack.count -= n;
                    moved = true;
                }
            }
        }
        if stack.count > 0 {
            for &j in &order {
                if self.slots[j].is_none() && self.may_place(j, stack) {
                    let n = stack.count.min(self.slot_max(j, stack));
                    self.slots[j] = Some(Stack { count: n, ..*stack });
                    stack.count -= n;
                    moved = true;
                    break;
                }
            }
        }
        moved
    }

    /// `quickMoveStack` окна (shift-клик).
    fn quick_move(&mut self, i: usize) {
        let inv = self.kind.inventory_start();
        let hotbar = inv + 27;
        let end = hotbar + 9;
        // `BeaconMenu.quickMoveStack`: в оплату идёт только одиночный предмет.
        if self.kind == Kind::Beacon {
            if i == 0 {
                let Some(mut s) = self.slots[0].take() else {
                    return;
                };
                self.move_to(&mut s, inv..end, false);
                self.slots[0] = (s.count > 0).then_some(s);
            } else if self.slots[0].is_none()
                && let Some(s) = self.slots[i]
                && s.count == 1
                && (self.rules.beacon_payment)(s.item)
            {
                self.slots[0] = self.slots[i].take();
            }
            return;
        }
        if self.kind.craft_output() == Some(i) {
            if !self.rules.can_take_output {
                return;
            }
            // Результат: крафтим, пока влезает и рецепт тот же.
            let Some(first) = self.slots[i] else { return };
            for _ in 0..64 {
                match self.slots[i] {
                    Some(r) if same(&r, &first) => {
                        if matches!(
                            self.kind,
                            Kind::Stonecutter | Kind::Anvil | Kind::Smithing | Kind::Loom
                        ) {
                            let capacity: i32 = (inv..end)
                                .map(|j| match self.slots[j] {
                                    Some(dst) if same(&dst, &r) => {
                                        (self.slot_max(j, &r) - dst.count).max(0)
                                    }
                                    None => self.slot_max(j, &r),
                                    _ => 0,
                                })
                                .sum();
                            if capacity < r.count {
                                break;
                            }
                        }
                        let mut s = r;
                        let before = s.count;
                        self.move_to(&mut s, inv..end, true);
                        if s.count == before {
                            break;
                        }
                        // Как в ванилле: влезла хотя бы часть — ингредиенты списаны, остаток пропадает.
                        self.take_output();
                        if s.count > 0 {
                            break;
                        }
                    }
                    _ => break,
                }
            }
            return;
        }
        let Some(mut s) = self.slots[i] else { return };
        let original = s.count;
        match self.kind {
            Kind::Lectern | Kind::Beacon => return,
            Kind::Player => {
                let armor = match (self.rules.equip)(s.item, s.extra) {
                    Some("head") => Some(5),
                    Some("chest") => Some(6),
                    Some("legs") => Some(7),
                    Some("feet") => Some(8),
                    _ => None,
                };
                let offhand = (self.rules.equip)(s.item, s.extra) == Some("offhand");
                if (1..9).contains(&i) {
                    self.move_to(&mut s, inv..end, false);
                } else if let Some(a) = armor.filter(|&a| self.slots[a].is_none() && i >= inv) {
                    self.move_to(&mut s, a..a + 1, false);
                } else if offhand && self.slots[45].is_none() && i < 45 {
                    self.move_to(&mut s, 45..46, false);
                } else if (inv..hotbar).contains(&i) {
                    self.move_to(&mut s, hotbar..end, false);
                } else if (hotbar..end).contains(&i) {
                    self.move_to(&mut s, inv..hotbar, false);
                } else {
                    self.move_to(&mut s, inv..end, false);
                }
            }
            Kind::Chest(_) | Kind::EnderChest => {
                if i < inv {
                    self.move_to(&mut s, inv..end, true);
                } else {
                    self.move_to(&mut s, 0..inv, false);
                }
            }
            Kind::Merchant => {
                // `MerchantMenu.quickMoveStack`: оплату кладёт только выбор
                // сделки, из инвентаря предмет уходит в хотбар и обратно.
                if i < inv {
                    self.move_to(&mut s, inv..end, false);
                } else if i < hotbar {
                    self.move_to(&mut s, hotbar..end, false);
                } else {
                    self.move_to(&mut s, inv..hotbar, false);
                }
            }
            Kind::Mount(_) => {
                // `AbstractMountInventoryMenu.quickMoveStack`: из игрока
                // сначала броня (1), затем седло (0), затем контейнер.
                if i < inv {
                    self.move_to(&mut s, inv..end, true);
                } else if self.slots[1].is_none() && self.may_place(1, &s) {
                    self.move_to(&mut s, 1..2, false);
                } else if self.slots[0].is_none() && self.may_place(0, &s) {
                    self.move_to(&mut s, 0..1, false);
                } else if !self.move_to(&mut s, 2..inv, false) {
                    if i < hotbar {
                        self.move_to(&mut s, hotbar..end, false);
                    } else {
                        self.move_to(&mut s, inv..hotbar, false);
                    }
                }
            }
            Kind::Furnace => {
                // `AbstractFurnaceMenu.quickMoveStack`.
                if i == 2 {
                    self.move_to(&mut s, inv..end, true);
                } else if i < inv {
                    self.move_to(&mut s, inv..end, false);
                } else if (self.rules.smeltable)(s.item) {
                    self.move_to(&mut s, 0..1, false);
                } else if (self.rules.fuel)(s.item) || Some(s.item) == self.rules.bucket {
                    self.move_to(&mut s, 1..2, false);
                } else if i < hotbar {
                    self.move_to(&mut s, hotbar..end, false);
                } else {
                    self.move_to(&mut s, inv..hotbar, false);
                }
            }
            Kind::Brewing => {
                if i < inv {
                    self.move_to(&mut s, inv..end, true);
                } else if (self.rules.brewing_accept)(4, s.item) && self.slots[4].is_none() {
                    self.move_to(&mut s, 4..5, false);
                } else if (self.rules.brewing_accept)(3, s.item) {
                    self.move_to(&mut s, 3..4, false);
                } else if (self.rules.brewing_accept)(4, s.item) {
                    self.move_to(&mut s, 4..5, false);
                } else if (self.rules.brewing_accept)(0, s.item) {
                    for slot in self.slots.iter_mut().take(3) {
                        if s.count == 0 {
                            break;
                        }
                        if slot.is_none() {
                            *slot = Some(Stack { count: 1, ..s });
                            s.count -= 1;
                        }
                    }
                } else if i < hotbar {
                    self.move_to(&mut s, hotbar..end, false);
                } else {
                    self.move_to(&mut s, inv..hotbar, false);
                }
            }
            Kind::Enchanting => {
                // `EnchantmentMenu.quickMoveStack`: лазурит — во второй слот, иначе один предмет — в первый.
                if i < inv {
                    self.move_to(&mut s, inv..end, true);
                } else if Some(s.item) == self.rules.lapis {
                    self.move_to(&mut s, 1..2, true);
                } else if self.slots[0].is_none() {
                    self.slots[0] = Some(Stack { count: 1, ..s });
                    s.count -= 1;
                }
            }
            Kind::Stonecutter => {
                if i == 0 {
                    self.move_to(&mut s, inv..end, true);
                } else if !self.move_to(&mut s, 0..1, false) {
                    if i < hotbar {
                        self.move_to(&mut s, hotbar..end, false);
                    } else {
                        self.move_to(&mut s, inv..hotbar, false);
                    }
                }
            }
            Kind::Grindstone | Kind::Anvil => {
                // Входы — в инвентарь. Из инвентаря по штуке в каждый свободный вход
                // (`move_to` останавливается на первой пустой ячейке).
                if i < inv {
                    self.move_to(&mut s, inv..end, true);
                } else {
                    let before = s.count;
                    for _ in 0..2 {
                        if s.count == 0 || !self.move_to(&mut s, 0..2, false) {
                            break;
                        }
                    }
                    if s.count == before {
                        if i < hotbar {
                            self.move_to(&mut s, hotbar..end, false);
                        } else {
                            self.move_to(&mut s, inv..hotbar, false);
                        }
                    }
                }
            }
            Kind::Smithing => {
                if i < inv {
                    self.move_to(&mut s, inv..end, true);
                } else if !self.move_to(&mut s, 0..3, false) {
                    if i < hotbar {
                        self.move_to(&mut s, hotbar..end, false);
                    } else {
                        self.move_to(&mut s, inv..hotbar, false);
                    }
                }
            }
            Kind::Cartography => {
                // `CartographyTableMenu.quickMoveStack`: без запасного хода в хотбар.
                if i < inv {
                    self.move_to(&mut s, inv..end, false);
                } else if (self.rules.cartography_accept)(0, &s) {
                    self.move_to(&mut s, 0..1, false);
                } else if (self.rules.cartography_accept)(1, &s) {
                    self.move_to(&mut s, 1..2, false);
                } else if i < hotbar {
                    self.move_to(&mut s, hotbar..end, false);
                } else {
                    self.move_to(&mut s, inv..hotbar, false);
                }
            }
            Kind::Loom => {
                if i < inv {
                    self.move_to(&mut s, inv..end, true);
                } else if !self.move_to(&mut s, 0..3, false) {
                    if i < hotbar {
                        self.move_to(&mut s, hotbar..end, false);
                    } else {
                        self.move_to(&mut s, inv..hotbar, false);
                    }
                }
            }
            Kind::Crafter(_) => {
                // `CrafterMenu.quickMoveStack`.
                if i < inv {
                    self.move_to(&mut s, inv..end, true);
                } else {
                    self.move_to(&mut s, 0..inv, false);
                }
            }
            Kind::Crafting => {
                if i < inv {
                    self.move_to(&mut s, inv..end, false);
                } else if !self.move_to(&mut s, 1..10, false) || s.count > 0 {
                    if i < hotbar {
                        self.move_to(&mut s, hotbar..end, false);
                    } else {
                        self.move_to(&mut s, inv..hotbar, false);
                    }
                }
            }
        }
        if s.count != original {
            self.slots[i] = (s.count > 0).then_some(s);
        }
    }

    fn swap(&mut self, i: usize, button: i8) {
        let target = match button {
            0..=8 => self.kind.hotbar(button as usize),
            40 if self.kind == Kind::Player => 45,
            _ => return,
        };
        if target == i {
            return;
        }
        if self.kind.craft_output() == Some(i) {
            if !self.rules.can_take_output {
                return;
            }
            if self.slots[target].is_none() {
                self.slots[target] = self.take_output();
            }
            return;
        }
        let (src, hot) = (self.slots[i], self.slots[target]);
        match (src, hot) {
            (None, None) => {}
            (Some(_), None) => {
                self.slots[target] = self.slots[i].take();
            }
            (_, Some(h)) => {
                if !self.may_place(i, &h) {
                    return;
                }
                let max = self.slot_max(i, &h);
                if h.count <= max {
                    self.slots[i] = Some(h);
                    self.slots[target] = src;
                } else if src.is_none() {
                    self.slots[i] = split(&mut self.slots[target], max);
                }
            }
        }
    }

    fn pickup_all(&mut self, i: usize, button: i8) {
        let Some(mut c) = *self.carried else { return };
        if self.slots[i].is_some() {
            return;
        }
        let max = self.max(&c);
        let order: Vec<usize> = if button == 0 {
            (0..self.slots.len()).collect()
        } else {
            (0..self.slots.len()).rev().collect()
        };
        for pass in 0..2 {
            for &j in &order {
                if c.count >= max {
                    break;
                }
                if self.kind.output() == Some(j) {
                    continue;
                }
                if let Some(s) = self.slots[j]
                    && same(&s, &c)
                    && !(pass == 0 && s.count >= self.max(&s))
                {
                    let n = (max - c.count).min(s.count);
                    split(&mut self.slots[j], n);
                    c.count += n;
                }
            }
        }
        *self.carried = Some(c);
    }

    /// Перетаскивание: начало (0), добавление слота (1), конец (2).
    fn quick_craft(&mut self, index: Option<usize>, button: i8) {
        let phase = button & 3;
        let kind = (button >> 2) & 3;
        match phase {
            0 => {
                *self.drag = Drag::default();
                let ok = kind == 0 || kind == 1 || (kind == 2 && self.rules.creative);
                if ok && self.carried.is_some() {
                    self.drag.kind = Some(kind);
                }
            }
            1 => {
                let (Some(k), Some(i), Some(c)) = (self.drag.kind, index, *self.carried) else {
                    *self.drag = Drag::default();
                    return;
                };
                let fits = match self.slots[i] {
                    None => true,
                    Some(s) => same(&s, &c),
                };
                if fits
                    && self.may_place(i, &c)
                    && (k == 2 || c.count > self.drag.slots.len() as i32)
                    && !self.drag.slots.contains(&i)
                {
                    self.drag.slots.push(i);
                }
            }
            2 => {
                let drag = std::mem::take(self.drag);
                let (Some(k), Some(c)) = (drag.kind, *self.carried) else {
                    return;
                };
                if drag.slots.is_empty() {
                    return;
                }
                if drag.slots.len() == 1 {
                    self.pickup(drag.slots[0], k == 0);
                    return;
                }
                let per = match k {
                    0 => c.count / drag.slots.len() as i32,
                    1 => 1,
                    _ => self.max(&c),
                };
                let mut left = c.count;
                for &i in &drag.slots {
                    // Слот мог измениться, пока кнопку держали (воронка, другой
                    // игрок): как `canItemQuickReplace` + `mayPlace` в ванили.
                    // Без проверки чужой предмет в слоте превращался в копию
                    // перетаскиваемого — дюп.
                    let Some(slot) = self.slots.get(i).copied() else {
                        continue;
                    };
                    if slot.is_some_and(|s| !same(&s, &c)) || !self.may_place(i, &c) {
                        continue;
                    }
                    let have = slot.map_or(0, |s| s.count);
                    let max = self.slot_max(i, &c);
                    if have >= max {
                        continue;
                    }
                    let put = (have + per).min(max);
                    if k != 2 {
                        left -= put - have;
                    }
                    self.slots[i] = Some(Stack { count: put, ..c });
                }
                *self.carried = (left > 0).then_some(Stack { count: left, ..c });
            }
            _ => *self.drag = Drag::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lectern_book_cannot_be_taken_by_slot_click() {
        let mut slots = vec![Some(Stack::new(7, 1))];
        let mut carried = None;
        let mut drag = Drag::default();
        let rules = Rules {
            max_stack: &|_| 64,
            mount_saddle: None,
            mount_armor: None,
            equip: &|_, _| None,
            smeltable: &|_| false,
            fuel: &|_| false,
            bucket: None,
            lapis: None,
            grindable: &|_| false,
            creative: false,
            can_take_output: true,
            smithing_accept: &|_, _| false,
            loom_accept: &|_, _| false,
            brewing_accept: &|_, _| false,
            cartography_accept: &|_, _| false,
            beacon_payment: &|_| false,
        };
        let mut craft = |_: &mut [Slot]| panic!("lectern must not craft");
        let mut menu = Menu {
            kind: Kind::Lectern,
            slots: &mut slots,
            carried: &mut carried,
            drag: &mut drag,
            rules: &rules,
            craft: &mut craft,
            taken: Vec::new(),
        };
        assert!(menu.click(0, 0, PICKUP).is_empty());
        assert_eq!(menu.slots[0], Some(Stack::new(7, 1)));
        assert_eq!(*menu.carried, None);
    }

    #[test]
    fn loom_shift_consumes_banner_and_dye_but_keeps_pattern() {
        let mut slots = vec![None; Kind::Loom.size()];
        slots[0] = Some(Stack::new(1, 2));
        slots[1] = Some(Stack::new(2, 3));
        slots[2] = Some(Stack::new(3, 1));
        slots[3] = Some(Stack::new(4, 1));
        let mut carried = None;
        let mut drag = Drag::default();
        let rules = Rules {
            max_stack: &|_| 64,
            mount_saddle: None,
            mount_armor: None,
            equip: &|_, _| None,
            smeltable: &|_| false,
            fuel: &|_| false,
            bucket: None,
            lapis: None,
            grindable: &|_| false,
            creative: false,
            can_take_output: true,
            smithing_accept: &|_, _| false,
            loom_accept: &|slot, item| item == slot as i32 + 1,
            brewing_accept: &|_, _| false,
            cartography_accept: &|_, _| false,
            beacon_payment: &|_| false,
        };
        let mut craft = |slots: &mut [Slot]| {
            for slot in &mut slots[..2] {
                let s = slot.as_mut().unwrap();
                s.count -= 1;
                if s.count == 0 {
                    *slot = None;
                }
            }
            slots[3] = (slots[0].is_some() && slots[1].is_some()).then_some(Stack::new(4, 1));
        };
        let mut menu = Menu {
            kind: Kind::Loom,
            slots: &mut slots,
            carried: &mut carried,
            drag: &mut drag,
            rules: &rules,
            craft: &mut craft,
            taken: Vec::new(),
        };
        menu.click(3, 0, QUICK_MOVE);
        assert_eq!(menu.slots[0], None);
        assert_eq!(menu.slots[1], Some(Stack::new(2, 1)));
        assert_eq!(menu.slots[2], Some(Stack::new(3, 1)));
        assert_eq!(menu.slots[39], Some(Stack::new(4, 2)));
    }

    #[test]
    fn smithing_shift_consumes_one_of_each_input_per_result() {
        let mut slots = vec![None; Kind::Smithing.size()];
        for (i, slot) in slots.iter_mut().enumerate().take(3) {
            *slot = Some(Stack::new(i as i32 + 1, 2));
        }
        slots[3] = Some(Stack::new(4, 1));
        let mut carried = None;
        let mut drag = Drag::default();
        let rules = Rules {
            max_stack: &|_| 64,
            mount_saddle: None,
            mount_armor: None,
            equip: &|_, _| None,
            smeltable: &|_| false,
            fuel: &|_| false,
            bucket: None,
            lapis: None,
            grindable: &|_| false,
            creative: false,
            can_take_output: true,
            loom_accept: &|_, _| false,
            brewing_accept: &|_, _| false,
            cartography_accept: &|_, _| false,
            beacon_payment: &|_| false,
            smithing_accept: &|slot, item| item == slot as i32 + 1,
        };
        let mut craft = |slots: &mut [Slot]| {
            for slot in &mut slots[..3] {
                let s = slot.as_mut().unwrap();
                s.count -= 1;
                if s.count == 0 {
                    *slot = None;
                }
            }
            slots[3] = slots[..3]
                .iter()
                .all(Option::is_some)
                .then_some(Stack::new(4, 1));
        };
        let mut menu = Menu {
            kind: Kind::Smithing,
            slots: &mut slots,
            carried: &mut carried,
            drag: &mut drag,
            rules: &rules,
            craft: &mut craft,
            taken: Vec::new(),
        };
        menu.click(3, 0, QUICK_MOVE);
        assert!(menu.slots[..4].iter().all(Option::is_none));
        assert_eq!(menu.slots[39], Some(Stack::new(4, 2)));
    }

    #[test]
    fn anvil_result_cannot_be_taken_without_levels() {
        let mut slots = vec![None; Kind::Anvil.size()];
        slots[0] = Some(Stack::new(1, 1));
        slots[2] = Some(Stack::new(2, 1));
        let mut carried = None;
        let mut drag = Drag::default();
        let mut taken = false;
        let mut craft = |_: &mut [Slot]| taken = true;
        let rules = Rules {
            max_stack: &|_| 64,
            mount_saddle: None,
            mount_armor: None,
            equip: &|_, _| None,
            smeltable: &|_| false,
            fuel: &|_| false,
            bucket: None,
            lapis: None,
            grindable: &|_| false,
            creative: false,
            can_take_output: false,
            loom_accept: &|_, _| false,
            brewing_accept: &|_, _| false,
            cartography_accept: &|_, _| false,
            beacon_payment: &|_| false,
            smithing_accept: &|_, _| false,
        };
        let mut menu = Menu {
            kind: Kind::Anvil,
            slots: &mut slots,
            carried: &mut carried,
            drag: &mut drag,
            rules: &rules,
            craft: &mut craft,
            taken: Vec::new(),
        };
        menu.click(2, 0, PICKUP);
        menu.click(2, 0, QUICK_MOVE);
        menu.click(2, 0, THROW);
        menu.click(2, 0, SWAP);
        assert_eq!(menu.slots[2], Some(Stack::new(2, 1)));
        assert_eq!(*menu.carried, None);
        assert!(!taken);
    }

    #[test]
    fn anvil_shift_requires_room_for_entire_named_stack() {
        let mut slots = vec![Some(Stack::new(9, 64)); Kind::Anvil.size()];
        slots[0] = Some(Stack::new(1, 64));
        slots[1] = None;
        slots[2] = Some(Stack::new(2, 64));
        slots[3] = Some(Stack::new(2, 32));
        let mut carried = None;
        let mut drag = Drag::default();
        let rules = Rules {
            max_stack: &|_| 64,
            mount_saddle: None,
            mount_armor: None,
            equip: &|_, _| None,
            smeltable: &|_| false,
            fuel: &|_| false,
            bucket: None,
            lapis: None,
            grindable: &|_| false,
            creative: false,
            can_take_output: true,
            loom_accept: &|_, _| false,
            brewing_accept: &|_, _| false,
            cartography_accept: &|_, _| false,
            beacon_payment: &|_| false,
            smithing_accept: &|_, _| false,
        };
        let mut craft = |slots: &mut [Slot]| slots[0] = None;
        let mut menu = Menu {
            kind: Kind::Anvil,
            slots: &mut slots,
            carried: &mut carried,
            drag: &mut drag,
            rules: &rules,
            craft: &mut craft,
            taken: Vec::new(),
        };
        menu.click(2, 0, QUICK_MOVE);
        assert_eq!(menu.slots[0], Some(Stack::new(1, 64)));
        assert_eq!(menu.slots[2], Some(Stack::new(2, 64)));
        menu.slots[4] = None;
        menu.click(2, 0, QUICK_MOVE);
        assert_eq!(menu.slots[0], None);
        assert_eq!(menu.slots[2], None);
        assert_eq!(menu.slots[3], Some(Stack::new(2, 64)));
        assert_eq!(menu.slots[4], Some(Stack::new(2, 32)));
    }

    fn st(item: i32, count: i32) -> Slot {
        Some(Stack {
            item,
            count,
            damage: 0,
            extra: 0,
        })
    }

    fn run(
        kind: Kind,
        slots: &mut [Slot],
        carried: &mut Slot,
        clicks: &[(i16, i8, i32)],
    ) -> Vec<Stack> {
        let max = |item: i32| if item == 9 { 1 } else { 64 };
        let equip = |item: i32, _: u32| (item == 9).then_some("head");
        let fuel = |item: i32| item == 7;
        let mount_armor = |item: i32| item == 12;
        let rules = Rules {
            max_stack: &max,
            mount_saddle: Some(11),
            mount_armor: Some(&mount_armor),
            equip: &equip,
            smeltable: &|item| item == 1,
            fuel: &fuel,
            bucket: Some(8),
            lapis: Some(10),
            grindable: &|_| false,
            creative: false,
            can_take_output: true,
            loom_accept: &|_, _| false,
            brewing_accept: &|_, _| false,
            cartography_accept: &|_, _| false,
            beacon_payment: &|_| false,
            smithing_accept: &|_, _| false,
        };
        let mut drag = Drag::default();
        let mut craft = |_: &mut [Slot]| {};
        let mut m = Menu {
            kind,
            slots,
            carried,
            drag: &mut drag,
            rules: &rules,
            craft: &mut craft,
            taken: Vec::new(),
        };
        clicks
            .iter()
            .flat_map(|&(s, b, mode)| m.click(s, b, mode))
            .collect()
    }

    #[test]
    fn stonecutter_takes_one_input_per_result_and_shift_moves_all() {
        let mut slots = vec![None; Kind::Stonecutter.size()];
        slots[0] = st(1, 3);
        slots[1] = st(2, 2);
        let mut carried = None;
        let rules = Rules {
            max_stack: &|_| 64,
            mount_saddle: None,
            mount_armor: None,
            equip: &|_, _| None,
            smeltable: &|item| item == 1,
            fuel: &|_| false,
            bucket: None,
            lapis: None,
            grindable: &|_| false,
            creative: false,
            can_take_output: true,
            loom_accept: &|_, _| false,
            brewing_accept: &|_, _| false,
            cartography_accept: &|_, _| false,
            beacon_payment: &|_| false,
            smithing_accept: &|_, _| false,
        };
        let mut drag = Drag::default();
        let mut craft = |slots: &mut [Slot]| {
            if let Some(input) = slots[0].as_mut() {
                input.count -= 1;
                if input.count == 0 {
                    slots[0] = None;
                }
            }
            slots[1] = slots[0].map(|_| Stack::new(2, 2));
        };
        let mut menu = Menu {
            kind: Kind::Stonecutter,
            slots: &mut slots,
            carried: &mut carried,
            drag: &mut drag,
            rules: &rules,
            craft: &mut craft,
            taken: Vec::new(),
        };
        menu.click(1, 0, PICKUP);
        assert_eq!(
            (menu.slots[0], menu.slots[1], *menu.carried),
            (st(1, 2), st(2, 2), st(2, 2))
        );
        *menu.carried = None;
        menu.click(1, 0, QUICK_MOVE);
        assert_eq!(
            (menu.slots[0], menu.slots[1], menu.slots[37]),
            (None, None, st(2, 4))
        );
        assert_eq!(*menu.carried, None);
    }

    #[test]
    fn stonecutter_shift_requires_room_for_whole_result() {
        let mut slots = vec![st(9, 64); Kind::Stonecutter.size()];
        slots[0] = st(1, 1);
        slots[1] = st(2, 2);
        let mut carried = None;
        run(
            Kind::Stonecutter,
            &mut slots,
            &mut carried,
            &[(1, 0, QUICK_MOVE)],
        );
        assert_eq!((slots[0], slots[1]), (st(1, 1), st(2, 2)));
        slots[2] = st(2, 63);
        run(
            Kind::Stonecutter,
            &mut slots,
            &mut carried,
            &[(1, 0, QUICK_MOVE)],
        );
        assert_eq!(
            (slots[0], slots[1], slots[2]),
            (st(1, 1), st(2, 2), st(2, 63))
        );
    }

    #[test]
    fn stonecutter_shift_merges_only_the_input_that_fits() {
        let mut slots = vec![None; Kind::Stonecutter.size()];
        slots[0] = st(1, 63);
        slots[2] = st(1, 5);
        let mut carried = None;
        run(
            Kind::Stonecutter,
            &mut slots,
            &mut carried,
            &[(2, 0, QUICK_MOVE)],
        );
        assert_eq!((slots[0], slots[2]), (st(1, 64), st(1, 4)));
        slots[3] = st(3, 5);
        run(
            Kind::Stonecutter,
            &mut slots,
            &mut carried,
            &[(3, 0, QUICK_MOVE)],
        );
        assert_eq!((slots[0], slots[3], slots[29]), (st(1, 64), None, st(3, 5)));
    }

    #[test]
    fn pickup_split_and_place() {
        let mut slots = vec![None; 46];
        slots[9] = st(1, 10);
        let mut carried = None;
        run(Kind::Player, &mut slots, &mut carried, &[(9, 1, PICKUP)]);
        assert_eq!((slots[9], carried), (st(1, 5), st(1, 5)));
        run(
            Kind::Player,
            &mut slots,
            &mut carried,
            &[(10, 1, PICKUP), (9, 0, PICKUP)],
        );
        assert_eq!((slots[9], slots[10], carried), (st(1, 9), st(1, 1), None));
        // Броня: камень в слот шлема не кладётся, шлем — кладётся.
        carried = st(1, 1);
        run(Kind::Player, &mut slots, &mut carried, &[(5, 0, PICKUP)]);
        assert_eq!(slots[5], None);
        carried = st(9, 1);
        run(Kind::Player, &mut slots, &mut carried, &[(5, 0, PICKUP)]);
        assert_eq!((slots[5], carried), (st(9, 1), None));
    }

    #[test]
    fn shift_click_and_throw() {
        let mut slots = vec![None; 46];
        slots[9] = st(1, 64);
        slots[36] = st(1, 60);
        slots[20] = st(9, 1);
        let mut carried = None;
        run(
            Kind::Player,
            &mut slots,
            &mut carried,
            &[(9, 0, QUICK_MOVE), (20, 0, QUICK_MOVE)],
        );
        assert_eq!(
            (slots[9], slots[36], slots[37]),
            (None, st(1, 64), st(1, 60))
        );
        assert_eq!((slots[20], slots[5]), (None, st(9, 1)));
        let thrown = run(
            Kind::Player,
            &mut slots,
            &mut carried,
            &[(36, 0, THROW), (37, 1, THROW)],
        );
        assert_eq!(thrown, vec![st(1, 1).unwrap(), st(1, 60).unwrap()]);
        // Сундук: из сундука — в инвентарь с конца.
        let mut chest = vec![None; 27 + 36];
        chest[0] = st(2, 5);
        run(
            Kind::Chest(27),
            &mut chest,
            &mut carried,
            &[(0, 0, QUICK_MOVE)],
        );
        assert_eq!(chest[62], st(2, 5));
    }

    #[test]
    fn mount_menu_layout_and_equipment_slots() {
        assert_eq!(
            (Kind::Mount(0).inventory_start(), Kind::Mount(0).size()),
            (2, 38)
        );
        assert_eq!(
            (Kind::Mount(5).inventory_start(), Kind::Mount(5).size()),
            (17, 53)
        );
        // Слот 0 принимает только седло, слот 1 — только броню тела.
        let mut slots = vec![None; Kind::Mount(5).size()];
        let mut carried = st(3, 2);
        run(Kind::Mount(5), &mut slots, &mut carried, &[(0, 0, PICKUP)]);
        assert_eq!((slots[0], carried), (None, st(3, 2)));
        carried = st(11, 1);
        run(Kind::Mount(5), &mut slots, &mut carried, &[(0, 0, PICKUP)]);
        assert_eq!((slots[0], carried), (st(11, 1), None));
        carried = st(12, 1);
        run(Kind::Mount(5), &mut slots, &mut carried, &[(0, 0, PICKUP)]);
        assert_eq!((slots[0], carried), (st(11, 1), st(12, 1)));
        run(Kind::Mount(5), &mut slots, &mut carried, &[(1, 0, PICKUP)]);
        assert_eq!((slots[1], carried), (st(12, 1), None));
        // Сундук (2..) принимает любой предмет.
        carried = st(3, 2);
        run(Kind::Mount(5), &mut slots, &mut carried, &[(2, 0, PICKUP)]);
        assert_eq!((slots[2], carried), (st(3, 2), None));
        // Shift-клик из инвентаря: броня в 1, седло в 0, остальное в сундук.
        let mut slots = vec![None; Kind::Mount(5).size()];
        slots[17] = st(4, 1);
        slots[18] = st(11, 1);
        slots[19] = st(12, 1);
        slots[20] = st(11, 1);
        run(
            Kind::Mount(5),
            &mut slots,
            &mut carried,
            &[
                (17, 0, QUICK_MOVE),
                (18, 0, QUICK_MOVE),
                (19, 0, QUICK_MOVE),
                (20, 0, QUICK_MOVE),
            ],
        );
        assert_eq!((slots[0], slots[1]), (st(11, 1), st(12, 1)));
        assert_eq!((slots[2], slots[3]), (st(4, 1), st(11, 1)));
        assert_eq!((slots[17], slots[18]), (None, None));
    }

    #[test]
    fn mount_without_chest_equips_saddle_and_armor_by_shift_click() {
        let mut slots = vec![None; Kind::Mount(0).size()];
        slots[2] = st(11, 1);
        slots[3] = st(12, 1);
        let mut carried = None;
        run(
            Kind::Mount(0),
            &mut slots,
            &mut carried,
            &[(2, 0, QUICK_MOVE), (3, 0, QUICK_MOVE)],
        );
        assert_eq!((slots[0], slots[1]), (st(11, 1), st(12, 1)));
        assert_eq!((slots[2], slots[3]), (None, None));
    }

    #[test]
    fn furnace_shift_click() {
        let mut slots = vec![None; 39];
        slots[3] = st(1, 5);
        slots[4] = st(7, 2);
        slots[5] = st(2, 1);
        let mut carried = None;
        run(
            Kind::Furnace,
            &mut slots,
            &mut carried,
            &[(3, 0, QUICK_MOVE), (4, 0, QUICK_MOVE), (5, 0, QUICK_MOVE)],
        );
        assert_eq!(
            (slots[0], slots[1], slots[30]),
            (st(1, 5), st(7, 2), st(2, 1))
        );
        // В результат класть нельзя, а забирать половину — можно.
        slots[2] = st(9, 1);
        carried = st(2, 1);
        run(Kind::Furnace, &mut slots, &mut carried, &[(2, 0, PICKUP)]);
        assert_eq!(slots[2], st(9, 1));
        carried = None;
        slots[2] = st(3, 4);
        run(Kind::Furnace, &mut slots, &mut carried, &[(2, 1, PICKUP)]);
        assert_eq!((slots[2], carried), (st(3, 2), st(3, 2)));
    }

    #[test]
    fn brewing_shift_routes_bottles_reagent_and_fuel() {
        let mut slots = vec![None; Kind::Brewing.size()];
        slots[5] = Some(Stack::new(1, 3)); // бутылки
        slots[6] = Some(Stack::new(2, 2)); // реагент
        slots[7] = Some(Stack::new(3, 2)); // огненный порошок
        let mut carried = None;
        let mut drag = Drag::default();
        let rules = Rules {
            max_stack: &|_| 64,
            mount_saddle: None,
            mount_armor: None,
            equip: &|_, _| None,
            smeltable: &|_| false,
            fuel: &|_| false,
            bucket: None,
            lapis: None,
            grindable: &|_| false,
            creative: false,
            can_take_output: true,
            smithing_accept: &|_, _| false,
            loom_accept: &|_, _| false,
            brewing_accept: &|slot, item| match slot {
                0..=2 => item == 1,
                3 => item == 2,
                4 => item == 3,
                _ => false,
            },
            cartography_accept: &|_, _| false,
            beacon_payment: &|_| false,
        };
        let mut craft = |_: &mut [Slot]| {};
        let mut menu = Menu {
            kind: Kind::Brewing,
            slots: &mut slots,
            carried: &mut carried,
            drag: &mut drag,
            rules: &rules,
            craft: &mut craft,
            taken: Vec::new(),
        };
        for slot in 5..=7 {
            menu.click(slot, 0, QUICK_MOVE);
        }
        assert_eq!(menu.slots[..3], [Some(Stack::new(1, 1)); 3]);
        assert_eq!(menu.slots[3], Some(Stack::new(2, 2)));
        assert_eq!(menu.slots[4], Some(Stack::new(3, 2)));
    }

    #[test]
    fn cartography_shift_routes_map_and_paper_and_takes_one_of_each() {
        // 1 — заполненная карта, 2 — бумага, 9 — прочее.
        let mut slots = vec![None; Kind::Cartography.size()];
        slots[3] = Some(Stack::new(1, 3));
        slots[4] = Some(Stack::new(2, 5));
        slots[5] = Some(Stack::new(9, 1));
        let mut carried = None;
        let mut drag = Drag::default();
        let rules = Rules {
            max_stack: &|_| 64,
            mount_saddle: None,
            mount_armor: None,
            equip: &|_, _| None,
            smeltable: &|_| false,
            fuel: &|_| false,
            bucket: None,
            lapis: None,
            grindable: &|_| false,
            creative: false,
            can_take_output: true,
            smithing_accept: &|_, _| false,
            loom_accept: &|_, _| false,
            brewing_accept: &|_, _| false,
            cartography_accept: &|slot, s| s.item == slot as i32 + 1,
            beacon_payment: &|_| false,
        };
        let mut craft = |slots: &mut [Slot]| {
            for slot in &mut slots[..2] {
                let s = slot.as_mut().unwrap();
                s.count -= 1;
                if s.count == 0 {
                    *slot = None;
                }
            }
            slots[2] = (slots[0].is_some() && slots[1].is_some()).then_some(Stack::new(7, 1));
        };
        let mut menu = Menu {
            kind: Kind::Cartography,
            slots: &mut slots,
            carried: &mut carried,
            drag: &mut drag,
            rules: &rules,
            craft: &mut craft,
            taken: Vec::new(),
        };
        menu.click(3, 0, QUICK_MOVE);
        menu.click(4, 0, QUICK_MOVE);
        assert_eq!(menu.slots[0], Some(Stack::new(1, 3)));
        assert_eq!(menu.slots[1], Some(Stack::new(2, 5)));
        // Прочее во входы не идёт: уходит в хотбар.
        menu.click(5, 0, QUICK_MOVE);
        assert_eq!(menu.slots[5], None);
        assert_eq!(menu.slots[30], Some(Stack::new(9, 1)));
        menu.slots[2] = Some(Stack::new(7, 1));
        menu.click(2, 0, PICKUP);
        assert_eq!(*menu.carried, Some(Stack::new(7, 1)));
        assert_eq!(menu.slots[0], Some(Stack::new(1, 2)));
        assert_eq!(menu.slots[1], Some(Stack::new(2, 4)));
        assert_eq!(menu.slots[2], Some(Stack::new(7, 1)));
    }

    /// `MerchantMenu.quickMoveStack`: из инвентаря в слоты оплаты не кладёт,
    /// а товар забирает, пока сделка возможна.
    #[test]
    fn merchant_shift_swaps_rows_and_repeats_the_trade() {
        let mut slots = vec![None; Kind::Merchant.size()];
        slots[3] = st(4, 5);
        slots[0] = st(5, 25);
        slots[2] = st(6, 1);
        let mut carried = None;
        let mut drag = Drag::default();
        let rules = Rules {
            max_stack: &|_| 64,
            mount_saddle: None,
            mount_armor: None,
            equip: &|_, _| None,
            smeltable: &|_| false,
            fuel: &|_| false,
            bucket: None,
            lapis: None,
            grindable: &|_| false,
            creative: false,
            can_take_output: true,
            smithing_accept: &|_, _| false,
            loom_accept: &|_, _| false,
            brewing_accept: &|_, _| false,
            cartography_accept: &|_, _| false,
            beacon_payment: &|_| false,
        };
        // Сделка: 10 штук за одну.
        let mut craft = |slots: &mut [Slot]| {
            let pay = slots[0].as_mut().unwrap();
            pay.count -= 10;
            slots[2] = (pay.count >= 10).then_some(Stack::new(6, 1));
        };
        let mut menu = Menu {
            kind: Kind::Merchant,
            slots: &mut slots,
            carried: &mut carried,
            drag: &mut drag,
            rules: &rules,
            craft: &mut craft,
            taken: Vec::new(),
        };
        menu.click(3, 1, QUICK_MOVE);
        assert_eq!((menu.slots[1], menu.slots[3]), (None, None));
        assert_eq!(menu.slots[30], st(4, 5));
        menu.click(30, 0, QUICK_MOVE);
        assert_eq!(menu.slots[3], st(4, 5));
        menu.click(2, 1, QUICK_MOVE);
        assert_eq!(menu.slots[0], st(5, 5));
        assert_eq!(menu.slots[2], None);
        assert_eq!(menu.slots[38], st(6, 2));
    }

    #[test]
    fn drag_and_double_click() {
        let mut slots = vec![None; 46];
        let mut carried = st(1, 10);
        run(
            Kind::Player,
            &mut slots,
            &mut carried,
            &[
                (OUTSIDE, 0, QUICK_CRAFT),
                (9, 1, QUICK_CRAFT),
                (10, 1, QUICK_CRAFT),
                (11, 1, QUICK_CRAFT),
                (OUTSIDE, 2, QUICK_CRAFT),
            ],
        );
        assert_eq!(
            (slots[9], slots[10], slots[11], carried),
            (st(1, 3), st(1, 3), st(1, 3), st(1, 1))
        );
        run(
            Kind::Player,
            &mut slots,
            &mut carried,
            &[(12, 0, PICKUP_ALL)],
        );
        assert_eq!((slots[9], carried), (None, st(1, 10)));
        // Обмен с хотбаром.
        slots[9] = st(2, 1);
        run(Kind::Player, &mut slots, &mut carried, &[(9, 3, SWAP)]);
        assert_eq!((slots[9], slots[39]), (None, st(2, 1)));
    }
}
