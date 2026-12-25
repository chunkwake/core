//! Инвентари плагинов.

use super::*;

/// Открытое окно с блоком мира (сундук, верстак): его слоты без инвентаря игрока.
/// Инвентарь плагина: слоты и тип меню клиента.
pub(super) struct PluginInv {
    pub(super) slots: Vec<Slot>,
    pub(super) menu: i32,
    /// Чей это инвентарь (`openInventory(player.getInventory())`): слоты
    /// берутся у игрока, а не отсюда.
    pub(super) player: Option<Uuid>,
}

/// Окно плагина хранится как сундук с условной позицией вне мира.
pub(super) fn plugin_pos(id: i32) -> [i32; 3] {
    [i32::MIN, i32::MIN, id]
}

pub(super) fn plugin_of(pos: [i32; 3]) -> Option<i32> {
    (pos[0] == i32::MIN && pos[1] == i32::MIN).then_some(pos[2])
}

/// Слот `PlayerInventory` (0–40) в нумерации окна игрока.
pub(super) fn player_window_slot(index: usize) -> Option<usize> {
    Some(match index {
        0..=8 => 36 + index,
        9..=35 => index,
        36..=39 => 44 - index,
        40 => survival::OFFHAND,
        _ => return None,
    })
}

/// Применяет правки верхнего инвентаря из ответа `InventoryOpenEvent`:
/// первая строка `k` (не отменено), далее `<индекс> <slot-line>`.
pub(super) fn apply_inventory_open_reply(
    slots: &mut [Slot],
    reply: &str,
    item_id: impl Fn(&str) -> Option<i32>,
) -> bool {
    let mut changed = false;
    for line in reply.lines().skip(1) {
        let Some((index, data)) = line.split_once(' ') else {
            continue;
        };
        let Ok(index) = index.trim().parse::<usize>() else {
            continue;
        };
        let Some(slot) = slots.get_mut(index) else {
            continue;
        };
        *slot = match data.trim() {
            "-" => None,
            data => crate::stack_nbt::from_line(data, &item_id),
        };
        changed = true;
    }
    changed
}

#[own_unit]
impl PlayPlan {
    /// `using` → `слот тики блокирует` или пусто.
    pub(super) fn using_request(&self, uuid: Uuid) -> String {
        let Some((slot, since)) = self.using.lock().unwrap().get(&uuid).copied() else {
            return String::new();
        };
        let ticks = self.game_time.load(Ordering::Relaxed) - since;
        let blocks = self
            .live
            .lock()
            .unwrap()
            .get(&uuid)
            .and_then(|l| l.slots[slot])
            .and_then(|s| self.survival.items.get(s.item as usize)?.blocks)
            .is_some_and(|b| ticks >= i64::from(b.block_delay_ticks));
        format!("{slot} {ticks} {}", u8::from(blocks))
    }

