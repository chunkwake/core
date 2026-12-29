//! Сведения о предметах, износ и надевание.

use super::*;

/// Глаза стоящего игрока: ноги + 1.62.
/// RGB красителя для `minecraft:dyed_color`.
pub(super) fn dye_color(name: &str) -> Option<i32> {
    let short = name.strip_prefix("minecraft:")?.strip_suffix("_dye")?;
    Some(match short {
        "white" => 0xF9FFFE,
        "orange" => 0xF9801D,
        "magenta" => 0xC74EBD,
        "light_blue" => 0x3AB3DA,
        "yellow" => 0xFED83D,
        "lime" => 0x80C71F,
        "pink" => 0xF38BAA,
        "gray" => 0x474F52,
        "light_gray" => 0x9D9D97,
        "cyan" => 0x169C9C,
        "purple" => 0x8932B8,
        "blue" => 0x3C44AA,
        "brown" => 0x835432,
        "green" => 0x5E7C16,
        "red" => 0xB02E26,
        "black" => 0x1D1D21,
        _ => return None,
    })
}

/// `PotionContents.createItemStack`: новая стопка с одним зельем.
pub(super) fn brewed_stack(item: i32, potion: i32) -> Stack {
    let extra = chunkwake_protocol::components::intern(chunkwake_protocol::components::Extra {
        potion: Some(potion),
        ..Default::default()
    });
    Stack {
        extra,
        ..Stack::new(item, 1)
    }
}

pub(super) fn charged_extra(extra: u32, charged: Vec<Stack>) -> u32 {
    let mut e = (*chunkwake_protocol::components::get(extra)).clone();
    e.charged = charged;
    e.raw = None;
    e.raw_tail = None;
    chunkwake_protocol::components::intern(e)
}

/// Предел `/give` за раз.
pub(super) const MAX_GIVE: i32 = 6400;

/// Инструмент рога (`Instrument`): что и как далеко слышно, сколько тиков
/// длится и на сколько изнашивает предмет.
pub(super) struct Horn {
    pub(super) sound: String,
    pub(super) range: f32,
    pub(super) ticks: u32,
    pub(super) wear: i32,
}

#[own_unit]
impl PlayPlan {
    /// Предметы для плагинов: строки `minecraft:stone 64`.
    pub fn item_list(&self) -> String {
        let mut out = String::new();
        for (id, name) in self
            .item_names
            .iter()
            .enumerate()
            .filter(|(_, n)| !n.is_empty())
        {
            let max = self.survival.items.get(id).map_or(64, |i| i.max_stack);
            out += &format!(
                "{name} {max}
"
            );
        }
        out
    }

    pub(super) fn item_name(&self, id: i32) -> &str {
        self.item_names
            .get(id as usize)
            .filter(|n| !n.is_empty())
            .map_or("minecraft:air", String::as_str)
    }

    /// Группа и тики `use_cooldown`. Компонент стопки заменяет описание.
    /// Без группы имя группы — id предмета.
    pub(super) fn item_cooldown(&self, item: i32, extra: u32) -> Option<(String, i32)> {
        let base = self
            .survival
            .items
            .get(item as usize)
            .and_then(|info| info.use_cooldown)
            .map(|cool| (cool.seconds, cool.group));
        let stored = chunkwake_protocol::components::get(extra);
        cooldown_choice(base, stored.use_cooldown.as_ref(), self.item_name(item))
    }

    /// `InstrumentItem.getInstrument`: компонент стопки или рог по умолчанию.
    pub(super) fn horn_of(&self, stack: Stack) -> Option<Horn> {
        let name = chunkwake_protocol::components::get(stack.extra)
            .instrument
            .and_then(chunkwake_protocol::components::instrument_name)
            .unwrap_or("minecraft:ponder_goat_horn");
        let json = super::commands::compute::read_data(self, "instrument", name)?;
        let sound = &json["sound_event"];
        Some(Horn {
            sound: sound
                .as_str()
                .or_else(|| sound["sound_id"].as_str())?
                .to_owned(),
            range: json["range"].as_f64()? as f32,
            ticks: (json["use_duration"].as_f64()? as f32 * 20.0).floor() as u32,
            wear: json["durability_damage"].as_i64().unwrap_or(0) as i32,
        })
    }

