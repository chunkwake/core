//! Растяжки и крюки.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `TripWireBlock.updateShape`: пересобрать `north/south/west/east` по
    /// соседям. Сторона без соседа получает `false`, а не исчезает.
    pub(super) fn refresh_tripwire_shape(&self, pos: [i32; 3]) {
        let pl = &self.survival.placement;
        let Some(state) = self.block(pos) else { return };
        let mut next = state;
        for dir in 2..6 {
            let side = crate::redstone::place(pos, dir, 1);
            let Some(neighbor) = self.block(side) else {
                continue;
            };
            let name = self.state_name(neighbor);
            let connects =
                crate::redstone::tripwire_connects(name, pl.prop(neighbor, "facing"), dir);
            let value = if connects { "true" } else { "false" };
            if let Some(n) = pl.with_prop(next, crate::redstone::DIRS[dir], value) {
                next = n;
            }
        }
        if next != state {
            self.set_block(pos, next);
        }
    }

    /// `TripWireBlock.checkPressed` для одной клетки нити.
    ///
    /// В ванили это `getEntities(null, shape.bounds().move(pos))`: нить
    /// задевают игроки, мобы и предметы. Сущности, игнорирующие триггеры
    /// (`isIgnoringBlockTriggers`), не считаются; в сервере так себя ведут
    /// только несуществующие здесь виды, поэтому фильтр — «живая».
    pub(super) fn tripwire_pressed(&self, pos: [i32; 3], attached: bool) -> bool {
        let hits =
            |min: [f64; 3], max: [f64; 3]| crate::redstone::touches_wire(attached, pos, min, max);
        // Игрок: рамка 0.6×1.8. Живость берётся из `live`, а не из таб-листа.
        let player = {
            let live = self.live.lock().unwrap();
            self.hub.players.lock().unwrap().values().any(|p| {
                let at = p.pos;
                let alive = live.get(&p.entry.uuid).is_some_and(|l| l.health > 0.0);
                alive
                    && hits(
                        [at[0] - 0.3, at[1], at[2] - 0.3],
                        [at[0] + 0.3, at[1] + 1.8, at[2] + 0.3],
                    )
            })
        };
        if player {
            return true;
        }
        let simulated = self.simulated_set();
        let mob = self.sim().mobs.lock().unwrap().values().any(|e| {
            if !e.mob.alive() || !self.mob_is_simulated(&simulated, e.mob.pos) {
                return false;
            }
            let (w, h) = e.mob.size();
            let at = e.mob.pos;
            hits(
                [at[0] - w / 2.0, at[1], at[2] - w / 2.0],
                [at[0] + w / 2.0, at[1] + h, at[2] + w / 2.0],
            )
        });
        if mob {
            return true;
        }
        let (w, h) = redstone_ticks::ARROW_SIZE;
        let arrow = self.sim().arrows.lock().unwrap().values().any(|a| {
            let r = w / 2.0;
            redstone_ticks::presses(a)
                && hits(
                    [a.pos[0] - r, a.pos[1], a.pos[2] - r],
                    [a.pos[0] + r, a.pos[1] + h, a.pos[2] + r],
                )
        });
        if arrow {
            return true;
        }
        // Предмет: куб 0.25 вокруг центра.
        self.sim().dropped.lock().unwrap().values().any(|d| {
            let at = d.pos;
            hits(
                [at[0] - 0.125, at[1], at[2] - 0.125],
                [at[0] + 0.125, at[1] + 0.25, at[2] + 0.125],
            )
        })
    }

    /// `TripWireBlock.checkPressed`: сменить `powered`, обновить крюки,
    /// запланировать перепроверку.
    pub(super) fn tripwire_check(&self, pos: [i32; 3]) {
        let pl = &self.survival.placement;
        let Some(state) = self.block(pos) else { return };
        let attached = pl.prop(state, "attached") == Some("true");
        let was = pl.prop(state, "powered") == Some("true");
        let pressed = self.tripwire_pressed(pos, attached);
        if pressed != was
            && let Some(next) =
                pl.with_prop(state, "powered", if pressed { "true" } else { "false" })
        {
            self.set_block(pos, next);
            self.update_tripwire_source(pos, next);
        }
        // Пока по нити идут — проверка раз в `RECHECK_PERIOD`; отпустило —
        // через тик, чтобы сигнал снимался сразу.
        if pressed {
            self.schedule(pos, crate::redstone::RECHECK_PERIOD);
        } else if was {
            self.schedule(pos, 1);
        }
    }

    /// `TripWireBlock.updateSource`: пересчитать крюки в обе стороны от нити.
    ///
    /// Ванила смотрит только `SOUTH` и `WEST`: второй крюк найдётся, когда
    /// очередь дойдёт до него от своей позиции.
    pub(super) fn update_tripwire_source(&self, pos: [i32; 3], state: u32) {
        for dir in crate::redstone::WIRE_SCAN {
            let Some((hook, distance)) = self.tripwire_hook_toward(pos, dir) else {
                continue;
            };
            self.tripwire_hook_state(hook, false, true, distance, Some(state));
        }
    }

    /// Крюк в стороне `dir` от нити: ванильный `updateSource` ищет его в
    /// пределах 42 блоков и требует, чтобы он смотрел навстречу.
    pub(super) fn tripwire_hook_toward(
        &self,
        pos: [i32; 3],
        dir: usize,
    ) -> Option<([i32; 3], i32)> {
        let pl = &self.survival.placement;
        for i in 1..crate::redstone::WIRE_DIST_MAX {
            let p = crate::redstone::place(pos, dir, i as usize);
            let s = self.block(p)?;
            if chunkwake_world::has_rare(s, chunkwake_world::rare::TRIPWIRE_HOOK) {
                return (pl.prop(s, "facing") == Some(crate::redstone::opposite_name(dir)))
                    .then_some((p, i));
            }
            if !chunkwake_world::has_rare(s, chunkwake_world::rare::TRIPWIRE) {
                return None;
            }
        }
        None
    }

    /// `TripWireHookBlock.calculateState`: от крюка в сторону `facing` найти
    /// второй крюк, посчитать `attached` и `powered` обоих, выставить их,
    /// проиграть звук и обновить соседей.
    ///
    /// `wire_source` — номер клетки, чьё состояние только что изменилось
    /// (`-1`, если смена пришла не от нити), `wire_state` — само состояние.
    pub(super) fn tripwire_hook_state(
        &self,
        pos: [i32; 3],
        being_destroyed: bool,
        can_update: bool,
        wire_source: i32,
        wire_state: Option<u32>,
    ) {
        let pl = &self.survival.placement;
        let Some(state) = self.block(pos) else { return };
        let Some(facing) = pl.prop(state, "facing") else {
            return;
        };
        let direction = crate::redstone::hook_reaches(facing);
        let was_attached = pl.prop(state, "attached") == Some("true");
        let was_powered = pl.prop(state, "powered") == Some("true");
        // Расчёт цепи — чистой функцией: её проверяет тест
        // `tripwire_chain_matches_vanilla`, и она же не зависит от мира.
        let scan = crate::redstone::scan_chain(
            pl,
            direction,
            being_destroyed,
            wire_source,
            wire_state,
            |i| {
                let at = crate::redstone::place(pos, direction, i);
                self.block(at)
            },
        );
        let attached = scan.attached;
        let powered = scan.powered;
        let receiver = scan.receiver;
        let Some(base) = pl
            .with_prop(state, "attached", if attached { "true" } else { "false" })
            .and_then(|s| pl.with_prop(s, "powered", if powered { "true" } else { "false" }))
        else {
            return;
        };
        // Вход из нити — перепроверка крюка через период (`scheduleTick`).
        if scan.reschedule {
            self.schedule(pos, crate::redstone::RECHECK_PERIOD);
        }
        if receiver > 0 {
            let other = crate::redstone::place(pos, direction, receiver as usize);
            if let Some(o) = pl.with_prop(base, "facing", crate::redstone::opposite_name(direction))
            {
                self.set_block(other, o);
            }
            self.notify_hook_neighbors(other, crate::redstone::opposite(direction));
            // Второй крюк могли снести посреди расчёта.
            if !self
                .block(pos)
                .is_some_and(|s| chunkwake_world::has_rare(s, chunkwake_world::rare::TRIPWIRE_HOOK))
            {
                self.tripwire_hook_removed(base, pos);
                return;
            }
            self.tripwire_hook_sound(other, attached, powered, was_attached, was_powered);
        }
        self.tripwire_hook_sound(pos, attached, powered, was_attached, was_powered);
        if !being_destroyed {
            self.set_block(pos, base);
            if can_update {
                self.notify_hook_neighbors(pos, direction);
            }
        }
        // Нить получает `attached` от крюка.
        if was_attached != attached {
            for i in 1..receiver {
                let Some(wire) = scan.wire(i) else {
                    continue;
                };
                let at = crate::redstone::place(pos, direction, i as usize);
                let Some(n) =
                    pl.with_prop(wire, "attached", if attached { "true" } else { "false" })
                else {
                    continue;
                };
                if self
                    .block(at)
                    .is_some_and(|s| chunkwake_world::has_rare(s, chunkwake_world::rare::TRIPWIRE))
                {
                    self.set_block(at, n);
                }
            }
        }
    }

    /// `TripWireHookBlock.notifyNeighbors`: сам крюк и блок за ним.
    pub(super) fn notify_hook_neighbors(&self, pos: [i32; 3], facing: usize) {
        self.wake_near(pos);
        self.redstone_update(&crate::redstone::near(crate::redstone::place(
            pos, facing, 1,
        )));
    }

    pub(super) fn tripwire_hook_sound(
        &self,
        pos: [i32; 3],
        attached: bool,
        powered: bool,
        was_attached: bool,
        was_powered: bool,
    ) {
        let random = rand::random::<f32>();
        if let Some((sound, volume, pitch)) =
            crate::redstone::hook_sound(powered, was_powered, attached, was_attached, random)
        {
            self.block_sound(None, sound, pos, volume, pitch);
            let event = match sound {
                "minecraft:block.tripwire.click_on" => "minecraft:block_activate",
                "minecraft:block.tripwire.click_off" => "minecraft:block_deactivate",
                "minecraft:block.tripwire.attach" => "minecraft:block_attach",
                "minecraft:block.tripwire.detach" => "minecraft:block_detach",
                _ => return,
            };
            self.emit_vibration(
                [
                    pos[0] as f64 + 0.5,
                    pos[1] as f64 + 0.5,
                    pos[2] as f64 + 0.5,
                ],
                event,
            );
        }
    }

    /// Блок `old` в `pos` заменила команда (`affectNeighborsAfterRemoval`):
    /// нить и крюк пересчитывают цепь, голова поршня ломает основание.
    pub(super) fn block_replaced(&self, pos: [i32; 3], old: u32, state: u32) {
        use chunkwake_world::{has_rare, rare};
        if has_rare(old, rare::TRIPWIRE) && !has_rare(state, rare::TRIPWIRE) {
            if let Some(on) = self.survival.placement.with_prop(old, "powered", "true") {
                self.update_tripwire_source(pos, on);
            }
        } else if has_rare(old, rare::TRIPWIRE_HOOK) && !has_rare(state, rare::TRIPWIRE_HOOK) {
            self.tripwire_hook_removed(old, pos);
        } else if self.state_name(old) != self.state_name(state) {
            self.piston_broken(pos, old);
            // Печь на месте другой печи пуста: сырьё и время не переходят.
            if furnace_kind(self.state_name(old)).is_some() {
                self.sim().furnaces.lock().unwrap().remove(&pos);
            }
        }
    }

    /// `onRemoved`: снятый крюк гасит сигнал, если был включён.
    pub(super) fn tripwire_hook_removed(&self, state: u32, pos: [i32; 3]) {
        let pl = &self.survival.placement;
        let attached = pl.prop(state, "attached") == Some("true");
        let powered = pl.prop(state, "powered") == Some("true");
        let facing = pl
            .prop(state, "facing")
            .map(crate::redstone::hook_reaches)
            .unwrap_or(2);
        if attached || powered {
            self.tripwire_hook_state(pos, true, false, -1, None);
        }
        if powered {
            self.notify_hook_neighbors(pos, facing);
        }
    }
}