    /// Инвентари плагинов: `new <размер> chest|hopper|dispenser` → номер,
    /// `get <id>` → строки слотов (`-` — пусто), `set <id> <слот> <стопка|->`.
    pub(super) fn plugin_inv_request(&self, line: &str) -> String {
        let mut it = line.splitn(4, ' ');
        let cmd = it.next().unwrap_or("");
        let num = |s: Option<&str>| s.and_then(|v| v.trim().parse::<i32>().ok());
        match cmd {
            "new" => {
                let Some(size) = num(it.next()).filter(|&n| n > 0 && n <= 54) else {
                    return String::new();
                };
                let menu = match it.next().map(str::trim) {
                    Some("hopper") if size == 5 => self.survival.menu_hopper,
                    Some("dispenser") if size == 9 => self.survival.menu_3x3,
                    _ if size % 9 == 0 => self.survival.menu_rows[size as usize / 9 - 1],
                    _ => return String::new(),
                };
                let id = self.next_plugin_inv.fetch_add(1, Ordering::Relaxed);
                self.plugin_invs.lock().unwrap().insert(
                    id,
                    PluginInv {
                        slots: vec![None; size as usize],
                        menu,
                        player: None,
                    },
                );
                id.to_string()
            }
            // Обёртку Java собрал сборщик мусора.
            "free" => {
                if let Some(id) = num(it.next()) {
                    self.plugin_invs.lock().unwrap().remove(&id);
                }
                String::new()
            }
            // Инвентарь игрока окном 9×5: 0–35 вещи, 36–39 броня, 40 вторая рука.
            "player" => {
                let Some(uuid) = it.next().and_then(|u| Uuid::parse_str(u.trim()).ok()) else {
                    return String::new();
                };
                let mut known = self.player_invs.lock().unwrap();
                let id = *known.entry(uuid).or_insert_with(|| {
                    let id = self.next_plugin_inv.fetch_add(1, Ordering::Relaxed);
                    self.plugin_invs.lock().unwrap().insert(
                        id,
                        PluginInv {
                            slots: vec![None; 45],
                            menu: self.survival.menu_rows[4],
                            player: Some(uuid),
                        },
                    );
                    id
                });
                id.to_string()
            }
            "ender" => it
                .next()
                .and_then(|u| Uuid::parse_str(u.trim()).ok())
                .and_then(|u| self.ender_invs.lock().unwrap().get(&u).copied())
                .map_or_else(String::new, |id| id.to_string()),
            "get" => {
                let Some(id) = num(it.next()) else {
                    return String::new();
                };
                let invs = self.plugin_invs.lock().unwrap();
                let Some(p) = invs.get(&id) else {
                    return String::new();
                };
                p.slots
                    .iter()
                    .map(|s| match s {
                        Some(s) => crate::stack_nbt::to_line(*s, self.item_name(s.item)),
                        None => "-".to_owned(),
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            "set" => {
                let (Some(id), Some(slot), Some(rest)) =
                    (num(it.next()), num(it.next()), it.next())
                else {
                    return "0".into();
                };
                let stack = match rest.trim() {
                    "-" => None,
                    l => match crate::stack_nbt::from_line(l, |n| self.item_id(n)) {
                        Some(s) => Some(s),
                        None => return "0".into(),
                    },
                };
                {
                    let mut invs = self.plugin_invs.lock().unwrap();
                    let Some(cell) = invs
                        .get_mut(&id)
                        .and_then(|p| p.slots.get_mut(slot as usize))
                    else {
                        return "0".into();
                    };
                    *cell = stack;
                }
                let pos = plugin_pos(id);
                for tx in self.controls.lock().unwrap().values() {
                    let _ = tx.send(Control::ContainerChanged(pos));
                }
                "1".into()
            }
            _ => String::new(),
        }
    }

    /// Строка стопки для плагинов (`-` — пусто).
    pub(super) fn slot_line(&self, s: Slot) -> String {
        s.map_or_else(
            || "-".to_owned(),
            |s| crate::stack_nbt::to_line(s, self.item_name(s.item)),
        )
    }

    /// Имя типа окна для `InventoryOpenEvent`/`InventoryClickEvent`.
    pub(super) fn window_type(kind: Kind) -> &'static str {
        match kind {
            Kind::Chest(5) => "HOPPER",
            Kind::Chest(9) => "DISPENSER",
            Kind::Chest(_) => "CHEST",
            Kind::EnderChest => "ENDER_CHEST",
            Kind::Crafting => "WORKBENCH",
            Kind::Furnace => "FURNACE",
            Kind::Enchanting => "ENCHANTING",
            Kind::Grindstone => "GRINDSTONE",
            Kind::Anvil => "ANVIL",
            Kind::Smithing => "SMITHING",
            Kind::Loom => "LOOM",
            Kind::Lectern => "LECTERN",
            Kind::Stonecutter => "STONECUTTER",
            Kind::Brewing => "BREWING",
            Kind::Cartography => "CARTOGRAPHY",
            Kind::Beacon => "BEACON",
            Kind::Crafter(_) => "CRAFTER",
            Kind::Merchant => "MERCHANT",
            Kind::Mount(_) => "CHEST",
            Kind::Player => "CRAFTING",
        }
    }

    /// `InventoryOpenEvent` до `open_screen`: `false` — плагин отменил.
    /// Plugin edits to the top inventory (`getTopInventory`) are applied to
    /// `window`: e.g. ChestSort reorders container contents before open_screen.
    pub(super) async fn inventory_open_allowed(
        &self,
        uuid: Uuid,
        window: &mut Window,
        title: &mut serde_json::Value,
    ) -> bool {
        if !self
            .hooks()
            .is_some_and(|h| h.listens(Event::InventoryOpen))
        {
            return true;
        }
        let shown = serde_json::to_string(title).unwrap_or_default();
        let holder = self.block(window.pos).map_or_else(
            || "minecraft:air".to_owned(),
            |state| self.state_name(state).to_owned(),
        );
        let mut arg = format!(
            "{} {} {} {} {} {} {}",
            Self::window_type(window.kind),
            window.id,
            window.slots.len(),
            window.pos[0],
            window.pos[1],
            window.pos[2],
            holder
        );
        for slot in &window.slots {
            arg.push('\n');
            arg.push_str(&self.slot_line(*slot));
        }
        arg.push('\n');
        arg.push_str(&shown);
        let Some(reply) = self.plugin_event(Event::InventoryOpen, uuid, || arg).await else {
            return true;
        };
        if reply.trim() == "c" {
            return false;
        }
        // `InventoryOpenEvent.titleOverride`.
        if let Some(own) = reply.lines().find_map(|l| l.strip_prefix("t "))
            && let Ok(own) = serde_json::from_str(own)
        {
            *title = own;
        }
        let changed =
            apply_inventory_open_reply(&mut window.slots, &reply, |name| self.item_id(name));
        if changed && matches!(window.kind, Kind::Chest(_)) {
            self.save_window(window, uuid);
        }
        true
    }

    /// `InventoryClickEvent` до применения клика: плагин видит все слоты окна,
    /// может их изменить (hotkey-сортировка), а `true` отменяет сам клик.
    pub(super) async fn click_event(
        &self,
        uuid: Uuid,
        inv: &mut Inventory,
        ender: &mut Vec<Slot>,
        window: &mut Option<Window>,
        c: &chunkwake_protocol::inventory::ContainerClick,
    ) -> (bool, bool) {
        // Перетаскивание: `InventoryDragEvent` при отпускании (фаза 2), как
        // в Paper — только если затронуто больше одного слота (один слот
        // ваниль превращает в обычный клик без события).
        let drag_end = c.mode == 5 && (c.button & 3) == 2;
        let drag = if drag_end {
            inv.drag
                .pending()
                .filter(|(_, s)| s.len() > 1)
                .map(|(k, s)| (k, s.to_vec()))
        } else {
            None
        };
        if (c.mode == 5 && drag.is_none())
            || !self
                .hooks()
                .is_some_and(|h| h.listens(Event::InventoryClick))
        {
            return (false, false);
        }
        let (ty, pid, top, current, top_slots) =
            if c.window == chunkwake_protocol::inventory::PLAYER_WINDOW {
                let cur = usize::try_from(c.slot)
                    .ok()
                    .and_then(|i| inv.slots.get(i).copied().flatten());
                let slots = inv.slots.iter().take(5).copied().collect::<Vec<_>>();
                ("CRAFTING", -1, slots.len(), cur, slots)
            } else if let Some(w) = window.as_ref().filter(|w| w.id == c.window) {
                let n = w.slots.len();
                let cur = usize::try_from(c.slot).ok().and_then(|i| {
                    if i < n {
                        w.slots[i]
                    } else {
                        inv.slots.get(9 + i - n).copied().flatten()
                    }
                });
                let ty = match w.kind {
                    Kind::Chest(5) => "HOPPER",
                    Kind::Chest(9) if plugin_of(w.pos).is_none() => "DISPENSER",
                    Kind::Chest(_) => "CHEST",
                    Kind::EnderChest => "ENDER_CHEST",
                    Kind::Crafting => "WORKBENCH",
                    Kind::Furnace => "FURNACE",
                    Kind::Brewing => "BREWING",
                    Kind::Enchanting => "ENCHANTING",
                    Kind::Grindstone => "GRINDSTONE",
                    Kind::Anvil => "ANVIL",
                    Kind::Smithing => "SMITHING",
                    Kind::Stonecutter => "STONECUTTER",
                    Kind::Loom => "LOOM",
                    Kind::Cartography => "CARTOGRAPHY",
                    Kind::Lectern => "LECTERN",
                    Kind::Beacon => "BEACON",
                    Kind::Crafter(_) => "CRAFTER",
                    Kind::Merchant => "MERCHANT",
                    Kind::Mount(_) => "CHEST",
                    Kind::Player => "CRAFTING",
                };
                (ty, plugin_of(w.pos).unwrap_or(-1), n, cur, w.slots.clone())
            } else {
                return (false, false);
            };
        let (cur, cursor) = (self.slot_line(current), self.slot_line(inv.carried));
        let mut arg = format!("{ty} {pid} {top} {} {} {}", c.slot, c.button, c.mode);
        for slot in &top_slots {
            arg.push('\n');
            arg.push_str(&self.slot_line(*slot));
        }
        arg.push('\n');
        arg.push_str(&cur);
        arg.push('\n');
        arg.push_str(&cursor);
        if let (Some((kind, slots)), Some(carried)) = (drag.as_ref(), inv.carried) {
            let n = top_slots.len();
            let player = c.window == chunkwake_protocol::inventory::PLAYER_WINDOW;
            let at = |i: usize| -> Option<Slot> {
                if player || i < n {
                    if player {
                        inv.slots.get(i).copied()
                    } else {
                        top_slots.get(i).copied()
                    }
                } else {
                    inv.slots.get(9 + i - n).copied()
                }
            };
            let max = self.max_stack(carried.item);
            let per = match kind {
                0 => carried.count / slots.len() as i32,
                1 => 1,
                _ => max,
            };
            let mut left = carried.count;
            let mut lines = String::new();
            for &i in slots {
                let Some(slot) = at(i) else { continue };
                if slot.is_some_and(|s| !s.same_kind(&carried)) {
                    continue;
                }
                let have = slot.map_or(0, |s| s.count);
                if have >= max {
                    continue;
                }
                let put = per.min(max - have);
                if *kind != 2 {
                    if left <= 0 {
                        break;
                    }
                    left -= put.min(left);
                }
                let mut s = carried;
                s.count = have + put;
                lines.push('\n');
                lines.push_str(&format!("{i} {}", self.slot_line(Some(s))));
            }
            let mut rest = carried;
            rest.count = left;
            arg.push('\n');
            arg.push_str(&self.slot_line((left > 0).then_some(rest)));
            arg.push_str(&lines);
        }
        let Some(reply) = self.plugin_event(Event::InventoryClick, uuid, || arg).await else {
            return (false, false);
        };
        if drag.is_some() {
            let cancelled = reply.lines().next().unwrap_or("").trim() == "c";
            if cancelled {
                // Отмена: сбросить перетаскивание, вызывающий пересылает окно.
                inv.drag = Default::default();
            }
            return (cancelled, false);
        }
        let cancelled = reply.lines().next().unwrap_or("").trim() == "c";
        let mut changed = false;
        if c.window == chunkwake_protocol::inventory::PLAYER_WINDOW {
            changed =
                apply_inventory_open_reply(&mut inv.slots[..5], &reply, |name| self.item_id(name));
        } else if let Some(w) = window.as_mut().filter(|w| w.id == c.window) {
            changed = apply_inventory_open_reply(&mut w.slots, &reply, |name| self.item_id(name));
            if changed {
                match w.kind {
                    Kind::Chest(_) => self.save_window(w, uuid),
                    Kind::EnderChest => ender.clone_from(&w.slots),
                    _ => {}
                }
            }
        }
        (cancelled, changed)
    }

    /// Закрыть окно; плагинам — `InventoryCloseEvent` (id окна и слоты).
    pub(super) async fn close_with_event(
        &self,
        inv: &mut Inventory,
        ender: &mut Vec<Slot>,
        window: &mut Option<Window>,
        uuid: Uuid,
        reason: &str,
    ) {
        let (native, arg) = match window.as_ref() {
            Some(w) => {
                let pid = plugin_of(w.pos);
                let mut arg = format!("{} {reason}", pid.unwrap_or(w.id));
                if pid.is_none() {
                    for slot in &w.slots {
                        arg.push('\n');
                        arg.push_str(&self.slot_line(*slot));
                    }
                }
                (pid.is_none(), arg)
            }
            None => (false, String::new()),
        };
        if window.is_some()
            && let Some(reply) = self.plugin_event(Event::InventoryClose, uuid, || arg).await
            && native
            && let Some(w) = window.as_mut()
            && apply_inventory_open_reply(&mut w.slots, &reply, |name| self.item_id(name))
        {
            match w.kind {
                Kind::Chest(_) => self.save_window(w, uuid),
                Kind::EnderChest => ender.clone_from(&w.slots),
                _ => {}
            }
        }
        self.close_window(inv, window, uuid);
    }
}
