//! События блоков, мира, транспорта и механизмов для плагинов (номера
//! 240–309, обработчики — `WorldEventTable.java`).
//!
//! Правило одно: без слушателей цена — проверка бита. Замки перед вызовом
//! не держать: обработчик зовёт обратно в мир.

use super::*;
use std::fmt::Write;

/// `x y z`.
pub(super) fn xyz([x, y, z]: [i32; 3]) -> String {
    format!("{x} {y} {z}")
}

/// Ответ обработчика нового состояния: `c`, `s <состояние>` или пусто.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum StateReply<'a> {
    Cancel,
    Keep,
    Replace(&'a str),
}

pub(super) fn state_reply(reply: Option<&str>) -> StateReply<'_> {
    match reply {
        Some("c") => StateReply::Cancel,
        Some(r) => r
            .strip_prefix("s ")
            .map_or(StateReply::Keep, StateReply::Replace),
        None => StateReply::Keep,
    }
}

#[own_unit]
impl PlayPlan {
    pub(super) fn wants(&self, kind: Event) -> bool {
        self.hooks().is_some_and(|h| h.listens(kind))
    }

    /// `WorldBorderBoundsChangeEvent`: размер и тики из события, `None` — отменено.
    pub(crate) fn border_bounds_event(
        &self,
        dim: Dimension,
        old: f64,
        new: f64,
        ticks: i64,
    ) -> Option<(f64, i64)> {
        let reply = self.sync_event(Event::BorderBoundsChange, || {
            format!("{} {old} {new} {}", dim.key(), ticks.max(0))
        });
        let r = reply.as_deref().map_or("", str::trim);
        if r == "c" {
            return None;
        }
        let mut f = r.split(' ');
        let size = f.next().and_then(|v| v.parse::<f64>().ok()).unwrap_or(new);
        Some((size, f.next().and_then(|v| v.parse().ok()).unwrap_or(ticks)))
    }

    /// `WorldBorderCenterChangeEvent`: центр из события, `None` — отменено.
    pub(crate) fn border_center_event(&self, dim: Dimension, x: f64, z: f64) -> Option<(f64, f64)> {
        let reply = self.sync_event(Event::BorderCenterChange, || {
            let b = self.vars.border(dim);
            format!("{} {} {} {x} {z}", dim.key(), b.center_x, b.center_z)
        });
        let r = reply.as_deref().map_or("", str::trim);
        if r == "c" {
            return None;
        }
        let mut f = r.split(' ').filter_map(|v| v.parse::<f64>().ok());
        Some((f.next().unwrap_or(x), f.next().unwrap_or(z)))
    }

    /// Граница доехала: `WorldBorderBoundsChangeFinishEvent`.
    pub(super) fn settle_borders(&self, now: i64) {
        for (dim, from, to, ticks) in self.vars.settle_borders(now) {
            self.notify_event(Event::BorderBoundsFinish, Uuid::nil(), || {
                format!("{} {from} {to} {ticks}", dim.key())
            });
        }
    }

    /// Белый список с `WhitelistStateUpdateEvent`; `false` — не изменился.
    pub(crate) fn set_whitelisted(&self, name: &str, on: bool) -> bool {
        if self.world_cancelled(Event::WhitelistStateUpdate, || {
            let uuid = self
                .player_uuid_by_name(name)
                .map_or_else(|| "-".to_owned(), |u| u.to_string());
            format!("{name} {} {uuid}", if on { "ADDED" } else { "REMOVED" })
        }) {
            return false;
        }
        self.vars
            .update_access(commands::state::AccessList::Whitelist, name, Some(on))
    }

