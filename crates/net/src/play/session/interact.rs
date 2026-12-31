//! Правый клик по сущности.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `ServerGamePacketListenerImpl.handleInteract`.
    pub(super) async fn on_interact(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let mut it = play::read_interact(r)?;
        it.entity = self.dragon_part(it.entity).map_or(it.entity, |(id, _)| id);
        // `PlayerUseUnknownEntityEvent`: клиент тронул то, чего на сервере нет.
        if self.event_listens(Event::UseUnknownEntity) && self.event_entity(it.entity) == "-" {
            let hand = if it.hand == 0 { "HAND" } else { "OFF_HAND" };
            self.notify_event(Event::UseUnknownEntity, uuid, || {
                let [x, y, z] = it.at;
                format!("{} 0 {hand} {x} {y} {z}", it.entity)
            });
            return Ok(Flow::Done);
        }
        // `handleInteract`: сущность должна быть рядом. Без
        // общей проверки клиент мог дёргать торговлю жителя,
        // сундук вагонетки или рамку с другого конца карты.
        let range = self.entity_interaction_range(uuid) + 3.0;
        if let (Some((feet, _, _)), Some(center)) =
            (self.player_at(uuid), self.interact_entity_center(it.entity))
        {
            let eye = eye_of(feet);
            let d2: f64 = (0..3).map(|i| (center[i] - eye[i]).powi(2)).sum();
            if d2 > range * range {
                return Ok(Flow::Done);
            }
        }
        if !(0..=1).contains(&it.hand) || !it.at.iter().all(|v| v.is_finite()) {
            return Ok(Flow::Done);
        }
        if self.event_listens(Event::PlayerInteractAtEntity) {
            let entity = self.event_entity(it.entity);
            let hand = if it.hand == 0 { "HAND" } else { "OFF_HAND" };
            if self.veto(Event::PlayerInteractAtEntity, uuid, || {
                format!("{entity} {hand} {} {} {}", it.at[0], it.at[1], it.at[2])
            }) {
                return Ok(Flow::Done);
            }
        }
        let it = &it;
        match self
            .interact_lead_or_villager(conn, me, state, sess, it)
            .await?
        {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self.interact_minecart(conn, me, state, sess, it).await? {
            Flow::Pass => {}
            other => return Ok(other),
        }
        match self.interact_object(conn, me, state, sess, it).await? {
            Flow::Pass => {}
            other => return Ok(other),
        }
        self.interact_living(conn, me, state, sess, it).await
    }

    /// Поводок и торговля.
    pub(super) async fn interact_lead_or_villager(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        it: &play::Interact,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        // `Entity.interact` с приседом: мобы с поводка в руке — на эту сущность.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && it.sneaking
            && self.leash_mobs_to(uuid, it.entity)
        {
            self.server_swing(me.entity_id, uuid, it.hand, state, &mut sess.swing);
            return Ok(Flow::Done);
        }
        // `LeadItem`/`Leashable`: поводок на моба, лодку или узел.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && let Some(slot) = Self::hand_index(&state.inv, it.hand)
        {
            let stack = state.inv.slots[slot];
            let item = stack.map_or("", |h| self.item_name(h.item));
            let lead = item == "minecraft:lead";
            // Именная бирка, яйцо призыва и ножницы действуют раньше поводка.
            let named = item == "minecraft:name_tag"
                && stack.is_some_and(|h| {
                    chunkwake_protocol::components::get(h.extra)
                        .custom_name
                        .is_some()
                });
            let first = named || item == "minecraft:shears" || item.ends_with("_spawn_egg");
            if (!first || self.knot_block(it.entity).is_some())
                && let Some(consumed) = self.leash_entity(
                    uuid,
                    me.entity_id,
                    it.entity,
                    sess.login.spawn.game_mode == 1,
                    lead,
                )
            {
                if consumed && sess.login.spawn.game_mode != 1 {
                    state.inv.consume_at(slot);
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                }
                let swing = &mut sess.swing;
                if consumed {
                    self.server_swing(me.entity_id, uuid, it.hand, state, swing);
                } else {
                    self.reset_after_use(me.entity_id, uuid, it.hand, state, swing);
                }
                return Ok(Flow::Done);
            }
        }
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && self.villager_at(it.entity).is_some()
            && let Some(slot) = Self::hand_index(&state.inv, it.hand)
            && let Some(spend) = self.villager_item(uuid, it.entity, state.inv.slots[slot])
        {
            if spend && sess.login.spawn.game_mode != 1 {
                state.inv.consume_at(slot);
            }
            self.send_slots(conn, &mut state.inv, &[slot]).await?;
            if spend {
                self.reset_after_use(me.entity_id, uuid, it.hand, state, &mut sess.swing);
            }
            return Ok(Flow::Done);
        }
        // `Villager.mobInteract`: присед торговле не мешает.
        if !state.vitals.dead
            && sess.login.spawn.game_mode != 3
            && it.hand == 0
            && let Some((vpos, vyaw)) = self.villager_at(it.entity)
        {
            let _ = vyaw;
            match self.villager_talk(it.entity) {
                villagers::Talk::Trade => {}
                villagers::Talk::Ignore => return Ok(Flow::Pass),
                villagers::Talk::Refuse => {
                    let stat = "minecraft:talked_to_villager";
                    self.award_stat(uuid, "minecraft:custom", stat, 1);
                    return Ok(Flow::Done);
                }
                villagers::Talk::Baby => {
                    self.reset_after_use(me.entity_id, uuid, it.hand, state, &mut sess.swing);
                    return Ok(Flow::Done);
                }
            }
            if let Some(w) = sess.window.as_ref() {
                conn.send(&chunkwake_protocol::inventory::container_close(
                    ids.container_close,
                    w.id,
                ))
                .await?;
            }
            self.close_with_event(
                &mut state.inv,
                &mut state.ender,
                &mut sess.window,
                uuid,
                "OPEN_NEW",
            )
            .await;
            sess.next_window = sess.next_window % 100 + 1;
            let pos = [
                vpos[0].floor() as i32,
                vpos[1].floor() as i32,
                vpos[2].floor() as i32,
            ];
            let mut w = Window {
                id: sess.next_window,
                kind: Kind::Merchant,
                pos,
                second: None,
                slots: vec![None; 3],
                data: [0; 4],
                enchant: [i32::MIN; 10],
                offer: None,
                stone_selection: None,
                loom_selection: None,
                anvil_name: None,
                anvil_cost: 0,
                anvil_materials: 0,
                anvil_only_renaming: false,
                crafter: [i32::MIN; 10],
                merchant: Some(villagers::MerchantWindow {
                    villager: it.entity,
                    selected: None,
                }),
                revision: 0,
                forced: false,
            };
            let menu = self.survival.menu_merchant;
            let title = self.villager_title(it.entity);
            let mut title = title;
            if !self.inventory_open_allowed(uuid, &mut w, &mut title).await {
                return Ok(Flow::Done);
            }
            conn.send(&chunkwake_protocol::inventory::open_screen(
                ids.open_screen,
                w.id,
                menu,
                &title,
            ))
            .await?;
            self.send_window(conn, &mut state.inv, Some(&w), w.id)
                .await?;
            if let Some(p) = self.villager_offers_packet(w.id, it.entity, uuid) {
                conn.send(&p).await?;
            }
            // `Villager.setTradingPlayer`: ambient становится
            // `entity.villager.trade`, пока окно открыто.
            self.set_villager_trading(it.entity, Some(uuid));
            sess.window = Some(w);
            self.award_stat(uuid, "minecraft:custom", "minecraft:talked_to_villager", 1);
            let swing = &mut sess.swing;
            if self.is_wandering_trader(it.entity) {
                self.server_swing(me.entity_id, uuid, it.hand, state, swing);
            } else {
                self.reset_after_use(me.entity_id, uuid, it.hand, state, swing);
            }
            return Ok(Flow::Done);
        }
        Ok(Flow::Pass)
    }

    /// Вагонетка.
    pub(super) async fn interact_minecart(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        it: &play::Interact,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        if self.is_minecart(it.entity) {
            if state.vitals.dead || it.hand != 0 || sess.login.spawn.game_mode == 3 {
                return Ok(Flow::Done);
            }
            match self.minecart_use(it.entity) {
                // `Minecart.interact`: без шифта и в пустую — сесть.
                minecarts::CartUse::Ride => {
                    if !it.sneaking
                        && !sess.in_boat
                        && !sess.in_cart
                        && self.mount_minecart(uuid, me.entity_id, it.entity, false)
                    {
                        sess.in_cart = true;
                        state.vitals.clear_fall();
                        self.server_swing(me.entity_id, uuid, it.hand, state, &mut sess.swing);
                    }
                }
                // `ContainerEntity.interactWithContainerVehicle`: окно инвентаря.
                minecarts::CartUse::Open(size, title) => {
                    if let Some(w) = sess.window.as_ref() {
                        conn.send(&chunkwake_protocol::inventory::container_close(
                            ids.container_close,
                            w.id,
                        ))
                        .await?;
                    }
                    self.close_with_event(
                        &mut state.inv,
                        &mut state.ender,
                        &mut sess.window,
                        uuid,
                        "OPEN_NEW",
                    )
                    .await;
                    self.unpack_minecart_loot(uuid, it.entity);
                    sess.next_window = sess.next_window % 100 + 1;
                    let menu = if size == 5 {
                        self.survival.menu_hopper
                    } else {
                        self.survival.menu_chest
                    };
                    let pos = cart_pos(it.entity);
                    let mut w = Window {
                        id: sess.next_window,
                        kind: Kind::Chest(size),
                        pos,
                        second: None,
                        slots: Vec::new(),
                        data: [0; 4],
                        enchant: [i32::MIN; 10],
                        offer: None,
                        stone_selection: None,
                        loom_selection: None,
                        anvil_name: None,
                        anvil_cost: 0,
                        anvil_materials: 0,
                        anvil_only_renaming: false,
                        crafter: [i32::MIN; 10],
                        merchant: None,
                        revision: 0,
                        forced: false,
                    };
                    w.slots = self.window_slots(&w);
                    let mut title = title;
                    if !self.inventory_open_allowed(uuid, &mut w, &mut title).await {
                        return Ok(Flow::Done);
                    }
                    conn.send(&chunkwake_protocol::inventory::open_screen(
                        ids.open_screen,
                        w.id,
                        menu,
                        &title,
                    ))
                    .await?;
                    self.send_window(conn, &mut state.inv, Some(&w), w.id)
                        .await?;
                    // `MinecartChest.interact`; воронка пиглинов не злит.
                    let chest = size != 5;
                    sess.window = Some(w);
                    self.container_viewers(uuid, &[pos], true);
                    if chest {
                        self.anger_piglins(uuid, true);
                    }
                    self.reset_after_use(me.entity_id, uuid, it.hand, state, &mut sess.swing);
                }
                // `MinecartFurnace.interact`: уголь — в топку (творческий не тратит).
                minecarts::CartUse::Fuel => {
                    let slot = state.inv.held_slot();
                    let fueled = state.inv.slots[slot]
                        .and_then(|held| self.player_at(uuid).map(|p| (held, p.0)))
                        .is_some_and(|(held, p)| {
                            self.fuel_minecart(it.entity, p, self.item_name(held.item))
                        });
                    if fueled && sess.login.spawn.game_mode != 1 {
                        state.inv.consume_at(slot);
                        self.send_slots(conn, &mut state.inv, &[slot]).await?;
                    }
                    if fueled {
                        self.reset_after_use(me.entity_id, uuid, it.hand, state, &mut sess.swing);
                    }
                }
                // `MinecartCommandBlock.interact`: gamemaster
                // открывает редактор, остальные садятся.
                minecarts::CartUse::CommandBlock => {
                    if self.op_level(uuid) >= 2 || sess.login.spawn.game_mode == 1 {
                        if let Some(packets) = self.minecart_command_packets(it.entity) {
                            for packet in packets {
                                conn.send(&packet).await?;
                            }
                        }
                        self.reset_after_use(me.entity_id, uuid, it.hand, state, &mut sess.swing);
                    } else if !it.sneaking
                        && !sess.in_boat
                        && !sess.in_cart
                        && self.mount_minecart(uuid, me.entity_id, it.entity, false)
                    {
                        sess.in_cart = true;
                        state.vitals.clear_fall();
                        self.reset_after_use(me.entity_id, uuid, it.hand, state, &mut sess.swing);
                    }
                }
                minecarts::CartUse::Pass => {}
            }
            return Ok(Flow::Done);
        }
        Ok(Flow::Pass)
    }

    /// Подушка, картина, стойка, рамка, лодка.
    pub(super) async fn interact_object(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        it: &play::Interact,
    ) -> Handled {
        let uuid = me.entry.uuid;
        // `Cushion.interact`: сесть, если не присел и место свободно.
        let free = !it.sneaking
            && !sess.in_boat
            && !sess.in_cart
            && sess.in_horse.is_none()
            && !state.vitals.dead
            && sess.login.spawn.game_mode != 3;
        if let Some(seated) = self.use_cushion(uuid, me.entity_id, it.entity, free) {
            if seated {
                sess.in_cart = true;
                state.vitals.clear_fall();
                self.server_swing(me.entity_id, uuid, it.hand, state, &mut sess.swing);
            }
            return Ok(Flow::Done);
        }
        // `Painting.interact`: у картины нет действия.
        if self.is_painting(it.entity) {
            return Ok(Flow::Done);
        }
        // `ArmorStand.interactAt`: надеть, снять или обменять.
        if self.is_armor_stand(it.entity) {
            if !state.vitals.dead && sess.login.spawn.game_mode != 3 {
                let creative = sess.login.spawn.game_mode == 1;
                if let Some(slots) =
                    self.use_armor_stand(uuid, it.entity, it.hand, it.at, &mut state.inv, creative)
                    && !slots.is_empty()
                {
                    self.send_slots(conn, &mut state.inv, &slots).await?;
                    self.server_swing(me.entity_id, uuid, it.hand, state, &mut sess.swing);
                }
            }
            return Ok(Flow::Done);
        }
        // `ItemFrame.interact`: предмет в рамку или поворот.
        if self.is_item_frame(it.entity) {
            if !state.vitals.dead
                && sess.login.spawn.game_mode != 3
                && let Some(slot) = Self::hand_index(&state.inv, it.hand)
                && self.use_item_frame(uuid, it.entity, state.inv.slots[slot]) == Some(true)
            {
                if sess.login.spawn.game_mode != 1 {
                    state.inv.consume_at(slot);
                    self.send_slots(conn, &mut state.inv, &[slot]).await?;
                }
                self.reset_after_use(me.entity_id, uuid, it.hand, state, &mut sess.swing);
            }
            return Ok(Flow::Done);
        }
        // `AbstractChestBoat.interact`: с сундуком ПКМ открывает
        // окно; шифт или полная лодка — посадка.
        if self.is_boat(it.entity) {
            if state.vitals.dead || it.hand != 0 {
                return Ok(Flow::Done);
            }
            let opened = match self.boat_use(it.entity) {
                boats::BoatUse::Open(..) if it.sneaking || self.boat_full(it.entity) => {
                    self.open_chest_boat(conn, uuid, state, sess, it.entity)
                        .await?
                }
                _ => false,
            };
            if opened {
                self.reset_after_use(me.entity_id, uuid, it.hand, state, &mut sess.swing);
            } else if !it.sneaking
                && !sess.in_boat
                && self.mount_boat(uuid, me.entity_id, it.entity, false)
            {
                sess.in_boat = true;
                state.vitals.clear_fall();
                self.reset_after_use(me.entity_id, uuid, it.hand, state, &mut sess.swing);
            }
            return Ok(Flow::Done);
        }
        Ok(Flow::Pass)
    }

    /// Моб или игрок.
    pub(super) async fn interact_living(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        it: &play::Interact,
    ) -> Handled {
        let uuid = me.entry.uuid;
        if !state.vitals.dead {
            let creative = sess.login.spawn.game_mode == 1;
            let held = Self::hand_index(&state.inv, it.hand)
                .and_then(|slot| state.inv.slots[slot])
                .map(|s| self.item_name(s.item).to_owned());
            if let Some(action) = self
                .interact_mob(
                    uuid,
                    it.entity,
                    it.hand,
                    &mut state.inv,
                    creative,
                    it.sneaking,
                )
                .await
            {
                match action {
                    mobs::MobUse::Mount => {
                        self.open_mount(conn, uuid, state, sess, it.entity).await?;
                        self.reset_after_use(me.entity_id, uuid, it.hand, state, &mut sess.swing);
                    }
                    mobs::MobUse::Ride => {
                        if self.mount_horse(uuid, me.entity_id, it.entity) {
                            sess.in_horse = Some(it.entity);
                            state.vitals.clear_fall();
                            self.reset_after_use(
                                me.entity_id,
                                uuid,
                                it.hand,
                                state,
                                &mut sess.swing,
                            );
                        }
                    }
                    mobs::MobUse::Served(slots) => {
                        self.send_slots(conn, &mut state.inv, &slots).await?;
                        self.server_swing(me.entity_id, uuid, it.hand, state, &mut sess.swing);
                    }
                    mobs::MobUse::Slots(slots) => {
                        self.send_slots(conn, &mut state.inv, &slots).await?;
                        self.reset_after_use(me.entity_id, uuid, it.hand, state, &mut sess.swing);
                    }
                }
                if let Some((species, baby, equipment)) = self.mob_interact_info(it.entity) {
                    let target_equipment = |slot: &str| {
                        equipment
                            .iter()
                            .find(|(s, _, _)| *s == slot)
                            .map(|(_, name, damage)| (name.clone(), *damage))
                    };
                    self.advancement_player_interacted_with_entity(
                        uuid,
                        species,
                        baby,
                        held.as_deref(),
                        &state.inv.slots,
                        state.inv.selected,
                        &target_equipment,
                    );
                }
            }
        }
        Ok(Flow::Done)
    }

    /// `AbstractHorse.openCustomInventoryScreen`: окно скакуна. `false` — плагин
    /// не дал открыть.
    async fn open_mount(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        state: &mut PlayerState,
        sess: &mut Session,
        entity: i32,
    ) -> Result<bool, NetError> {
        let ids = &self.ids;
        if let Some(w) = sess.window.as_ref() {
            conn.send(&chunkwake_protocol::inventory::container_close(
                ids.container_close,
                w.id,
            ))
            .await?;
        }
        self.close_with_event(
            &mut state.inv,
            &mut state.ender,
            &mut sess.window,
            uuid,
            "OPEN_NEW",
        )
        .await;
        sess.next_window = sess.next_window % 100 + 1;
        let columns = self.mob_mount_columns(entity);
        let pos = mount_pos(entity);
        let title = self.mob_mount_title(entity);
        let mut w = Window {
            id: sess.next_window,
            kind: Kind::Mount(columns),
            pos,
            second: None,
            slots: Vec::new(),
            data: [0; 4],
            enchant: [i32::MIN; 10],
            offer: None,
            stone_selection: None,
            loom_selection: None,
            anvil_name: None,
            anvil_cost: 0,
            anvil_materials: 0,
            anvil_only_renaming: false,
            crafter: [i32::MIN; 10],
            merchant: None,
            revision: 0,
            forced: false,
        };
        w.slots = self.window_slots(&w);
        let mut title = title;
        if !self.inventory_open_allowed(uuid, &mut w, &mut title).await {
            return Ok(false);
        }
        self.set_mob_mount_slots(entity, &w.slots[2..]);
        conn.send(&chunkwake_protocol::inventory::mount_screen_open(
            ids.mount_screen_open,
            w.id,
            columns as i32,
            entity,
        ))
        .await?;
        self.send_window(conn, &mut state.inv, Some(&w), w.id)
            .await?;
        sess.window = Some(w);
        Ok(true)
    }

    /// `AbstractChestBoat.openCustomInventoryScreen`. `false` — в лодке нет
    /// сундука или плагин не дал открыть.
    async fn open_chest_boat(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        state: &mut PlayerState,
        sess: &mut Session,
        entity: i32,
    ) -> Result<bool, NetError> {
        let ids = &self.ids;
        let boats::BoatUse::Open(size, title) = self.boat_use(entity) else {
            return Ok(false);
        };
        if let Some(w) = sess.window.as_ref() {
            conn.send(&chunkwake_protocol::inventory::container_close(
                ids.container_close,
                w.id,
            ))
            .await?;
        }
        self.close_with_event(
            &mut state.inv,
            &mut state.ender,
            &mut sess.window,
            uuid,
            "OPEN_NEW",
        )
        .await;
        sess.next_window = sess.next_window % 100 + 1;
        let pos = boat_pos(entity);
        let mut w = Window {
            id: sess.next_window,
            kind: Kind::Chest(size),
            pos,
            second: None,
            slots: Vec::new(),
            data: [0; 4],
            enchant: [i32::MIN; 10],
            offer: None,
            stone_selection: None,
            loom_selection: None,
            anvil_name: None,
            anvil_cost: 0,
            anvil_materials: 0,
            anvil_only_renaming: false,
            crafter: [i32::MIN; 10],
            merchant: None,
            revision: 0,
            forced: false,
        };
        w.slots = self.window_slots(&w);
        let mut title = title;
        if !self.inventory_open_allowed(uuid, &mut w, &mut title).await {
            return Ok(false);
        }
        conn.send(&chunkwake_protocol::inventory::open_screen(
            ids.open_screen,
            w.id,
            self.survival.menu_chest,
            &title,
        ))
        .await?;
        self.send_window(conn, &mut state.inv, Some(&w), w.id)
            .await?;
        sess.window = Some(w);
        self.container_viewers(uuid, &[pos], true);
        self.anger_piglins(uuid, true);
        Ok(true)
    }

    /// `OPEN_INVENTORY`: клавиша инвентаря у седока открывает окно транспорта
    /// (`HasCustomInventoryScreen`): скакуна или лодки с сундуком.
    pub(super) async fn open_vehicle_inventory(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        state: &mut PlayerState,
        sess: &mut Session,
    ) -> Result<(), NetError> {
        if state.vitals.dead {
            return Ok(());
        }
        if let Some(mount) = sess.in_horse {
            if self.mount_opens(mount) {
                self.open_mount(conn, uuid, state, sess, mount).await?;
            }
        } else if let Some((_, boat, _)) = self.boat_of_rider(uuid) {
            self.open_chest_boat(conn, uuid, state, sess, boat).await?;
        }
        Ok(())
    }
}
