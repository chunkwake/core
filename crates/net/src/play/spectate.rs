//! `ServerboundSpectatorActionPacket`: наблюдатель выбирает сущность для
//! слежения (`handleSpectatorAction` → `ServerPlayer.setCamera`).
//!
//! Сервер проверяет, что игрок в режиме наблюдателя и клиент загружен,
//! сущность есть в его измерении, её блок внутри границы мира, она
//! `isPickable` (живые, лодки, вагонетки, стойки без `Marker`) и попадает в
//! `entity_interaction_range + 3.0`, затем отправляет `set_camera`.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Позиция и AABB подходящей для слежения сущности по сетевому ID.
    pub(super) fn spectator_entity_target(
        &self,
        entity_id: i32,
    ) -> Option<([f64; 3], [[f64; 3]; 2])> {
        {
            let players = self.hub.players.lock().unwrap();
            if let Some(player) = players.values().find(|p| p.entity_id == entity_id) {
                if player.dimension != self.active_dim() {
                    return None;
                }
                return Some((player.pos, entity_box(player.pos, 0.6, 1.8)));
            }
        }
        {
            let mobs = self.sim().mobs.lock().unwrap();
            if let Some(entry) = mobs.get(&entity_id) {
                if !entry.mob.alive() {
                    return None;
                }
                let scale = if entry.mob.is_baby() { 0.5 } else { 1.0 };
                let (width, height) = entry.mob.species.info().size;
                return Some((
                    entry.mob.pos,
                    entity_box(entry.mob.pos, width * scale, height * scale),
                ));
            }
        }
        {
            let villagers = self.sim().villagers.lock().unwrap();
            if let Some(v) = villagers.get(&entity_id) {
                let (w, h) = v.size();
                return Some((v.pos, entity_box(v.pos, w, h)));
            }
        }
        {
            let boats = self.sim().boats.lock().unwrap();
            if let Some(boat) = boats.get(&entity_id) {
                return Some((boat.pos, entity_box(boat.pos, boats::WIDTH, boats::HEIGHT)));
            }
        }
        {
            let carts = self.sim().minecarts.lock().unwrap();
            if let Some(cart) = carts.get(&entity_id) {
                return Some((cart.cart.pos, entity_box(cart.cart.pos, 0.98, 0.7)));
            }
        }
        {
            let stands = self.sim().armor_stands.lock().unwrap();
            if let Some(stand) = stands.get(&entity_id) {
                if stand.marker {
                    return None;
                }
                let scale = if stand.small { 0.5 } else { 1.0 };
                return Some((stand.pos, entity_box(stand.pos, 0.5 * scale, 1.975 * scale)));
            }
        }
        None
    }
}

fn entity_box(pos: [f64; 3], width: f64, height: f64) -> [[f64; 3]; 2] {
    let half = width / 2.0;
    [
        [pos[0] - half, pos[1], pos[2] - half],
        [pos[0] + half, pos[1] + height, pos[2] + half],
    ]
}
