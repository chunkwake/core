//! Сила сигнала: компараторы и источники.

use super::*;

/// `CommandBlock.getAnalogOutputSignal`: `SuccessCount` (0..15).
pub(super) fn command_block_signal(success: i64) -> i32 {
    success.clamp(0, 15) as i32
}

/// `CreakingHeartBlockEntity.computeAnalogOutputSignal`: `uprooted` или нет
/// крикуна — 0, иначе `15 - floor(clamp(distance, 0, 32) / 32 · 15)`.
pub(super) fn creaking_heart_signal(state: &str, distance: Option<f64>) -> i32 {
    if state == "uprooted" {
        return 0;
    }
    let Some(distance) = distance else {
        return 0;
    };
    15 - (distance.clamp(0.0, 32.0) / 32.0 * 15.0).floor() as i32
}

/// `ShelfBlock.getAnalogOutputSignal`: маска трёх слотов.
pub(super) fn shelf_analog_signal(slots: &[Slot]) -> i32 {
    let mut mask = 0;
    for (i, slot) in slots.iter().take(3).enumerate() {
        if slot.is_some() {
            mask |= 1 << i;
        }
    }
    mask
}

#[own_unit]
impl PlayPlan {
    /// Выход компаратора: из памяти или блок-сущности.
    pub(super) fn comparator_output(&self, p: [i32; 3]) -> i32 {
        if let Some(&v) = self.sim().comparators.lock().unwrap().get(&p) {
            return v;
        }
        let v = self
            .block_entity(p)
            .and_then(|be| be.nbt.get("OutputSignal").and_then(Tag::as_i64))
            .unwrap_or(0) as i32;
        self.sim().comparators.lock().unwrap().insert(p, v);
        v
    }

    /// Динамический выход редстоуна: у ловушки это число открывших её игроков.
    pub(super) fn redstone_output(&self, p: [i32; 3]) -> i32 {
        if self
            .block(p)
            .is_some_and(|s| self.state_name(s) == "minecraft:trapped_chest")
        {
            let viewers = self
                .sim()
                .open_blocks
                .lock()
                .unwrap()
                .get(&p)
                .map_or(0, Vec::len);
            return crate::redstone::trapped_chest_power(viewers);
        }
        // `JukeboxBlock.ownSignal`: 15, пока играет песня.
        if self
            .block(p)
            .is_some_and(|s| self.state_name(s) == jukebox::JUKEBOX)
        {
            return i32::from(self.jukebox_playing(p)) * 15;
        }
        self.comparator_output(p)
    }

    /// Заполненность контейнера в `p` для компаратора; `dir` — аргумент
    /// `getAnalogOutputSignal` (`facing.getOpposite()` компаратора).
    pub(super) fn analog_at(&self, p: [i32; 3], dir: usize) -> Option<i32> {
        let s = self.block(p)?;
        let name = self.state_name(s);
        // `DetectorRailBlock.getAnalogOutputSignal`: нажатый рельс отдаёт
        // заполненность вагонетки с инвентарём на нём.
        if crate::redstone::is_detector_rail(name) {
            if self.survival.placement.prop(s, "powered") != Some("true") {
                return Some(0);
            }
            let (min, max) = crate::redstone::detector_search_box(p);
            return Some(self.minecart_signal_in_box(min, max));
        }
        if let Some(power) = crate::redstone::block_analog(&self.survival.placement, s) {
            return Some(power);
        }
        // `SculkSensorBlock.getAnalogOutputSignal`: активный сенсор отдаёт
        // частоту последней вибрации, неактивный — ноль.
        if crate::redstone::is_sculk_sensor(name) {
            let active = self.survival.placement.prop(s, "sculk_sensor_phase") == Some("active");
            if !active {
                return Some(0);
            }
            return Some(
                self.sim()
                    .sculk_frequency
                    .lock()
                    .unwrap()
                    .get(&p)
                    .copied()
                    .unwrap_or(0),
            );
        }
        if name == jukebox::JUKEBOX {
            return Some(self.jukebox_analog(p));
        }
        if name == crafter::CRAFTER {
            return Some(self.crafter_analog(p));
        }
        // `LecternBlock.getAnalogOutputSignal`: страница из блок-сущности.
        if crate::redstone::is_lectern(name) {
            let (has_book, page, pages) = self.lectern_page_state(p);
            return Some(crate::redstone::lectern_analog(has_book, page, pages));
        }
        // `ChiseledBookShelfBlock.getAnalogOutputSignal`: `last_interacted_slot + 1`.
        if name == "minecraft:chiseled_bookshelf" {
            let last = self
                .block_entity(p)
                .and_then(|be| be.nbt.get("last_interacted_slot").and_then(Tag::as_i64))
                .unwrap_or(-1);
            return Some(i32::try_from(last + 1).unwrap_or(0).clamp(0, 15));
        }
        // `CommandBlock.getAnalogOutputSignal`: `SuccessCount`.
        if matches!(
            name,
            "minecraft:command_block"
                | "minecraft:chain_command_block"
                | "minecraft:repeating_command_block"
        ) {
            let success = self
                .block_entity(p)
                .and_then(|be| be.nbt.get("SuccessCount").and_then(Tag::as_i64))
                .unwrap_or(0);
            return Some(command_block_signal(success));
        }
        // `CreakingHeartBlock.getAnalogOutputSignal`: кэш `outputSignal`
        // (`uprooted`/нет крикуна → 0).
        if name == "minecraft:creaking_heart" {
            let state = self
                .survival
                .placement
                .prop(s, "creaking_heart_state")
                .unwrap_or("");
            return Some(creaking_heart_signal(state, None));
        }
        // `ShelfBlock.getAnalogOutputSignal`: маска трёх слотов, только если
        // направление совпадает с `facing.getOpposite()`.
        if name.ends_with("_shelf") {
            let facing = self.survival.placement.prop(s, "facing").unwrap_or("");
            let Some(facing) = crate::redstone::DIRS.iter().position(|d| *d == facing) else {
                return Some(0);
            };
            if dir != crate::redstone::opposite(facing) {
                return Some(0);
            }
            return Some(shelf_analog_signal(&self.container_items(p)));
        }
        let full = |slots: &[Slot]| {
            slots
                .iter()
                .flatten()
                .map(|st| (st.count, self.max_stack(st.item)))
                .collect::<Vec<_>>()
        };
        if furnace_kind(name).is_some() {
            let slots = self.with_furnace(p, |e| e.f.slots)?;
            return Some(crate::redstone::fullness(full(&slots), 3));
        }
        container_entity(name)?;
        let mut slots = self.container_items(p);
        if let Some((other, _)) = self.chest_partner(p) {
            slots.extend(self.container_items(other));
        }
        Some(crate::redstone::fullness(full(&slots), slots.len()))
    }

    /// `DetectorRailBlock.checkPressed`: есть ли вагонетка в рамке `0.2…0.8`.
    ///
    /// Рамка проверена тестом `detector_rail_search_box`, вагонетки — по их коробкам.
    pub(super) fn detector_rail_pressed(&self, pos: [i32; 3]) -> bool {
        let (min, max) = crate::redstone::detector_search_box(pos);
        self.minecart_in_box(min, max)
    }
}