    /// `TNTPrimeEvent`; `by` — виновник, `from` — блок, от которого загорелось.
    pub(super) fn tnt_prime_cancelled(
        &self,
        [x, y, z]: [i32; 3],
        cause: &str,
        by: Option<u128>,
        from: Option<[i32; 3]>,
    ) -> bool {
        self.world_cancelled(Event::TntPrime, || {
            let by = by.map_or_else(|| "-".to_owned(), |u| self.token_of(u));
            let from = from.map_or_else(|| "- - -".to_owned(), |[x, y, z]| format!("{x} {y} {z}"));
            format!("{x} {y} {z} {cause} {by} {from}")
        })
    }

    /// `Player.causeFoodExhaustion`: событие и расход сытости.
    pub(super) fn exhaust(&self, uuid: Uuid, v: &mut survival::Vitals, amount: f32, reason: &str) {
        if amount <= 0.0 {
            return;
        }
        let reply = self.sync_player_event(Event::EntityExhaustion, uuid, || {
            format!("{reason} {amount}")
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => {}
            Some(r) => v.exhaust(r.parse().unwrap_or(amount)),
            None => v.exhaust(amount),
        }
    }

    /// Событие мира из тика с ответом «только отмена».
    pub(super) fn world_cancelled(&self, kind: Event, arg: impl FnOnce() -> String) -> bool {
        self.sync_event(kind, arg).is_some_and(|r| r == "c")
    }

    /// Событие о будущем состоянии блока: `None` — отменено, иначе
    /// состояние, которое следует поставить (плагин может подменить).
    pub(super) fn state_event(
        &self,
        kind: Event,
        pos: [i32; 3],
        new: u32,
        extra: impl FnOnce() -> String,
    ) -> Option<u32> {
        if !self.wants(kind) {
            return Some(new);
        }
        let reply = self.sync_event(kind, || {
            format!("{} {}\n{}", xyz(pos), extra(), self.state_string(new))
        });
        match state_reply(reply.as_deref()) {
            StateReply::Cancel => None,
            StateReply::Keep => Some(new),
            StateReply::Replace(s) => Some(self.parse_state(s).unwrap_or(new)),
        }
    }

    /// Событие и `set_block`; `false` — отменено.
    pub(super) fn set_with_event(
        &self,
        kind: Event,
        pos: [i32; 3],
        new: u32,
        extra: impl FnOnce() -> String,
    ) -> bool {
        match self.state_event(kind, pos, new, extra) {
            Some(state) => {
                self.set_block(pos, state);
                true
            }
            None => false,
        }
    }

    /// `BlockGrowEvent`.
    pub(super) fn grow_block(&self, pos: [i32; 3], new: u32) -> bool {
        self.set_with_event(Event::BlockGrow, pos, new, String::new)
    }

    /// `BlockSpreadEvent` от блока `source`.
    pub(super) fn spread_block(&self, pos: [i32; 3], new: u32, source: [i32; 3]) -> bool {
        self.set_with_event(Event::BlockSpread, pos, new, || xyz(source))
    }

    /// `BlockFadeEvent`.
    pub(super) fn fade_block(&self, pos: [i32; 3], new: u32) -> bool {
        let done = self.set_with_event(Event::BlockFade, pos, new, String::new);
        if done && !self.survival.placement.support.is_empty() {
            self.redstone_update(&crate::redstone::around(pos));
        }
        done
    }

    /// `BlockFormEvent`.
    pub(super) fn form_block(&self, pos: [i32; 3], new: u32) -> bool {
        self.set_with_event(Event::BlockForm, pos, new, String::new)
    }

    /// `EntityBlockFormEvent`: блок образовала сущность `by` (токен).
    pub(super) fn form_block_by(&self, pos: [i32; 3], new: u32, by: &str) -> bool {
        self.set_with_event(Event::BlockForm, pos, new, || by.to_owned())
    }

    /// `CauldronLevelChangeEvent`: `reason` и сущность-виновник (`-` — нет).
    pub(super) fn cauldron_event(
        &self,
        pos: [i32; 3],
        new: u32,
        reason: &str,
        by: impl FnOnce() -> String,
    ) -> Option<u32> {
        self.state_event(Event::CauldronLevel, pos, new, || {
            format!("{reason} {}", by())
        })
    }

    /// `BlockPhysicsEvent` соседям изменившегося блока одним вызовом: соседи
    /// отменённого события убираются из реакции (`None`).
    pub(super) fn physics_event(&self, source: [i32; 3], neighbours: &mut [Option<u32>; 6]) {
        let mut sent = [usize::MAX; 6];
        let mut arg = xyz(source);
        let mut n = 0;
        for (d, state) in neighbours.iter().enumerate() {
            let Some(state) = *state else { continue };
            if state == AIR {
                continue;
            }
            let at = crate::redstone::step(source, d);
            let _ = write!(arg, "\n{} {}", xyz(at), self.state_string(state));
            sent[n] = d;
            n += 1;
        }
        if n == 0 {
            return;
        }
        let Some(reply) = self.sync_event(Event::BlockPhysics, || arg) else {
            return;
        };
        for (i, c) in reply.bytes().take(n).enumerate() {
            if c == b'1' {
                neighbours[sent[i]] = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_reply_forms() {
        assert_eq!(state_reply(None), StateReply::Keep);
        assert_eq!(state_reply(Some("")), StateReply::Keep);
        assert_eq!(state_reply(Some("c")), StateReply::Cancel);
        assert_eq!(
            state_reply(Some("s minecraft:snow[layers=2]")),
            StateReply::Replace("minecraft:snow[layers=2]")
        );
    }
}

// --- игрок, инструменты, дроп ---

thread_local! {
    /// Кто сейчас удобряет костной мукой (нулевой — раздатчик): рост внутри
    /// `bonemeal_at` даёт `BlockFertilizeEvent` и `StructureGrowEvent` с мукой.
    static BONEMEAL: std::cell::Cell<Option<Uuid>> = const { std::cell::Cell::new(None) };
}

/// Выполнить рост как удобрение от `by`.
pub(super) fn bonemealing<R>(by: Uuid, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Uuid>);
    impl Drop for Restore {
        fn drop(&mut self) {
            BONEMEAL.set(self.0);
        }
    }
    let _restore = Restore(BONEMEAL.replace(Some(by)));
    f()
}

/// `org.bukkit.TreeType` по фиче дерева.
pub(super) fn tree_type(feature: &str) -> &'static str {
    match feature {
        "fancy_oak" => "BIG_TREE",
        "spruce" => "REDWOOD",
        "mega_spruce" => "MEGA_REDWOOD",
        "mega_pine" => "MEGA_PINE",
        "mega_jungle_tree" => "JUNGLE",
        "jungle_tree" => "SMALL_JUNGLE",
        "birch" => "BIRCH",
        "acacia" => "ACACIA",
        "dark_oak" => "DARK_OAK",
        "cherry" => "CHERRY",
        "pale_oak_bonemeal" => "PALE_OAK",
        "mangrove" => "MANGROVE",
        "tall_mangrove" => "TALL_MANGROVE",
        "red_poplar" | "orange_poplar" | "yellow_poplar" => "POPLAR",
        _ => "TREE",
    }
}

/// Инструменты нотного блока: имя свойства → `org.bukkit.Instrument`.
const INSTRUMENTS: [(&str, &str); 6] = [
    ("harp", "PIANO"),
    ("basedrum", "BASS_DRUM"),
    ("snare", "SNARE_DRUM"),
    ("hat", "STICKS"),
    ("bass", "BASS_GUITAR"),
    ("dragon", "DRAGON"),
];

/// Имя свойства `instrument` → Bukkit; остальные совпадают заглавными.
pub(super) fn bukkit_instrument(prop: &str) -> String {
    INSTRUMENTS
        .iter()
        .find(|(p, _)| *p == prop)
        .map_or_else(|| prop.to_ascii_uppercase(), |(_, b)| (*b).to_owned())
}

/// Обратное к [`bukkit_instrument`].
pub(super) fn instrument_prop(bukkit: &str) -> String {
    INSTRUMENTS
        .iter()
        .find(|(_, b)| *b == bukkit)
        .map_or_else(|| bukkit.to_ascii_lowercase(), |(p, _)| (*p).to_owned())
}

#[own_unit]
impl PlayPlan {
    pub(super) fn stack_lines(&self, head: String, stacks: &[Stack]) -> String {
        let mut arg = head;
        for s in stacks {
            arg.push('\n');
            arg.push_str(&self.slot_line(Some(*s)));
        }
        arg
    }

    /// Ответ `i` со строками стопок; `None` — плагин дроп не менял.
    pub(super) fn replaced_stacks(&self, reply: &str) -> Option<Vec<Stack>> {
        let mut lines = reply.split('\n');
        (lines.next() == Some("i")).then(|| {
            lines
                .filter_map(|l| crate::stack_nbt::from_line(l, |n| self.item_id(n)))
                .collect()
        })
    }

    /// `BlockDropItemEvent`: дроп сломанного игроком блока; отмена — пусто.
    pub(super) async fn drop_item_event(
        &self,
        uuid: Uuid,
        pos: [i32; 3],
        state: u32,
        loot: Vec<Stack>,
    ) -> Vec<Stack> {
        if loot.is_empty() || !self.wants(Event::BlockDropItem) {
            return loot;
        }
        let reply = self
            .plugin_event(Event::BlockDropItem, uuid, || {
                self.stack_lines(format!("{} {}", xyz(pos), self.state_string(state)), &loot)
            })
            .await;
        match reply.as_deref() {
            Some("c") => Vec::new(),
            Some(r) => self.replaced_stacks(r).unwrap_or(loot),
            None => loot,
        }
    }

    /// `BlockBreakBlockEvent` (поршень, жидкость смыла блок): дроп можно менять.
    pub(super) fn break_block_block_event(
        &self,
        pos: [i32; 3],
        source: [i32; 3],
        loot: Vec<Stack>,
    ) -> Vec<Stack> {
        if !self.wants(Event::BlockBreakBlock) {
            return loot;
        }
        let reply = self.sync_event(Event::BlockBreakBlock, || {
            self.stack_lines(format!("{} {}", xyz(pos), xyz(source)), &loot)
        });
        reply.and_then(|r| self.replaced_stacks(&r)).unwrap_or(loot)
    }

    /// `BlockDestroyEvent`: блок без игрока ломается сам. `None` — отменено,
    /// иначе — выпадет ли дроп.
    pub(super) fn destroy_event(&self, pos: [i32; 3], state: u32) -> Option<bool> {
        let drop = self.vars.flag("block_drops");
        let reply = self.sync_event(Event::BlockDestroy, || {
            format!(
                "{} {} 0 {}",
                xyz(pos),
                self.state_string(state),
                u8::from(drop)
            )
        });
        match reply.as_deref() {
            Some("c") => None,
            Some("1") => Some(true),
            Some("0") => Some(false),
            _ => Some(drop),
        }
    }

    /// Удобрение одиночного блока: `BlockFertilizeEvent`; `false` — отменено.
    /// Вне костной муки события нет.
    pub(super) fn fertilize_event(&self, changes: &[([i32; 3], u32)]) -> bool {
        let Some(by) = BONEMEAL.get() else {
            return true;
        };
        let Some(&(at, _)) = changes.first() else {
            return true;
        };
        if !self.wants(Event::BlockFertilize) {
            return true;
        }
        self.sync_player_event(Event::BlockFertilize, by, || {
            self.block_lines(xyz(at), changes)
        })
        .is_none_or(|r| r != "c")
    }

    fn block_lines(&self, head: String, blocks: &[([i32; 3], u32)]) -> String {
        let mut arg = head;
        for &(at, state) in blocks {
            let _ = write!(arg, "\n{} {}", xyz(at), self.state_string(state));
        }
        arg
    }

    /// `StructureGrowEvent` выросшего дерева (и `BlockFertilizeEvent` следом,
    /// если это мука); `false` — не расти.
    pub(super) fn structure_grow_event(
        &self,
        origin: [i32; 3],
        feature: &str,
        blocks: &FastMap<[i32; 3], u32>,
    ) -> bool {
        let bonemeal = BONEMEAL.get();
        if !self.wants(Event::StructureGrow) && bonemeal.is_none() {
            return true;
        }
        let list: Vec<([i32; 3], u32)> = blocks.iter().map(|(&p, &s)| (p, s)).collect();
        if self.wants(Event::StructureGrow) {
            let by = bonemeal.unwrap_or(Uuid::nil());
            let reply = self.sync_player_event(Event::StructureGrow, by, || {
                let head = format!(
                    "{} {} {}",
                    xyz(origin),
                    tree_type(feature),
                    u8::from(bonemeal.is_some())
                );
                self.block_lines(head, &list)
            });
            if reply.as_deref() == Some("c") {
                return false;
            }
        }
        self.fertilize_event(&list)
    }

    /// `NotePlayEvent`: `None` — отменено, иначе инструмент (свойство) и нота.
    pub(super) fn note_event(
        &self,
        pos: [i32; 3],
        instrument: &str,
        note: i32,
    ) -> Option<(String, i32)> {
        let reply = self.sync_event(Event::NotePlay, || {
            format!("{} {} {note}", xyz(pos), bukkit_instrument(instrument))
        });
        match reply.as_deref() {
            Some("c") => None,
            Some(r) => Some(
                r.split_once(' ')
                    .and_then(|(i, n)| Some((instrument_prop(i), n.parse().ok()?)))
                    .unwrap_or_else(|| (instrument.to_owned(), note)),
            ),
            None => Some((instrument.to_owned(), note)),
        }
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;

    #[test]
    fn instruments_round_trip_and_tree_types() {
        for prop in ["harp", "basedrum", "hat", "bass", "iron_xylophone", "pling"] {
            assert_eq!(instrument_prop(&bukkit_instrument(prop)), prop);
        }
        assert_eq!(bukkit_instrument("harp"), "PIANO");
        assert_eq!(tree_type("mega_spruce"), "MEGA_REDWOOD");
        assert_eq!(tree_type("oak"), "TREE");
    }
}

// --- механизмы ---

/// Ответ `FurnaceBurnEvent`: `время горит(1|0)`.
pub(super) fn parse_burn(reply: &str) -> Option<(i32, bool)> {
    let (time, burning) = reply.split_once(' ')?;
    Some((time.parse().ok()?, burning == "1"))
}

/// События печи: вызываются из [`crate::furnace::Furnace::tick`] без замков.
pub(super) struct FurnaceEvents<'a> {
    pub(super) plan: &'a PlayPlan,
    pub(super) pos: [i32; 3],
}

impl crate::furnace::Hooks for FurnaceEvents<'_> {
    fn burn(&self, fuel: Stack, time: i32) -> Option<(i32, bool)> {
        let reply = self.plan.sync_event(Event::FurnaceBurn, || {
            format!(
                "{} {time}\n{}",
                xyz(self.pos),
                self.plan.slot_line(Some(fuel))
            )
        });
        match reply.as_deref() {
            Some("c") => None,
            Some(r) => Some(parse_burn(r).unwrap_or((time, true))),
            None => Some((time, true)),
        }
    }

    fn start(&self, input: Stack, time: i32) -> i32 {
        self.plan
            .sync_event(Event::FurnaceStartSmelt, || {
                format!(
                    "{} {time}\n{}",
                    xyz(self.pos),
                    self.plan.slot_line(Some(input))
                )
            })
            .and_then(|r| r.parse().ok())
            .unwrap_or(time)
    }

    fn smelt(&self, input: Stack, result: Stack) -> Option<Stack> {
        let reply = self.plan.sync_event(Event::FurnaceSmelt, || {
            format!(
                "{}\n{}\n{}",
                xyz(self.pos),
                self.plan.slot_line(Some(input)),
                self.plan.slot_line(Some(result))
            )
        });
        match reply.as_deref() {
            Some("c") => None,
            Some(r) => Some(
                r.strip_prefix("r ")
                    .and_then(|l| crate::stack_nbt::from_line(l, |n| self.plan.item_id(n)))
                    .unwrap_or(result),
            ),
            None => Some(result),
        }
    }
}

#[own_unit]
impl PlayPlan {
    /// Есть слушатели событий печи: тогда печи тикают вне общего замка.
    pub(super) fn furnace_listeners(&self) -> bool {
        self.wants(Event::FurnaceBurn)
            || self.wants(Event::FurnaceSmelt)
            || self.wants(Event::FurnaceStartSmelt)
    }

