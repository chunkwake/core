//! Окна контейнеров: открытие, закрытие, данные.

use super::*;

/// Инвентарь вагонетки (сундук, воронка) — тоже условная позиция вне мира:
/// окна, воронки и `ContainerChanged` работают с ней как с блоком.
pub(super) fn cart_pos(id: i32) -> [i32; 3] {
    [i32::MIN, i32::MIN + 1, id]
}

pub(super) fn cart_of(pos: [i32; 3]) -> Option<i32> {
    (pos[0] == i32::MIN && pos[1] == i32::MIN + 1).then_some(pos[2])
}

/// Позиция-ключ контейнера лодки: `(MIN, MIN+2, id)`.
pub(super) fn boat_pos(id: i32) -> [i32; 3] {
    [i32::MIN, i32::MIN + 2, id]
}

pub(super) fn boat_of(pos: [i32; 3]) -> Option<i32> {
    (pos[0] == i32::MIN && pos[1] == i32::MIN + 2).then_some(pos[2])
}

/// Инвентарь верхового животного: `(MIN, MIN+3, entity id)`.
pub(super) fn mount_pos(id: i32) -> [i32; 3] {
    [i32::MIN, i32::MIN + 3, id]
}

pub(super) fn mount_of(pos: [i32; 3]) -> Option<i32> {
    (pos[0] == i32::MIN && pos[1] == i32::MIN + 3).then_some(pos[2])
}

pub(super) struct Window {
    pub(super) id: i32,
    pub(super) kind: Kind,
    pub(super) pos: [i32; 3],
    /// Вторая половина двойного сундука.
    pub(super) second: Option<[i32; 3]>,
    pub(super) slots: Vec<Slot>,
    /// Последние отправленные свойства окна (печь). У сундука над
    /// проигрывателем — позиция плейлиста и отметка `PLAYLIST_WINDOW`.
    pub(super) data: [i32; 4],
    /// Последние отправленные свойства стола зачарования.
    pub(super) enchant: [i32; 10],
    /// Варианты стола (после `PrepareItemEnchantEvent`) и для чего они: предмет, полки, зерно.
    pub(super) offer: Option<((Slot, i32, i32), crate::enchanting::Offer)>,
    /// Индекс рецепта среди подходящих текущему входу камнереза.
    pub(super) stone_selection: Option<usize>,
    pub(super) loom_selection: Option<usize>,
    pub(super) anvil_name: Option<String>,
    pub(super) anvil_cost: i32,
    pub(super) anvil_materials: i32,
    pub(super) anvil_only_renaming: bool,
    /// Последние отправленные данные крафтера (`CrafterMenu`: слоты 0–8, `triggered`).
    pub(super) crafter: [i32; 10],
    /// Торговля жителя: кто и выбранная сделка.
    pub(super) merchant: Option<villagers::MerchantWindow>,
    /// Последняя учтённая ревизия block entity.
    pub(super) revision: u64,
    /// `AbstractContainerMenu.checkReachable = false`: окно открыл плагин, от
    /// блока и расстояния оно не зависит.
    pub(super) forced: bool,
}

#[chunkwake_units::own_unit]
impl Window {
    pub(super) fn new(id: i32, kind: Kind, pos: [i32; 3]) -> Self {
        Self {
            id,
            kind,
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
        }
    }

    pub(super) fn positions(&self) -> Vec<[i32; 3]> {
        std::iter::once(self.pos).chain(self.second).collect()
    }
}

