//! `ServerPlayer.lastActionTime`: когда игрок действовал в последний раз.
//! Нужен `/setidletimeout` и `Player.getIdleDuration`.

use super::*;

#[chunkwake_units::own_unit]
impl Ids {
    /// Пакеты, на которых ванила зовёт `resetLastActionTime`
    /// (`ServerGamePacketListenerImpl`). Служебные пакеты клиента (конец тика,
    /// pong, подтверждение чанков) действием не считаются.
    pub(super) fn active(&self, id: i32) -> bool {
        [
            self.sb_player_input,
            self.sb_player_action,
            self.sb_use_item_on,
            self.sb_use_item,
            self.sb_set_carried_item,
            self.sb_chat,
            self.sb_chat_command,
            self.sb_chat_command_signed,
            self.sb_punch,
            self.sb_player_command,
            self.sb_attack,
            self.sb_interact,
            self.sb_spectator_action,
            self.sb_client_command,
            self.sb_container_click,
            self.sb_place_recipe,
            self.sb_container_button_click,
            self.sb_sign_update,
        ]
        .contains(&id)
    }

    /// Пакеты движения с координатами: действие, только если игрок сдвинулся.
    pub(super) fn moves(&self, id: i32) -> bool {
        id == self.sb_move_pos || id == self.sb_move_pos_rot || id == self.sb_move_vehicle
    }
}

/// `handlePlayerKnownMovement`: сдвиг из пакета движения заметен
/// (`lengthSqr > 1.0E-5`); стоящий на месте игрок шлёт те же координаты.
pub(super) fn moved_from(packet: &[u8], pos: [f64; 3]) -> bool {
    let mut r = Reader::new(packet);
    let mut read = || -> Option<[f64; 3]> {
        r.var_int().ok()?;
        Some([r.f64().ok()?, r.f64().ok()?, r.f64().ok()?])
    };
    read().is_some_and(|to| {
        let d: f64 = (0..3).map(|i| (to[i] - pos[i]).powi(2)).sum();
        d > 1.0e-5
    })
}

#[own_unit]
impl PlayPlan {
    /// Часы простоя новой сессии: отсчёт с момента входа.
    pub(super) fn idle_clock(&self, uuid: Uuid) -> Arc<AtomicU64> {
        let clock = Arc::new(AtomicU64::new(self.idle_now()));
        self.idle.lock().unwrap().insert(uuid, clock.clone());
        clock
    }

    pub(super) fn idle_now(&self) -> u64 {
        self.idle_from.elapsed().as_millis() as u64
    }

    pub(super) fn idle_for(&self, clock: &AtomicU64) -> Duration {
        Duration::from_millis(
            self.idle_now()
                .saturating_sub(clock.load(Ordering::Relaxed)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(pos: [f64; 3]) -> Vec<u8> {
        let mut out = vec![0x1d];
        for v in pos {
            out.extend(v.to_be_bytes());
        }
        out
    }

    #[test]
    fn standing_still_is_not_an_action() {
        let pos = [1.5, 64.0, -3.25];
        assert!(!moved_from(&packet(pos), pos));
        assert!(!moved_from(&packet([1.501, 64.0, -3.25]), pos));
        assert!(moved_from(&packet([1.51, 64.0, -3.25]), pos));
        assert!(!moved_from(&[0x1d], pos), "короткий пакет");
    }
}
