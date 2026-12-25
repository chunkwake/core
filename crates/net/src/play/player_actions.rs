//! События действий игрока.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `FoodLevelChangeEvent`: `уровень [предмет]` → `None` при отмене, иначе
    /// уровень (плагин мог сменить).
    pub(super) async fn food_event(
        &self,
        uuid: Uuid,
        level: i32,
        item: Option<&str>,
    ) -> Option<i32> {
        let reply = self
            .plugin_event(Event::FoodLevel, uuid, || match item {
                Some(item) => format!("{level} {item}"),
                None => level.to_string(),
            })
            .await;
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            Some(r) => Some(r.parse().unwrap_or(level)),
            None => Some(level),
        }
    }

    /// `HangingPlaceEvent` (`ТИП x y z ГРАНЬ`, координаты новой сущности) или
    /// `HangingBreakByEntityEvent` (`ТИП id x y z`) → `c` отменяет.
    pub(crate) fn hanging_cancelled(
        &self,
        kind: Event,
        uuid: Uuid,
        entity: &str,
        id: i32,
        pos: [i32; 3],
        face: i32,
    ) -> bool {
        self.sync_player_event(kind, uuid, || {
            let ty = entity.trim_start_matches("minecraft:").to_ascii_uppercase();
            if kind == Event::HangingPlace {
                let face =
                    ["DOWN", "UP", "NORTH", "SOUTH", "WEST", "EAST"][face.clamp(0, 5) as usize];
                format!("{ty} {} {} {} {face}", pos[0], pos[1], pos[2])
            } else {
                format!("{ty} {id} {} {} {}", pos[0], pos[1], pos[2])
            }
        })
        .is_some_and(|r| r.trim() == "c")
    }

    /// `VehicleEnterEvent`/`VehicleExitEvent`: `ТИП id x y z` → `c` отменяет.
    pub(crate) fn vehicle_cancelled(
        &self,
        kind: Event,
        uuid: Uuid,
        entity: &str,
        id: i32,
        pos: [f64; 3],
    ) -> bool {
        self.sync_player_event(kind, uuid, || {
            let ty = entity.trim_start_matches("minecraft:").to_ascii_uppercase();
            format!("{ty} {id} {} {} {}", pos[0], pos[1], pos[2])
        })
        .is_some_and(|r| r.trim() == "c")
    }

    /// `VehicleExitEvent` без права отмены, как Paper `removePassenger` с
    /// `suppressCancellation` и выход из уничтоженного транспорта: лодка
    /// разбита или утонула, вагонетку сломали, клиент
    /// уже сошёл сам. Ответ не ждём (вызывается и под блокировками тика);
    /// в Java событие уходит, только если `uuid` — игрок в сети.
    pub(crate) fn exit_notice(&self, uuid: Uuid, entity: &str, id: i32, pos: [f64; 3]) {
        if let Some(h) = self.hooks().filter(|h| h.listens(Event::VehicleExit)) {
            let ty = entity.trim_start_matches("minecraft:").to_ascii_uppercase();
            let _ = h.event(
                Event::VehicleExit,
                uuid,
                format!("{ty} {id} {} {} {}", pos[0], pos[1], pos[2]),
            );
        }
    }

    /// Шифт на транспорте: `VehicleExitEvent` (отмена — игрок остаётся).
    pub(super) fn exit_cancelled(&self, uuid: Uuid) -> bool {
        if self.dismount_cancelled(uuid) {
            return true;
        }
        if !self.hooks().is_some_and(|h| h.listens(Event::VehicleExit)) {
            return false;
        }
        let found = self.boat_of_rider(uuid).or_else(|| {
            self.cart_of_rider(uuid)
                .map(|(id, pos)| ("minecraft:minecart".to_owned(), id, pos))
        });
        found.is_some_and(|(kind, id, pos)| {
            self.vehicle_cancelled(Event::VehicleExit, uuid, &kind, id, pos)
        })
    }

    /// `PlayerItemConsumeEvent` перед тем, как еда или зелье подействуют:
    /// `стопка HAND|OFF_HAND` → `c` отменяет.
    pub(super) async fn consume_cancelled(&self, uuid: Uuid, stack: Slot, slot: usize) -> bool {
        let hand = if slot == survival::OFFHAND {
            "OFF_HAND"
        } else {
            "HAND"
        };
        self.plugin_event(Event::Consume, uuid, || {
            format!("{hand}\n{}", self.slot_line(stack))
        })
        .await
        .is_some_and(|r| r.trim() == "c")
    }

    /// `PlayerSwapHandItemsEvent`: `main` пойдёт в основную руку, `off` — во
    /// вторую. `None` — отмена; иначе итоговые стопки (плагин мог их сменить).
    pub(super) async fn swap_hands_event(
        &self,
        uuid: Uuid,
        main: Slot,
        off: Slot,
    ) -> Option<(Slot, Slot)> {
        let reply = self
            .plugin_event(Event::SwapHands, uuid, || {
                format!("{}\n{}", self.slot_line(main), self.slot_line(off))
            })
            .await;
        let Some(reply) = reply else {
            return Some((main, off));
        };
        let mut lines = reply.lines();
        match lines.next().map(str::trim) {
            Some("c") => None,
            Some("i") => {
                let mut parse = || match lines.next().map(str::trim) {
                    None | Some("-") => None,
                    Some(l) => crate::stack_nbt::from_line(l, |n| self.item_id(n)),
                };
                let m = parse();
                Some((m, parse()))
            }
            _ => Some((main, off)),
        }
    }

    /// Удочка в любой руке; без поплавков в мире ответ не важен.
    pub(super) fn holds_rod(&self, inv: &Inventory) -> bool {
        self.sim().fish.lock().unwrap().is_empty()
            || [36 + inv.selected, survival::OFFHAND]
                .iter()
                .filter_map(|&s| inv.slots[s])
                .any(|s| self.item_name(s.item) == "minecraft:fishing_rod")
    }

    /// Игрок начал, сменил или закончил пользоваться предметом.
    pub(super) fn note_using(&self, uuid: Uuid, slot: Option<usize>, ticks: u32) {
        let mut using = self.using.lock().unwrap();
        let Some(slot) = slot else {
            using.remove(&uuid);
            return;
        };
        if using.get(&uuid).is_none_or(|u| u.0 != slot) || ticks <= 1 {
            using.insert(uuid, (slot, self.game_time.load(Ordering::Relaxed)));
        }
    }
}
