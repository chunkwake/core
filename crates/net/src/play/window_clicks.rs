//! Клик в окне, наковальня, точило.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Клик в окне: итог считает сервер (`AbstractContainerMenu.doClick`).
    /// Возвращает выброшенное и нужна ли клиенту полная пересылка окна.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn click(
        &self,
        inv: &mut Inventory,
        ender: &mut Vec<Slot>,
        window: &mut Option<Window>,
        c: &chunkwake_protocol::inventory::ContainerClick,
        xp: &mut crate::xp::Experience,
        creative: bool,
        me: Uuid,
    ) -> (Vec<Stack>, bool) {
        let (kind, mut view) = if c.window == chunkwake_protocol::inventory::PLAYER_WINDOW {
            (Kind::Player, inv.slots.to_vec())
        } else if let Some(w) = window.as_mut().filter(|w| w.id == c.window) {
            if matches!(w.kind, Kind::Chest(_) | Kind::Furnace | Kind::Brewing) {
                w.slots = self.window_slots(w);
            }
            if matches!(w.kind, Kind::Crafter(_)) {
                w.kind = Kind::Crafter(self.crafter_disabled(w.pos));
                w.slots = self.window_slots(w);
            }
            let mut view: Vec<Slot> = w.slots.iter().chain(&inv.slots[9..45]).copied().collect();
            if matches!(w.kind, Kind::Crafter(_)) {
                view.push(self.crafter_result(&w.slots));
            }
            (w.kind, view)
        } else {
            return (Vec::new(), false);
        };
        let merchant = window.as_ref().and_then(|w| w.merchant);
        let quick = c.mode == 1;
        // Что клиент ожидает увидеть после своего клика.
        let mut expected = view.clone();
        for &(s, stack) in &c.changed {
            if let Some(e) = expected.get_mut(s as usize) {
                *e = stack;
            }
        }
        let size = match kind {
            Kind::Player => 2,
            Kind::Crafting => 3,
            Kind::Chest(_)
            | Kind::Mount(_)
            | Kind::EnderChest
            | Kind::Crafter(_)
            | Kind::Furnace
            | Kind::Brewing
            | Kind::Enchanting
            | Kind::Grindstone
            | Kind::Anvil
            | Kind::Smithing
            | Kind::Loom
            | Kind::Cartography
            | Kind::Lectern
            | Kind::Stonecutter
            | Kind::Beacon
            | Kind::Merchant => 0,
        };
        let anvil_name = window.as_ref().and_then(|w| w.anvil_name.clone());
        let anvil_before = if kind == Kind::Anvil {
            self.anvil_prepared(me, view[0], view[1], anvil_name.as_deref(), creative)
        } else {
            Default::default()
        };
        if kind == Kind::Anvil {
            view[2] = anvil_before.output;
        }
        let stone_selection = window.as_ref().and_then(|w| w.stone_selection);
        let loom_selection = std::cell::Cell::new(window.as_ref().and_then(|w| w.loom_selection));
        let loom_selected_pattern = (kind == Kind::Loom)
            .then(|| {
                self.loom_options(view[2])
                    .get(loom_selection.get()?)
                    .copied()
            })
            .flatten();
        let loom_before = (kind == Kind::Loom).then(|| {
            (
                view[0].map(|s| (s.item, s.extra)),
                view[1].map(|s| s.item),
                view[2].map(|s| s.item),
            )
        });
        let stone_input = (kind == Kind::Stonecutter)
            .then(|| view[0].map(|s| s.item))
            .flatten();
        let fill = |slots: &mut [Slot]| {
            if kind == Kind::Grindstone {
                slots[2] = self.grind_result(slots[0], slots[1]);
            } else if kind == Kind::Anvil {
                slots[2] = self
                    .anvil_prepared(me, slots[0], slots[1], anvil_name.as_deref(), creative)
                    .output;
            } else if kind == Kind::Smithing {
                slots[3] = self.smithing_prepared(me, slots);
            } else if kind == Kind::Loom {
                slots[3] = self.loom_result(slots, loom_selection.get());
            } else if kind == Kind::Cartography {
                slots[2] = self.cartography_result(slots[0], slots[1]);
            } else if kind == Kind::Stonecutter {
                slots[1] = self.stone_result(slots[0], stone_selection);
            } else if kind == Kind::Merchant {
                let first = [slots[0], slots[1]];
                slots[2] = merchant.and_then(|m| self.merchant_result(m, &first));
            } else if matches!(kind, Kind::Crafter(_)) {
                slots[45] = self.crafter_result(&slots[..9]);
            } else if size > 0 {
                slots[0] = self.craft_prepared(me, &slots[1..=size * size], size);
            }
        };
        // `ResultSlot.onTake`: остаток (ведро, бутылка) — в опустевшую ячейку, иначе в инвентарь.
        let mut leftovers = Vec::new();
        let mut grind_xp = 0;
        let mut grind_took = false;
        let mut anvil_took = false;
        let mut smithing_took = false;
        // Рецепт кузнечного стола или камнереза и его состав до расхода.
        let mut used_recipe: Option<(String, Vec<String>)> = None;
        let mut loom_took = false;
        let mut carto_took = false;
        let mut trade_vetoed = false;
        // Состояние окна после последней удачной сделки: отказ плагина на
        // третьей сделке shift-клика не отменяет первые две.
        let mut traded: Option<Vec<Slot>> = None;
        let mut craft = |slots: &mut [Slot]| {
            if kind == Kind::Merchant {
                if let Some(m) = merchant
                    && let Some(idx) = self.merchant_match(m, &[slots[0], slots[1]])
                    && let Some(offer) = self.villager_offer(m.villager, idx)
                {
                    // `MerchantResultSlot.onTake`: `take(slot0, slot1)`, иначе
                    // `take(slot1, slot0)` (оплата могла лежать в любом слоте).
                    let (mut a, mut b) = (slots[0], slots[1]);
                    slots[2] = None;
                    if offer.take(&mut a, &mut b) || offer.take(&mut b, &mut a) {
                        match self.trade_event(me, m.villager, &offer) {
                            None => {
                                trade_vetoed = true;
                                return;
                            }
                            Some((uses, exp)) => {
                                slots[0] = a;
                                slots[1] = b;
                                self.notify_trade(m.villager, idx, me, uses, exp, quick);
                                self.award_stat(
                                    me,
                                    "minecraft:custom",
                                    "minecraft:traded_with_villager",
                                    1,
                                );
                                if m.villager >= 0 {
                                    self.advancement_trigger(me, "minecraft:villager_trade", None);
                                }
                            }
                        }
                    }
                }
                // `MerchantContainer.updateSellItem`: товар появляется снова,
                // и shift-клик торгует, пока хватает оплаты и запаса.
                fill(slots);
                traded = Some(slots.to_vec());
                return;
            }
            if kind == Kind::Cartography {
                // `CartographyTableMenu$5.onTake`: по одной из обоих входов.
                carto_took = true;
                for slot in &mut slots[..2] {
                    if let Some(s) = slot {
                        s.count -= 1;
                        if s.count <= 0 {
                            *slot = None;
                        }
                    }
                }
                fill(slots);
                return;
            }
            if kind == Kind::Smithing {
                smithing_took = true;
                // `SmithingMenu.onTake` → `triggerRecipeCrafted`: id рецепта
                // и ингредиенты до расхода.
                if let Some((id, _)) = self.smithing_match(slots) {
                    let used = slots[..3]
                        .iter()
                        .flatten()
                        .map(|s| self.item_name(s.item).to_owned());
                    used_recipe = Some((id, used.collect()));
                }
                for slot in &mut slots[..3] {
                    if let Some(s) = slot {
                        s.count -= 1;
                        if s.count <= 0 {
                            *slot = None;
                        }
                    }
                }
                fill(slots);
                return;
            }
            if kind == Kind::Loom {
                loom_took = true;
                for slot in &mut slots[..2] {
                    if let Some(s) = slot {
                        s.count -= 1;
                        if s.count <= 0 {
                            *slot = None;
                        }
                    }
                }
                fill(slots);
                return;
            }
            if kind == Kind::Anvil {
                anvil_took = true;
                slots[0] = None;
                if anvil_before.materials > 0 {
                    if let Some(right) = slots[1].as_mut() {
                        right.count -= anvil_before.materials;
                        if right.count <= 0 {
                            slots[1] = None;
                        }
                    }
                } else if !anvil_before.only_renaming {
                    slots[1] = None;
                }
                return;
            }
            if kind == Kind::Grindstone {
                grind_xp += self.grind_experience(slots[0]) + self.grind_experience(slots[1]);
                grind_took = true;
                slots[0] = None;
                slots[1] = None;
                return;
            }
            if kind == Kind::Stonecutter {
                if let (Some(input), Some(selected)) = (slots[0], stone_selection)
                    && let Some(id) = self.stone_recipe(&input, selected)
                {
                    used_recipe = Some((id, vec![self.item_name(input.item).to_owned()]));
                }
                if let Some(input) = slots[0].as_mut() {
                    input.count -= 1;
                    if input.count <= 0 {
                        slots[0] = None;
                    }
                }
                fill(slots);
                return;
            }
            let keep = if size > 0 {
                self.craft_keep_slot(&slots[1..=size * size], size)
            } else {
                None
            };
            for (i, s) in slots[1..=size * size].iter_mut().enumerate() {
                if keep == Some(i) {
                    continue;
                }
                if let Some(x) = s {
                    let rest = self.craft_remainder(x.item);
                    x.count -= 1;
                    if x.count <= 0 {
                        *s = rest;
                    } else {
                        leftovers.extend(rest);
                    }
                }
            }
            fill(slots);
        };
        let max = |item: i32| self.max_stack(item);
        let equip = |item: i32, extra: u32| {
            let over = chunkwake_protocol::components::get(extra)
                .equippable
                .as_ref()
                .map(|eq| eq.slot);
            let defined = self.survival.items.get(item as usize).and_then(|i| i.equip);
            chunkwake_protocol::components::equip_slot_of(over, defined)
        };
        let beacon_payment = |item: i32| self.beacon_payment(item);
        // Печь окна: рецепты её вида.
        let fk = window
            .as_ref()
            .filter(|w| w.kind == Kind::Furnace)
            .and_then(|w| furnace_kind(self.state_name(self.block(w.pos).unwrap_or(AIR))))
            .unwrap_or(0);
        let smeltable = |item: i32| {
            if kind == Kind::Stonecutter {
                self.stone_accepts(item)
            } else {
                self.cooks_item(fk, item)
            }
        };
        let fuel = |item: i32| {
            self.survival
                .items
                .get(item as usize)
                .is_some_and(|i| i.fuel.is_some())
        };
        let grindable = |s: &Stack| crate::grindstone::acceptable(s, self.stack_max_damage(s));
        let smithing_accept = |slot, item| self.smithing_accepts(slot, item);
        let loom_accept = |slot, item| match slot {
            0 => self.item_name(item).ends_with("_banner"),
            1 => self
                .item_name(item)
                .strip_prefix("minecraft:")
                .and_then(|n| n.strip_suffix("_dye"))
                .is_some_and(|n| chunkwake_protocol::components::DYE_COLORS.contains(&n)),
            2 => self.survival.loom_special.contains_key(&item),
            _ => false,
        };
        let brewing_accept = |slot, item| match slot {
            0..=2 => matches!(
                self.item_name(item),
                "minecraft:potion"
                    | "minecraft:splash_potion"
                    | "minecraft:lingering_potion"
                    | "minecraft:glass_bottle"
            ),
            3 => self
                .survival
                .brewing
                .recipes
                .keys()
                .any(|key| key.2 == item),
            4 => self.item_name(item) == "minecraft:blaze_powder",
            _ => false,
        };
        let cartography_accept = |slot: usize, s: &Stack| match slot {
            0 => self.map_id_of(*s).is_some(),
            1 => matches!(
                self.item_name(s.item),
                "minecraft:paper" | "minecraft:map" | "minecraft:glass_pane"
            ),
            _ => false,
        };
        // `HorseInventoryMenu` слот 1: броня тела только у видов из
        // `#minecraft:can_wear_horse_armor`, у лам — ковёр.
        let mount_species = window
            .as_ref()
            .filter(|w| matches!(w.kind, Kind::Mount(_)))
            .and_then(|w| mount_of(w.pos))
            .and_then(|id| {
                self.sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .get(&id)
                    .map(|e| e.mob.species)
            });
        let mount_armor = move |item: i32| {
            mount_species.is_some_and(|species| {
                crate::mobs::mount_armor_acceptable(species, self.item_name(item))
            })
        };
        let rules = click::Rules {
            max_stack: &max,
            mount_saddle: self.item_id("minecraft:saddle"),
            mount_armor: Some(&mount_armor),
            equip: &equip,
            smeltable: &smeltable,
            fuel: &fuel,
            bucket: self.item_id("minecraft:bucket"),
            lapis: self.item_id(crate::enchanting::LAPIS),
            grindable: &grindable,
            creative,
            can_take_output: kind != Kind::Anvil
                || (anvil_before.output.is_some()
                    && anvil_before.cost > 0
                    && (creative || xp.level >= anvil_before.cost)),
            smithing_accept: &smithing_accept,
            loom_accept: &loom_accept,
            brewing_accept: &brewing_accept,
            cartography_accept: &cartography_accept,
            beacon_payment: &beacon_payment,
        };
        let shulker_container = window.as_ref().is_some_and(|w| {
            matches!(w.kind, Kind::Chest(_))
                && self
                    .block(w.pos)
                    .is_some_and(|s| self.state_name(s).ends_with("shulker_box"))
        });
        let inv_before = inv.slots;
        let carried_before = inv.carried;
        let view_before = view.clone();
        let brewing_take =
            if kind == Kind::Brewing && c.window != chunkwake_protocol::inventory::PLAYER_WINDOW {
                usize::try_from(c.slot)
                    .ok()
                    .filter(|&slot| slot < 3)
                    .and_then(|slot| view_before.get(slot).copied().flatten())
                    .filter(|stack| {
                        let extra = chunkwake_protocol::components::get(stack.extra);
                        crate::potions::contents(&extra, self.survival.potion_component).is_some()
                    })
            } else {
                None
            };
        let mut bundle_sync = false;
        let (mut thrown, mut crafted_taken) = if c.mode == click::PICKUP
            && matches!(c.button, 0 | 1)
            && usize::try_from(c.slot).ok().is_some_and(|index| {
                index < view.len()
                    && Self::bundle_slot_ok(kind, index)
                    && self.bundle_click(&mut view[index], &mut inv.carried, c.button == 0, me)
            }) {
            bundle_sync = true;
            (Vec::new(), Vec::new())
        } else {
            let mut menu = click::Menu {
                kind,
                slots: &mut view,
                carried: &mut inv.carried,
                drag: &mut inv.drag,
                rules: &rules,
                craft: &mut craft,
                taken: Vec::new(),
            };
            let thrown = menu.click(c.slot, c.button, c.mode);
            (thrown, menu.taken)
        };
        if let Some(stack) = brewing_take
            && view
                .get(usize::try_from(c.slot).unwrap_or(usize::MAX))
                .copied()
                .flatten()
                .is_none_or(|now| now.count < stack.count)
        {
            let potion = self
                .brewing_potion(stack)
                .and_then(|id| self.survival.potions.get(id as usize).map(String::as_str));
            self.advancement_brewed_potion(me, potion);
        }
        // `ShulkerBoxSlot.mayPlace`: шалкер в шалкер не кладётся. Клик
        // откатываем целиком, иначе предмет мог уехать в инвентарь.
        let shulker_reject = shulker_container
            && view[..kind.inventory_start()]
                .iter()
                .flatten()
                .any(|s| self.item_name(s.item).ends_with("shulker_box"));
        // `PlayerTradeEvent` отменён: товар не выдан, оплата на месте.
        if shulker_reject || trade_vetoed {
            view = traded.take().unwrap_or_else(|| view_before.clone());
            inv.slots = inv_before;
            inv.carried = carried_before;
            thrown.clear();
            crafted_taken.clear();
        }
        if kind == Kind::Stonecutter
            && !crafted_taken.is_empty()
            && let Some(w) = window.as_ref()
        {
            self.take_result_sound(w.pos, "minecraft:ui.stonecutter.take_result");
        }
        if let Some((recipe, used)) = used_recipe
            && !crafted_taken.is_empty()
        {
            self.award_used_recipe(me, recipe, &used);
        }
        if matches!(kind, Kind::Player | Kind::Crafting) && !crafted_taken.is_empty() {
            // `ResultSlot`: `ItemCraftedEvent` на каждое взятие результата.
            for &s in &crafted_taken {
                self.sync_player_event(Event::ItemCrafted, me, || {
                    format!("\n{}", self.slot_line(Some(s)))
                });
            }
            // `MapItem.onCraftedBy`: увеличение карты из верстака снимает пометку.
            let pending: Vec<u32> = crafted_taken
                .iter()
                .map(|s| s.extra)
                .filter(|extra| {
                    chunkwake_protocol::components::get(*extra)
                        .map_post_processing
                        .is_some()
                })
                .collect();
            if !pending.is_empty() {
                for stack in view
                    .iter_mut()
                    .chain(std::iter::once(&mut inv.carried))
                    .flatten()
                {
                    if pending.contains(&stack.extra) {
                        self.finish_map_processing(stack);
                    }
                }
            }
            // `RecipeCraftingHolder.awardUsedRecipes`: id рецепта и состав
            // сетки до расхода (сетка 2×2 в инвентаре, 3×3 у верстака).
            let size = if kind == Kind::Crafting { 3 } else { 2 };
            let grid = &view_before[1..1 + size * size];
            if let Some((id, _)) = self.craft_with_id(grid, size, Some(me)) {
                let used: Vec<String> = grid
                    .iter()
                    .flatten()
                    .map(|s| self.item_name(s.item).to_owned())
                    .collect();
                self.award_used_recipe(me, id, &used);
            }
        }
        if matches!(kind, Kind::Player | Kind::Crafting | Kind::Furnace) {
            for s in &crafted_taken {
                let name = self.item_name(s.item).to_owned();
                self.award_stat(me, "minecraft:crafted", &name, s.count);
            }
        }
        if carto_took {
            // `MapItem.onCraftedBy`: увеличенная или запертая копия — новая карта.
            for s in view
                .iter_mut()
                .skip(3)
                .chain(std::iter::once(&mut inv.carried))
                .flatten()
            {
                self.finish_map_processing(s);
            }
            if let Some(w) = window.as_ref() {
                self.take_result_sound(w.pos, "minecraft:ui.cartography_table.take_result");
            }
        }
        if kind == Kind::Loom {
            let after = (
                view[0].map(|s| (s.item, s.extra)),
                view[1].map(|s| s.item),
                view[2].map(|s| s.item),
            );
            if loom_before != Some(after) {
                let available = view[0].is_some_and(|banner| {
                    chunkwake_protocol::components::get(banner.extra)
                        .banner_patterns
                        .len()
                        < 6
                }) && view[1].is_some();
                let choices = self.loom_options(view[2]);
                loom_selection.set(if !available {
                    None
                } else if choices.len() == 1 {
                    Some(0)
                } else {
                    loom_selected_pattern
                        .and_then(|pattern| choices.iter().position(|&p| p == pattern))
                });
            }
        }
        fill(&mut view);
        // `AbstractVillager.notifyTradeUpdated` на смену слотов.
        if kind == Kind::Merchant
            && let Some(m) = merchant
        {
            self.notify_trade_updated(m.villager, view[2].is_some());
        }
        let anvil_after = if kind == Kind::Anvil {
            self.anvil_prepared(me, view[0], view[1], anvil_name.as_deref(), creative)
        } else {
            Default::default()
        };
        let stone_changed = kind == Kind::Stonecutter && view[0].map(|s| s.item) != stone_input;
        if stone_changed {
            view[1] = None;
        }
        let same =
            |a: &Slot, b: &Slot| a.map(|s| (s.item, s.count)) == b.map(|s| (s.item, s.count));
        // Точило меняет чары и износ: сравнение смотрит только предмет и число.
        let resync = bundle_sync
            || shulker_reject
            || matches!(
                kind,
                Kind::Grindstone
                    | Kind::Anvil
                    | Kind::Smithing
                    | Kind::Loom
                    | Kind::Cartography
                    | Kind::Merchant
            )
            || c.state != inv.state
            || view.iter().zip(&expected).any(|(a, b)| !same(a, b))
            || !same(&inv.carried, &c.carried);
        match window.as_mut().filter(|_| kind != Kind::Player) {
            Some(w) => {
                let n = w.slots.len();
                if stone_changed {
                    w.stone_selection = None;
                }
                if kind == Kind::Loom {
                    w.loom_selection = loom_selection.get();
                }
                if kind == Kind::Anvil {
                    w.anvil_cost = anvil_after.cost;
                    w.anvil_materials = anvil_after.materials;
                    w.anvil_only_renaming = anvil_after.only_renaming;
                }
                if matches!(kind, Kind::Chest(_) | Kind::Crafter(_)) && w.slots[..] != view[..n] {
                    w.slots.copy_from_slice(&view[..n]);
                    self.save_window(w, me);
                }
                if matches!(kind, Kind::Mount(_)) && w.slots[..] != view[..n] {
                    w.slots.copy_from_slice(&view[..n]);
                    // `HorseInventoryMenu` слоты 2.. — это `AbstractHorse.inventory`.
                    if let Some(id) = mount_of(w.pos) {
                        self.set_mob_mount_slots(id, &w.slots[2..]);
                        self.set_mob_mount_equipment(id, &w.slots[..2]);
                    }
                }
                if kind == Kind::EnderChest && w.slots[..] != view[..n] {
                    if ender.len() < n {
                        ender.resize(n, None);
                    }
                    ender[..n].copy_from_slice(&view[..n]);
                }
                if kind == Kind::Furnace && w.slots[..] != view[..n] {
                    self.set_furnace_slots(w.pos, [view[0], view[1], view[2]], me);
                }
                if kind == Kind::Brewing && w.slots[..] != view[..n] {
                    self.save_brewing_slots(
                        w.pos,
                        [view[0], view[1], view[2], view[3], view[4]],
                        me,
                    );
                }
                w.slots.copy_from_slice(&view[..n]);
                inv.slots[9..45].copy_from_slice(&view[n..n + 36]);
            }
            None => inv.slots.copy_from_slice(&view),
        }
        if kind == Kind::Player
            && let Some((feet, _, _)) = self.player_at(me)
        {
            let armor = [5, 6, 7, 8, 45];
            let same =
                |a: &Slot, b: &Slot| a.map(|s| (s.item, s.extra)) == b.map(|s| (s.item, s.extra));
            let equipped = armor
                .iter()
                .any(|&i| inv_before[i].is_none() && inv.slots[i].is_some());
            let unequipped = armor
                .iter()
                .any(|&i| inv_before[i].is_some() && inv.slots[i].is_none());
            let swapped = armor.iter().any(|&i| !same(&inv_before[i], &inv.slots[i]));
            if equipped || swapped && !unequipped {
                self.emit_vibration_from(feet, "minecraft:equip", me);
            }
            if unequipped {
                self.emit_vibration_from(feet, "minecraft:unequip", me);
            }
        }
        for s in leftovers {
            thrown.extend(inv.add_stack(s, self.max_stack(s.item)));
        }
        if grind_took && let Some(pos) = window.as_ref().map(|w| w.pos) {
            self.grind_taken(pos, grind_xp, me);
        }
        if anvil_took {
            if !creative {
                xp.add_levels(-anvil_before.cost);
            }
            if let Some(pos) = window.as_ref().map(|w| w.pos) {
                self.anvil_wear(pos, me, creative);
            }
        }
        if smithing_took && let Some(pos) = window.as_ref().map(|w| w.pos) {
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, 1044, pos, 0, false),
            );
        }
        if loom_took && let Some(pos) = window.as_ref().map(|w| w.pos) {
            self.block_sound(None, "minecraft:ui.loom.take_result", pos, 1.0, 1.0);
        }
        (thrown, resync)
    }

    /// Прочность стопки: компонент `max_damage` важнее описания предмета.
    pub(super) fn stack_max_damage(&self, stack: &Stack) -> i32 {
        chunkwake_protocol::components::max_damage(stack.extra, self.item_max_damage(stack.item))
    }

    pub(super) fn item_max_damage(&self, item: i32) -> i32 {
        self.survival
            .items
            .get(item as usize)
            .map_or(0, |i| i.max_damage)
    }

    pub(super) fn anvil_result(
        &self,
        left: Slot,
        right: Slot,
        name: Option<&str>,
        creative: bool,
    ) -> crate::anvil::Result {
        let max_damage = |item| self.item_max_damage(item);
        let repairable = |item: i32, material: i32| {
            self.survival
                .anvil_repair
                .get(&item)
                .is_some_and(|set| set.contains(&material))
        };
        let item_name = |item| self.item_name(item);
        let ctx = crate::anvil::Ctx {
            max_damage: &max_damage,
            repairable: &repairable,
            item_name: &item_name,
            enchantments: &self.survival.enchanting.defs,
            enchanted_book: self.item_id("minecraft:enchanted_book").unwrap_or(-1),
            creative,
        };
        crate::anvil::compute(left, right, name, &ctx)
    }

    pub(super) fn anvil_wear(&self, pos: [i32; 3], uuid: Uuid, creative: bool) {
        let state = self.block(pos).unwrap_or(AIR);
        let name = self.state_name(state);
        let mut broken = false;
        if !creative && rand::random::<f32>() < 0.12 {
            let mut next_name = match name {
                "minecraft:anvil" => Some("minecraft:chipped_anvil"),
                "minecraft:chipped_anvil" => Some("minecraft:damaged_anvil"),
                _ => None,
            };
            broken = name == "minecraft:damaged_anvil";
            // `AnvilDamagedEvent`: отмена — ни урона, ни звука; состояние меняется.
            if let Some(reply) = self.sync_player_event(Event::AnvilDamaged, uuid, || {
                let damage = match next_name {
                    Some("minecraft:chipped_anvil") => "CHIPPED",
                    Some(_) => "DAMAGED",
                    None => "BROKEN",
                };
                let data = next_name
                    .and_then(|n| self.survival.placement.default_state(n))
                    .map_or_else(|| "-".to_owned(), |s| self.state_string(s));
                format!("{damage}\n{data}")
            }) {
                if reply == "c" {
                    return;
                }
                if let Some(chosen) = reply.strip_prefix("s ") {
                    broken = chosen == "BROKEN";
                    next_name = match chosen {
                        "FULL" => Some("minecraft:anvil"),
                        "CHIPPED" => Some("minecraft:chipped_anvil"),
                        "DAMAGED" => Some("minecraft:damaged_anvil"),
                        _ => None,
                    };
                }
            }
            if broken {
                self.set_block(pos, AIR);
            } else if let Some(next_name) = next_name
                && let Some(mut next) = self.survival.placement.default_state(next_name)
            {
                if let Some(facing) = self.survival.placement.prop(state, "facing") {
                    next = self
                        .survival
                        .placement
                        .with_prop(next, "facing", facing)
                        .unwrap_or(next);
                }
                self.set_block(pos, next);
            }
        }
        self.hub.send(
            None,
            play::level_event(
                self.ids.level_event,
                if broken { 1029 } else { 1030 },
                pos,
                0,
                false,
            ),
        );
    }

    pub(super) fn grind_result(&self, top: Slot, bottom: Slot) -> Slot {
        // Замыкания живут до конца вызова: `Ctx` держит на них ссылки.
        let max_damage = |item| self.item_max_damage(item);
        let max_stack = |item| self.max_stack(item);
        let curse = |id| {
            self.survival
                .enchanting
                .defs
                .iter()
                .find(|d| d.id == id)
                .is_some_and(|d| d.curse)
        };
        let min_cost = |id, level| {
            self.survival
                .enchanting
                .defs
                .iter()
                .find(|d| d.id == id)
                .map_or(0, |d| d.min_cost(level))
        };
        let ctx = crate::grindstone::Ctx {
            enchanted_book: self
                .item_id(crate::enchanting::ENCHANTED_BOOK)
                .unwrap_or(-1),
            book: self.item_id(crate::enchanting::BOOK).unwrap_or(-1),
            max_damage: &max_damage,
            max_stack: &max_stack,
            curse: &curse,
            min_cost: &min_cost,
        };
        crate::grindstone::compute(top, bottom, &ctx)
    }

    pub(super) fn grind_experience(&self, stack: Slot) -> i32 {
        let max_damage = |item| self.item_max_damage(item);
        let max_stack = |item| self.max_stack(item);
        let curse = |id| {
            self.survival
                .enchanting
                .defs
                .iter()
                .find(|d| d.id == id)
                .is_some_and(|d| d.curse)
        };
        let min_cost = |id, level| {
            self.survival
                .enchanting
                .defs
                .iter()
                .find(|d| d.id == id)
                .map_or(0, |d| d.min_cost(level))
        };
        let ctx = crate::grindstone::Ctx {
            enchanted_book: self
                .item_id(crate::enchanting::ENCHANTED_BOOK)
                .unwrap_or(-1),
            book: self.item_id(crate::enchanting::BOOK).unwrap_or(-1),
            max_damage: &max_damage,
            max_stack: &max_stack,
            curse: &curse,
            min_cost: &min_cost,
        };
        crate::grindstone::experience_of(stack, &ctx)
    }

    /// Забор результата: сферы в центре блока и звук точила.
    pub(super) fn grind_taken(&self, pos: [i32; 3], n: i32, trigger: Uuid) {
        let roll = if n <= 0 {
            0
        } else {
            let half = (n + 1) / 2;
            rand::Rng::gen_range(&mut rand::thread_rng(), 0..half)
        };
        let amount = crate::grindstone::xp_amount(n, roll);
        if amount > 0 {
            self.spawn_orbs_with(
                [
                    pos[0] as f64 + 0.5,
                    pos[1] as f64 + 0.5,
                    pos[2] as f64 + 0.5,
                ],
                amount,
                crate::orbs::REASON_GRINDSTONE,
                Some(trigger),
                None,
            );
        }
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 1042, pos, 0, false),
        );
    }
}
