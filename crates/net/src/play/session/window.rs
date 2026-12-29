//! Окна, инвентарь и рецепты.

use super::*;
use crate::play::armor_stands::worn_slots;

#[own_unit]
impl PlayPlan {
    /// Смена выбранной ячейки.
    pub(super) async fn on_set_carried_item(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let slot = (r.u16()? as usize).min(8);
        // Paper: `PlayerItemHeldEvent` на каждый пакет; отмена — клиенту
        // старый слот.
        let old = state.inv.selected;
        if self
            .sync_player_event(Event::ItemHeld, uuid, || format!("{old} {slot}"))
            .is_some_and(|r| r.trim() == "c")
        {
            conn.send(&chunkwake_protocol::inventory::set_held_slot(
                ids.set_held_slot,
                old as i32,
            ))
            .await?;
            return Ok(Flow::Done);
        }
        state.inv.selected = slot;
        sess.eating = None;
        sess.spyglass = None;
        Ok(Flow::Done)
    }

    /// Эффекты маяка.
    pub(super) async fn on_set_beacon(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let ids = &self.ids;
        let (primary, secondary) = play::read_set_beacon(r)?;
        if let Some(w) = sess
            .window
            .as_mut()
            .filter(|w| w.kind == Kind::Beacon && self.window_valid(w))
        {
            let paid = w.slots[0].is_some_and(|s| self.beacon_payment(s.item));
            if paid
                && let Some(consume) =
                    self.set_beacon_effects(me.entry.uuid, w.pos, primary, secondary)
            {
                if consume {
                    w.slots[0] = None;
                }
                let data = self.beacon_data(w.pos);
                for (i, &v) in data.iter().take(3).enumerate() {
                    conn.send(&chunkwake_protocol::inventory::container_set_data(
                        ids.container_set_data,
                        w.id,
                        i as i16,
                        v as i16,
                    ))
                    .await?;
                }
                w.data[..3].copy_from_slice(&data[..3]);
                self.send_window(conn, &mut state.inv, Some(w), w.id)
                    .await?;
            }
        }
        Ok(Flow::Done)
    }

    /// Выбор предмета по блоку.
    pub(super) async fn on_pick_item_from_block(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let pos = play::unpack_block_pos(r.i64()?);
        let include_data = r.bool()?;
        if !state.vitals.dead
            && let creative = sess.login.spawn.game_mode == 1
            && let Some(item) = self.clone_item(uuid, pos, creative && include_data)
        {
            let head = |source, target| {
                format!(
                    "{} {} {} {} {source} {target}",
                    pos[0],
                    pos[1],
                    pos[2],
                    u8::from(include_data)
                )
            };
            if let Some(changed) = self.pick_event(
                uuid,
                Event::PlayerPickBlock,
                &mut state.inv,
                item,
                creative,
                head,
            ) {
                if !changed.is_empty() {
                    self.send_slots(conn, &mut state.inv, &changed).await?;
                }
                conn.send(&chunkwake_protocol::inventory::set_held_slot(
                    ids.set_held_slot,
                    state.inv.selected as i32,
                ))
                .await?;
            }
        }
        Ok(Flow::Done)
    }

    /// Выбор предмета по сущности.
    pub(super) async fn on_pick_item_from_entity(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let target = r.var_int()?;
        let include_data = r.bool()?;
        // У ванили данные профиля копируются только для Avatar
        // с правами администратора; таких сущностей здесь пока нет.
        if !state.vitals.dead
            && let Some(item) = self.clone_entity_item(uuid, target)
        {
            let creative = sess.login.spawn.game_mode == 1;
            let head = |source, to| {
                format!(
                    "{} {} {source} {to}",
                    self.event_entity(target),
                    u8::from(include_data)
                )
            };
            if let Some(changed) = self.pick_event(
                uuid,
                Event::PlayerPickEntity,
                &mut state.inv,
                item,
                creative,
                head,
            ) {
                if !changed.is_empty() {
                    self.send_slots(conn, &mut state.inv, &changed).await?;
                }
                conn.send(&chunkwake_protocol::inventory::set_held_slot(
                    ids.set_held_slot,
                    state.inv.selected as i32,
                ))
                .await?;
            }
        }
        Ok(Flow::Done)
    }

