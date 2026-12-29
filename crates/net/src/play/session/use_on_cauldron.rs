//! Правый клик по котлу (`CauldronInteractions`) и компасом по магнетиту.

use super::use_on::UseOn;
use super::*;
use chunkwake_protocol::components::{self, Lodestone};

/// Что котёл сделает с предметом в руке.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// Полное ведро выливается: новый котёл и звук. Лава и снег под водой не
    /// выливаются, но клик съедают.
    Pour(&'static str, &'static str, bool),
    /// Пустое ведро зачерпывает всё: что вышло и звук.
    Scoop(&'static str, &'static str),
    /// Бутылка воды доливает уровень.
    Bottle,
    /// Пустая бутылка забирает уровень.
    Draw,
    /// Смывается краска, верхний узор или цвет шалкера.
    WashDye,
    WashBanner,
    WashShulker,
}

/// Содержимое стопки, важное котлу.
#[derive(Clone, Copy, Debug, Default)]
struct Held<'a> {
    item: &'a str,
    water_bottle: bool,
    dyed: bool,
    patterns: bool,
    /// `#minecraft:cauldron_can_remove_dye`.
    washable: bool,
}

/// `CauldronInteraction.Dispatcher.get(..).interact`: `None` — котёл предмету
/// не отвечает (`TRY_WITH_EMPTY_HAND`), дальше решает сам предмет.
fn act(cauldron: &str, level: u8, held: Held<'_>) -> Option<Act> {
    let full = level == 3;
    match (cauldron, held.item) {
        (_, "minecraft:water_bucket") => Some(Act::Pour(
            "minecraft:water_cauldron",
            "minecraft:item.bucket.empty",
            false,
        )),
        (_, "minecraft:lava_bucket") => Some(Act::Pour(
            "minecraft:lava_cauldron",
            "minecraft:item.bucket.empty_lava",
            true,
        )),
        (_, "minecraft:powder_snow_bucket") => Some(Act::Pour(
            "minecraft:powder_snow_cauldron",
            "minecraft:item.bucket.empty_powder_snow",
            true,
        )),
        ("minecraft:lava_cauldron", "minecraft:bucket") => Some(Act::Scoop(
            "minecraft:lava_bucket",
            "minecraft:item.bucket.fill_lava",
        )),
        ("minecraft:water_cauldron", "minecraft:bucket") if full => Some(Act::Scoop(
            "minecraft:water_bucket",
            "minecraft:item.bucket.fill",
        )),
        ("minecraft:powder_snow_cauldron", "minecraft:bucket") if full => Some(Act::Scoop(
            "minecraft:powder_snow_bucket",
            "minecraft:item.bucket.fill_powder_snow",
        )),
        ("minecraft:cauldron", "minecraft:potion") if held.water_bottle => Some(Act::Bottle),
        ("minecraft:water_cauldron", "minecraft:potion") if held.water_bottle && !full => {
            Some(Act::Bottle)
        }
        ("minecraft:water_cauldron", "minecraft:glass_bottle") => Some(Act::Draw),
        ("minecraft:water_cauldron", _) if held.washable && held.dyed => Some(Act::WashDye),
        ("minecraft:water_cauldron", item) if item.ends_with("_banner") && held.patterns => {
            Some(Act::WashBanner)
        }
        ("minecraft:water_cauldron", item) if item.ends_with("_shulker_box") => {
            Some(Act::WashShulker)
        }
        _ => None,
    }
}

#[own_unit]
impl PlayPlan {
    /// `ItemUtils.createFilledResult`: одна штука из `slot` становится `new`.
    /// В творческом стопка цела, а `new` добавляется — при `once` только если
    /// такого предмета ещё нет.
    fn fill_hand(
        &self,
        uuid: Uuid,
        inv: &mut Inventory,
        slot: usize,
        new: Stack,
        mode: (bool, bool),
    ) {
        let (creative, once) = mode;
        if creative && once {
            let same = |s: &Slot| s.is_some_and(|s| s.same_kind(&new));
            if !inv.slots.iter().any(same) {
                inv.add_stack(new, self.max_stack(new.item));
            }
            return;
        }
        if !creative {
            inv.consume_at(slot);
        }
        if inv.slots[slot].is_none() {
            inv.slots[slot] = Some(new);
            return;
        }
        if let Some(left) = inv.add_stack(new, self.max_stack(new.item))
            && let Some((feet, yaw, pitch)) = self.player_at(uuid)
        {
            let vel = items::throw_velocity(yaw, pitch, rand::random());
            self.drop_item(items::throw_origin(feet), vel, left, items::THROW_DELAY);
        }
    }