    /// `BrewingStandFuelEvent` и `BrewEvent` по разнице состояния стойки до и
    /// после тика; отмена возвращает прежнее.
    pub(super) fn brewing_events(
        &self,
        pos: [i32; 3],
        before: &crate::brewing::Stand,
        stand: &mut crate::brewing::Stand,
        leftover: &mut Slot,
    ) {
        if before.time <= 0
            && stand.time > 0
            && let Some(reagent) = stand.slots[3]
            && self.wants(Event::BrewingStart)
        {
            let reply = self.sync_event(Event::BrewingStart, || {
                format!(
                    "{} {}\n{}",
                    xyz(pos),
                    stand.time,
                    self.slot_line(Some(reagent))
                )
            });
            let reply = reply.unwrap_or_default();
            let mut times = reply.split(' ').filter_map(|v| v.parse::<i32>().ok());
            if let (Some(time), Some(total)) = (times.next(), times.next()) {
                stand.time = time;
                stand.total_time = total.max(1);
            }
        }
        let refuelled = before.fuel <= 0 && stand.fuel > 0;
        if refuelled
            && let Some(fuel) = before.slots[4]
            && self.wants(Event::BrewingStandFuel)
        {
            let reply = self.sync_event(Event::BrewingStandFuel, || {
                format!(
                    "{} 20\n{}",
                    xyz(pos),
                    self.slot_line(Some(Stack { count: 1, ..fuel }))
                )
            });
            match reply.as_deref() {
                Some("c") => {
                    *stand = before.clone();
                    return;
                }
                Some(r) => {
                    if let Some((power, consumes)) = parse_burn(r) {
                        stand.fuel += power - 20;
                        if !consumes {
                            stand.slots[4] = before.slots[4];
                        }
                    }
                }
                None => {}
            }
        }
        let brewed = before.time == 1 && stand.time == 0 && before.slots[..4] != stand.slots[..4];
        if !brewed || !self.wants(Event::Brew) {
            return;
        }
        let reply = self.sync_event(Event::Brew, || {
            let mut arg = format!("{} {}", xyz(pos), stand.fuel);
            for slot in before.slots[..3].iter().chain(&stand.slots[..3]) {
                arg.push('\n');
                arg.push_str(&self.slot_line(*slot));
            }
            // Обработчик читает три прежние бутылки и три результата.
            arg
        });
        match reply.as_deref() {
            Some("c") => {
                stand.slots = before.slots;
                *leftover = None;
            }
            Some(r) => {
                if let Some(rest) = r.strip_prefix("i\n") {
                    for (slot, line) in stand.slots.iter_mut().take(3).zip(rest.split('\n')) {
                        *slot = crate::stack_nbt::from_line(line, |n| self.item_id(n));
                    }
                }
            }
            None => {}
        }
    }