    /// Ячейка творческого режима.
    pub(super) async fn on_set_creative_mode_slot(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        // Пакет принимается только в творческом (`handleSetCreativeModeSlot`:
        // `player.hasInfiniteMaterials()`), и проверка идёт до разбора:
        // иначе игрок в выживании и наблюдатель заставляли сервер
        // разбирать и запоминать произвольные компоненты предметов.
        if sess.login.spawn.game_mode != 1 {
            return Ok(Flow::Done);
        }
        let (slot, stack) = chunkwake_protocol::inventory::read_creative_slot(r)?;
        // `handleSetCreativeModeSlot`: слот 1..=45 (0 — результат
        // крафта, его клиент не шлёт), предмет из реестра и
        // количество не больше максимального. Иначе сервер
        // запоминал невидимые и «бесконечные» стопки.
        if slot >= 0 && !(1..=45).contains(&slot) {
            return Ok(Flow::Done);
        }
        let stack = match stack {
            Some(s) if s.item == 0 => None,
            Some(s)
                if s.item > 0
                    && (s.item as usize) < self.survival.items.len()
                    && s.count > 0
                    && s.count <= self.max_stack(s.item).max(1) =>
            {
                Some(s)
            }
            Some(_) => return Ok(Flow::Done),
            None => None,
        };
        let Some(stack) = self.creative_event(uuid, slot, stack) else {
            if slot >= 0 {
                self.send_slots(conn, &mut state.inv, &[slot as usize])
                    .await?;
            }
            return Ok(Flow::Done);
        };
        {
            // Слот < 0 — выброс из креатив-меню (`handleSetCreativeModeSlot`).
            if slot < 0 {
                if let (Some(s), Some((feet, yaw, pitch))) = (stack, self.player_at(uuid))
                    && sess.creative_drops.allow(sess.game_ticks)
                {
                    self.throw(uuid, feet, yaw, pitch, s);
                }
            } else {
                let worn = worn_slots(&state.inv);
                state.inv.set(slot, stack);
                self.worn_sounds(uuid, &worn, &worn_slots(&state.inv));
                self.refresh_glide(
                    conn,
                    me,
                    state,
                    sess.sneaking,
                    sess.flying,
                    &mut sess.gliding,
                )
                .await?;
            }
        }
        Ok(Flow::Done)
    }

    /// Раскладка рецепта из книги.
    pub(super) async fn on_place_recipe(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let container = r.var_int()?;
        let display = r.var_int()?;
        let mut use_max = r.bool()?;
        let mut entry = self.survival.recipe_book.entry_by_display(display).cloned();
        if self.event_listens(Event::PlayerRecipeBookClick)
            && let Some(found) = &entry
        {
            match self.sync_player_event(Event::PlayerRecipeBookClick, uuid, || {
                format!("{} {}", found.id, u8::from(use_max))
            }) {
                Some(r) if r == "c" => return Ok(Flow::Done),
                Some(r) => {
                    if let Some((id, max)) = r.split_once(' ') {
                        use_max = max == "1";
                        let id = id.strip_prefix("minecraft:").unwrap_or(id);
                        entry = self
                            .survival
                            .recipe_book
                            .entry(&found.id)
                            .filter(|_| {
                                id == found.id.strip_prefix("minecraft:").unwrap_or(&found.id)
                            })
                            .or_else(|| self.survival.recipe_book.entry(id))
                            .cloned();
                    }
                }
                None => {}
            }
        }
        if let Some(entry) = entry
            && self.recipe_known(uuid, &entry.id)
        {
            match self.place_recipe(&mut state.inv, &mut sess.window, container, &entry, use_max) {
                Ok(true) => {
                    if container == chunkwake_protocol::inventory::PLAYER_WINDOW {
                        self.send_inventory(conn, &mut state.inv).await?;
                    } else {
                        self.send_window(conn, &mut state.inv, sess.window.as_ref(), container)
                            .await?;
                    }
                }
                Ok(false) => {
                    conn.send(&recipe_book::place_ghost(
                        ids.place_ghost_recipe,
                        container,
                        &entry,
                    ))
                    .await?;
                }
                Err(()) => {}
            }
        }
        Ok(Flow::Done)
    }