    /// Шлёт слоты, изменившиеся против `before`.
    async fn send_changed_slots(
        &self,
        conn: &mut Connection,
        inv: &mut Inventory,
        before: &[Slot],
    ) -> Result<(), NetError> {
        let changed: Vec<usize> = (0..before.len())
            .filter(|&i| inv.slots[i] != before[i])
            .collect();
        self.send_slots(conn, inv, &changed).await
    }

    /// `AbstractCauldronBlock.useItemOn`.
    pub(super) async fn use_on_cauldron(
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
        if !on.clicked.ends_with("cauldron") || state.vitals.dead || mode == 3 || bypass {
            return Ok(Flow::Pass);
        }
        let Some(slot) = Self::hand_index(&state.inv, u.hand) else {
            return Ok(Flow::Pass);
        };
        let (Some(held), Some(block)) = (state.inv.slots[slot], self.block(u.pos)) else {
            return Ok(Flow::Pass);
        };
        let pl = &self.survival.placement;
        let level = pl.prop(block, "level").and_then(|l| l.parse().ok());
        let level: u8 = level.unwrap_or(0);
        let item = self.item_name(held.item).to_owned();
        let extra = components::get(held.extra);
        let washable = self
            .survival
            .item_tags
            .get("minecraft:cauldron_can_remove_dye")
            .is_some_and(|t| t.contains(item.as_str()));
        let wanted = act(
            &on.clicked,
            level,
            Held {
                item: &item,
                water_bottle: self.is_water_bottle(held),
                dyed: extra.dyed_color.is_some(),
                patterns: !extra.banner_patterns.is_empty(),
                washable,
            },
        );
        let Some(act) = wanted else {
            return Ok(Flow::Pass);
        };
        let drowned = matches!(act, Act::Pour(_, _, true)) && {
            let above = crate::redstone::step(u.pos, 1);
            let fluid = crate::fluids::state_fluid(pl, self.block(above).unwrap_or(AIR));
            fluid.is_some_and(|f| f.kind == crate::fluids::Kind::Water)
        };
        if !drowned {
            let done = self.apply_cauldron(
                uuid,
                state,
                (slot, held),
                act,
                (u.pos, block, level),
                mode == 1,
            );
            let before = done.unwrap_or_else(|| {
                // Плагин отменил: клиент уже показал своё.
                let mut before = state.inv.slots.to_vec();
                before[slot] = None;
                before
            });
            self.send_changed_slots(conn, &mut state.inv, &before)
                .await?;
            let now = self.block(u.pos).unwrap_or(AIR);
            conn.send(&play::block_update(
                self.ids.block_update,
                u.pos,
                now as i32,
            ))
            .await?;
        }
        self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
        conn.send(&play::block_changed_ack(
            self.ids.block_changed_ack,
            u.sequence,
        ))
        .await?;
        Ok(Flow::Done)
    }

