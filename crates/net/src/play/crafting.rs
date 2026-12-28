//! Верстак, ткацкий станок, камнерез.

use super::*;

pub(super) fn add_banner_pattern(banner: Stack, pattern: i32, color: i32) -> Slot {
    let mut extra = (*chunkwake_protocol::components::get(banner.extra)).clone();
    if extra.banner_patterns.len() >= 6 {
        return None;
    }
    extra.banner_patterns.push((pattern, color));
    Some(Stack {
        count: 1,
        extra: chunkwake_protocol::components::intern(extra),
        ..banner
    })
}

/// `ClientboundUpdateRecipesPacket`: пустые наборы свойств, затем рецепты камнереза.
pub(super) fn encode_stonecutter_recipes(id: i32, recipes: &[(Vec<i32>, Stack)]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(0).var_int(recipes.len() as i32);
    for (items, result) in recipes {
        // Ingredient.CONTENTS_STREAM_CODEC: прямой HolderSet, размер + 1.
        w.var_int(items.len() as i32 + 1);
        for item in items {
            w.var_int(*item);
        }
        // SelectableRecipe.optionDisplay = ItemStackSlotDisplay (тип 5).
        w.var_int(5);
        chunkwake_protocol::inventory::write_stack_template(&mut w, result);
    }
    w.buf
}

#[own_unit]
impl PlayPlan {
    /// `limited_crafting`: игрок крафтит только открытый рецепт. Крафтер — всегда.
    pub(super) fn craft_allowed(&self, player: Option<Uuid>, id: &str) -> bool {
        let Some(uuid) = player else {
            return true;
        };
        // `RecipeCraftingHolder.setRecipeUsed`: особым рецептам книга не нужна.
        !self.vars.flag("limited_crafting")
            || self.recipe_known(uuid, id)
            || self
                .survival
                .recipe_book
                .entry(id)
                .is_none_or(|entry| entry.hidden)
    }

    /// Результат крафта для сетки `size × size`.
    ///
    /// `player` — игрок у верстака. `None` у крафтера: `limited_crafting` его не касается.
    /// Количество, урон, узоры, поколение и проклятия одной клетки сетки.
    pub(super) fn craft_facts(&self, stack: Stack) -> recipe_book::CraftFacts {
        let extra = chunkwake_protocol::components::get(stack.extra);
        let generation = extra
            .book
            .as_ref()
            .filter(|book| book.written)
            .map(|book| book.generation);
        let map_scale = extra
            .map_id
            .and_then(|id| self.map_info(id).map(|(scale, _)| scale));
        let curses = extra
            .enchantments
            .iter()
            .copied()
            .filter(|(id, _)| {
                chunkwake_protocol::components::enchantment_name(*id)
                    .is_some_and(|name| name.ends_with("_curse"))
            })
            .collect();
        recipe_book::CraftFacts {
            count: stack.count,
            damage: stack.damage,
            max_damage: self.stack_max_damage(&stack),
            patterns: extra.banner_patterns.len(),
            generation,
            map_scale,
            curses,
        }
    }

    /// Слот знамени или книги, который этот особый рецепт не тратит.
    pub(super) fn craft_keep_slot(&self, grid: &[Slot], size: usize) -> Option<usize> {
        let ids: Vec<Option<i32>> = grid.iter().map(|s| s.map(|s| s.item)).collect();
        let explosions: Vec<Option<chunkwake_protocol::components::Explosion>> = grid
            .iter()
            .map(|slot| {
                slot.and_then(|stack| {
                    chunkwake_protocol::components::get(stack.extra)
                        .explosion
                        .clone()
                })
            })
            .collect();
        let facts: Vec<Option<recipe_book::CraftFacts>> = grid
            .iter()
            .map(|slot| slot.map(|stack| self.craft_facts(stack)))
            .collect();
        self.survival
            .recipe_book
            .special_craft(&ids, size, &explosions, &facts)
            .and_then(|(_, result)| result.keep_slot)
    }

    pub(super) fn craft_result(&self, grid: &[Slot], size: usize, player: Option<Uuid>) -> Slot {
        self.craft_with_id(grid, size, player).map(|(_, out)| out)
    }

    /// Имя сработавшего рецепта и результат.
    pub(super) fn craft_with_id(
        &self,
        grid: &[Slot],
        size: usize,
        player: Option<Uuid>,
    ) -> Option<(String, Stack)> {
        // `RecipeMap.getRecipesFor`: из подошедших берётся первый по имени, и
        // `firework_rocket` опережает `firework_rocket_simple`.
        let plain = self.find_craft(grid, size);
        let special = match &plain {
            Some((id, _)) if id != "minecraft:firework_rocket_simple" => None,
            _ => self.special_craft(grid, size, player),
        };
        if special.is_some() {
            return special;
        }
        plain.filter(|(id, _)| self.craft_allowed(player, id))
    }

