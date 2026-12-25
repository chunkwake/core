//! Правый клик по хранилищу: ключ в руке.

use super::use_on::UseOn;
use super::*;

#[own_unit]
impl PlayPlan {
    /// `VaultBlock.useItemOn`.
    pub(super) async fn use_on_vault(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        on: &UseOn,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let u = &on.u;
        let mode = sess.login.spawn.game_mode;
        // Шифт с предметом в руке — не трогать блок.
        let bypass = sess.sneaking
            && (state.inv.held().is_some() || state.inv.slots[survival::OFFHAND].is_some());
        if on.clicked != "minecraft:vault" || state.vitals.dead || mode == 3 || bypass {
            return Ok(Flow::Pass);
        }
        let in_reach = self.player_at(uuid).is_some_and(|(p, _, _)| {
            block_reach(eye_of(p), u.pos, self.block_interaction_range(uuid) + 1.0)
        });
        let Some(slot) = Self::hand_index(&state.inv, u.hand).filter(|_| in_reach) else {
            return Ok(Flow::Pass);
        };
        let Some(held) = state.inv.slots[slot] else {
            return Ok(Flow::Pass);
        };
        let Some(keys) = self.use_vault(uuid, u.pos, held) else {
            return Ok(Flow::Pass);
        };
        // `CriteriaTriggers.ITEM_USED_ON_BLOCK`: щелчок принят блоком.
        let item = self.item_name(held.item).to_owned();
        self.advancement_item_used_on_block(uuid, &item, &on.clicked, u.pos);
        if keys > 0 && mode != 1 {
            for _ in 0..keys {
                state.inv.consume_at(slot);
            }
            self.send_slots(conn, &mut state.inv, &[slot]).await?;
        }
        self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
        conn.send(&play::block_changed_ack(
            self.ids.block_changed_ack,
            u.sequence,
        ))
        .await?;
        Ok(Flow::Done)
    }
}