    /// Настройки книги рецептов.
    pub(super) fn on_recipe_book_change_settings(
        &self,
        me: &Online,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let kind = r.var_int()?;
        let open = r.bool()?;
        let filtering = r.bool()?;
        if let Some(name) = usize::try_from(kind)
            .ok()
            .and_then(|k| ["CRAFTING", "FURNACE", "BLAST_FURNACE", "SMOKER"].get(k))
        {
            self.notify_event(Event::PlayerRecipeBookSettingsChange, uuid, || {
                format!("{name} {} {}", u8::from(open), u8::from(filtering))
            });
        }
        self.recipe_book_change_settings(uuid, kind, open, filtering);
        Ok(Flow::Done)
    }

    /// Рецепт просмотрен.
    pub(super) fn on_recipe_book_seen_recipe(&self, me: &Online, r: &mut Reader<'_>) -> Handled {
        let uuid = me.entry.uuid;
        let display = r.var_int()?;
        self.recipe_book_seen(uuid, display);
        Ok(Flow::Done)
    }

    /// Выбор сделки.
    pub(super) async fn on_select_trade(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let idx = r.var_int()?;
        if let Some(w) = sess.window.as_mut().filter(|w| w.kind == Kind::Merchant) {
            if self.veto(Event::TradeSelect, uuid, || idx.max(0).to_string()) {
                return Ok(Flow::Done);
            }
            if let Some(m) = w.merchant.as_mut() {
                m.selected = Some(idx.max(0) as usize);
            }
            if let Some(m) = w.merchant {
                self.move_payment(m, &mut state.inv.slots, &mut w.slots);
            }
            let first = [w.slots[0], w.slots[1]];
            w.slots[2] = w.merchant.and_then(|m| self.merchant_result(m, &first));
            if let Some(m) = w.merchant {
                self.notify_trade_updated(m.villager, w.slots[2].is_some());
            }
            let wid = w.id;
            self.send_window(conn, &mut state.inv, Some(&*w), wid)
                .await?;
        }
        Ok(Flow::Done)
    }

