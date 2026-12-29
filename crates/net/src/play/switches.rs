//! Рычаги, двери, кнопки.

use super::*;

pub(super) struct ToggleAction {
    pub(super) next: u32,
    pub(super) sound: String,
    pub(super) opening: bool,
    pub(super) vibration: &'static str,
}

pub(super) fn toggle_action(pl: &crate::placement::Placement, state: u32) -> Option<ToggleAction> {
    let name = pl.name(state)?;
    let opening = pl.prop(state, "open") != Some("true");
    let sound = crate::sounds::toggle_sound(name, opening)?;
    let next = pl.with_prop(state, "open", if opening { "true" } else { "false" })?;
    Some(ToggleAction {
        next,
        sound,
        opening,
        vibration: if opening {
            "minecraft:block_open"
        } else {
            "minecraft:block_close"
        },
    })
}

#[own_unit]
impl PlayPlan {
    /// Рычаг или кнопка под рукой: переключить, звук, питание соседей.
    pub(super) async fn use_switch(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        pos: [i32; 3],
    ) -> Result<bool, NetError> {
        let Some(state) = self.block(pos) else {
            return Ok(false);
        };
        let name = self.state_name(state).to_owned();
        let pl = &self.survival.placement;
        // Нотный блок: клик меняет ноту по кругу и играет её
        // (`NoteBlock.useWithoutItem`: `cycle(NOTE)`).
        if crate::redstone::is_note_block(&name) {
            if let Some(next) = self.note_next(pos) {
                self.set_block(pos, next);
                conn.send(&play::block_update(self.ids.block_update, pos, next as i32))
                    .await?;
            }
            self.play_note(pos);
            self.award_stat(uuid, "minecraft:custom", "minecraft:tune_noteblock", 1);
            return Ok(true);
        }
        // Повторитель: задержка 1→4 по кругу (`RepeaterBlock.useWithoutItem`).
        if crate::redstone::is_repeater(&name) {
            let d = pl
                .prop(state, "delay")
                .and_then(|v| v.parse::<u8>().ok())
                .unwrap_or(1)
                % 4
                + 1;
            if let Some(n) = pl.with_prop(state, "delay", &d.to_string()) {
                self.set_block(pos, n);
                conn.send(&play::block_update(self.ids.block_update, pos, n as i32))
                    .await?;
            }
            return Ok(true);
        }
        // Компаратор: сравнение ↔ вычитание (`ComparatorBlock.useWithoutItem`).
        if crate::redstone::is_comparator(&name) {
            let sub = pl.prop(state, "mode") == Some("subtract");
            if let Some(n) = pl.with_prop(state, "mode", if sub { "compare" } else { "subtract" }) {
                self.set_block(pos, n);
                conn.send(&play::block_update(self.ids.block_update, pos, n as i32))
                    .await?;
                // Игрок слышит щелчок у себя сам (`playSound(player, …)`).
                self.block_sound(
                    Some(uuid),
                    "minecraft:block.comparator.click",
                    pos,
                    0.3,
                    if sub { 0.5 } else { 0.55 },
                );
                self.schedule(pos, 2);
            }
            return Ok(true);
        }
        // Провод без соединений: крест ↔ точка (`RedStoneWireBlock.useWithoutItem`).
        if crate::redstone::is_wire(&name) {
            let sides =
                ["north", "south", "west", "east"].map(|k| pl.prop(state, k).unwrap_or("none"));
            let cross = sides.iter().all(|v| *v == "side");
            let dot = sides.iter().all(|v| *v == "none");
            if !cross && !dot {
                return Ok(false);
            }
            let mut n = state;
            for k in ["north", "south", "west", "east"] {
                if let Some(m) = pl.with_prop(n, k, if cross { "none" } else { "side" }) {
                    n = m;
                }
            }
            self.set_block(pos, n);
            self.wake_near(pos);
            let now = self.block(pos).unwrap_or(n);
            conn.send(&play::block_update(self.ids.block_update, pos, now as i32))
                .await?;
            return Ok(now != state);
        }
        let lever = crate::redstone::is_lever(&name);
        if !lever && !crate::redstone::is_button(&name) {
            return Ok(false);
        }
        let on = self.survival.placement.prop(state, "powered") != Some("true");
        // Нажатая кнопка не отжимается рукой.
        if !lever && !on {
            return Ok(true);
        }
        // `BlockRedstoneEvent`: плагин может не дать переключить.
        let (old, new) = if on { (0, 15) } else { (15, 0) };
        if (self.redstone_event(pos, old, new) > 0) != on {
            return Ok(true);
        }
        let Some(next) =
            self.survival
                .placement
                .with_prop(state, "powered", if on { "true" } else { "false" })
        else {
            return Ok(false);
        };
        self.set_block(pos, next);
        conn.send(&play::block_update(self.ids.block_update, pos, next as i32))
            .await?;
        let (sound, v, p) = crate::redstone::click_sound(&name, on);
        // Кнопку клиент озвучивает сам, рычаг — нет.
        self.block_sound(if lever { None } else { Some(uuid) }, &sound, pos, v, p);
        if !lever {
            self.schedule(pos, crate::redstone::button_ticks(&name));
        }
        self.update_power(next, pos);
        self.emit_vibration_from(
            [
                pos[0] as f64 + 0.5,
                pos[1] as f64 + 0.5,
                pos[2] as f64 + 0.5,
            ],
            if on {
                "minecraft:block_activate"
            } else {
                "minecraft:block_deactivate"
            },
            uuid,
        );
        Ok(true)
    }