#[own_unit]
impl PlayPlan {
    /// Какое окно открывает блок (`BlockState.getMenuProvider`).
    pub(super) fn block_window(&self, clicked: &str, pos: [i32; 3]) -> Option<Kind> {
        match clicked {
            "minecraft:crafting_table" => Some(Kind::Crafting),
            "minecraft:enchanting_table" => Some(Kind::Enchanting),
            "minecraft:grindstone" => Some(Kind::Grindstone),
            "minecraft:anvil" | "minecraft:chipped_anvil" | "minecraft:damaged_anvil" => {
                Some(Kind::Anvil)
            }
            "minecraft:stonecutter" => Some(Kind::Stonecutter),
            "minecraft:smithing_table" => Some(Kind::Smithing),
            "minecraft:loom" => Some(Kind::Loom),
            "minecraft:cartography_table" => Some(Kind::Cartography),
            "minecraft:lectern"
                if self.block(pos).is_some_and(|s| {
                    self.survival.placement.prop(s, "has_book") == Some("true")
                }) =>
            {
                Some(Kind::Lectern)
            }
            "minecraft:chest" | "minecraft:trapped_chest" | "minecraft:barrel" => {
                Some(Kind::Chest(27))
            }
            "minecraft:ender_chest" => Some(Kind::EnderChest),
            "minecraft:brewing_stand" => Some(Kind::Brewing),
            "minecraft:beacon" => Some(Kind::Beacon),
            n if is_copper_chest(n) => Some(Kind::Chest(27)),
            "minecraft:hopper" => Some(Kind::Chest(5)),
            "minecraft:dispenser" | "minecraft:dropper" => Some(Kind::Chest(9)),
            n if n.ends_with("shulker_box") => Some(Kind::Chest(27)),
            "minecraft:crafter" => Some(Kind::Crafter(self.crafter_disabled(pos))),
            n if furnace_kind(n).is_some() => Some(Kind::Furnace),
            _ => None,
        }
    }

    /// Меню и ключ заголовка окна.
    /// `ChestBlockEntity.createMenu`: под одиночным сундуком проигрыватель.
    pub(super) fn chest_over_jukebox(&self, kind: Kind, pos: [i32; 3]) -> bool {
        kind == Kind::Chest(27)
            && self
                .block([pos[0], pos[1] - 1, pos[2]])
                .is_some_and(|s| self.state_name(s) == jukebox::JUKEBOX)
            && self.block(pos).is_some_and(|s| {
                self.survival
                    .block_tags
                    .get("minecraft:jukebox_containers")
                    .is_some_and(|tag| tag.contains(self.state_name(s)))
            })
    }

    pub(super) fn window_menu(&self, kind: Kind, clicked: &str) -> (i32, &'static str) {
        match kind {
            Kind::Crafting => (self.survival.menu_crafting, "container.crafting"),
            Kind::Enchanting => (self.survival.menu_enchantment, "container.enchant"),
            Kind::Grindstone => (self.survival.menu_grindstone, "container.grindstone_title"),
            Kind::Anvil => (self.survival.menu_anvil, "container.repair"),
            Kind::Stonecutter => (self.survival.menu_stonecutter, "container.stonecutter"),
            Kind::Smithing => (self.survival.menu_smithing, "container.upgrade"),
            Kind::Loom => (self.survival.menu_loom, "container.loom"),
            Kind::Cartography => (
                self.survival.menu_cartography,
                "container.cartography_table",
            ),
            Kind::Lectern => (self.survival.menu_lectern, "container.lectern"),
            Kind::Brewing => (self.survival.menu_brewing, "container.brewing"),
            Kind::Beacon => (self.survival.menu_beacon, "container.beacon"),
            Kind::Furnace => {
                let k = furnace_kind(clicked).unwrap_or(0) as usize;
                (
                    self.survival.menu_furnace[k],
                    [
                        "container.furnace",
                        "container.blast_furnace",
                        "container.smoker",
                    ][k],
                )
            }
            Kind::Chest(54) => (self.survival.menu_double_chest, "container.chestDouble"),
            Kind::EnderChest => (self.survival.menu_chest, "container.enderchest"),
            Kind::Chest(5) => (self.survival.menu_hopper, "container.hopper"),
            Kind::Crafter(_) => (self.survival.menu_crafter, "container.crafter"),
            Kind::Chest(9) => (
                self.survival.menu_3x3,
                if clicked == "minecraft:dropper" {
                    "container.dropper"
                } else {
                    "container.dispenser"
                },
            ),
            _ if clicked == "minecraft:barrel" => (self.survival.menu_chest, "container.barrel"),
            _ if clicked.ends_with("shulker_box") => {
                (self.survival.menu_chest, "container.shulkerBox")
            }
            _ => (self.survival.menu_chest, "container.chest"),
        }
    }