    /// Клик в окне.
    pub(super) async fn on_container_click(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let c = chunkwake_protocol::inventory::read_container_click(r)?;
        // Сундук сломали, пока окно открыто: закрываем без клика.
        if let Some(w) = sess
            .window
            .as_ref()
            .filter(|w| w.id == c.window && !self.window_valid(w))
        {
            conn.send(&chunkwake_protocol::inventory::container_close(
                ids.container_close,
                w.id,
            ))
            .await?;
            self.close_with_event(
                &mut state.inv,
                &mut state.ender,
                &mut sess.window,
                uuid,
                "CANT_USE",
            )
            .await;
            self.send_inventory(conn, &mut state.inv).await?;
            return Ok(Flow::Done);
        }
        if sess
            .window
            .as_ref()
            .is_some_and(|w| w.id == c.window && w.kind == Kind::Lectern)
        {
            self.send_window(conn, &mut state.inv, sess.window.as_ref(), c.window)
                .await?;
            return Ok(Flow::Done);
        }
        let (cancelled, plugin_changed) = self
            .click_event(uuid, &mut state.inv, &mut state.ender, &mut sess.window, &c)
            .await;
        if cancelled {
            self.send_window(conn, &mut state.inv, sess.window.as_ref(), c.window)
                .await?;
            return Ok(Flow::Done);
        }
        {
            let creative = sess.login.spawn.game_mode == 1;
            let old_level = state.xp.level;
            let worn = worn_slots(&state.inv);
            let trader = (sess.window.as_ref())
                .and_then(|w| w.merchant)
                .map(|m| m.villager);
            let career = trader.map(|id| self.villager_level(id));
            let (thrown, resync) = self.click(
                &mut state.inv,
                &mut state.ender,
                &mut sess.window,
                &c,
                &mut state.xp,
                creative,
                uuid,
            );
            self.worn_sounds(uuid, &worn, &worn_slots(&state.inv));
            if sess
                .window
                .as_ref()
                .is_some_and(|w| w.kind == Kind::EnderChest)
            {
                self.push_ender(uuid, &state.ender);
            }
            if old_level != state.xp.level {
                self.send_xp(conn, &state.xp).await?;
            }
            if resync
                || plugin_changed
                || sess.window.as_ref().is_some_and(|w| {
                    w.id == c.window
                        && matches!(w.kind, Kind::Stonecutter | Kind::Anvil | Kind::Loom)
                })
            {
                self.send_window(conn, &mut state.inv, sess.window.as_ref(), c.window)
                    .await?;
            }
            if let Some(w) = sess
                .window
                .as_ref()
                .filter(|w| w.id == c.window && w.kind == Kind::Anvil)
            {
                conn.send(&chunkwake_protocol::inventory::container_set_data(
                    ids.container_set_data,
                    w.id,
                    0,
                    w.anvil_cost.min(i16::MAX as i32) as i16,
                ))
                .await?;
            }
            if let Some(w) = sess
                .window
                .as_ref()
                .filter(|w| w.id == c.window && w.kind == Kind::Stonecutter)
            {
                conn.send(&chunkwake_protocol::inventory::container_set_data(
                    ids.container_set_data,
                    w.id,
                    0,
                    w.stone_selection.map_or(-1, |n| n as i16),
                ))
                .await?;
            }
            if let Some(w) = sess
                .window
                .as_ref()
                .filter(|w| w.id == c.window && w.kind == Kind::Loom)
            {
                conn.send(&chunkwake_protocol::inventory::container_set_data(
                    ids.container_set_data,
                    w.id,
                    0,
                    w.loom_selection.map_or(-1, |n| n as i16),
                ))
                .await?;
            }
            if let Some(w) = sess.window.as_mut().filter(|w| w.kind == Kind::Enchanting) {
                self.refresh_enchant(conn, w, state.xp.seed, uuid).await?;
            }
            if let Some(w) = sess.window.as_mut().filter(|w| w.kind == Kind::Grindstone) {
                self.refresh_grindstone(conn, &mut state.inv, w, uuid)
                    .await?;
            }
            let mut kept = false;
            if let Some((feet, yaw, pitch)) = self.player_at(uuid) {
                for s in thrown {
                    let name = self.item_name(s.item);
                    if self
                        .cancelled(Event::Drop, uuid, || format!("{name} {}", s.count))
                        .await
                    {
                        if let Some(left) = state.inv.add_stack(s, self.max_stack(s.item)) {
                            self.throw(uuid, feet, yaw, pitch, left);
                        }
                        kept = true;
                    } else {
                        self.throw(uuid, feet, yaw, pitch, s);
                    }
                }
            }
            if kept {
                self.send_window(conn, &mut state.inv, sess.window.as_ref(), c.window)
                    .await?;
            }
            if let Some(w) = sess
                .window
                .as_ref()
                .filter(|w| w.id == c.window && w.kind == Kind::Merchant)
                && let Some(m) = w.merchant
                // Расход запаса клиент считает сам: шлём, только если
                // сделки стали другими — новый уровень или правка плагина.
                && (career != Some(self.villager_level(m.villager))
                    || self.event_listens(Event::PlayerTrade))
                && let Some(p) = self.villager_offers_packet(w.id, m.villager, uuid)
            {
                conn.send(&p).await?;
            }
        }
        self.refresh_glide(
            conn,
            me,
            state,
            sess.sneaking,
            sess.flying,
            &mut sess.gliding,
        )
        .await?;
        Ok(Flow::Done)
    }

