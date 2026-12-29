//! Полка (`ShelfBlock`): включённые соседние полки сцепляются и меняются с
//! быстрой панелью все разом.

use super::*;
use crate::side_chain::{self, Part};

#[own_unit]
impl PlayPlan {
    /// Клетка в `n` шагах вправо (минус — влево) от полки: слева —
    /// `facing.getClockWise()`.
    fn shelf_step(pos: [i32; 3], facing: &str, n: i32) -> [i32; 3] {
        let [x, y, z] = pos;
        match facing {
            "north" => [x - n, y, z],
            "south" => [x + n, y, z],
            "west" => [x, y, z + n],
            _ => [x, y, z - n],
        }
    }

    /// Звено включённой полки с тем же `facing` в клетке.
    fn shelf_part(&self, pos: [i32; 3], facing: &str) -> Option<Part> {
        let state = self.block(pos)?;
        let pl = &self.survival.placement;
        (self.is_kind(state, kinds::SHELF)
            && pl.prop(state, "powered") == Some("true")
            && pl.prop(state, "facing") == Some(facing))
        .then(|| Part::parse(pl.prop(state, "side_chain").unwrap_or("")))
    }

    /// `ShelfBlock.onPlace` и `affectNeighborsAfterRemoval`.
    pub(super) fn relink_shelves(&self, pos: [i32; 3], old: u32, state: u32) {
        let pl = &self.survival.placement;
        let on = |s: u32| self.is_kind(s, kinds::SHELF) && pl.prop(s, "powered") == Some("true");
        let linked = |s: u32| on(s) && pl.prop(s, "side_chain") != Some("unconnected");
        let shelf = if self.is_kind(state, kinds::SHELF) {
            state
        } else {
            old
        };
        let facing = pl.prop(shelf, "facing").unwrap_or("north");
        let at = |n: i32| self.shelf_part(Self::shelf_step(pos, facing, n), facing);
        let changes = if !on(state) {
            side_chain::power_down(&at)
        } else if linked(state) || linked(old) {
            // `isBeingUpdatedByNeighbor`: звено сменил сосед.
            return;
        } else {
            side_chain::power_up(&at)
        };
        for (n, part) in changes {
            let cell = Self::shelf_step(pos, facing, n);
            if let Some(s) = self.block(cell)
                && let Some(next) = pl.with_prop(s, "side_chain", part.name())
                && next != s
            {
                self.set_block(cell, next);
            }
        }
    }

    /// `getAllBlocksConnectedTo`: полки цепочки слева направо; пусто — эта
    /// полка выключена.
    pub(super) fn linked_shelves(&self, pos: [i32; 3]) -> Vec<[i32; 3]> {
        let state = self.block(pos).unwrap_or(AIR);
        let facing = self.survival.placement.prop(state, "facing");
        let Some(facing) = facing.filter(|f| self.shelf_part(pos, f).is_some()) else {
            return Vec::new();
        };
        side_chain::chain(&|n| self.shelf_part(Self::shelf_step(pos, facing, n), facing))
            .into_iter()
            .map(|n| Self::shelf_step(pos, facing, n))
            .collect()
    }

    /// `ShelfBlock.neighborChanged`; `true` — состояние сменилось.
    pub(super) fn power_shelf(&self, pos: [i32; 3], state: u32, on: bool) -> bool {
        let pl = &self.survival.placement;
        if (pl.prop(state, "powered") == Some("true")) == on {
            return false;
        }
        let next = pl.with_prop(state, "powered", if on { "true" } else { "false" });
        let next = match next {
            Some(n) if !on => pl.with_prop(n, "side_chain", "unconnected"),
            next => next,
        };
        let Some(next) = next else { return false };
        self.set_block(pos, next);
        let (sound, event) = if on {
            ("minecraft:block.shelf.activate", "minecraft:block_activate")
        } else {
            (
                "minecraft:block.shelf.deactivate",
                "minecraft:block_deactivate",
            )
        };
        self.block_sound(None, sound, pos, 1.0, 1.0);
        self.emit_vibration(pos.map(|v| f64::from(v) + 0.5), event);
        true
    }

    /// `ShelfBlock.swapHotbar`: цепочка из `n` полок меняется с последними
    /// `3n` ячейками быстрой панели. `true` — что-то переложено.
    pub(super) fn swap_shelves(&self, pos: [i32; 3], slots: &mut [Slot]) -> bool {
        let shelves = self.linked_shelves(pos);
        let mut any = false;
        for (index, &shelf) in shelves.iter().enumerate() {
            let mut items = self.container_items(shelf);
            let first = survival::HOTBAR + 9 - (shelves.len() - index) * items.len();
            let mut moved = false;
            for (item, held) in items.iter_mut().zip(&mut slots[first..]) {
                if item.is_some() || held.is_some() {
                    std::mem::swap(item, held);
                    moved = true;
                }
            }
            if moved {
                self.save_container(shelf, &items);
                let center = shelf.map(|v| f64::from(v) + 0.5);
                self.emit_vibration(center, "minecraft:entity_interact");
            }
            any |= moved;
        }
        any
    }
}