    /// Особый рецепт: ракеты, окраска, копии книг, починка.
    fn special_craft(
        &self,
        grid: &[Slot],
        size: usize,
        player: Option<Uuid>,
    ) -> Option<(String, Stack)> {
        let ids: Vec<Option<i32>> = grid.iter().map(|s| s.map(|s| s.item)).collect();
        let explosions: Vec<Option<chunkwake_protocol::components::Explosion>> = grid
            .iter()
            .map(|slot| {
                slot.and_then(|stack| {
                    chunkwake_protocol::components::get(stack.extra)
                        .explosion
                        .clone()
                })
            })
            .collect();
        let facts: Vec<Option<recipe_book::CraftFacts>> = grid
            .iter()
            .map(|slot| slot.map(|stack| self.craft_facts(stack)))
            .collect();
        let (recipe_id, special) =
            self.survival
                .recipe_book
                .special_craft(&ids, size, &explosions, &facts)?;
        if !self.recipe_kept(recipe_id) || !self.craft_allowed(player, recipe_id) {
            return None;
        }
        let base = special
            .copy_from
            .and_then(|i| grid.get(i).copied().flatten());
        let mut extra = base.map_or(0, |b| b.extra);
        if let Some(slot) = special.banner_slot
            && let Some(target) = base
            && let Some(banner) = grid.get(slot).copied().flatten()
        {
            let mut e = (*chunkwake_protocol::components::get(target.extra)).clone();
            // `ShieldDecorationRecipe.matches`: у щита ещё нет узоров.
            if !e.banner_patterns.is_empty() {
                return None;
            }
            e.banner_patterns = chunkwake_protocol::components::get(banner.extra)
                .banner_patterns
                .clone();
            e.base_color = banners::banner_color(self.item_name(banner.item)).map(i32::from);
            extra = chunkwake_protocol::components::intern(e);
        }
        if let Some(slot) = special.dye_slot
            && let Some(dye) = grid.get(slot).copied().flatten()
            && let Some(rgb) = dye_color(self.item_name(dye.item))
        {
            let mut e = (*chunkwake_protocol::components::get(extra)).clone();
            e.dyed_color = Some(rgb);
            extra = chunkwake_protocol::components::intern(e);
        }
        if let Some(slot) = special.potion_slot
            && let Some(source) = grid.get(slot).copied().flatten()
        {
            let from = chunkwake_protocol::components::get(source.extra);
            let mut e = (*chunkwake_protocol::components::get(extra)).clone();
            if crate::potions::copy_contents(&from, &mut e, self.survival.potion_component) {
                extra = chunkwake_protocol::components::intern(e);
            }
        }
        if let Some(product) = special.firework {
            let mut e = (*chunkwake_protocol::components::get(extra)).clone();
            match product {
                recipe_book::FireworkProduct::Star(explosion) => e.explosion = Some(explosion),
                recipe_book::FireworkProduct::Rocket(fireworks) => e.fireworks = Some(fireworks),
            }
            extra = chunkwake_protocol::components::intern(e);
        }
        if special.book_copy {
            let mut e = (*chunkwake_protocol::components::get(extra)).clone();
            if let Some(book) = e.book.as_mut() {
                book.generation = book.generation.saturating_add(1);
                book.resolved = true;
            }
            extra = chunkwake_protocol::components::intern(e);
        }
        if special.map_scale {
            let mut e = (*chunkwake_protocol::components::get(extra)).clone();
            e.map_post_processing = Some(1);
            extra = chunkwake_protocol::components::intern(e);
        }
        let mut damage = base.map_or(0, |b| b.damage);
        if let Some(repair) = special.repair {
            let e = chunkwake_protocol::components::Extra {
                enchantments: repair.curses,
                ..chunkwake_protocol::components::Extra::default()
            };
            extra = chunkwake_protocol::components::intern(e);
            damage = repair.damage;
        }
        let out = Stack {
            item: special.item,
            count: special.count,
            damage,
            extra,
        };
        Some((recipe_id.to_owned(), out))
    }

    pub(super) fn stone_result(&self, input: Slot, selected: Option<usize>) -> Slot {
        self.stone_choices(&input?).get(selected?).copied()
    }

    pub(super) fn loom_options(&self, pattern: Slot) -> &[i32] {
        match pattern {
            None => &self.survival.loom_basic,
            Some(s) => self
                .survival
                .loom_special
                .get(&s.item)
                .map_or(&[], Vec::as_slice),
        }
    }

    pub(super) fn loom_color(&self, dye: Slot) -> Option<i32> {
        let name = self
            .item_name(dye?.item)
            .strip_prefix("minecraft:")?
            .strip_suffix("_dye")?;
        Some(
            chunkwake_protocol::components::DYE_COLORS
                .iter()
                .position(|&n| n == name)? as i32,
        )
    }

    pub(super) fn loom_result(&self, slots: &[Slot], selected: Option<usize>) -> Slot {
        let banner = slots[0]?;
        if !self.item_name(banner.item).ends_with("_banner") {
            return None;
        }
        let color = self.loom_color(slots[1])?;
        let pattern = *self.loom_options(slots[2]).get(selected?)?;
        add_banner_pattern(banner, pattern, color)
    }

    /// `ClientboundUpdateRecipesPacket`: пустые наборы свойств, затем рецепты камнереза.
    /// `Ingredient` и `TagSlotDisplay` передают развернутый набор item ID.
    pub(super) fn stonecutter_recipes_packet(&self) -> Vec<u8> {
        encode_stonecutter_recipes(self.ids.update_recipes, &self.stone_list())
    }

    /// Остаток предмета после крафта (`Item.craftRemainder` в `Items`).
    pub(super) fn craft_remainder(&self, item: i32) -> Slot {
        let rest = match self.item_name(item) {
            "minecraft:water_bucket" | "minecraft:lava_bucket" | "minecraft:milk_bucket" => {
                "minecraft:bucket"
            }
            "minecraft:honey_bottle" | "minecraft:dragon_breath" => "minecraft:glass_bottle",
            _ => return None,
        };
        Some(Stack {
            item: self.item_id(rest)?,
            count: 1,
            damage: 0,
            extra: 0,
        })
    }
}
