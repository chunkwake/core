//! Вибрации и датчики скалка.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `SculkSensorBlock.activate`: сенсор включается, держит сигнал
    /// `ACTIVE_TICKS`, затем уходит в `cooldown` на `COOLDOWN_TICKS`.
    ///
    /// `power` считается по расстоянию от источника вибрации:
    /// `getRedstoneStrengthForDistance`. Звук `sculk_clicking` (кроме
    /// затопленного), событие `sculk_sensor_tendrils_clicking` и резонанс
    /// аметиста вокруг — всё как в ванили.
    pub(super) fn activate_sculk(&self, pos: [i32; 3], state: u32, distance: f32, frequency: i32) {
        let pl = &self.survival.placement;
        let power =
            crate::redstone::vibration_power(distance, crate::redstone::SCULK_LISTENER_RANGE);
        let Some(next) = pl
            .with_prop(state, "sculk_sensor_phase", "active")
            .and_then(|s| pl.with_prop(s, "power", &power.to_string()))
        else {
            return;
        };
        self.set_block(pos, next);
        // Частота последней вибрации — для компаратора (`getAnalogOutputSignal`).
        self.sim()
            .sculk_frequency
            .lock()
            .unwrap()
            .insert(pos, frequency);
        self.schedule(pos, crate::redstone::SCULK_ACTIVE_TICKS);
        let waterlogged = pl.prop(next, "waterlogged") == Some("true");
        // `updateNeighbours`: сам сенсор и блок под ним.
        self.redstone_update(&crate::redstone::around(pos));
        self.redstone_update(&crate::redstone::around(crate::redstone::place(pos, 0, 1)));
        self.resonate(pos, frequency);
        // `sculk_clicking` с дрожащей высотой `random * 0.2 + 0.8`; в воде
        // звука нет.
        if !waterlogged {
            let pitch = rand::random::<f32>() * 0.2 + 0.8;
            self.block_sound(
                None,
                "minecraft:block.sculk_sensor.clicking",
                pos,
                1.0,
                pitch,
            );
        }
    }

    /// `SculkSensorBlock.deactivate`: снять сигнал и уйти в `cooldown`.
    pub(super) fn deactivate_sculk(&self, pos: [i32; 3], state: u32) {
        let pl = &self.survival.placement;
        let Some(next) = pl
            .with_prop(state, "sculk_sensor_phase", "cooldown")
            .and_then(|s| pl.with_prop(s, "power", "0"))
        else {
            return;
        };
        self.set_block(pos, next);
        self.schedule(pos, crate::redstone::SCULK_COOLDOWN_TICKS);
        self.redstone_update(&crate::redstone::around(pos));
        self.redstone_update(&crate::redstone::around(crate::redstone::place(pos, 0, 1)));
    }

    /// `tryResonateVibration`: аметист вокруг сенсора откликается на частоту.
    pub(super) fn resonate(&self, pos: [i32; 3], frequency: i32) {
        if frequency <= 0 {
            return;
        }
        let pitch = crate::redstone::resonance_pitch(frequency);
        for dir in 0..6 {
            let at = crate::redstone::place(pos, dir, 1);
            let Some(state) = self.block(at) else {
                continue;
            };
            if !crate::redstone::is_resonator(self.state_name(state)) {
                continue;
            }
            let _ = crate::redstone::resonance_event(frequency);
            self.block_sound(
                None,
                "minecraft:block.amethyst_block.resonate",
                at,
                1.0,
                pitch,
            );
        }
    }

    /// Приём вибрации скалк-сенсором (`onReceiveVibration`).
    ///
    /// Слышно только из фазы `inactive`; калиброванный дополнительно требует,
    /// чтобы частота совпала с сигналом сзади, если он ненулевой.
    pub(crate) fn sculk_hears(&self, pos: [i32; 3], origin: [f64; 3], frequency: i32) -> bool {
        let pl = &self.survival.placement;
        let Some(state) = self.block(pos) else {
            return false;
        };
        let name = self.state_name(state);
        if !crate::redstone::is_sculk_sensor(name) {
            return false;
        }
        let phase = crate::redstone::SculkPhase::parse(
            pl.prop(state, "sculk_sensor_phase").unwrap_or("inactive"),
        );
        if !phase.can_activate() {
            return false;
        }
        if name == "minecraft:calibrated_sculk_sensor" {
            let facing = pl
                .prop(state, "facing")
                .and_then(|f| crate::redstone::DIRS.iter().position(|d| *d == f))
                .unwrap_or(2);
            // `getBackSignal`: сигнал от блока позади, в сторону `facing`.
            let back = crate::redstone::place(pos, crate::redstone::opposite(facing), 1);
            let at = |p: [i32; 3]| self.block(p).unwrap_or(AIR);
            let w = crate::redstone::World {
                pl,
                at: &at,
                output: &|p| self.redstone_output(p),
                analog: &|p, d| self.analog_at(p, d),
                frame: &|q, d| self.item_frame_signal(q, d),
            };
            let signal = w.signal(back, crate::redstone::opposite(facing), true);
            if !crate::redstone::calibrated_accepts(signal, frequency) {
                return false;
            }
        }
        // Расстояние до источника вибрации (`receivingDistance`).
        let center = [
            pos[0] as f64 + 0.5,
            pos[1] as f64 + 0.5,
            pos[2] as f64 + 0.5,
        ];
        let dist = ((center[0] - origin[0]).powi(2)
            + (center[1] - origin[1]).powi(2)
            + (center[2] - origin[2]).powi(2))
        .sqrt() as f32;
        if dist > crate::redstone::SCULK_LISTENER_RANGE as f32 {
            return false;
        }
        self.activate_sculk(pos, state, dist, frequency);
        true
    }

    /// Рассылает вибрацию всем сенсорам в радиусе: `gameEvent`.
    ///
    /// Ванила держит у каждого сенсора слушателя с радиусом 8 и на каждое
    /// событие проверяет попадание. Здесь сенсоры ищутся в кубе радиуса
    /// вокруг источника — их в мире единицы, а обхода всех чанков нет.
    pub(super) fn emit_vibration(&self, origin: [f64; 3], event: &str) {
        self.dispatch_vibration(origin, event, None, None);
    }

    /// Вибрация от игрока (`GameEvent.Context.of(player)`): страж узнаёт
    /// источник и добавляет ему злость.
    pub(crate) fn emit_vibration_from(&self, origin: [f64; 3], event: &str, source: Uuid) {
        self.dispatch_vibration(origin, event, Some(source.as_u128()), None);
    }

    /// Вибрация снаряда: `source` — сущность снаряда/события, `owner` —
    /// стрелявший (`VibrationInfo.getProjectileOwner`).
    pub(crate) fn emit_vibration_projectile(
        &self,
        origin: [f64; 3],
        event: &str,
        source: Uuid,
        owner: Uuid,
    ) {
        self.dispatch_vibration(origin, event, Some(source.as_u128()), Some(owner.as_u128()));
    }

    /// Наступили на скалк-сенсор (`SculkSensorBlock.stepOn`): вибрация шага.
    pub(super) fn sculk_step_on(&self, pos: [i32; 3], entity: [f64; 3]) {
        let Some(state) = self.block(pos) else { return };
        let origin = [entity[0], entity[1], entity[2]];
        if crate::redstone::is_sculk_shrieker(self.state_name(state)) {
            self.sculk_shrieker_hear(pos, origin);
            return;
        }
        if !crate::redstone::is_sculk_sensor(self.state_name(state)) {
            return;
        }
        let frequency = crate::redstone::vibration_frequency("minecraft:step");
        self.sculk_hears(pos, origin, frequency);
    }
}