    /// `CrafterCraftEvent`: `None` — отменено, иначе результат.
    pub(super) fn crafter_event(&self, pos: [i32; 3], result: Stack) -> Option<Stack> {
        if !self.wants(Event::CrafterCraft) {
            return Some(result);
        }
        let reply = self.sync_event(Event::CrafterCraft, || {
            format!("{}\n{}", xyz(pos), self.slot_line(Some(result)))
        });
        match reply.as_deref() {
            Some("c") => None,
            Some(r) => Some(
                r.strip_prefix("r ")
                    .and_then(|l| crate::stack_nbt::from_line(l, |n| self.item_id(n)))
                    .unwrap_or(result),
            ),
            None => Some(result),
        }
    }

    /// `BeaconEffectEvent` игроку; `false` — отменено.
    pub(super) fn beacon_effect_event(
        &self,
        pos: [i32; 3],
        uuid: Uuid,
        effect: &survival::Effect,
        primary: bool,
    ) -> bool {
        self.sync_player_event(Event::BeaconEffect, uuid, || {
            format!(
                "{} {} {} {} {}",
                xyz(pos),
                self.effect_name(effect.id).unwrap_or("minecraft:speed"),
                effect.amplifier,
                effect.duration,
                u8::from(primary)
            )
        })
        .is_none_or(|r| r != "c")
    }
}

// --- транспорт, мир ---

/// Где транспорт был прошлым тиком: для `VehicleMoveEvent`.
type Seen = FastMap<i32, ([f64; 3], f32)>;

static VEHICLES: std::sync::LazyLock<Mutex<Seen>> = std::sync::LazyLock::new(Default::default);

#[own_unit]
impl PlayPlan {
    /// `VehicleCreateEvent` только что появившейся лодки или вагонетки;
    /// `false` — плагин отменил, сущность убрана.
    pub(super) fn vehicle_created(&self, id: i32) -> bool {
        if !self.wants(Event::VehicleCreate) {
            return true;
        }
        let token = self.event_entity(id);
        if !self.world_cancelled(Event::VehicleCreate, || token) {
            return true;
        }
        self.sim().boats.lock().unwrap().remove(&id);
        self.sim().minecarts.lock().unwrap().remove(&id);
        self.hub.remove_tracked(&[id]);
        false
    }

