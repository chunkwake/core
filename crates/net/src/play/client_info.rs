//! `client_information` в play (`ServerGamePacketListenerImpl.handleClientInformation`).
//!
//! Клиент шлёт его при смене настроек. Ванила:
//! - шляпа сменилась → всем `player_info_update` с `UPDATE_HAT`;
//! - `ServerPlayer.updateOptions` ставит руку и части скина в `SynchedEntityData`:
//!   изменённые значения уходят следящим и самому игроку;
//! - дальность обзора (`requestedViewDistance`) меняет `getPlayerViewDistance`,
//!   поток чанков пересобирается под новый радиус.

use super::*;
use chunkwake_protocol::configuration::ClientInfo;

#[own_unit]
impl PlayPlan {
    /// Сохраняет настройки в записи игрока и рассылает изменения модели.
    pub(super) fn client_information(&self, uuid: Uuid, entity_id: i32, info: &ClientInfo) {
        let old = {
            let mut players = self.hub.players.lock().unwrap();
            let Some(p) = players.get_mut(&uuid) else {
                return;
            };
            let old = (p.model, p.entry.show_hat);
            p.model = [info.main_hand, info.skin_parts];
            p.view_distance = info.view_distance;
            p.text_filtering = info.text_filtering;
            p.entry.show_hat = info.shows_hat();
            old
        };
        let ([hand, skin], hat) = old;
        if hat != info.shows_hat() {
            self.hub.send_global(play::player_info_hat(
                self.ids.player_info_update,
                uuid,
                info.shows_hat(),
            ));
        }
        let hand = (hand != info.main_hand).then_some(info.main_hand);
        let skin = (skin != info.skin_parts).then_some(info.skin_parts);
        if hand.is_some() || skin.is_some() {
            // `broadcastAndSend`: следящим и себе.
            self.hub.send(
                None,
                inv::set_player_model(self.ids.set_entity_data, entity_id, hand, skin),
            );
        }
    }

    /// Рука и части скина самому игроку: у новой сущности клиента они нулевые,
    /// и без пакета не видно ни второго слоя, ни плаща. В ванили значения
    /// грязные после входа и возрождения (`ServerEntity.sendDirtyEntityData`).
    pub(super) fn own_model(&self, uuid: Uuid) -> Option<Vec<u8>> {
        let (entity_id, [hand, skin]) = {
            let players = self.hub.players.lock().unwrap();
            let p = players.get(&uuid)?;
            (p.entity_id, p.model)
        };
        let d = ClientInfo::DEFAULT;
        let hand = (hand != d.main_hand).then_some(hand);
        let skin = (skin != d.skin_parts).then_some(skin);
        (hand.is_some() || skin.is_some())
            .then(|| inv::set_player_model(self.ids.set_entity_data, entity_id, hand, skin))
    }

    /// Обзор и симуляция мира: заданные плагином (`World.setViewDistance`,
    /// `setSimulationDistance`) или из настроек сервера.
    pub(super) fn world_distances(&self, dim: Dimension) -> [i32; 2] {
        let own = self.dims.get(&dim).map_or([0; 2], |d| {
            [0, 1].map(|i| d.distances[i].load(Ordering::Relaxed))
        });
        let view = if own[0] > 0 {
            own[0]
        } else {
            self.login.view_distance.max(2)
        };
        let simulation = if own[1] > 0 {
            own[1]
        } else {
            self.login.simulation_distance
        };
        [view, simulation]
    }

    /// `ChunkMap.getPlayerViewDistance`: запрос клиента в пределах 2..обзор
    /// мира, где игрок сейчас. `asked` — пока записи игрока ещё нет.
    pub(super) fn player_view(&self, uuid: Uuid, asked: u8) -> i32 {
        let (dim, asked) = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map_or((self.active_dim(), asked), |p| {
                (p.dimension, p.view_distance)
            });
        i32::from(asked).clamp(2, self.world_distances(dim)[0])
    }

    /// Новый радиус обзора: выгрузить кольцо за ним или догрузить новое.
    pub(super) async fn stream_resize(
        &self,
        conn: &mut Connection,
        s: &mut stream::ChunkStream,
        radius: i32,
    ) -> Result<(), NetError> {
        let (c, old) = (s.center(), s.radius());
        if radius == old {
            return Ok(());
        }
        let forget = chunks_around(c, old, Some((c, radius)));
        let fresh = chunks_around(c, radius, Some((c, old)));
        s.set_radius(radius);
        conn.send(&play::set_chunk_cache_radius(
            self.ids.set_chunk_cache_radius,
            radius,
        ))
        .await?;
        self.stream_enter(conn, s, c, &forget, fresh).await
    }
}