    /// Есть ли сигнал у блока `pos` (`hasNeighborSignal`).
    pub(super) fn powered_at(&self, pos: [i32; 3]) -> bool {
        let at = |p: [i32; 3]| self.block(p).unwrap_or(AIR);
        crate::redstone::World {
            pl: &self.survival.placement,
            at: &at,
            output: &|p| self.redstone_output(p),
            analog: &|p, d| self.analog_at(p, d),
            frame: &|q, d| self.item_frame_signal(q, d),
        }
        .powered(pos)
    }

    /// После переключения рычага или кнопки в `pos`: соседи его и блока, к
    /// которому он прикреплён (сильный сигнал).
    pub(super) fn update_power(&self, source: u32, pos: [i32; 3]) {
        let pl = &self.survival.placement;
        let face = pl.prop(source, "face").unwrap_or("wall");
        let facing = pl.prop(source, "facing").unwrap_or("north");
        let base = crate::redstone::attached(pos, face, facing);
        let mut all: Vec<[i32; 3]> = crate::redstone::near(pos).to_vec();
        all.extend_from_slice(&crate::redstone::beyond(base));
        self.redstone_update(&all);
    }

    /// `neighborChanged` двери, люка или калитки в `c`: открыть или закрыть по
    /// сигналу. `sound` — со звуком (при установке ванила молчит). Возвращает
    /// изменённые позиции.
    pub(super) fn refresh_openable(&self, c: [i32; 3], sound: bool) -> Vec<[i32; 3]> {
        let pl = &self.survival.placement;
        let mut out = Vec::new();
        let Some(state) = self.block(c) else {
            return out;
        };
        let name = self.state_name(state).to_owned();
        if !crate::redstone::openable(&name) {
            return out;
        }
        // Дверь: сигнал любой из половин.
        let other = pl
            .partner(state)
            .filter(|_| name.ends_with("_door"))
            .map(|o| crate::redstone::add(c, o))
            .filter(|&p| self.block(p).is_some_and(|s| pl.name(s) == pl.name(state)));
        let mut power = self.powered_at(c) || other.is_some_and(|p| self.powered_at(p));
        if pl.prop(state, "powered") == Some(if power { "true" } else { "false" }) {
            return out;
        }
        let old = if power { 0 } else { 15 };
        power = self.redstone_event(c, old, 15 - old) > 0;
        let value = if power { "true" } else { "false" };
        let was_open = pl.prop(state, "open") == Some("true");
        for p in std::iter::once(c).chain(other) {
            if let Some(s) = self.block(p)
                && let Some(n) = pl
                    .with_prop(s, "powered", value)
                    .and_then(|n| pl.with_prop(n, "open", value))
            {
                self.set_block(p, n);
                out.push(p);
            }
        }
        if sound && was_open != power {
            if let Some(sound) = crate::sounds::door_sound(&name, power) {
                self.block_sound(None, &sound, c, 1.0, crate::sounds::pitch_09());
            }
            // `DoorBlock` и `FenceGateBlock.neighborChanged` посылают событие;
            // `TrapDoorBlock.neighborChanged` только меняет блок и играет звук.
            if (name.ends_with("_door") && !name.ends_with("_trapdoor"))
                || name.ends_with("_fence_gate")
            {
                self.emit_vibration(
                    [c[0] as f64 + 0.5, c[1] as f64 + 0.5, c[2] as f64 + 0.5],
                    if power {
                        "minecraft:block_open"
                    } else {
                        "minecraft:block_close"
                    },
                );
            }
        }
        out
    }

    /// `DoorBlock`/`TrapDoorBlock`/`FenceGateBlock.useWithoutItem`: открыть или закрыть
    /// (дверь — обе половины), звук остальным. Калитка открывается от игрока.
    pub(super) async fn toggle_block(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        pos: [i32; 3],
        yaw: f32,
    ) -> Result<bool, NetError> {
        let Some(state) = self.block(pos) else {
            return Ok(false);
        };
        let pl = &self.survival.placement;
        let Some(action) = toggle_action(pl, state) else {
            return Ok(false);
        };
        let name = self.state_name(state).to_owned();
        let open = action.opening;
        let value = if open { "true" } else { "false" };
        let mut next = action.next;
        if open && name.ends_with("_fence_gate") {
            // Как в ваниле: открывается от игрока — если смотрит на него, разворот.
            let dir = ["south", "west", "north", "east"]
                [((yaw.rem_euclid(360.0) / 90.0 + 0.5) as usize) % 4];
            let back = |d: &str| match d {
                "north" => "south",
                "south" => "north",
                "east" => "west",
                _ => "east",
            };
            if pl.prop(state, "facing") == Some(back(dir)) {
                next = pl.with_prop(next, "facing", dir).unwrap_or(next);
            }
        }
        let mut changed = vec![(pos, next)];
        if let Some(o) = pl.partner(state).filter(|_| name.ends_with("_door")) {
            let p = [pos[0] + o[0], pos[1] + o[1], pos[2] + o[2]];
            if let Some(other) = self.block(p).filter(|&s| pl.name(s) == pl.name(state))
                && let Some(n) = pl.with_prop(other, "open", value)
            {
                changed.push((p, n));
            }
        }
        for &(p, s) in &changed {
            self.set_block(p, s);
            conn.send(&play::block_update(self.ids.block_update, p, s as i32))
                .await?;
        }
        self.block_sound(
            Some(uuid),
            &action.sound,
            pos,
            1.0,
            crate::sounds::pitch_09(),
        );
        self.emit_vibration_from(
            [
                pos[0] as f64 + 0.5,
                pos[1] as f64 + 0.5,
                pos[2] as f64 + 0.5,
            ],
            action.vibration,
            uuid,
        );
        Ok(true)
    }
}