    /// Меняет котёл и предмет; прежние слоты или `None`, если отменил плагин.
    fn apply_cauldron(
        &self,
        uuid: Uuid,
        state: &mut PlayerState,
        (slot, held): (usize, Stack),
        act: Act,
        (pos, block, level): ([i32; 3], u32, u8),
        creative: bool,
    ) -> Option<Vec<Slot>> {
        let pl = &self.survival.placement;
        let of = |name: &str| self.survival.block_defaults.get(name).copied();
        let at_level = |state: u32, level: u8| pl.with_prop(state, "level", &level.to_string());
        // `LayeredCauldronBlock.lowerFillLevel`.
        let lowered = || match level {
            0 | 1 => of("minecraft:cauldron"),
            _ => at_level(block, level - 1),
        };
        // Причины `CauldronLevelChangeEvent` — как у CraftBukkit.
        let (next, reason) = match act {
            Act::Pour(name, ..) => {
                let full = of(name)?;
                (at_level(full, 3).or(Some(full)), "BUCKET_EMPTY")
            }
            Act::Scoop(..) => (of("minecraft:cauldron"), "BUCKET_FILL"),
            Act::Bottle if level == 0 => (of("minecraft:water_cauldron"), "BOTTLE_EMPTY"),
            Act::Bottle => (at_level(block, level + 1), "BOTTLE_EMPTY"),
            Act::Draw => (lowered(), "BOTTLE_FILL"),
            Act::WashDye => (lowered(), "ARMOR_WASH"),
            Act::WashBanner => (lowered(), "BANNER_WASH"),
            Act::WashShulker => (lowered(), "SHULKER_WASH"),
        };
        let next = self.cauldron_event(pos, next?, reason, || uuid.to_string())?;
        let one = |name: &str| self.item_id(name).map(|id| Stack::new(id, 1));
        let washed = |change: &dyn Fn(&mut components::Extra)| {
            let mut extra = (*components::get(held.extra)).clone();
            change(&mut extra);
            components::intern(extra)
        };
        let before = state.inv.slots.to_vec();
        let (new, sound, event, stat) = match act {
            Act::Pour(_, sound, _) => (
                one("minecraft:bucket")?,
                Some(sound),
                "minecraft:fluid_place",
                "minecraft:fill_cauldron",
            ),
            Act::Scoop(full, sound) => (
                one(full)?,
                Some(sound),
                "minecraft:fluid_pickup",
                "minecraft:use_cauldron",
            ),
            Act::Bottle => (
                one("minecraft:glass_bottle")?,
                Some("minecraft:item.bottle.empty"),
                "minecraft:fluid_place",
                "minecraft:use_cauldron",
            ),
            Act::Draw => (
                self.water_bottle()?,
                Some("minecraft:item.bottle.fill"),
                "minecraft:fluid_pickup",
                "minecraft:use_cauldron",
            ),
            Act::WashDye => (
                Stack {
                    extra: washed(&|e| e.dyed_color = None),
                    ..held
                },
                None,
                "minecraft:block_change",
                "minecraft:clean_armor",
            ),
            Act::WashBanner => (
                Stack {
                    count: 1,
                    extra: washed(&|e| {
                        e.banner_patterns.pop();
                    }),
                    ..held
                },
                None,
                "minecraft:block_change",
                "minecraft:clean_banner",
            ),
            Act::WashShulker => (
                Stack {
                    item: self.item_id("minecraft:shulker_box")?,
                    count: 1,
                    ..held
                },
                None,
                "minecraft:block_change",
                "minecraft:clean_shulker_box",
            ),
        };
        if act == Act::WashDye {
            // Броню котёл меняет прямо в руке.
            state.inv.slots[slot] = Some(new);
        } else {
            let once = !matches!(act, Act::WashBanner | Act::WashShulker);
            self.fill_hand(uuid, &mut state.inv, slot, new, (creative, once));
        }
        self.award_stat(uuid, "minecraft:custom", stat, 1);
        self.set_block(pos, next);
        self.wake_near(pos);
        self.redstone_update(&crate::redstone::near(pos));
        if let Some(sound) = sound {
            self.block_sound(None, sound, pos, 1.0, 1.0);
        }
        self.emit_vibration(pos.map(|c| f64::from(c) + 0.5), event);
        Some(before)
    }

