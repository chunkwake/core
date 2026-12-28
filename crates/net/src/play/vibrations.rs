//! Вибрации и датчики скалка.

use super::*;

/// Кто шумел: источник вибрации и хозяин снаряда.
pub(super) type Noise = (Option<u128>, Option<u128>);

fn block_center(pos: [i32; 3]) -> [f64; 3] {
    pos.map(|v| f64::from(v) + 0.5)
}

#[own_unit]
impl PlayPlan {
    /// `SculkSensorBlock.activate`: сенсор включается, держит сигнал
    /// `ACTIVE_TICKS`, затем уходит в `cooldown` на `COOLDOWN_TICKS`.
    ///
    /// `power` считается по расстоянию от источника вибрации:
    /// `getRedstoneStrengthForDistance`. Звук `sculk_clicking` (кроме
    /// затопленного), событие `sculk_sensor_tendrils_clicking` и резонанс
    /// аметиста вокруг — всё как в ванили.
    pub(super) fn activate_sculk(
        &self,
        pos: [i32; 3],
        state: u32,
        distance: f32,
        frequency: i32,
        (source, owner): Noise,
    ) {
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
        self.wake_near(pos);
        self.wake_near(pos);
        self.resonate(pos, frequency, (source, owner));
        // Щелчок усиков слышат крикуны и хранитель, но не другие сенсоры.
        self.dispatch_vibration(
            block_center(pos),
            "minecraft:sculk_sensor_tendrils_clicking",
            source,
            owner,
        );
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
        self.wake_near(pos);
        self.wake_near(pos);
    }

    /// `tryResonateVibration`: аметист вокруг сенсора откликается на частоту.
    pub(super) fn resonate(&self, pos: [i32; 3], frequency: i32, (source, owner): Noise) {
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
            // Резонанс — тоже вибрация: так сигнал идёт дальше по аметистам.
            let event = crate::redstone::resonance_event(frequency);
            self.dispatch_vibration(block_center(at), &event, source, owner);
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
    pub(super) fn sculk_hears(
        &self,
        pos: [i32; 3],
        origin: [f64; 3],
        frequency: i32,
        noise: Noise,
    ) -> bool {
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
        self.activate_sculk(pos, state, dist, frequency, noise);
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

    /// `SculkSensorBlock.stepOn` и `SculkShriekerBlock.stepOn`: шаг стоящих
    /// на блоке. Крикуну нужен игрок, хранителя сенсор не замечает.
    pub(super) fn sculk_step_on(&self, pos: [i32; 3]) {
        let Some(state) = self.block(pos) else { return };
        let shrieker = crate::redstone::is_sculk_shrieker(self.state_name(state));
        if !shrieker && !crate::redstone::is_sculk_sensor(self.state_name(state)) {
            return;
        }
        let frequency = crate::redstone::vibration_frequency("minecraft:step");
        for (at, noise) in self.steppers(pos) {
            if shrieker {
                self.try_shriek(pos, self.noise_player(noise.0, noise.1));
            } else if self.sculk_hears(pos, at, frequency, noise) {
                return;
            }
        }
    }

    /// Кто опирается на блок (`Entity.getOnPosLegacy`): точка и чей это шум.
    fn steppers(&self, pos: [i32; 3]) -> Vec<([f64; 3], Noise)> {
        let on =
            |p: [f64; 3]| [p[0], p[1] - f64::from(0.2f32), p[2]].map(|v| v.floor() as i32) == pos;
        let dim = self.active_dim();
        let mut out: Vec<([f64; 3], Noise)> = {
            let players = self.hub.players.lock().unwrap();
            let here = players
                .values()
                .filter(|p| p.dimension == dim && p.collects && p.on_ground && !p.riding);
            here.filter(|p| on(p.pos))
                .map(|p| (p.pos, (Some(p.entry.uuid.as_u128()), None)))
                .collect()
        };
        let mobs = self.sim().mobs.lock().unwrap();
        out.extend(
            mobs.values()
                .filter(|e| e.mob.alive() && e.mob.on_ground && on(e.mob.pos))
                .filter(|e| e.mob.species != crate::mobs::Species::Warden)
                .map(|e| (e.mob.pos, (Some(e.mob.uuid), None))),
        );
        drop(mobs);
        let items = self.sim().dropped.lock().unwrap();
        out.extend(
            items
                .values()
                .filter(|i| i.on_ground && on(i.pos))
                // `ItemEntity.tick`: лежащий двигается, а значит и наступает,
                // раз в 4 тика.
                .filter(|i| !i.resting() || i.age.is_multiple_of(4))
                .map(|i| (i.pos, (None, i.owner))),
        );
        out
    }
}