    /// `AbstractContainerMenu.sendAllDataToRemote`: числовые поля окна сразу
    /// после открытия.
    pub(super) async fn send_window_data(
        &self,
        conn: &mut Connection,
        w: &mut Window,
        seed: i32,
        uuid: Uuid,
    ) -> Result<(), NetError> {
        let (kind, pos) = (w.kind, w.pos);
        if kind == Kind::Enchanting {
            self.refresh_enchant(conn, w, seed, uuid).await?;
        }
        if kind == Kind::Loom {
            conn.send(&chunkwake_protocol::inventory::container_set_data(
                self.ids.container_set_data,
                w.id,
                0,
                -1,
            ))
            .await?;
        }
        if w.data[jukebox::PLAYLIST_WINDOW] != 0 && matches!(kind, Kind::Chest(_)) {
            w.data[0] = self.playlist_position([pos[0], pos[1] - 1, pos[2]]);
            conn.send(&chunkwake_protocol::inventory::container_set_data(
                self.ids.container_set_data,
                w.id,
                0,
                w.data[0] as i16,
            ))
            .await?;
        }
        if kind == Kind::Lectern {
            let (_, page, _) = self.lectern_page_state(pos);
            conn.send(&chunkwake_protocol::inventory::container_set_data(
                self.ids.container_set_data,
                w.id,
                0,
                page as i16,
            ))
            .await?;
            w.data[0] = page;
        }
        if kind == Kind::Furnace {
            let data = self
                .with_furnace(pos, |e| {
                    e.viewers.push(uuid);
                    e.f.data()
                })
                .unwrap_or_default();
            for (i, v) in data.into_iter().enumerate() {
                conn.send(&chunkwake_protocol::inventory::container_set_data(
                    self.ids.container_set_data,
                    w.id,
                    i as i16,
                    v as i16,
                ))
                .await?;
            }
            w.data = data;
        }
        if kind == Kind::Brewing {
            let data = self.brewing_data(pos);
            for (i, v) in data.into_iter().enumerate() {
                conn.send(&chunkwake_protocol::inventory::container_set_data(
                    self.ids.container_set_data,
                    w.id,
                    i as i16,
                    v as i16,
                ))
                .await?;
            }
            w.data[..2].copy_from_slice(&data);
        }
        if kind == Kind::Beacon {
            let data = self.beacon_data(pos);
            for (i, &v) in data.iter().take(3).enumerate() {
                conn.send(&chunkwake_protocol::inventory::container_set_data(
                    self.ids.container_set_data,
                    w.id,
                    i as i16,
                    v as i16,
                ))
                .await?;
            }
            w.data[..3].copy_from_slice(&data[..3]);
        }
        if kind == Kind::Anvil {
            conn.send(&chunkwake_protocol::inventory::container_set_data(
                self.ids.container_set_data,
                w.id,
                0,
                0,
            ))
            .await?;
        }
        if matches!(kind, Kind::Crafter(_)) {
            let data = self.crafter_data(pos);
            for (i, v) in data.into_iter().enumerate() {
                conn.send(&chunkwake_protocol::inventory::container_set_data(
                    self.ids.container_set_data,
                    w.id,
                    i as i16,
                    v as i16,
                ))
                .await?;
            }
            w.crafter = data;
        }
        Ok(())
    }

    /// Вид окна для `Control::OpenStation`: станок по имени, `BLOCK` — по
    /// блоку на месте.
    #[allow(clippy::type_complexity)]
    pub(super) fn station_window(
        &self,
        kind: &str,
        pos: [i32; 3],
    ) -> Option<(Kind, [i32; 3], Option<[i32; 3]>, i32)> {
        let name = self
            .block(pos)
            .map_or("minecraft:air", |s| self.state_name(s))
            .to_owned();
        let kind = match kind {
            "WORKBENCH" => Kind::Crafting,
            "ENCHANTING" => Kind::Enchanting,
            "ANVIL" => Kind::Anvil,
            "GRINDSTONE" => Kind::Grindstone,
            "LOOM" => Kind::Loom,
            "SMITHING" => Kind::Smithing,
            "STONECUTTER" => Kind::Stonecutter,
            "CARTOGRAPHY" => Kind::Cartography,
            "BLOCK" => self.block_window(&name, pos)?,
            _ => return None,
        };
        let (kind, pos, second) = match (kind, self.chest_partner(pos)) {
            (Kind::Chest(_), Some((partner, true))) => (Kind::Chest(54), pos, Some(partner)),
            (Kind::Chest(_), Some((partner, false))) => (Kind::Chest(54), partner, Some(pos)),
            _ => (kind, pos, None),
        };
        let menu = if self.chest_over_jukebox(kind, pos) {
            self.survival.menu_jukebox
        } else {
            self.window_menu(kind, &name).0
        };
        Some((kind, pos, second, menu))
    }