    /// `VehicleDamageEvent`, а если удар ломает — `VehicleDestroyEvent`.
    /// `None` — отменено, иначе урон (плагин может сменить).
    /// `accumulated` — накопленное и порог поломки в тех же единицах.
    pub(super) fn vehicle_hit(
        &self,
        uuid: Uuid,
        id: i32,
        amount: f32,
        creative: bool,
        accumulated: Option<f32>,
    ) -> Option<f32> {
        if !self.wants(Event::VehicleDamage) && !self.wants(Event::VehicleDestroy) {
            return Some(amount);
        }
        let token = self.event_entity(id);
        let mut amount = amount;
        let reply = self.sync_player_event(Event::VehicleDamage, uuid, || {
            format!("{token} P:{uuid} {amount}")
        });
        match reply.as_deref() {
            Some("c") => return None,
            Some(r) => amount = r.parse().unwrap_or(amount),
            None => {}
        }
        let breaks = creative || accumulated.is_some_and(|a| a + amount * 10.0 > 40.0);
        if breaks
            && self
                .sync_player_event(Event::VehicleDestroy, uuid, || format!("{token} P:{uuid}"))
                .is_some_and(|r| r == "c")
        {
            return None;
        }
        Some(amount)
    }

    /// `VehicleUpdateEvent` и `VehicleMoveEvent` — после тика транспорта,
    /// пачкой и без ожидания: отменить движение в Bukkit нельзя.
    pub(super) fn vehicle_tick_events(&self) {
        let (update, moved) = (
            self.wants(Event::VehicleUpdate),
            self.wants(Event::VehicleMove),
        );
        if !update && !moved {
            return;
        }
        let mut list: Vec<(i32, [f64; 3], f32)> = self
            .sim()
            .boats
            .lock()
            .unwrap()
            .iter()
            .map(|(&id, b)| (id, b.pos, b.yaw))
            .collect();
        list.extend(
            self.sim()
                .minecarts
                .lock()
                .unwrap()
                .iter()
                .map(|(&id, e)| (id, e.cart.pos, e.cart.yaw)),
        );
        if list.is_empty() {
            return;
        }
        let mut updates = String::new();
        let mut moves = String::new();
        for (id, pos, yaw) in list {
            let token = self.event_entity(id);
            if update {
                let _ = writeln!(updates, "{token}");
            }
            if moved {
                let from = VEHICLES.lock().unwrap().insert(id, (pos, yaw));
                if let Some((f, fy)) = from.filter(|&old| old != (pos, yaw)) {
                    let _ = writeln!(
                        moves,
                        "{token} {} {} {} {fy} 0 {} {} {} {yaw} 0",
                        f[0], f[1], f[2], pos[0], pos[1], pos[2]
                    );
                }
            }
        }
        if !updates.is_empty() {
            self.notify_event(Event::VehicleUpdate, Uuid::nil(), || updates);
        }
        if !moves.is_empty() {
            self.notify_event(Event::VehicleMove, Uuid::nil(), || moves);
        }
    }

