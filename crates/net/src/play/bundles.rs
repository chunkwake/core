//! `BundleItem` и `BundleContents` (26.3): вес мешка, вставка, извлечение,
//! выбор предмета и тайминг выброса при удержании.

use chunkwake_protocol::components::{self, Extra};
use chunkwake_protocol::inventory::{Slot, Stack};

/// Сколько тиков длится удержание (`BundleItem.getUseDuration`).
pub const USE_TICKS: i32 = 200;

pub const INSERT: &str = "minecraft:item.bundle.insert";
pub const INSERT_FAIL: &str = "minecraft:item.bundle.insert_fail";
pub const REMOVE_ONE: &str = "minecraft:item.bundle.remove_one";
pub const DROP: &str = "minecraft:item.bundle.drop_contents";

/// Клик по мешку: обычный клик продолжается или этот клик уже съеден.
#[derive(Debug)]
pub enum ClickOutcome {
    Pass,
    Done(Option<&'static str>),
}

/// Удержание мешка в руке. `remaining` — как `onUseTick`: 200 на первом тике.
#[derive(Clone, Copy, Debug)]
pub struct Hold {
    pub slot: usize,
    pub item: i32,
    pub remaining: i32,
    pub main_hand: bool,
}

#[derive(Clone, Copy)]
struct Frac {
    n: i64,
    d: i64,
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a.max(1)
}

#[chunkwake_units::own_unit]
impl Frac {
    fn new(n: i64, d: i64) -> Option<Self> {
        if d == 0 {
            return None;
        }
        let (n, d) = if d < 0 { (-n, -d) } else { (n, d) };
        let g = gcd(n.unsigned_abs(), d.unsigned_abs()) as i64;
        Some(Self { n: n / g, d: d / g })
    }

    fn zero() -> Self {
        Self { n: 0, d: 1 }
    }

    fn add(self, other: Self) -> Option<Self> {
        let n = i128::from(self.n) * i128::from(other.d) + i128::from(other.n) * i128::from(self.d);
        let d = i128::from(self.d) * i128::from(other.d);
        if d <= 0 || n > i64::MAX as i128 || d > i64::MAX as i128 {
            return None;
        }
        Self::new(n as i64, d as i64)
    }