    /// Окно всё ещё у своего блока (сундук не сломали).
    /// Дальняя часть `stillValid`: блок — `isWithinBlockInteractionRange(pos,
    /// 4.0)` (`Container.stillValidBlockEntity`, `AbstractContainerMenu.stillValid`),
    /// вагонетка, лодка и торговец — `canInteractWithEntity(box, 4.0)`.
    /// Окна плагинов от места не зависят.
    pub(super) fn window_in_reach(&self, w: &Window, uuid: Uuid) -> bool {
        if w.forced {
            return true;
        }
        let Some((feet, _, _)) = self.player_at(uuid) else {
            return false;
        };
        let eye = eye_of(feet);
        let entity_reach = || self.entity_interaction_range(uuid) + 4.0;
        let near_box = |pos: [f64; 3], (w, h): (f64, f64)| {
            let lo = [pos[0] - w / 2.0, pos[1], pos[2] - w / 2.0];
            let hi = [pos[0] + w / 2.0, pos[1] + h, pos[2] + w / 2.0];
            let d2: f64 = (0..3)
                .map(|i| {
                    let d = eye[i] - eye[i].clamp(lo[i], hi[i]);
                    d * d
                })
                .sum();
            d2 < entity_reach().powi(2)
        };
        if let Some(id) = mount_of(w.pos) {
            let mob = self.sim().mobs.lock().unwrap().get(&id).map(|e| {
                let scale = if e.mob.is_baby() { 0.5 } else { 1.0 };
                let (w, h) = e.mob.species.info().size;
                (e.mob.pos, (w * scale, h * scale))
            });
            return mob.is_none_or(|(pos, size)| near_box(pos, size));
        }
        if w.kind == Kind::Merchant {
            return w
                .merchant
                .and_then(|m| self.villager_at(m.villager))
                .is_none_or(|(pos, _)| near_box(pos, (0.6, 1.95)));
        }
        let block_reach_far = self.block_interaction_range(uuid) + 4.0;
        w.positions().iter().all(|&p| {
            if plugin_of(p).is_some() {
                true
            } else if let Some(id) = cart_of(p) {
                let pos = self
                    .sim()
                    .minecarts
                    .lock()
                    .unwrap()
                    .get(&id)
                    .map(|e| e.cart.pos);
                pos.is_none_or(|pos| near_box(pos, (0.98, 0.7)))
            } else if let Some(id) = boat_of(p) {
                let pos = self.sim().boats.lock().unwrap().get(&id).map(|b| b.pos);
                pos.is_none_or(|pos| near_box(pos, (1.375, 0.5625)))
            } else {
                block_reach(eye, p, block_reach_far)
            }
        })
    }

    pub(super) fn window_valid(&self, w: &Window) -> bool {
        if w.forced {
            return true;
        }
        match w.kind {
            Kind::Chest(_) => w.positions().iter().all(|&p| match plugin_of(p) {
                Some(id) => self.plugin_invs.lock().unwrap().contains_key(&id),
                None if cart_of(p).is_some() => {
                    cart_of(p).and_then(|id| self.minecart_slots(id)).is_some()
                }
                None if boat_of(p).is_some() => {
                    boat_of(p).and_then(|id| self.boat_slots(id)).is_some()
                }
                // Пустой контейнер из `/setblock` ещё без записи блок-сущности:
                // у ванили она создаётся вместе с блоком, окно живо, пока блок на месте.
                None => {
                    self.block_entity(p).is_some()
                        || self
                            .block(p)
                            .is_some_and(|s| container_entity(self.state_name(s)).is_some())
                }
            }),
            Kind::EnderChest => self
                .block(w.pos)
                .is_some_and(|s| self.state_name(s) == "minecraft:ender_chest"),
            Kind::Furnace => self
                .block(w.pos)
                .is_some_and(|s| furnace_kind(self.state_name(s)).is_some()),
            Kind::Brewing => self
                .block(w.pos)
                .is_some_and(|s| self.state_name(s) == "minecraft:brewing_stand"),
            Kind::Enchanting => self
                .block(w.pos)
                .is_some_and(|s| self.state_name(s) == "minecraft:enchanting_table"),
            Kind::Grindstone => self
                .block(w.pos)
                .is_some_and(|s| self.state_name(s) == "minecraft:grindstone"),
            Kind::Anvil => self.block(w.pos).is_some_and(|s| {
                matches!(
                    self.state_name(s),
                    "minecraft:anvil" | "minecraft:chipped_anvil" | "minecraft:damaged_anvil"
                )
            }),
            Kind::Smithing => self
                .block(w.pos)
                .is_some_and(|s| self.state_name(s) == "minecraft:smithing_table"),
            Kind::Cartography => self
                .block(w.pos)
                .is_some_and(|s| self.state_name(s) == "minecraft:cartography_table"),
            Kind::Loom => self
                .block(w.pos)
                .is_some_and(|s| self.state_name(s) == "minecraft:loom"),
            Kind::Lectern => self
                .block(w.pos)
                .is_some_and(|s| self.state_name(s) == "minecraft:lectern"),
            Kind::Stonecutter => self
                .block(w.pos)
                .is_some_and(|s| self.state_name(s) == "minecraft:stonecutter"),
            Kind::Beacon => self
                .block(w.pos)
                .is_some_and(|s| self.state_name(s) == "minecraft:beacon"),
            Kind::Crafter(_) => self
                .block(w.pos)
                .is_some_and(|s| self.state_name(s) == crafter::CRAFTER),
            Kind::Merchant => w.merchant.is_some_and(|m| self.is_villager(m.villager)),
            // `HorseInventoryMenu.stillValid`: животное живо.
            Kind::Mount(_) => mount_of(w.pos).is_some_and(|id| {
                self.sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .get(&id)
                    .is_some_and(|e| e.mob.alive())
            }),
            _ => self
                .block(w.pos)
                .is_some_and(|s| self.state_name(s) == "minecraft:crafting_table"),
        }
    }