    /// `HangingBreakEvent` без игрока (опора, взрыв); `false` — отменено.
    pub(super) fn hanging_break_event(&self, id: i32, cause: &str) -> bool {
        if !self.wants(Event::HangingPhysics) {
            return true;
        }
        let token = self.event_entity(id);
        !self.world_cancelled(Event::HangingPhysics, || format!("{token} {cause}"))
    }

    /// `TimeSkipEvent` при переводе часов на полное время `to`: `None` —
    /// отменено, иначе новое полное время.
    pub(crate) fn time_skip(&self, reason: &str, to: i64) -> Option<i64> {
        let now = self.day_time.load(Ordering::Relaxed);
        let skip = to.saturating_sub(now);
        match self
            .sync_event(Event::TimeSkip, || format!("{reason} {skip}"))
            .as_deref()
        {
            Some("c") => None,
            Some(r) => Some(
                r.parse::<i64>()
                    .map_or(to, |v| now.saturating_add(v).max(0)),
            ),
            None => Some(to),
        }
    }

    /// `PortalCreateEvent` до постройки; `false` — отменено.
    pub(super) fn portal_create_event(
        &self,
        reason: &str,
        blocks: impl FnOnce() -> Vec<([i32; 3], u32)>,
    ) -> bool {
        if !self.wants(Event::PortalCreate) {
            return true;
        }
        let list = blocks();
        !self.world_cancelled(Event::PortalCreate, || {
            self.block_lines(format!("- {reason}"), &list)
        })
    }
}

#[own_unit]
impl PlayPlan {
    /// `SpawnChangeEvent`: прежняя точка; событие уходит без ожидания, плагин
    /// читает новую из мира уже после записи.
    pub(crate) fn spawn_change_event(&self) {
        self.notify_event(Event::SpawnChange, Uuid::nil(), || {
            let [x, y, z] = self
                .vars
                .world_spawn(self.active_dim().key())
                .unwrap_or(self.spawn);
            format!("{x} {y} {z}")
        });
    }

    /// `WorldDifficultyChangeEvent` — только уведомление.
    pub(crate) fn difficulty_event(&self, level: u8) {
        self.notify_event(Event::Difficulty, Uuid::nil(), || level.to_string());
    }

    /// `WorldGameRuleChangeEvent`: `None` — отменено, иначе значение.
    pub(crate) fn gamerule_event(
        &self,
        rule: &str,
        value: &str,
        sender: Option<Uuid>,
    ) -> Option<String> {
        let reply = self.sync_player_event(Event::GameRule, sender.unwrap_or(Uuid::nil()), || {
            format!("{rule} {value}")
        });
        match reply {
            Some(r) if r == "c" => None,
            Some(r) if !r.is_empty() => Some(r),
            _ => Some(value.to_owned()),
        }
    }
}