    /// `CompassItem.useOn`: компас запоминает магнетит.
    pub(super) async fn use_on_lodestone(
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
        if on.clicked != "minecraft:lodestone" || state.vitals.dead || mode == 3 {
            return Ok(Flow::Pass);
        }
        let Some(slot) = Self::hand_index(&state.inv, u.hand) else {
            return Ok(Flow::Pass);
        };
        let Some(held) = state.inv.slots[slot]
            .filter(|held| self.item_name(held.item) == "minecraft:compass")
            .filter(|held| mode != 2 || self.adventure_can_place(*held, u.pos))
        else {
            return Ok(Flow::Pass);
        };
        self.play_sound(
            None,
            "minecraft:item.lodestone_compass.lock",
            crate::sounds::PLAYERS,
            u.pos.map(|c| f64::from(c) + 0.5),
            1.0,
            1.0,
        );
        let mut extra = (*components::get(held.extra)).clone();
        extra.lodestone = Some(Lodestone {
            target: Some((self.active_dim().key().to_owned(), u.pos)),
            tracked: true,
        });
        let tied = Stack {
            count: 1,
            extra: components::intern(extra),
            ..held
        };
        let before = state.inv.slots.to_vec();
        self.fill_hand(uuid, &mut state.inv, slot, tied, (mode == 1, false));
        self.send_changed_slots(conn, &mut state.inv, &before)
            .await?;
        self.advancement_item_used_on_block(uuid, "minecraft:compass", &on.clicked, u.pos);
        self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
        conn.send(&play::block_changed_ack(
            self.ids.block_changed_ack,
            u.sequence,
        ))
        .await?;
        Ok(Flow::Done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Таблицы `CauldronInteractions.EMPTY/WATER/LAVA/POWDER_SNOW`.
    #[test]
    fn cauldron_answers_match_vanilla_tables() {
        let plain = |item| Held {
            item,
            ..Held::default()
        };
        let water = Held {
            water_bottle: true,
            ..plain("minecraft:potion")
        };
        for cauldron in ["", "water_", "lava_", "powder_snow_"] {
            let cauldron = format!("minecraft:{cauldron}cauldron");
            // Полное ведро выливается в любой котёл.
            for bucket in ["water", "lava", "powder_snow"] {
                let item: &str = format!("minecraft:{bucket}_bucket").leak();
                let got = act(&cauldron, 1, plain(item));
                let name = format!("minecraft:{bucket}_cauldron");
                assert!(
                    matches!(got, Some(Act::Pour(to, _, dry)) if to == name && dry == (bucket != "water")),
                    "{cauldron} {bucket}: {got:?}"
                );
            }
        }
        let scoop = |cauldron, level| act(cauldron, level, plain("minecraft:bucket")).is_some();
        assert!(!scoop("minecraft:cauldron", 0));
        assert!(!scoop("minecraft:water_cauldron", 2));
        assert!(scoop("minecraft:water_cauldron", 3));
        assert!(!scoop("minecraft:powder_snow_cauldron", 1));
        assert!(scoop("minecraft:powder_snow_cauldron", 3));
        assert!(scoop("minecraft:lava_cauldron", 0));

        assert_eq!(act("minecraft:cauldron", 0, water), Some(Act::Bottle));
        assert_eq!(act("minecraft:water_cauldron", 2, water), Some(Act::Bottle));
        assert_eq!(act("minecraft:water_cauldron", 3, water), None);
        assert_eq!(act("minecraft:lava_cauldron", 0, water), None);
        assert_eq!(
            act("minecraft:cauldron", 0, plain("minecraft:potion")),
            None,
            "зелье — не вода"
        );
        let bottle = plain("minecraft:glass_bottle");
        assert_eq!(act("minecraft:water_cauldron", 1, bottle), Some(Act::Draw));
        assert_eq!(act("minecraft:powder_snow_cauldron", 3, bottle), None);

        let helmet = Held {
            dyed: true,
            washable: true,
            ..plain("minecraft:leather_helmet")
        };
        assert_eq!(
            act("minecraft:water_cauldron", 1, helmet),
            Some(Act::WashDye)
        );
        assert_eq!(act("minecraft:cauldron", 0, helmet), None);
        let clean = Held {
            dyed: false,
            ..helmet
        };
        assert_eq!(act("minecraft:water_cauldron", 1, clean), None);
        let banner = Held {
            patterns: true,
            ..plain("minecraft:white_banner")
        };
        assert_eq!(
            act("minecraft:water_cauldron", 1, banner),
            Some(Act::WashBanner)
        );
        assert_eq!(
            act(
                "minecraft:water_cauldron",
                1,
                plain("minecraft:white_banner")
            ),
            None
        );
        let of = |item| act("minecraft:water_cauldron", 1, plain(item));
        assert_eq!(of("minecraft:red_shulker_box"), Some(Act::WashShulker));
        assert_eq!(
            of("minecraft:shulker_box"),
            None,
            "без цвета нечего смывать"
        );
    }
}