    pub(super) fn container_viewers(
        &self,
        uuid: Uuid,
        positions: &[[i32; 3]],
        add: bool,
    ) -> Vec<([i32; 3], usize)> {
        let mut map = self.sim().open_blocks.lock().unwrap();
        let closed = update_container_viewers(&mut map, uuid, positions, add);
        drop(map);
        if !add {
            let mut revisions = self.sim().container_revisions.lock().unwrap();
            for (pos, viewers) in &closed {
                if *viewers == 0 {
                    revisions.remove(pos);
                }
            }
        }
        closed
    }

    /// Помечает содержимое контейнера изменённым: открытые окна догонят
    /// ревизию на следующем тике.
    pub(super) fn bump_container(&self, positions: &[[i32; 3]]) {
        let mut revisions = self.sim().container_revisions.lock().unwrap();
        bump_container_revisions(&mut revisions, positions);
    }

    pub(super) fn container_revision(&self, positions: &[[i32; 3]]) -> u64 {
        let revisions = self.sim().container_revisions.lock().unwrap();
        container_revision_of(&revisions, positions)
    }

    /// Крышка эндер-сундука: `EnderChestBlockEntity.triggerEvent(1, openers)`.
    pub(super) fn update_ender_lid(&self, pos: [i32; 3]) {
        let viewers = self
            .sim()
            .open_blocks
            .lock()
            .unwrap()
            .get(&pos)
            .map_or(0, Vec::len);
        let manual = self.sim().ender_open.lock().unwrap().contains(&pos);
        let count = viewers + usize::from(manual);
        if let Some(&block) = self.survival.block_types.get("minecraft:ender_chest") {
            self.hub.send(
                None,
                play::block_event(self.ids.block_event, pos, 1, count.min(255) as u8, block),
            );
        }
    }