    /// `ItemCooldowns.isOnCooldown`.
    pub(super) fn item_use_blocked(&self, uuid: Uuid, item: i32, extra: u32) -> bool {
        // `getCooldownGroup`: без компонента группа — сам предмет (рог).
        let group = self
            .item_cooldown(item, extra)
            .map_or_else(|| self.item_name(item).to_owned(), |(group, _)| group);
        let now = self.game_time.load(Ordering::Relaxed);
        self.item_use_cooldown
            .lock()
            .unwrap()
            .get(&uuid)
            .and_then(|groups| groups.get(&group))
            .is_some_and(|until| now < *until)
    }

    /// Успешное использование запускает перезарядку и серый предмет у клиента.
    pub(super) async fn arm_item_cooldown(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        item: i32,
        extra: u32,
    ) -> Result<(), NetError> {
        let Some((group, ticks)) = self.item_cooldown(item, extra) else {
            return Ok(());
        };
        self.start_cooldown(conn, uuid, item, group, ticks).await
    }

    /// `ItemCooldowns.addCooldown(stack, ticks)`: срок задаёт не предмет.
    pub(super) async fn arm_cooldown(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        stack: Stack,
        ticks: i32,
    ) -> Result<(), NetError> {
        if ticks <= 0 {
            return Ok(());
        }
        let group = self
            .item_cooldown(stack.item, stack.extra)
            .map_or_else(|| self.item_name(stack.item).to_owned(), |(group, _)| group);
        self.start_cooldown(conn, uuid, stack.item, group, ticks)
            .await
    }

