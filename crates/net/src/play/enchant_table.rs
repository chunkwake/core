//! Стол зачарования и точило.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Варианты стола для предмета в окне (зачарованный или незачаряемый — пусто)
    /// и число полок.
    /// `EnchantmentOffer.rollEnchantmentOffers` (плагины): три
    /// предложения для стола. Формат строки:
    /// `offers <item> <seed> <shelves>`, ответ — три строки
    /// `<cost> <level> <enchantment>`, где `0 0 -` — слот недоступен.
    pub(crate) fn plugin_enchant(&self, line: &str) -> String {
        let mut it = line.split_whitespace();
        let (Some("offers"), Some(item), Some(seed), Some(shelves)) =
            (it.next(), it.next(), it.next(), it.next())
        else {
            return String::new();
        };
        let (Ok(seed), Ok(shelves)) = (seed.parse::<i32>(), shelves.parse::<i32>()) else {
            return String::new();
        };
        let offer = crate::enchanting::offer(&self.survival.enchanting, item, shelves, seed);
        let mut out = Vec::with_capacity(3);
        for (slot, &cost) in offer.costs.iter().enumerate() {
            if cost > 0 && offer.clue[slot] >= 0 {
                out.push(format!(
                    "{cost} {} {}",
                    offer.level[slot],
                    self.enchant_name(offer.clue[slot])
                ));
            } else {
                out.push("0 0 -".to_owned());
            }
        }
        out.join("\n")
    }

    pub(super) fn enchant_offer(&self, w: &Window, seed: i32) -> (crate::enchanting::Offer, i32) {
        let none = crate::enchanting::Offer {
            clue: [-1; 3],
            level: [-1; 3],
            ..Default::default()
        };
        let item = w.slots.first().copied().flatten().filter(|s| {
            chunkwake_protocol::components::get(s.extra)
                .enchantments
                .is_empty()
        });
        let Some(s) = item else {
            return (none, 0);
        };
        let e = &self.survival.enchanting;
        let at = |o: [i32; 3]| {
            let p = [w.pos[0] + o[0], w.pos[1] + o[1], w.pos[2] + o[2]];
            self.state_name(self.block(p).unwrap_or(AIR)).to_owned()
        };
        let shelves = crate::enchanting::shelves(e, at);
        (
            crate::enchanting::offer(e, self.item_name(s.item), shelves, seed),
            shelves,
        )
    }

    pub(super) fn enchant_name(&self, id: i32) -> &str {
        self.survival
            .enchanting
            .defs
            .iter()
            .find(|d| d.id == id)
            .map_or("-", |d| d.name.as_str())
    }

    pub(super) fn enchant_id(&self, name: &str) -> Option<i32> {
        self.survival
            .enchanting
            .defs
            .iter()
            .find(|d| d.name == name)
            .map(|d| d.id)
    }

    /// `slotsChanged`: при смене предмета, полок или зерна — новые варианты и
    /// `PrepareItemEnchantEvent`; затем шлёт изменившиеся свойства стола.
    /// `PrepareGrindstoneEvent` после клика: плагин может подменить результат.
    pub(super) async fn refresh_grindstone(
        &self,
        conn: &mut Connection,
        inv: &mut Inventory,
        w: &mut Window,
        uuid: Uuid,
    ) -> Result<(), NetError> {
        let (top, bottom, result) = (
            w.slots.first().copied().flatten(),
            w.slots.get(1).copied().flatten(),
            w.slots.get(2).copied().flatten(),
        );
        let Some(reply) = self
            .plugin_event(Event::PrepareGrindstone, uuid, || {
                format!(
                    "{} {} {}\n{}\n{}\n{}",
                    w.pos[0],
                    w.pos[1],
                    w.pos[2],
                    self.slot_line(top),
                    self.slot_line(bottom),
                    self.slot_line(result),
                )
            })
            .await
        else {
            return Ok(());
        };
        let next = match reply.trim() {
            "" => return Ok(()),
            "e" => None,
            s => {
                let Some(rest) = s.strip_prefix("i ") else {
                    return Ok(());
                };
                crate::stack_nbt::from_line(rest, |n| self.item_id(n))
            }
        };
        if w.slots.get(2).copied().flatten() == next {
            return Ok(());
        }
        if let Some(slot) = w.slots.get_mut(2) {
            *slot = next;
            self.send_window(conn, inv, Some(w), w.id).await?;
        }
        Ok(())
    }

    pub(super) async fn refresh_enchant(
        &self,
        conn: &mut Connection,
        w: &mut Window,
        seed: i32,
        uuid: Uuid,
    ) -> Result<(), NetError> {
        let item = w.slots.first().copied().flatten();
        let (mut offer, shelves) = self.enchant_offer(w, seed);
        let key = (item, shelves, seed);
        if w.offer.as_ref().is_some_and(|(k, _)| *k == key) {
            offer = w.offer.as_ref().unwrap().1;
        } else if let Some(s) = item.filter(|_| offer.costs.iter().any(|&c| c > 0)) {
            let reply = self
                .plugin_event(Event::PrepareEnchant, uuid, || {
                    let mut arg = format!(
                        "{} {} {} {shelves}\n{}",
                        w.pos[0],
                        w.pos[1],
                        w.pos[2],
                        crate::stack_nbt::to_line(s, self.item_name(s.item))
                    );
                    for i in 0..3 {
                        arg += &format!(
                            "\n{} {} {}",
                            offer.costs[i],
                            if offer.clue[i] < 0 {
                                "-"
                            } else {
                                self.enchant_name(offer.clue[i])
                            },
                            offer.level[i]
                        );
                    }
                    arg
                })
                .await;
            match reply.as_deref().map(str::trim) {
                Some("c") => {
                    offer = crate::enchanting::Offer {
                        clue: [-1; 3],
                        level: [-1; 3],
                        ..Default::default()
                    }
                }
                Some(r) if !r.is_empty() => {
                    for (i, line) in r.lines().take(3).enumerate() {
                        let f: Vec<&str> = line.split(' ').collect();
                        offer.costs[i] = f.first().and_then(|c| c.parse().ok()).unwrap_or(0);
                        offer.clue[i] = f.get(1).and_then(|n| self.enchant_id(n)).unwrap_or(-1);
                        offer.level[i] = f.get(2).and_then(|c| c.parse().ok()).unwrap_or(-1);
                    }
                }
                _ => {}
            }
        }
        w.offer = Some((key, offer));
        let data = offer.data(seed);
        for (i, &v) in data.iter().enumerate() {
            if w.enchant[i] != v {
                conn.send(&chunkwake_protocol::inventory::container_set_data(
                    self.ids.container_set_data,
                    w.id,
                    i as i16,
                    v as i16,
                ))
                .await?;
            }
        }
        w.enchant = data;
        Ok(())
    }

    /// `EnchantmentMenu.clickMenuButton`: чары варианта `button`, `EnchantItemEvent`,
    /// списание уровней (`button + 1`) и лазурита (кроме творческого), новое зерно.
    pub(super) async fn enchant(
        &self,
        w: &mut Window,
        button: i32,
        xp: &mut crate::xp::Experience,
        creative: bool,
        uuid: Uuid,
    ) -> bool {
        use chunkwake_protocol::components;
        let Some(b) = usize::try_from(button).ok().filter(|&b| b < 3) else {
            return false;
        };
        let Some((_, offer)) = w.offer else {
            return false;
        };
        let mut cost = offer.costs[b];
        let need = button + 1;
        let Some(item) = w.slots[0] else {
            return false;
        };
        let lapis_id = self.item_id(crate::enchanting::LAPIS);
        let lapis = w.slots[1]
            .filter(|s| Some(s.item) == lapis_id)
            .map_or(0, |s| s.count);
        if cost <= 0 || (!creative && (lapis < need || xp.level < cost)) {
            return false;
        }
        let name = self.item_name(item.item);
        let mut list =
            crate::enchanting::enchantments(&self.survival.enchanting, name, button, cost, xp.seed);
        let reply = self
            .plugin_event(Event::Enchant, uuid, || {
                let hint = if offer.clue[b] < 0 {
                    "-"
                } else {
                    self.enchant_name(offer.clue[b])
                };
                let mut arg = format!(
                    "{} {} {} {cost} {button} {hint} {}\n{}",
                    w.pos[0],
                    w.pos[1],
                    w.pos[2],
                    offer.level[b],
                    crate::stack_nbt::to_line(item, name)
                );
                for &(id, level) in &list {
                    arg += &format!("\n{} {level}", self.enchant_name(id));
                }
                arg
            })
            .await;
        match reply.as_deref().map(str::trim) {
            Some("c") => return false,
            Some(r) if !r.is_empty() => {
                let mut lines = r.lines();
                cost = lines.next().and_then(|c| c.parse().ok()).unwrap_or(cost);
                list = lines
                    .filter_map(|l| {
                        let (n, lv) = l.split_once(' ')?;
                        Some((self.enchant_id(n)?, lv.parse().ok()?))
                    })
                    .collect();
                if !creative && xp.level < cost {
                    return false;
                }
            }
            _ => {}
        }
        if list.is_empty() {
            return false;
        }
        let mut extra = (*components::get(item.extra)).clone();
        let mut out = item;
        if name == crate::enchanting::BOOK {
            out.item = self
                .item_id(crate::enchanting::ENCHANTED_BOOK)
                .unwrap_or(item.item);
            extra.stored = list;
        } else {
            extra.enchantments = list;
        }
        out.extra = components::intern(extra);
        w.slots[0] = Some(out);
        if !creative {
            w.slots[1] = w.slots[1].and_then(|s| {
                (s.count > need).then_some(Stack {
                    count: s.count - need,
                    ..s
                })
            });
        }
        xp.enchanted(need, rand::random());
        self.advancement_enchanted_item(uuid, self.item_name(out.item), cost);
        true
    }
}