    /// Не даёт ли что-то открыть крышку: у сундуков полный блок сверху
    /// (`ChestBlock.isChestBlockedAt`, у двойного — над любой половиной) или
    /// сидящая кошка, у шалкера — блок в полуметре перед крышкой.
    pub(super) fn lid_blocked(&self, pos: [i32; 3], name: &str) -> bool {
        let pl = &self.survival.placement;
        let ender = name == "minecraft:ender_chest";
        if ender
            || matches!(name, "minecraft:chest" | "minecraft:trapped_chest")
            || is_copper_chest(name)
        {
            let second = (!ender).then(|| self.chest_partner(pos)).flatten();
            let tops: Vec<[i32; 3]> = std::iter::once(pos)
                .chain(second.map(|s| s.0))
                .map(|p| [p[0], p[1] + 1, p[2]])
                .collect();
            if tops.iter().any(|&p| {
                self.block(p)
                    .is_some_and(|s| crate::redstone::conductor_block(pl, s, self.state_name(s)))
            }) {
                return true;
            }
            return !ender
                && self.sim().mobs.lock().unwrap().values().any(|e| {
                    let (width, height) = e.mob.size();
                    e.mob.species == crate::mobs::Species::Cat
                        && e.mob.sitting
                        && tops.iter().any(|t| {
                            let (at, lo) = (e.mob.pos, t.map(f64::from));
                            at[1] < lo[1] + 1.0
                                && at[1] + height > lo[1]
                                && [0, 2].iter().all(|&i| {
                                    at[i] - width / 2.0 < lo[i] + 1.0 && at[i] + width / 2.0 > lo[i]
                                })
                        })
                });
        }
        if !name.ends_with("shulker_box") {
            return false;
        }
        // Уже приоткрытый ящик открывается и второму.
        if self
            .sim()
            .open_blocks
            .lock()
            .unwrap()
            .get(&pos)
            .is_some_and(|v| !v.is_empty())
        {
            return false;
        }
        let facing = self
            .block(pos)
            .and_then(|s| pl.prop(s, "facing"))
            .and_then(crate::redstone::dir_index)
            .unwrap_or(1);
        let d = crate::placement::step(facing);
        let mut lo = pos.map(f64::from);
        let mut hi = lo.map(|v| v + 1.0);
        for i in 0..3 {
            match d[i] {
                1 => (lo[i], hi[i]) = (hi[i], hi[i] + 0.5),
                -1 => (lo[i], hi[i]) = (lo[i] - 0.5, lo[i]),
                _ => {}
            }
        }
        let lo = lo.map(|v| v + 1.0e-6);
        let hi = hi.map(|v| v - 1.0e-6);
        !crate::ray::is_box_free(lo, hi, |cell| self.shape_at(self.block(cell), cell))
    }

    /// `ContainerOpenersCounter.recheckOpeners`: раз в пять тиков открытая
    /// крышка напоминает о себе — подошедший позже видит её поднятой.
    pub(super) fn recheck_lids(&self) {
        let open: Vec<([i32; 3], usize)> = {
            let map = self.sim().open_blocks.lock().unwrap();
            let shown = map.iter().filter(|(_, v)| !v.is_empty());
            shown.map(|(&p, v)| (p, v.len())).collect()
        };
        for (pos, viewers) in open {
            let Some(state) = self.block(pos) else {
                continue;
            };
            let name = self.state_name(state);
            if name == "minecraft:ender_chest" {
                self.update_ender_lid(pos);
            } else if (matches!(name, "minecraft:chest" | "minecraft:trapped_chest")
                || is_copper_chest(name))
                && let Some(&block) = self.survival.block_types.get(name)
            {
                self.hub.send(
                    None,
                    play::block_event(self.ids.block_event, pos, 1, viewers.min(255) as u8, block),
                );
            }
        }
    }