    /// Слот крафтера.
    pub(super) fn on_container_slot_state_changed(
        &self,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        // `handleContainerSlotStateChanged`: слот крафтера вкл/выкл.
        let (slot, wid, enabled) = (r.var_int()?, r.var_int()?, r.bool()?);
        if sess.login.spawn.game_mode != 3
            && let Some(w) = sess.window.as_ref().filter(|w| {
                w.id == wid && matches!(w.kind, Kind::Crafter(_)) && self.window_valid(w)
            })
        {
            self.crafter_set_slot_state(w.pos, slot, enabled);
        }
        Ok(Flow::Done)
    }

    /// Имя в наковальне.
    pub(super) async fn on_rename_item(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let name = r.string(50)?.to_owned();
        if let Some(w) = sess
            .window
            .as_mut()
            .filter(|w| w.kind == Kind::Anvil && self.window_valid(w))
        {
            w.anvil_name = Some(name);
            let result = self.anvil_prepared(
                uuid,
                w.slots[0],
                w.slots[1],
                w.anvil_name.as_deref(),
                sess.login.spawn.game_mode == 1,
            );
            w.slots[2] = result.output;
            w.anvil_cost = result.cost;
            w.anvil_materials = result.materials;
            w.anvil_only_renaming = result.only_renaming;
            self.send_window(conn, &mut state.inv, Some(w), w.id)
                .await?;
            conn.send(&chunkwake_protocol::inventory::container_set_data(
                ids.container_set_data,
                w.id,
                0,
                w.anvil_cost.min(i16::MAX as i32) as i16,
            ))
            .await?;
        }
        Ok(Flow::Done)
    }