    fn mul_int(self, k: i64) -> Option<Self> {
        let n = i128::from(self.n) * i128::from(k);
        if n > i64::MAX as i128 {
            return None;
        }
        Self::new(n as i64, self.d)
    }
}

fn same_kind(a: &Stack, b: &Stack) -> bool {
    a.item == b.item && a.damage == b.damage && a.extra == b.extra
}

/// Вес одной штуки. Мешок — всегда 1/16 (даже пустой). Улей с пчёлами — 1.
/// Вложенный мешок тяжелее целого — ошибка, вставить его нельзя.
fn item_weight<M, B>(stack: &Stack, max_stack: &M, is_bundle: &B, depth: u8) -> Option<Frac>
where
    M: Fn(i32) -> i32,
    B: Fn(i32) -> bool,
{
    if depth > 4 {
        return None;
    }
    if is_bundle(stack.item) {
        let inner = components::get(stack.extra);
        if !inner.bundle.is_empty() {
            let total = total_weight(&inner.bundle, max_stack, is_bundle, depth + 1)?;
            if total.n > total.d {
                return None;
            }
        }
        return Frac::new(1, 16);
    }
    if !components::get(stack.extra).bees.is_empty() {
        return Frac::new(1, 1);
    }
    let max = i64::from(max_stack(stack.item).max(1));
    Frac::new(1, max)
}

fn total_weight<M, B>(items: &[Stack], max_stack: &M, is_bundle: &B, depth: u8) -> Option<Frac>
where
    M: Fn(i32) -> i32,
    B: Fn(i32) -> bool,
{
    let mut total = Frac::zero();
    for stack in items {
        let unit = item_weight(stack, max_stack, is_bundle, depth)?;
        total = total.add(unit.mul_int(i64::from(stack.count))?)?;
    }
    Some(total)
}

/// Сколько ещё штук такого веса влезет (`(1 - weight) / unit`, целая часть).
fn room_for(weight: Frac, unit: Frac) -> i64 {
    if unit.n <= 0 || weight.n >= weight.d {
        return 0;
    }
    let num = (i128::from(weight.d) - i128::from(weight.n)) * i128::from(unit.d);
    let den = i128::from(weight.d) * i128::from(unit.n);
    if den <= 0 {
        0
    } else {
        (num / den).clamp(0, i64::MAX as i128) as i64
    }
}

fn open(stack: &Stack) -> Extra {
    let mut extra = (*components::get(stack.extra)).clone();
    if extra.bundle.is_empty() {
        extra.bundle_selected = -1;
    }
    extra
}

/// `BundleContents.Mutable.tryInsert`: новая стопка встаёт в начало,
/// одинаковая сливается и тоже переезжает в начало.
pub fn try_insert<M, B, C>(
    bundle: &mut Stack,
    incoming: &mut Stack,
    max_stack: &M,
    is_bundle: &B,
    can_fit: &C,
) -> i32
where
    M: Fn(i32) -> i32,
    B: Fn(i32) -> bool,
    C: Fn(&Stack) -> bool,
{
    if incoming.count <= 0 || !can_fit(incoming) {
        return 0;
    }
    let Some(unit) = item_weight(incoming, max_stack, is_bundle, 0) else {
        return 0;
    };
    let mut extra = open(bundle);
    let Some(total) = total_weight(&extra.bundle, max_stack, is_bundle, 0) else {
        return 0;
    };
    let amount = (i64::from(incoming.count))
        .min(room_for(total, unit))
        .max(0) as i32;
    if amount == 0 {
        return 0;
    }
    if let Some(i) = extra.bundle.iter().position(|st| same_kind(st, incoming)) {
        let mut merged = extra.bundle.remove(i);
        merged.count = merged.count.saturating_add(amount);
        extra.bundle.insert(0, merged);
    } else {
        let mut split = *incoming;
        split.count = amount;
        extra.bundle.insert(0, split);
    }
    incoming.count -= amount;
    bundle.extra = components::intern(extra);
    amount
}

/// `Mutable.removeOne`: выбранная стопка целиком, иначе первая (самая новая).
/// Выбор после этого сбрасывается.
pub fn take_one(stack: &mut Stack) -> Option<Stack> {
    let current = components::get(stack.extra);
    if current.bundle.is_empty() {
        return None;
    }
    let mut extra = (*current).clone();
    let index = if extra.bundle_selected < 0 || extra.bundle_selected as usize >= extra.bundle.len()
    {
        0
    } else {
        extra.bundle_selected as usize
    };
    let taken = extra.bundle.remove(index);
    extra.bundle_selected = -1;
    stack.extra = components::intern(extra);
    Some(taken)
}

fn clear_selection(stack: &mut Stack) {
    let current = components::get(stack.extra);
    if current.bundle.is_empty() || current.bundle_selected < 0 {
        return;
    }
    let mut extra = (*current).clone();
    extra.bundle_selected = -1;
    stack.extra = components::intern(extra);
}

/// `BundleContents.toggleSelectedItem`. Индекс вне списка или повтор того же — сброс.
pub fn select(stack: &mut Stack, index: i32) {
    let current = components::get(stack.extra);
    if current.bundle.is_empty() {
        return;
    }
    let len = current.bundle.len();
    let mut extra = (*current).clone();
    let outside = index < 0 || index as usize >= len;
    extra.bundle_selected = if outside || index == extra.bundle_selected {
        -1
    } else {
        index
    };
    stack.extra = components::intern(extra);
}

pub fn contents(stack: &Stack) -> Vec<Stack> {
    components::get(stack.extra).bundle.clone()
}

/// `overrideStackedOnOther` / `overrideOtherStackedOnMe`.
/// Левый клик — primary, правый — secondary.
pub fn on_click<M, B, C>(
    slot: &mut Slot,
    carried: &mut Slot,
    left: bool,
    max_stack: M,
    is_bundle: B,
    can_fit: C,
) -> ClickOutcome
where
    M: Fn(i32) -> i32,
    B: Fn(i32) -> bool,
    C: Fn(&Stack) -> bool,
{
    let carried_is = carried.as_ref().is_some_and(|s| is_bundle(s.item));
    let slot_is = slot.as_ref().is_some_and(|s| is_bundle(s.item));
    if carried_is && left && slot.is_some() {
        let n = {
            let bundle = carried.as_mut().unwrap();
            let incoming = slot.as_mut().unwrap();
            try_insert(bundle, incoming, &max_stack, &is_bundle, &can_fit)
        };
        if slot.as_ref().is_some_and(|s| s.count <= 0) {
            *slot = None;
        }
        return ClickOutcome::Done(Some(if n > 0 { INSERT } else { INSERT_FAIL }));
    }
    if carried_is && !left && slot.is_none() {
        return extract_into(carried, slot);
    }
    if slot_is && left && carried.is_some() {
        let n = {
            let bundle = slot.as_mut().unwrap();
            let incoming = carried.as_mut().unwrap();
            try_insert(bundle, incoming, &max_stack, &is_bundle, &can_fit)
        };
        if carried.as_ref().is_some_and(|s| s.count <= 0) {
            *carried = None;
        }
        return ClickOutcome::Done(Some(if n > 0 { INSERT } else { INSERT_FAIL }));
    }
    if slot_is && !left && carried.is_none() {
        return extract_into(slot, carried);
    }
    if slot_is && let Some(bundle) = slot.as_mut() {
        clear_selection(bundle);
    }
    ClickOutcome::Pass
}

fn extract_into(source: &mut Slot, dest: &mut Slot) -> ClickOutcome {
    let Some(bundle) = source.as_mut() else {
        return ClickOutcome::Done(None);
    };
    match take_one(bundle) {
        Some(item) => {
            *dest = Some(item);
            ClickOutcome::Done(Some(REMOVE_ONE))
        }
        None => ClickOutcome::Done(None),
    }
}

/// `BundleItem.onUseTick`: первый тик (200) выбрасывает, следующие девять —
/// через один, дальше каждый тик.
pub fn drop_this_tick(remaining: i32) -> bool {
    let first = remaining == USE_TICKS;
    !(!first && remaining >= USE_TICKS - 10 && remaining % 2 != 0)
}

/// Один тик удержания. `remaining == 0` значит «отпустить».
pub fn pulse(slots: &mut [Slot], hold: &mut Hold, held_slot: usize, stop: bool) -> Option<Stack> {
    let in_hand = !hold.main_hand || hold.slot == held_slot;
    let same = slots
        .get(hold.slot)
        .copied()
        .flatten()
        .is_some_and(|s| s.item == hold.item);
    if stop || !in_hand || !same || hold.remaining <= 0 {
        hold.remaining = 0;
        return None;
    }
    let remaining = hold.remaining;
    hold.remaining -= 1;
    if !drop_this_tick(remaining) {
        return None;
    }
    let stack = slots.get_mut(hold.slot)?.as_mut()?;
    take_one(stack)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chunkwake_protocol::components::HiveBee;

    fn max_of(item: i32) -> i32 {
        if item == 2 { 16 } else { 64 }
    }

    fn is_bundle(item: i32) -> bool {
        item == 1
    }

    fn can_fit(stack: &Stack) -> bool {
        stack.item != 9
    }

    fn bundle(items: Vec<Stack>, selected: i32) -> Stack {
        Stack {
            extra: components::intern(Extra {
                bundle: items,
                bundle_selected: selected,
                ..Default::default()
            }),
            ..Stack::new(1, 1)
        }
    }

    fn bees() -> Stack {
        Stack {
            extra: components::intern(Extra {
                bees: vec![HiveBee {
                    kind: 11,
                    entity: vec![10],
                    ticks_in_hive: 0,
                    min_ticks_in_hive: 0,
                }],
                ..Default::default()
            }),
            ..Stack::new(8, 1)
        }
    }

    #[test]
    fn bundle_contents_follow_vanilla_weight() {
        let mut sack = bundle(Vec::new(), -1);
        let mut cobble = Stack::new(3, 64);
        assert_eq!(
            try_insert(&mut sack, &mut cobble, &max_of, &is_bundle, &can_fit),
            64
        );
        assert_eq!(cobble.count, 0);
        assert_eq!(contents(&sack).len(), 1);
        assert_eq!(contents(&sack)[0].count, 64);
        let mut extra = Stack::new(3, 1);
        assert_eq!(
            try_insert(&mut sack, &mut extra, &max_of, &is_bundle, &can_fit),
            0
        );
        assert_eq!(extra.count, 1);

        let mut sack = bundle(Vec::new(), -1);
        let mut pearl = Stack::new(2, 1);
        assert_eq!(
            try_insert(&mut sack, &mut pearl, &max_of, &is_bundle, &can_fit),
            1
        );
        let mut more = Stack::new(2, 20);
        assert_eq!(
            try_insert(&mut sack, &mut more, &max_of, &is_bundle, &can_fit),
            15
        );
        assert_eq!(more.count, 5);
        assert_eq!(contents(&sack)[0].count, 16);

        let mut sack = bundle(vec![Stack::new(3, 32)], -1);
        let mut stone = Stack::new(4, 10);
        assert_eq!(
            try_insert(&mut sack, &mut stone, &max_of, &is_bundle, &can_fit),
            10
        );
        let inside = contents(&sack);
        assert_eq!(inside[0].item, 4);
        assert_eq!(inside[1].item, 3);

        let mut sack = bundle(vec![Stack::new(3, 32), Stack::new(4, 1)], -1);
        let mut more_cobble = Stack::new(3, 40);
        assert_eq!(
            try_insert(&mut sack, &mut more_cobble, &max_of, &is_bundle, &can_fit),
            31
        );
        let inside = contents(&sack);
        assert_eq!(inside[0].item, 3);
        assert_eq!(inside[0].count, 63);
        assert_eq!(inside[1].item, 4);
        assert_eq!(more_cobble.count, 9);

        let mut sack = bundle(Vec::new(), -1);
        let mut hive = bees();
        hive.count = 2;
        assert_eq!(
            try_insert(&mut sack, &mut hive, &max_of, &is_bundle, &can_fit),
            1
        );
        assert_eq!(hive.count, 1);
        assert_eq!(
            try_insert(&mut sack, &mut hive, &max_of, &is_bundle, &can_fit),
            0
        );

        let mut outer = bundle(Vec::new(), -1);
        let mut inner = bundle(Vec::new(), -1);
        assert_eq!(
            try_insert(&mut outer, &mut inner, &max_of, &is_bundle, &can_fit),
            1
        );
        let heavy = bundle(vec![Stack::new(3, 65)], -1);
        let mut heavy = heavy;
        assert_eq!(
            try_insert(&mut outer, &mut heavy, &max_of, &is_bundle, &can_fit),
            0
        );
        assert_eq!(heavy.count, 1);

        let mut shulker = Stack::new(9, 1);
        let mut sack = bundle(Vec::new(), -1);
        assert_eq!(
            try_insert(&mut sack, &mut shulker, &max_of, &is_bundle, &can_fit),
            0
        );
        assert!(contents(&sack).is_empty());

        let mut sack = bundle(vec![Stack::new(4, 1), Stack::new(3, 5)], 1);
        let taken = take_one(&mut sack).unwrap();
        assert_eq!(taken.item, 3);
        assert_eq!(taken.count, 5);
        assert_eq!(components::get(sack.extra).bundle_selected, -1);
        let taken = take_one(&mut sack).unwrap();
        assert_eq!(taken.item, 4);
        assert!(take_one(&mut sack).is_none());

        let mut sack = bundle(
            vec![Stack::new(3, 1), Stack::new(4, 1), Stack::new(2, 1)],
            -1,
        );
        select(&mut sack, 2);
        assert_eq!(components::get(sack.extra).bundle_selected, 2);
        select(&mut sack, 2);
        assert_eq!(components::get(sack.extra).bundle_selected, -1);
        select(&mut sack, 9);
        assert_eq!(components::get(sack.extra).bundle_selected, -1);

        assert!(drop_this_tick(200));
        assert!(!drop_this_tick(199));
        assert!(drop_this_tick(198));
        assert!(!drop_this_tick(191));
        assert!(drop_this_tick(190));
        assert!(drop_this_tick(189));

        let mut slots = vec![Some(bundle(vec![Stack::new(3, 2), Stack::new(4, 1)], -1))];
        let mut hold = Hold {
            slot: 0,
            item: 1,
            remaining: 200,
            main_hand: true,
        };
        let first = pulse(&mut slots, &mut hold, 0, false).unwrap();
        assert_eq!(first.item, 3);
        assert_eq!(hold.remaining, 199);
        assert!(pulse(&mut slots, &mut hold, 0, false).is_none());
        assert_eq!(hold.remaining, 198);
        assert!(pulse(&mut slots, &mut hold, 1, false).is_none());
        assert_eq!(hold.remaining, 0);
    }

    #[test]
    fn bundle_contents_clicks_insert_and_extract() {
        let mut carried = Some(bundle(Vec::new(), -1));
        let mut slot = Some(Stack::new(3, 10));
        match on_click(&mut slot, &mut carried, true, max_of, is_bundle, can_fit) {
            ClickOutcome::Done(Some(sound)) => assert_eq!(sound, INSERT),
            other => panic!("expected insert, {other:?}"),
        }
        assert!(slot.is_none());
        assert_eq!(contents(carried.as_ref().unwrap())[0].count, 10);

        let mut empty = None;
        match on_click(&mut empty, &mut carried, false, max_of, is_bundle, can_fit) {
            ClickOutcome::Done(Some(sound)) => assert_eq!(sound, REMOVE_ONE),
            other => panic!("expected extract, {other:?}"),
        }
        assert_eq!(empty.unwrap().item, 3);
        assert!(contents(carried.as_ref().unwrap()).is_empty());

        let mut slot = Some(bundle(vec![Stack::new(4, 3)], -1));
        let mut carried = Some(Stack::new(3, 5));
        match on_click(&mut slot, &mut carried, true, max_of, is_bundle, can_fit) {
            ClickOutcome::Done(Some(INSERT)) => {}
            other => panic!("expected insert onto bundle, {other:?}"),
        }
        assert!(carried.is_none());
        assert_eq!(contents(slot.as_ref().unwrap())[0].item, 3);

        let mut carried = None;
        match on_click(&mut slot, &mut carried, false, max_of, is_bundle, can_fit) {
            ClickOutcome::Done(Some(REMOVE_ONE)) => {}
            other => panic!("expected cursor extract, {other:?}"),
        }
        assert_eq!(carried.unwrap().item, 3);

        let mut carried = None;
        let before = slot;
        match on_click(&mut slot, &mut carried, true, max_of, is_bundle, can_fit) {
            ClickOutcome::Pass => {}
            other => panic!("empty cursor keeps the click, {other:?}"),
        }
        assert!(carried.is_none());
        assert_eq!(slot.unwrap().item, before.unwrap().item);

        let mut carried = Some(bundle(Vec::new(), -1));
        let mut shulker = Some(Stack::new(9, 1));
        match on_click(&mut shulker, &mut carried, true, max_of, is_bundle, can_fit) {
            ClickOutcome::Done(Some(INSERT_FAIL)) => {}
            other => panic!("expected fail, {other:?}"),
        }
        assert_eq!(shulker.unwrap().count, 1);
    }
}