    /// Крышка сундука — `block_event`, бочка — свойство `open`.
    pub(super) fn show_container(&self, pos: [i32; 3], viewers: usize, opening: bool) {
        let Some(state) = self.block(pos) else { return };
        let name = self.state_name(state).to_owned();
        if name == "minecraft:ender_chest" {
            self.update_ender_lid(pos);
            if (opening && viewers == 1) || (!opening && viewers == 0) {
                let sound = if opening { "open" } else { "close" };
                let sound = format!("minecraft:block.ender_chest.{sound}");
                self.block_sound(None, &sound, pos, 0.5, crate::sounds::pitch_09());
            }
            return;
        }
        // Звук — на первом открытии и последнем закрытии (`ContainerOpenersCounter`).
        let kind = match name.as_str() {
            "minecraft:barrel" => Some("barrel"),
            "minecraft:chest" | "minecraft:trapped_chest" => Some("chest"),
            n if is_copper_chest(n) => Some("copper_chest"),
            n if n.ends_with("shulker_box") => Some("shulker_box"),
            _ => None,
        };
        let changed = kind.is_some() && ((opening && viewers == 1) || (!opening && viewers == 0));
        if let Some(kind) = kind
            && changed
        {
            let sound = format!(
                "minecraft:block.{kind}.{}",
                if opening { "open" } else { "close" }
            );
            // `BarrelBlockEntity.playSound`: звук у крышки.
            let mut at = pos.map(|c| f64::from(c) + 0.5);
            // `ChestBlockEntity.playSound`: двойной сундук звучит раз, посередине.
            let half = self.survival.placement.prop(state, "type");
            if half == Some("right")
                && let Some((partner, _)) = self.chest_partner(pos)
            {
                at = std::array::from_fn(|i| (at[i] + f64::from(partner[i]) + 0.5) / 2.0);
            }
            if kind == "barrel" {
                let facing = self.survival.placement.prop(state, "facing");
                let (axis, side) = match facing.unwrap_or("up") {
                    "down" => (1, -0.5),
                    "north" => (2, -0.5),
                    "south" => (2, 0.5),
                    "west" => (0, -0.5),
                    "east" => (0, 0.5),
                    _ => (1, 0.5),
                };
                at[axis] += side;
            }
            if half != Some("left") {
                self.play_sound(
                    None,
                    &sound,
                    crate::sounds::BLOCKS,
                    at,
                    0.5,
                    crate::sounds::pitch_09(),
                );
            }
        }
        if name == "minecraft:barrel" {
            let value = if viewers > 0 { "true" } else { "false" };
            if let Some(next) = self.survival.placement.with_prop(state, "open", value) {
                self.set_block(pos, next);
                self.hub.send(
                    None,
                    play::block_update(self.ids.block_update, pos, next as i32),
                );
            }
        } else {
            if (matches!(name.as_str(), "minecraft:chest" | "minecraft:trapped_chest")
                || is_copper_chest(&name)
                || name.ends_with("shulker_box"))
                && let Some(&block) = self.survival.block_types.get(name.as_str())
            {
                self.hub.send(
                    None,
                    play::block_event(self.ids.block_event, pos, 1, viewers.min(255) as u8, block),
                );
            }
            if name == "minecraft:trapped_chest" {
                self.wake_near(pos);
                self.redstone_update(&crate::redstone::near(crate::redstone::step(pos, 0)));
            }
        }
        if changed {
            self.emit_vibration(
                [
                    pos[0] as f64 + 0.5,
                    pos[1] as f64 + 0.5,
                    pos[2] as f64 + 0.5,
                ],
                if opening {
                    "minecraft:container_open"
                } else {
                    "minecraft:container_close"
                },
            );
        }
    }