    async fn start_cooldown(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        item: i32,
        group: String,
        mut ticks: i32,
    ) -> Result<(), NetError> {
        let reply = self.sync_player_event(Event::ItemCooldown, uuid, || {
            format!("{} {group} {ticks}", self.item_name(item))
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => {
                conn.send(&play::cooldown(self.ids.cooldown, &group, 0))
                    .await?;
                return Ok(());
            }
            Some(r) => ticks = r.parse().unwrap_or(ticks),
            None => {}
        }
        let now = self.game_time.load(Ordering::Relaxed);
        self.item_use_cooldown
            .lock()
            .unwrap()
            .entry(uuid)
            .or_default()
            .insert(group.clone(), now.saturating_add(i64::from(ticks)));
        conn.send(&play::cooldown(self.ids.cooldown, &group, ticks))
            .await?;
        Ok(())
    }

    /// `ItemCooldowns.tick`: перезарядка кончилась — клиент узнаёт об этом
    /// отдельным пакетом с нулём.
    pub(super) fn end_cooldowns(&self, uuid: Uuid) {
        let now = self.game_time.load(Ordering::Relaxed);
        let mut all = self.item_use_cooldown.lock().unwrap();
        let Some(groups) = all.get_mut(&uuid) else {
            return;
        };
        groups.retain(|group, until| {
            let runs = now < *until;
            if !runs {
                self.send_to(uuid, play::cooldown(self.ids.cooldown, group, 0));
            }
            runs
        });
        if groups.is_empty() {
            all.remove(&uuid);
        }
    }

    /// Имя предмета для сообщений команды (`/item`).
    pub(crate) fn item_name_of(&self, id: i32) -> &str {
        self.item_name(id)
    }

    /// Название предмета переводом: у предмета-блока ключ `block.…`.
    pub(crate) fn item_description(&self, id: i32) -> serde_json::Value {
        let name = self.item_name_of(id);
        let path = name.strip_prefix("minecraft:").unwrap_or(name);
        let block = format!("block.minecraft.{path}");
        let key = if self.command_lang.lock().unwrap().contains_key(&block) {
            block
        } else {
            format!("item.minecraft.{path}")
        };
        serde_json::json!({"translate": key})
    }

    /// `ItemStack.getHoverName`: своё имя, заголовок книги или название вида.
    pub(crate) fn stack_title(&self, stack: Stack) -> serde_json::Value {
        let extra = chunkwake_protocol::components::get(stack.extra);
        let text = |json: &str| serde_json::from_str(json).ok();
        if let Some(name) = extra.custom_name.as_deref().and_then(text) {
            return name;
        }
        let title = extra.book.as_ref().filter(|book| book.written);
        if let Some(book) = title.filter(|book| !book.title.0.trim().is_empty()) {
            return serde_json::json!({ "text": book.title.0 });
        }
        let kind = self.item_name_of(stack.item);
        let path = kind.strip_prefix("minecraft:").unwrap_or(kind);
        let special = match path {
            "potion" | "splash_potion" | "lingering_potion" | "tipped_arrow" => {
                let potion = extra.potion;
                let name = potion.and_then(chunkwake_protocol::components::potion_name);
                let name = name.map(|n| n.trim_start_matches("minecraft:"));
                // `Potion.name`: у долгих и сильных зелий имя общее.
                let name = name.map(|n| {
                    let long = n.strip_prefix("long_");
                    long.or_else(|| n.strip_prefix("strong_")).unwrap_or(n)
                });
                let name = extra.potion_name.as_deref().or(name).unwrap_or("empty");
                Some(format!("effect.{name}"))
            }
            "shield" => extra.base_color.and_then(|color| {
                let colors = chunkwake_protocol::components::DYE_COLORS;
                colors.get(color as usize).map(|c| (*c).to_string())
            }),
            "compass" if extra.lodestone.is_some() => {
                return serde_json::json!({"translate": "item.minecraft.lodestone_compass"});
            }
            "player_head" => {
                // `PlayerHeadItem.getName`: «Голова игрока Ada».
                let owner = extra.profile.as_ref().and_then(|p| p.name.as_deref());
                if let Some(owner) = owner {
                    let key = "block.minecraft.player_head.named";
                    return serde_json::json!({"translate": key, "with": [owner]});
                }
                None
            }
            _ => None,
        };
        if let Some(special) = special {
            return serde_json::json!({"translate": format!("item.minecraft.{path}.{special}")});
        }
        let name = extra.item_name.as_deref().and_then(text);
        name.unwrap_or_else(|| self.item_description(stack.item))
    }

    /// `ItemStack.getRarity`: зачарованный предмет на ступень ценнее.
    fn stack_rarity(&self, stack: Stack) -> u8 {
        let extra = chunkwake_protocol::components::get(stack.extra);
        let born = self.survival.items.get(stack.item as usize);
        let base = extra.rarity.unwrap_or(born.map_or(0, |info| info.rarity));
        match base {
            _ if extra.enchantments.is_empty() => base,
            0 | 1 => 2,
            2 => 3,
            other => other,
        }
    }

    /// `ItemStack.getDisplayName`: `[Название]` цвета редкости с предметом
    /// под курсором.
    pub(crate) fn item_shown(&self, stack: Stack) -> serde_json::Value {
        let kind = self.item_name_of(stack.item);
        let mut hover = serde_json::json!({
            "action": "show_item",
            "id": kind,
            "count": stack.count.clamp(1, 99),
        });
        let nbt =
            crate::stack_nbt::named_nbt(stack, kind, &|id| Some(self.item_name_of(id).to_owned()));
        if let Some(parts) = nbt.as_ref().and_then(|nbt| nbt.get("components")) {
            hover["components"] = crate::stack_nbt::tag_to_json(parts);
        }
        let mut name = serde_json::json!({"text": "", "extra": [self.stack_title(stack)]});
        if chunkwake_protocol::components::get(stack.extra)
            .custom_name
            .is_some()
        {
            name["italic"] = true.into();
        }
        let color = ["white", "yellow", "aqua", "light_purple"];
        let mut shown = serde_json::json!({
            "translate": "chat.square_brackets",
            "with": [name],
        });
        // `ItemStack.getDisplayName`: у пустого стека ни цвета, ни подсказки, а с
        // `minecraft:air` в ней клиент не прочёл бы всё сообщение.
        if stack.count > 0 && kind != "minecraft:air" {
            shown["color"] = color[usize::from(self.stack_rarity(stack).min(3))].into();
            shown["hover_event"] = hover;
        }
        shown
    }

    /// ID предмета по полному имени (`/loot`).
    pub(crate) fn item_id_named(&self, name: &str) -> Option<i32> {
        self.item_id(name)
    }

    pub(super) fn item_id(&self, name: &str) -> Option<i32> {
        self.survival.item_ids.get(name).copied()
    }

    pub(super) fn hand_index(inv: &survival::Inventory, hand: i32) -> Option<usize> {
        match hand {
            0 => Some(inv.held_slot()),
            1 => Some(survival::OFFHAND),
            _ => None,
        }
    }

    /// Стрела или (для арбалета) ракета: вторая рука, основная, хотбар, остальной инвентарь.
    pub(super) fn projectile_slot(
        &self,
        uuid: Uuid,
        weapon: Stack,
        inv: &survival::Inventory,
        crossbow: bool,
    ) -> Option<usize> {
        // `ProjectileWeaponItem.ARROW_ONLY`: `#minecraft:arrows`, то есть и
        // зельевые, и спектральные. Ракету арбалет берёт только из рук
        // (`getSupportedHeldProjectiles`).
        let want = |s: Stack, in_hand: bool| {
            let n = self.item_name(s.item);
            matches!(
                n,
                "minecraft:arrow" | "minecraft:tipped_arrow" | "minecraft:spectral_arrow"
            ) || (crossbow && in_hand && n == "minecraft:firework_rocket")
        };
        let held = inv.held_slot();
        let mut order = vec![survival::OFFHAND, held];
        order.extend((36..45).filter(|i| *i != held));
        order.extend(9..36);
        order.into_iter().enumerate().find_map(|(n, i)| {
            let s = inv
                .slots
                .get(i)
                .and_then(|s| *s)
                .filter(|&s| want(s, n < 2))?;
            // `Player.tryReadyArrow`: отменённая стрела пропускается.
            let vetoed = self
                .sync_player_event(Event::ReadyArrow, uuid, || {
                    format!(
                        "\n{}\n{}",
                        self.slot_line(Some(weapon)),
                        self.slot_line(Some(s))
                    )
                })
                .is_some_and(|r| r == "c");
            (!vetoed).then_some(i)
        })
    }

    /// `EnchantmentHelper.processDurabilityChange` (`remove_binomial`): каждая
    /// единица износа пропадает сама по себе — у брони с шансом
    /// `2L / (5L + 5)`, у остального `L / (L + 1)`.
    fn unbreaking_wear(&self, stack: &Stack, level: i32, amount: i32) -> i32 {
        if level <= 0 {
            return amount;
        }
        let armor = self
            .survival
            .item_tags
            .get("minecraft:enchantable/armor")
            .is_some_and(|set| set.contains(self.item_name(stack.item)));
        let level = f64::from(level);
        let spared = if armor {
            2.0 * level / (5.0 * level + 5.0)
        } else {
            level / (level + 1.0)
        };
        (0..amount)
            .filter(|_| rand::random::<f64>() >= spared)
            .count() as i32
    }

    /// `ItemStack.hurtAndBreak`: износ на `amount` с учётом Unbreaking.
    /// `true`, если прочности не осталось.
    pub(super) fn wear_many(&self, stack: &mut Stack, amount: i32) -> bool {
        let max = self
            .survival
            .items
            .get(stack.item as usize)
            .map_or(0, |i| i.max_damage);
        if max <= 0 || amount <= 0 {
            return false;
        }
        let unbreaking =
            chunkwake_protocol::components::stack_level(stack.extra, "minecraft:unbreaking");
        let amount = self.unbreaking_wear(stack, unbreaking, amount);
        if amount == 0 {
            return false;
        }
        let (damage, broken) = worn_damage(stack.damage, amount, max);
        stack.damage = damage;
        broken
    }

    pub(super) fn break_in_hand(&self, entity: i32, offhand: bool) {
        let event = if offhand {
            chunkwake_protocol::inventory::ENTITY_EVENT_BREAK_OFFHAND
        } else {
            chunkwake_protocol::inventory::ENTITY_EVENT_BREAK_MAINHAND
        };
        self.hub.send(
            None,
            chunkwake_protocol::inventory::entity_event(self.ids.entity_event, entity, event),
        );
    }

    pub(super) fn max_stack(&self, item: i32) -> i32 {
        self.survival
            .items
            .get(item as usize)
            .map_or(64, |i| i.max_stack as i32)
    }
}

/// Куда игрок может надеть слот. `body` и `saddle` ему недоступны.
pub(super) fn player_equip_index(name: &str, mainhand: usize) -> Option<usize> {
    Some(match name {
        "head" => 5,
        "chest" => 6,
        "legs" => 7,
        "feet" => 8,
        "offhand" => survival::OFFHAND,
        "mainhand" => mainhand,
        _ => return None,
    })
}

/// Id слота в пакете `set_equipment`.
pub(super) fn equipment_network(index: usize) -> u8 {
    if index == 5 {
        4
    } else if index == 6 {
        3
    } else if index == 7 {
        2
    } else if index == 8 {
        1
    } else if index == survival::OFFHAND {
        5
    } else {
        0
    }
}

/// Результат `swapWithEquipmentSlot` до записи в инвентарь.
pub(super) enum EquipPlan {
    Fail,
    Swap {
        hand: Option<Stack>,
        dest: Stack,
        give_back: Option<Stack>,
    },
}

pub(super) enum EquipAttempt {
    Pass,
    Fail,
    /// Плагин отменил обмен: вернуть клиенту эти слоты.
    Cancelled(Vec<usize>),
    Done {
        sound: Option<String>,
        network: u8,
        dest: usize,
        slots: Vec<usize>,
        full: bool,
        dropped: Option<Stack>,
    },
}

/// Имя слота снаряжения как в Bukkit `EquipmentSlot`.
pub(super) fn equipment_slot_bukkit(name: &str) -> &'static str {
    match name {
        "head" => "HEAD",
        "chest" => "CHEST",
        "legs" => "LEGS",
        "feet" => "FEET",
        "offhand" => "OFF_HAND",
        "body" => "BODY",
        "saddle" => "SADDLE",
        _ => "HAND",
    }
}

