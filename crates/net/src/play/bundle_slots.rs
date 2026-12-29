//! Мешки в окнах.

use super::*;

#[own_unit]
impl PlayPlan {
    pub(super) fn bundle_item(&self, item: i32) -> bool {
        let name = self.item_name(item);
        name == "minecraft:bundle" || name.ends_with("_bundle")
    }

    /// Слоты, куда ваниль пускает любой предмет: мешок не обходит `mayPlace` брони,
    /// топлива и результата.
    pub(super) fn bundle_slot_ok(kind: Kind, index: usize) -> bool {
        match kind {
            Kind::Lectern => false,
            Kind::Player => (1..=4).contains(&index) || (9..=45).contains(&index),
            Kind::Chest(_) | Kind::EnderChest => true,
            Kind::Mount(_) => index >= 2,
            Kind::Crafter(_) => index != 45,
            Kind::Crafting => index != 0,
            other => index >= other.inventory_start(),
        }
    }

    pub(super) fn bundle_click(
        &self,
        slot: &mut Slot,
        carried: &mut Slot,
        left: bool,
        me: Uuid,
    ) -> bool {
        let max = |item| self.max_stack(item);
        let is_bundle = |item| self.bundle_item(item);
        let can_fit = |stack: &Stack| !self.item_name(stack.item).ends_with("shulker_box");
        match bundles::on_click(slot, carried, left, max, is_bundle, can_fit) {
            bundles::ClickOutcome::Pass => false,
            bundles::ClickOutcome::Done(sound) => {
                if let Some(name) = sound
                    && let Some((feet, _, _)) = self.player_at(me)
                {
                    let pitch = 0.8 + rand::random::<f32>() * 0.4;
                    // `Player.playSound`: свой клиент играет звук сам.
                    self.play_sound(Some(me), name, crate::sounds::PLAYERS, feet, 0.8, pitch);
                }
                true
            }
        }
    }

    /// Один тик `BundleItem.onUseTick`: выбросить выбранную стопку и сократить удержание.
    pub(super) async fn bundle_tick(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        inv: &mut Inventory,
        hold: &mut bundles::Hold,
        stop: bool,
    ) -> Result<(), NetError> {
        let held = inv.held_slot();
        let dropped = bundles::pulse(&mut inv.slots, hold, held, stop);
        let Some(stack) = dropped else {
            return Ok(());
        };
        let slot = hold.slot;
        if let Some((feet, yaw, pitch)) = self.player_at(uuid) {
            let vel = items::throw_velocity(yaw, pitch, rand::random());
            self.drop_item(items::throw_origin(feet), vel, stack, items::THROW_DELAY);
            let pitch = 0.8 + rand::random::<f32>() * 0.4;
            self.play_sound(
                None,
                bundles::DROP,
                crate::sounds::PLAYERS,
                block_centre(feet),
                0.8,
                pitch,
            );
        } else if let Some(bundle) = inv.slots.get_mut(slot).and_then(|s| s.as_mut()) {
            let mut extra = (*chunkwake_protocol::components::get(bundle.extra)).clone();
            extra.bundle.insert(0, stack);
            bundle.extra = chunkwake_protocol::components::intern(extra);
        }
        self.send_slots(conn, inv, &[slot]).await
    }

    /// `PlayerBundleItemSelectEvent` до смены выбора (`callPlayerBundleItemSelectEvent`).
    pub(super) fn bundle_select_event(
        &self,
        uuid: Uuid,
        inv: &Inventory,
        window: Option<&Window>,
        creative: bool,
        slot: i32,
        index: i32,
    ) {
        // Творческий в своём инвентаре событие не получает.
        if slot < 0 || index < 0 || (creative && window.is_none()) {
            return;
        }
        if !self.wants(Event::BundleSelect) {
            return;
        }
        let at = slot as usize;
        let stack = match window {
            Some(w) if at < w.slots.len() => w.slots[at],
            Some(w) => inv.slots.get(9 + at - w.slots.len()).copied().flatten(),
            None => inv.slots.get(at).copied().flatten(),
        };
        let Some(stack) = stack.filter(|s| self.bundle_item(s.item)) else {
            return;
        };
        let held = chunkwake_protocol::components::get(stack.extra);
        let Some(&chosen) = held.bundle.get(index as usize) else {
            return;
        };
        let previous = held.bundle_selected;
        let before = usize::try_from(previous)
            .ok()
            .and_then(|i| held.bundle.get(i).copied());
        self.sync_player_event(Event::BundleSelect, uuid, || {
            format!(
                "{slot} {previous} {index} {}\n{}\n{}\n{}",
                held.bundle.len(),
                self.slot_line(Some(stack)),
                self.slot_line(before),
                self.slot_line(Some(chosen))
            )
        });
    }

    /// `ServerboundSelectBundleItemPacket`: слот открытого окна и индекс в мешке.
    pub(super) fn select_bundle_item(
        &self,
        inv: &mut Inventory,
        window: &mut Option<Window>,
        slot: i32,
        index: i32,
    ) {
        if slot < 0 {
            return;
        }
        let slot = slot as usize;
        let apply = |stack: &mut Stack| {
            if self.bundle_item(stack.item) {
                bundles::select(stack, index);
            }
        };
        if let Some(w) = window.as_mut() {
            let n = w.slots.len();
            if slot < n {
                if let Some(stack) = w.slots.get_mut(slot).and_then(|s| s.as_mut()) {
                    apply(stack);
                }
            } else if let Some(stack) = inv.slots.get_mut(9 + slot - n).and_then(|s| s.as_mut()) {
                apply(stack);
            }
        } else if let Some(stack) = inv.slots.get_mut(slot).and_then(|s| s.as_mut()) {
            apply(stack);
        }
    }
}