    pub(super) fn release_viewer(&self, uuid: Uuid) {
        let positions: Vec<[i32; 3]> = self
            .sim()
            .open_blocks
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, viewers)| viewers.contains(&uuid))
            .map(|(pos, _)| *pos)
            .collect();
        if positions.is_empty() {
            return;
        }
        for (pos, n) in self.container_viewers(uuid, &positions, false) {
            self.show_container(pos, n, false);
        }
    }

    /// Закрытие окна: сетка крафта и курсор возвращаются в инвентарь (не влезло — на землю).
    pub(super) fn close_window(
        &self,
        inv: &mut Inventory,
        window: &mut Option<Window>,
        uuid: Uuid,
    ) {
        let mut back: Vec<Stack> = inv.slots[1..5]
            .iter_mut()
            .filter_map(Option::take)
            .collect();
        inv.slots[0] = None;
        if let Some(mut w) = window.take() {
            match w.kind {
                Kind::Crafting => back.extend(w.slots[1..10].iter_mut().filter_map(Option::take)),
                Kind::Enchanting => back.extend(w.slots.iter_mut().filter_map(Option::take)),
                Kind::Grindstone
                | Kind::Anvil
                | Kind::Smithing
                | Kind::Loom
                | Kind::Cartography => {
                    for slot in
                        w.slots
                            .iter_mut()
                            .take(if matches!(w.kind, Kind::Smithing | Kind::Loom) {
                                3
                            } else {
                                2
                            })
                    {
                        back.extend(slot.take());
                    }
                }
                Kind::Stonecutter => back.extend(w.slots[0].take()),
                Kind::Beacon => back.extend(w.slots[0].take()),
                Kind::Merchant => {
                    if let Some(m) = w.merchant {
                        self.set_villager_trading(m.villager, None);
                    }
                    back.extend(w.slots[0].take());
                    back.extend(w.slots[1].take());
                }
                Kind::Lectern => {}
                Kind::Furnace => {
                    if let Some(e) = self.sim().furnaces.lock().unwrap().get_mut(&w.pos) {
                        e.viewers.retain(|v| *v != uuid);
                    }
                }
                Kind::Brewing | Kind::Crafter(_) => {}
                Kind::Chest(_) => {
                    let positions = w.positions();
                    for (pos, n) in self.container_viewers(uuid, &positions, false) {
                        self.show_container(pos, n, false);
                    }
                }
                Kind::Mount(_) => {
                    if let Some(id) = mount_of(w.pos) {
                        self.set_mob_mount_slots(id, &w.slots[2..]);
                        self.set_mob_mount_equipment(id, &w.slots[..2]);
                    }
                }
                Kind::EnderChest => {
                    let positions = w.positions();
                    for (pos, n) in self.container_viewers(uuid, &positions, false) {
                        self.show_container(pos, n, false);
                    }
                }
                Kind::Player => {}
            }
        }
        back.extend(inv.carried.take());
        inv.drag = Default::default();
        for s in back {
            if let Some(left) = inv.add_stack(s, self.max_stack(s.item))
                && let Some((feet, yaw, pitch)) = self.player_at(uuid)
            {
                self.throw(uuid, feet, yaw, pitch, left);
            }
        }
    }

    /// Окно целиком клиенту (свои слоты, затем инвентарь игрока).
    pub(super) async fn send_window(
        &self,
        conn: &mut Connection,
        inv: &mut Inventory,
        window: Option<&Window>,
        id: i32,
    ) -> Result<(), NetError> {
        let Some(w) =
            window.filter(|w| w.id == id && id != chunkwake_protocol::inventory::PLAYER_WINDOW)
        else {
            return self.send_inventory(conn, inv).await;
        };
        let view: Vec<Slot> = if w.kind == Kind::Lectern {
            w.slots.clone()
        } else if matches!(w.kind, Kind::Crafter(_)) {
            // Результат крафтера — после инвентаря (слот 45).
            w.slots
                .iter()
                .chain(&inv.slots[9..45])
                .copied()
                .chain(std::iter::once(self.crafter_result(&w.slots)))
                .collect()
        } else {
            w.slots.iter().chain(&inv.slots[9..45]).copied().collect()
        };
        let state = inv.next_state();
        conn.send(&chunkwake_protocol::inventory::container_set_content(
            self.ids.container_set_content,
            w.id,
            state,
            &view,
            inv.carried,
        ))
        .await
    }

    /// Слоты окна из блок-сущностей (двойной сундук — две половины подряд).
    pub(super) fn window_slots(&self, w: &Window) -> Vec<Slot> {
        match w.kind {
            Kind::Chest(_) => w
                .positions()
                .iter()
                .flat_map(|&p| self.container_items(p))
                .collect(),
            Kind::EnderChest => w.slots.clone(),
            Kind::Mount(columns) => {
                let mut slots = mount_of(w.pos)
                    .map_or_else(|| vec![None; 2], |id| self.mob_mount_equipment(id).to_vec());
                if columns > 0
                    && let Some(id) = mount_of(w.pos)
                {
                    slots.extend(self.mob_mount_slots(id));
                }
                slots
            }
            Kind::Furnace => self
                .with_furnace(w.pos, |e| e.f.slots.to_vec())
                .unwrap_or_else(|| vec![None; 3]),
            Kind::Brewing | Kind::Crafter(_) => self.container_items(w.pos),
            Kind::Crafting if w.slots.is_empty() => vec![None; 10],
            Kind::Enchanting if w.slots.is_empty() => vec![None; 2],
            Kind::Grindstone if w.slots.is_empty() => vec![None; 3],
            Kind::Anvil if w.slots.is_empty() => vec![None; 3],
            Kind::Smithing if w.slots.is_empty() => vec![None; 4],
            Kind::Loom if w.slots.is_empty() => vec![None; 4],
            Kind::Cartography if w.slots.is_empty() => vec![None; 3],
            Kind::Lectern => vec![self.lectern_book(w.pos)],
            Kind::Stonecutter if w.slots.is_empty() => vec![None; 2],
            Kind::Beacon if w.slots.is_empty() => vec![None; 1],
            _ => w.slots.clone(),
        }
    }

    /// Сохраняет сундук окна и сообщает остальным, у кого он открыт.
    pub(super) fn save_window(&self, w: &Window, me: Uuid) {
        for (i, &pos) in w.positions().iter().enumerate() {
            let n = w.slots.len() / w.positions().len();
            self.save_container(pos, &w.slots[i * n..(i + 1) * n]);
        }
        let controls = self.controls.lock().unwrap();
        for (_, tx) in controls.iter().filter(|(id, _)| **id != me) {
            for &pos in &w.positions() {
                let _ = tx.send(Control::ContainerChanged(pos));
            }
        }
    }
}
