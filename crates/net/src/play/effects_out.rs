//! Звуки.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `Level.playSound(except, …)`: звук всем, кроме `skip`.
    pub(super) fn play_sound(
        &self,
        skip: Option<Uuid>,
        name: &str,
        source: i32,
        pos: [f64; 3],
        volume: f32,
        pitch: f32,
    ) {
        let Some(&id) = self.survival.sounds.get(name) else {
            return;
        };
        // `SoundEvent.getRange`: 16 блоков, громкий звук — дальше.
        let range = 16.0 * volume.max(1.0);
        self.hub.send_entity(
            skip,
            play::sound(
                self.ids.sound,
                id,
                source,
                pos,
                volume,
                pitch,
                rand::random(),
            ),
            Some(super::hub::EntityEvent::Near(pos, range)),
        );
    }

    /// `Level.playLocalSound(Entity, …)`: звук, привязанный к сущности, для
    /// игроков, которые её видят.
    pub(super) fn play_entity_sound(
        &self,
        entity: i32,
        name: &str,
        source: i32,
        volume: f32,
        pitch: f32,
    ) {
        let Some(&id) = self.survival.sounds.get(name) else {
            return;
        };
        self.hub.send_about(
            entity,
            play::sound_entity(
                self.ids.sound_entity,
                id,
                source,
                entity,
                volume,
                pitch,
                rand::random(),
            ),
        );
    }

    pub(super) fn block_sound(
        &self,
        skip: Option<Uuid>,
        name: &str,
        pos: [i32; 3],
        volume: f32,
        pitch: f32,
    ) {
        let c = [
            pos[0] as f64 + 0.5,
            pos[1] as f64 + 0.5,
            pos[2] as f64 + 0.5,
        ];
        self.play_sound(skip, name, crate::sounds::BLOCKS, c, volume, pitch);
    }

    /// Звук у игрока (`Player.playSound` с `null` — слышат все, и он сам).
    pub(super) fn player_sound(&self, uuid: Uuid, name: &str, volume: f32, pitch: f32) {
        if let Some((feet, _, _)) = self.player_at(uuid) {
            self.play_sound(None, name, crate::sounds::PLAYERS, feet, volume, pitch);
        }
    }

    /// `Player.playSound`: свой звук игроку играет его клиент, сервер — остальным.
    pub(super) fn player_sound_to_others(&self, uuid: Uuid, name: &str, volume: f32, pitch: f32) {
        if let Some((feet, _, _)) = self.player_at(uuid) {
            self.play_sound(
                Some(uuid),
                name,
                crate::sounds::PLAYERS,
                feet,
                volume,
                pitch,
            );
        }
    }

    /// `Player.giveExperienceLevels`: каждый пятый уровень звучит, но не чаще
    /// раза в 100 тиков, поэтому слышен первый из пройденных.
    pub(super) fn xp_sounds(&self, uuid: Uuid, old_level: i32, xp: &crate::xp::Experience) {
        let level = (old_level.div_euclid(5) + 1) * 5;
        if level > xp.level {
            return;
        }
        let now = self.server_ticks.load(Ordering::Relaxed);
        {
            let mut last = self.level_sounds.lock().unwrap();
            if last.get(&uuid).is_some_and(|&at| now <= at + 100) {
                return;
            }
            last.insert(uuid, now);
        }
        let volume = level.min(30) as f32 / 30.0 * 0.75;
        self.player_sound(uuid, "minecraft:entity.player.levelup", volume, 1.0);
    }
}