/// `swapWithEquipmentSlot`: проклятие удержания и та же стопка — отказ.
/// Стопка больше 1 отдаёт одну штуку, прежняя броня возвращается в инвентарь.
pub(super) fn equip_swap_plan(
    held: Stack,
    worn: Option<Stack>,
    creative: bool,
    binding: bool,
) -> EquipPlan {
    if worn.is_some() && binding && !creative {
        return EquipPlan::Fail;
    }
    if worn.is_some_and(|worn| {
        worn.item == held.item && worn.damage == held.damage && worn.extra == held.extra
    }) {
        return EquipPlan::Fail;
    }
    if held.count > 1 {
        return EquipPlan::Swap {
            hand: Some(Stack {
                count: held.count - 1,
                ..held
            }),
            dest: Stack { count: 1, ..held },
            give_back: worn,
        };
    }
    if creative {
        return EquipPlan::Swap {
            hand: worn.or(Some(held)),
            dest: held,
            give_back: None,
        };
    }
    EquipPlan::Swap {
        hand: worn,
        dest: held,
        give_back: None,
    }
}

/// `minecraft:tool` стопки: тег раскрывается в имена блоков, id — в имя.
pub(super) fn resolved_tool(
    spec: &chunkwake_protocol::components::ItemTool,
    tag_blocks: impl Fn(&str) -> Option<chunkwake_data::world::TagSet>,
    block_name: impl Fn(i32) -> Option<String>,
) -> chunkwake_data::tools::Tool {
    use chunkwake_data::tools::{Tool, ToolRule};
    use chunkwake_protocol::components::BlockSet;
    let rules = spec
        .rules
        .iter()
        .map(|rule| {
            let blocks = match &rule.blocks {
                BlockSet::Tag(tag) => tag_blocks(tag)
                    .map(|set| set.iter().map(|n| n.to_string()).collect())
                    .unwrap_or_default(),
                BlockSet::Blocks(list) => list
                    .iter()
                    .filter_map(|(name, id)| {
                        if name.is_empty() {
                            block_name(*id)
                        } else {
                            Some(name.clone())
                        }
                    })
                    .collect(),
            };
            ToolRule {
                blocks: std::sync::Arc::new(blocks),
                speed: rule.speed_bits.map(f32::from_bits),
                correct_for_drops: rule.correct,
            }
        })
        .collect();
    Tool {
        default_speed: f32::from_bits(spec.default_speed_bits),
        damage_per_block: spec.damage_per_block,
        creative: spec.creative,
        rules,
    }
}

