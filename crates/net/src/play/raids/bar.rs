//! Полоса рейда (`ServerBossEvent`): игрокам уходят только изменения.

use super::*;
use chunkwake_protocol::play as packets;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum BarName {
    Raid,
    /// Осталось не больше двух разбойников.
    Remaining(i32),
    Victory,
    Defeat,
}

#[chunkwake_units::own_unit]
impl BarName {
    fn component(self) -> serde_json::Value {
        match self {
            BarName::Raid => serde_json::json!({"translate": "event.minecraft.raid"}),
            BarName::Remaining(n) => serde_json::json!({
                "translate": "event.minecraft.raid",
                "extra": [{"text": " - "}, {
                    "translate": "event.minecraft.raid.raiders_remaining",
                    "with": [{"text": n.to_string()}],
                }],
            }),
            BarName::Victory => serde_json::json!({
                "translate": "event.minecraft.raid.victory.full"
            }),
            BarName::Defeat => serde_json::json!({
                "translate": "event.minecraft.raid.defeat.full"
            }),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Bar {
    uuid: Uuid,
    pub(super) players: HashSet<Uuid>,
    visible: bool,
    name: BarName,
    progress: f32,
    /// Пакеты к отправке: уходят, когда замки сняты.
    out: Vec<(Uuid, Vec<u8>)>,
    packet: i32,
}

#[chunkwake_units::own_unit]
impl Bar {
    pub(super) fn new(packet: i32) -> Self {
        Self {
            uuid: Uuid::from_u128(rand::random()),
            players: HashSet::new(),
            visible: true,
            name: BarName::Raid,
            progress: 0.0,
            out: Vec::new(),
            packet,
        }
    }

    fn tell(&mut self, bytes: &[u8]) {
        if self.visible {
            for &player in &self.players {
                self.out.push((player, bytes.to_vec()));
            }
        }
    }

    fn added(&self) -> Vec<u8> {
        // Красная, десять делений (`RED`, `NOTCHED_10`).
        packets::boss_event_add(
            self.packet,
            self.uuid,
            &self.name.component(),
            self.progress,
            2,
            2,
            0,
        )
    }

    pub(super) fn set_name(&mut self, name: BarName) {
        if self.name != name {
            self.name = name;
            self.tell(&packets::boss_event_name(
                self.packet,
                self.uuid,
                &name.component(),
            ));
        }
    }

    pub(super) fn set_progress(&mut self, progress: f32) {
        let progress = progress.clamp(0.0, 1.0);
        if self.progress.to_bits() != progress.to_bits() {
            self.progress = progress;
            self.tell(&packets::boss_event_progress(
                self.packet,
                self.uuid,
                progress,
            ));
        }
    }

    pub(super) fn set_visible(&mut self, visible: bool) {
        if self.visible == visible {
            return;
        }
        self.visible = true;
        let bytes = if visible {
            self.added()
        } else {
            packets::boss_event_remove(self.packet, self.uuid)
        };
        self.tell(&bytes);
        self.visible = visible;
    }

    /// `Raid.updatePlayers`: кому полоса видна теперь.
    pub(super) fn set_players(&mut self, near: HashSet<Uuid>) {
        if self.visible {
            let (add, remove) = (
                self.added(),
                packets::boss_event_remove(self.packet, self.uuid),
            );
            for &p in near.difference(&self.players) {
                self.out.push((p, add.clone()));
            }
            for &p in self.players.difference(&near) {
                self.out.push((p, remove.clone()));
            }
        }
        self.players = near;
    }

    pub(super) fn drain(&mut self) -> Vec<(Uuid, Vec<u8>)> {
        std::mem::take(&mut self.out)
    }
}