    /// Кнопка окна: зачарование, камнерез, станок, кафедра.
    pub(super) async fn on_container_button_click(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let wid = r.var_int()?;
        let button = r.var_int()?;
        if let Some(w) = sess
            .window
            .as_mut()
            .filter(|w| w.id == wid && w.kind == Kind::Lectern && self.window_valid(w))
        {
            if button == 3 && !matches!(sess.login.spawn.game_mode, 2 | 3) {
                let [x, y, z] = w.pos;
                if self.lectern_book(w.pos).is_some()
                    && self.veto(Event::TakeLecternBook, uuid, || format!("{x} {y} {z}"))
                {
                    return Ok(Flow::Done);
                }
                if let Some(book) = self.lectern_take_book(w.pos) {
                    if let Some(left) = state.inv.add_stack(book, self.max_stack(book.item))
                        && let Some((feet, yaw, pitch)) = self.player_at(uuid)
                    {
                        self.throw(uuid, feet, yaw, pitch, left);
                    }
                    w.slots[0] = None;
                    self.send_inventory(conn, &mut state.inv).await?;
                    self.send_window(conn, &mut state.inv, Some(w), wid).await?;
                }
            } else if let Some(requested) =
                lectern_page_request(button, self.lectern_page_state(w.pos).1)
                && let Some(requested) = self.lectern_page_event(uuid, w.pos, button, requested)
                && let Some(page) = self.lectern_set_page(w.pos, requested)
            {
                w.data[0] = page;
                conn.send(&chunkwake_protocol::inventory::container_set_data(
                    ids.container_set_data,
                    wid,
                    0,
                    page as i16,
                ))
                .await?;
            }
            return Ok(Flow::Done);
        }
        if let Some(w) = sess
            .window
            .as_mut()
            .filter(|w| w.id == wid && w.kind == Kind::Loom && self.window_valid(w))
        {
            if button >= 0
                && (button as usize) < self.loom_options(w.slots[2]).len()
                && self.loom_color(w.slots[1]).is_some()
            {
                if self.event_listens(Event::PlayerLoomPatternSelect)
                    && let Some(&pattern) = self.loom_options(w.slots[2]).get(button as usize)
                    && self.veto(Event::PlayerLoomPatternSelect, uuid, || {
                        let mut arg = self.pattern_name(pattern);
                        for slot in &w.slots {
                            arg.push('\n');
                            arg.push_str(&self.slot_line(*slot));
                        }
                        arg
                    })
                {
                    return Ok(Flow::Done);
                }
                w.loom_selection = Some(button as usize);
                w.slots[3] = self.loom_result(&w.slots, w.loom_selection);
                conn.send(&chunkwake_protocol::inventory::container_set_data(
                    ids.container_set_data,
                    wid,
                    0,
                    button as i16,
                ))
                .await?;
                self.send_window(conn, &mut state.inv, Some(w), wid).await?;
            }
            return Ok(Flow::Done);
        }
        if let Some(w) = sess
            .window
            .as_mut()
            .filter(|w| w.id == wid && w.kind == Kind::Stonecutter && self.window_valid(w))
        {
            let choices = w.slots[0]
                .map(|s| self.stone_choices(&s))
                .unwrap_or_default();
            if button >= 0 && (button as usize) < choices.len() {
                if self.event_listens(Event::PlayerStonecutterRecipeSelect) {
                    let output = self.stone_result(w.slots[0], Some(button as usize));
                    let recipe = output
                        .map_or("minecraft:air", |s| self.item_name(s.item))
                        .to_owned();
                    let input = w.slots[0];
                    if self.veto(Event::PlayerStonecutterRecipeSelect, uuid, || {
                        format!(
                            "{recipe}_from_stonecutting\n{}\n{}",
                            self.slot_line(input),
                            self.slot_line(output)
                        )
                    }) {
                        return Ok(Flow::Done);
                    }
                }
                w.stone_selection = Some(button as usize);
                w.slots[1] = self.stone_result(w.slots[0], w.stone_selection);
                conn.send(&chunkwake_protocol::inventory::container_set_data(
                    ids.container_set_data,
                    wid,
                    0,
                    button as i16,
                ))
                .await?;
                self.send_window(conn, &mut state.inv, Some(w), wid).await?;
            }
            return Ok(Flow::Done);
        }
        let creative = sess.login.spawn.game_mode == 1;
        let done = match sess
            .window
            .as_mut()
            .filter(|w| w.id == wid && w.kind == Kind::Enchanting)
        {
            Some(w) => self.enchant(w, button, &mut state.xp, creative, uuid).await,
            None => false,
        };
        if done {
            if let Some(w) = sess.window.as_ref() {
                self.block_sound(
                    None,
                    "minecraft:block.enchantment_table.use",
                    w.pos,
                    1.0,
                    crate::sounds::pitch_09(),
                );
            }
            self.send_window(conn, &mut state.inv, sess.window.as_ref(), wid)
                .await?;
            self.send_xp(conn, &state.xp).await?;
        }
        if let Some(w) = sess.window.as_mut().filter(|w| w.kind == Kind::Enchanting) {
            self.refresh_enchant(conn, w, state.xp.seed, uuid).await?;
        }
        self.publish_live(uuid, state, sess.login.spawn.game_mode);
        Ok(Flow::Done)
    }

    /// Клиент закрыл окно.
    pub(super) async fn on_container_close(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let _id = r.var_int()?;
        self.close_with_event(
            &mut state.inv,
            &mut state.ender,
            &mut sess.window,
            uuid,
            "PLAYER",
        )
        .await;
        self.send_inventory(conn, &mut state.inv).await?;
        self.refresh_glide(
            conn,
            me,
            state,
            sess.sneaking,
            sess.flying,
            &mut sess.gliding,
        )
        .await?;
        Ok(Flow::Done)
    }

    /// Выбор предмета в мешке.
    pub(super) fn on_bundle_item_selected(
        &self,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let slot = r.var_int()?;
        let index = r.var_int()?;
        let creative = sess.login.spawn.game_mode == 1;
        self.bundle_select_event(
            me.entry.uuid,
            &state.inv,
            sess.window.as_ref(),
            creative,
            slot,
            index,
        );
        self.select_bundle_item(&mut state.inv, &mut sess.window, slot, index);
        Ok(Flow::Done)
    }
}