/// Перезарядка стопки. Компонент заменяет описание целиком.
pub(super) fn cooldown_choice(
    base: Option<(f32, Option<&str>)>,
    over: Option<&chunkwake_protocol::components::UseCooldown>,
    item_name: &str,
) -> Option<(String, i32)> {
    if let Some(cool) = over {
        let ticks = cool.ticks()?;
        let group = cool.group.clone().unwrap_or_else(|| item_name.to_owned());
        return Some((group, ticks));
    }
    let (seconds, group) = base?;
    let ticks = (seconds * 20.0) as i32;
    (ticks > 0).then(|| (group.unwrap_or(item_name).to_owned(), ticks))
}

#[cfg(test)]
#[test]
pub(super) fn equip_component_replaces_the_item_slot() {
    use chunkwake_protocol::components::equip_slot_of;
    assert_eq!(equip_slot_of(Some(4), Some("chest")), Some("head"));
    assert_eq!(equip_slot_of(Some(6), Some("head")), Some("body"));
    assert_eq!(equip_slot_of(Some(9), Some("head")), None);
    assert_eq!(equip_slot_of(None, Some("feet")), Some("feet"));
    let helmet = Stack::new(9, 1);
    let boots = Stack::new(3, 1);
    match equip_swap_plan(helmet, None, false, false) {
        EquipPlan::Swap {
            hand,
            dest,
            give_back,
        } => {
            assert!(hand.is_none());
            assert_eq!(dest, helmet);
            assert!(give_back.is_none());
        }
        EquipPlan::Fail => panic!("empty slot should accept the helmet"),
    }
    match equip_swap_plan(helmet, Some(boots), false, true) {
        EquipPlan::Fail => {}
        EquipPlan::Swap { .. } => panic!("binding curse blocks the swap"),
    }
    match equip_swap_plan(helmet, Some(helmet), false, false) {
        EquipPlan::Fail => {}
        EquipPlan::Swap { .. } => panic!("the same stack is not swapped"),
    }
    match equip_swap_plan(Stack::new(9, 3), Some(boots), true, false) {
        EquipPlan::Swap {
            hand,
            dest,
            give_back,
        } => {
            assert_eq!(hand.unwrap().count, 2);
            assert_eq!(dest.count, 1);
            assert_eq!(give_back, Some(boots));
        }
        EquipPlan::Fail => panic!("a stack equips one item"),
    }
}

/// `ItemStack.hurtAndBreak`: прибавляет износ, не выходя за `max`.
/// Возвращает новый `damage` и признак поломки.
pub(super) fn worn_damage(damage: i32, amount: i32, max: i32) -> (i32, bool) {
    if max <= 0 || amount <= 0 {
        return (damage, false);
    }
    let next = damage.saturating_add(amount);
    (next.min(max), next >= max)
}
