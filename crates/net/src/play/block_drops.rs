//! Добыча из блоков и таблиц.

use super::*;

/// Таблица требует сломавшую сущность (`entity_properties` с `this`): без
/// опоры или командой цветок хоруса пропадает.
pub(super) fn needs_breaker(block: &str) -> bool {
    block == "minecraft:chorus_flower"
}

#[own_unit]
impl PlayPlan {
    /// `Items` из NBT блок-сущности: слоты 0..`size`, только занятые.
    pub(super) fn items_from_nbt(&self, nbt: &Compound, size: usize) -> Vec<Slot> {
        let mut slots = vec![None; size];
        for t in nbt.get("Items").and_then(Tag::as_list).unwrap_or(&[]) {
            let Some(c) = t.as_compound() else { continue };
            let slot = c.get("Slot").and_then(Tag::as_i64).unwrap_or(-1);
            if slot < 0 {
                continue;
            }
            if let Some(dst) = slots.get_mut(slot as usize) {
                *dst = crate::stack_nbt::from_nbt(c, |n| self.item_id(n));
            }
        }
        slots
    }

    /// `ShulkerBoxBlock.getDrops` + `copy_components`: содержимое шалкера
    /// возвращается в предмет, а не высыпается отдельными стопками.
    pub(super) fn dress_container_loot(
        &self,
        be: Option<&BlockEntity>,
        block: &str,
        loot: Vec<Stack>,
    ) -> Vec<Stack> {
        if !block.ends_with("shulker_box") {
            return loot;
        }
        let Some(be) = be else {
            return loot;
        };
        let slots = self.items_from_nbt(&be.nbt, 27);
        let name = be
            .nbt
            .get("CustomName")
            .map(|t| crate::stack_nbt::tag_to_json(t).to_string());
        // `copy_components` шалкера: `custom_name`, `container`, `lock`,
        // `container_loot` (см. `loot_table/blocks/shulker_box.json`).
        let lock = be
            .nbt
            .get("lock")
            .map(crate::play::commands::snbt::format_tag);
        let container_loot = be.nbt.get("LootTable").and_then(Tag::as_str).map(|table| {
            let mut c = Compound::from([("loot_table".into(), Tag::String(table.to_owned()))]);
            if let Some(seed) = be.nbt.get("LootTableSeed").and_then(Tag::as_i64)
                && seed != 0
            {
                c.insert("seed".into(), Tag::Long(seed));
            }
            crate::play::commands::snbt::format_tag(&Tag::Compound(c))
        });
        if slots.iter().all(Option::is_none)
            && name.is_none()
            && lock.is_none()
            && container_loot.is_none()
        {
            return loot;
        }
        let extra = chunkwake_protocol::components::intern(chunkwake_protocol::components::Extra {
            container: slots,
            custom_name: name,
            lock,
            container_loot,
            ..Default::default()
        });
        loot.into_iter()
            .map(|mut s| {
                if self.item_name(s.item).ends_with("shulker_box") {
                    s.extra = extra;
                }
                s
            })
            .collect()
    }

    /// `skip_existing`: отметить структуру, уже выданную на карте.
    pub(super) fn claim_map_structure(&self, pos: [i32; 3]) {
        self.map_claims
            .lock()
            .unwrap()
            .insert((self.active_dim(), pos));
    }

    /// Позиции структур этого измерения, уже отмеченные на картах.
    pub(super) fn claimed_structures(&self) -> HashSet<[i32; 3]> {
        let dim = self.active_dim();
        self.map_claims
            .lock()
            .unwrap()
            .iter()
            .filter(|(d, _)| *d == dim)
            .map(|(_, pos)| *pos)
            .collect()
    }

    /// `ChunkGenerator.findNearestMapStructure`: радиус `search_radius` чанков
    /// по квадрату вокруг чанка точки (`SectionPos.blockToSectionCoord`).
    pub(super) fn map_structure_in_search_radius(
        origin: [i32; 3],
        pos: [i32; 3],
        search_radius: i32,
    ) -> bool {
        if search_radius < 0 {
            return false;
        }
        let dx = (pos[0].div_euclid(16) - origin[0].div_euclid(16)).abs();
        let dz = (pos[2].div_euclid(16) - origin[2].div_euclid(16)).abs();
        dx.max(dz) <= search_radius
    }

    /// `ExplorationMapFunction`: `claimStructureAt` при `skip_existing_chunks`
    /// и поиск ближайшей структуры тега в радиусе `search_radius` чанков без
    /// уже отмеченных на картах. Позицию вызывающий отмечает сам после
    /// успешного создания карты.
    pub(super) fn exploration_map_structure(
        &self,
        destination: &str,
        origin: [i32; 3],
        search_radius: i32,
        skip_existing: bool,
    ) -> Option<[i32; 3]> {
        let mut excluded = if skip_existing {
            self.claimed_structures()
        } else {
            HashSet::new()
        };
        // `ExplorationMapFunction.claimStructureAt`: структура, в которой лежит
        // сундук/житель, тоже помечается (если у неё есть ссылка), иначе карта
        // может повести в неё же.
        if skip_existing && let Some(claimed) = self.structure_start_at(destination, origin) {
            excluded.insert(claimed);
            self.claim_map_structure(claimed);
        }
        let pos = self.locate_structure_excluding(destination, origin, &excluded)?;
        if !Self::map_structure_in_search_radius(origin, pos, search_radius) {
            return None;
        }
        Some(pos)
    }

    /// `ExplorationMapFunction.run`: карта к ближайшей структуре тега и значок
    /// `+`. `None` — структура не найдена (у лут-функции `on_fail: discard`).
    pub(super) fn loot_extra(
        &self,
        drop: &crate::loot::LootDrop,
        origin: Option<[i32; 3]>,
    ) -> Option<u32> {
        let Some(spec) = &drop.exploration else {
            return Some(0);
        };
        let origin = origin?;
        let pos = self.exploration_map_structure(
            &spec.destination,
            origin,
            spec.search_radius,
            spec.skip_existing,
        )?;
        let decoration = *self.survival.map_decorations.get(&spec.decoration)?;
        let map_id = self.create_map(pos[0], pos[2], spec.zoom, true, true);
        self.add_map_target(map_id, decoration, pos[0], pos[2], "+");
        self.claim_map_structure(pos);
        Some(chunkwake_protocol::components::intern(
            chunkwake_protocol::components::Extra {
                map_id: Some(map_id),
                ..Default::default()
            },
        ))
    }

    /// Предмет входит в тег (`minecraft:…`, без `#`).
    pub(crate) fn item_tagged(&self, item: i32, tag: &str) -> bool {
        self.survival
            .item_tags
            .get(tag)
            .is_some_and(|t| t.contains(self.item_name(item)))
    }

    /// Стопки одной записи добычи: больше предела — несколько
    /// (`LootTable.createStackSplitter`), карта сокровищ — готовая.
    pub(crate) fn drop_stacks(
        &self,
        drop: &crate::loot::LootDrop,
        origin: Option<[i32; 3]>,
    ) -> Vec<Stack> {
        let Some(item) = self.item_id(&drop.name) else {
            return Vec::new();
        };
        let Some(map) = self.loot_extra(drop, origin) else {
            return Vec::new();
        };
        let extra = commands::loot_cmd::combine_extra(drop.extra, map);
        let limit = self.max_stack(item).max(1);
        let mut left = drop.count;
        let mut out = Vec::new();
        while left > 0 {
            let mut stack = Stack::new(item, left.min(limit));
            stack.damage = drop.damage;
            stack.extra = extra;
            left -= stack.count;
            out.push(stack);
        }
        out
    }

    /// Дроп блока `state`, сломанного предметом `held`, по таблице лута.
    /// `be` — NBT блок-сущности до удаления: `copy_components` читает имя.
    pub(super) fn block_loot(&self, state: u32, held: Slot, be: Option<&Compound>) -> Vec<Stack> {
        self.block_loot_at(state, held, be, None, false)
    }

    /// [`Self::block_loot`] с местом для `location_check`. `paired` — вторая
    /// половина высокого растения стояла до слома, хотя мир её уже снял.
    pub(super) fn block_loot_at(
        &self,
        state: u32,
        held: Slot,
        be: Option<&Compound>,
        at: Option<[i32; 3]>,
        paired: bool,
    ) -> Vec<Stack> {
        if !self.rule_flag("block_drops") {
            return Vec::new();
        }
        let Some(block) = self.survival.placement.name(state) else {
            return Vec::new();
        };
        // Слой снега без опоры исчезает: таблица требует того, кто ломал.
        if block == "minecraft:snow" && held.is_none() {
            return Vec::new();
        }
        // `minecraft:sherds`: треснувшая ваза роняет стороны, а не себя.
        // Таблица зовёт `dynamic`, которого ролл не раскрывает.
        if block == "minecraft:decorated_pot"
            && self.survival.placement.prop(state, "cracked") == Some("true")
        {
            return self.pot_sherd_drops(be);
        }
        let prop = |k: &str| self.survival.placement.prop(state, k).map(str::to_owned);
        let level = |n: &str| {
            held.map_or(0, |s| {
                chunkwake_protocol::components::stack_level(s.extra, n)
            })
        };
        let mut table = format!(
            "minecraft:blocks/{}",
            block.strip_prefix("minecraft:").unwrap_or(block)
        );
        // `Blocks.wallVariant`: у настенного вида таблица стоячего.
        if block.contains("wall_") && self.survival.loot.table(&table).is_none() {
            table = table.replacen("wall_", "", 1);
        }
        let ctx = crate::loot::Ctx {
            prop: &prop,
            table: &table,
            block,
            tool: held.map(|s| self.item_name(s.item)),
            level: &level,
            entity: None,
            killed_by_player: true,
            smelt: &|_| None,
            tagged: &|tag| held.is_some_and(|s| self.item_tagged(s.item, tag)),
            location: &|c| {
                paired || at.is_some_and(|at| commands::loot_eval::location_holds(self, at, c))
            },
        };
        let tables = std::sync::Arc::clone(&self.survival.loot);
        crate::loot::roll_with(
            &tables,
            &ctx,
            &mut rand::thread_rng(),
            &mut |function, name, count, damage, extra| {
                commands::loot_cmd::apply_block_drop(
                    self,
                    function,
                    name,
                    count,
                    damage,
                    extra,
                    Some(state),
                    be,
                )
            },
        )
        .into_iter()
        .flat_map(|drop| self.drop_stacks(&drop, None))
        .collect()
    }

    /// Инструмент, который разбивает вазу на стороны (`BREAKS_DECORATED_POTS`),
    /// если на нём нет шёлка (`PREVENTS_DECORATED_POT_SHATTERING`).
    pub(super) fn pot_tool_shatters(&self, held: Slot) -> bool {
        let Some(stack) = held else {
            return false;
        };
        let name = self.item_name(stack.item);
        let breaks = self
            .survival
            .item_tags
            .get("minecraft:breaks_decorated_pots")
            .is_some_and(|set| set.contains(name));
        breaks
            && chunkwake_protocol::components::stack_level(stack.extra, "minecraft:silk_touch") == 0
    }

    pub(super) fn cracked_pot(&self, state: u32) -> u32 {
        self.survival
            .placement
            .with_prop(state, "cracked", "true")
            .unwrap_or(state)
    }

    /// Стороны треснувшей вазы: left, back, front, right. Пустая не падает.
    pub(super) fn pot_sherd_drops(&self, be: Option<&Compound>) -> Vec<Stack> {
        let Some(tag) = be.and_then(|nbt| nbt.get("sherds")) else {
            return Vec::new();
        };
        let Some(sides) = crate::stack_nbt::sherds_from_tag(tag, |name| self.item_id(name)) else {
            return Vec::new();
        };
        Self::sherd_stacks(sides)
    }

    /// `DecoratedPotBlock.getDrops`: left, back, front, right.
    pub(super) fn sherd_stacks(sides: [Option<i32>; 4]) -> Vec<Stack> {
        [sides[1], sides[0], sides[3], sides[2]]
            .into_iter()
            .flatten()
            .map(|item| Stack::new(item, 1))
            .collect()
    }

    /// `minecraft:pot_decorations`: back, left, right, front.
    pub(super) fn pot_decorations_extra(&self, sides: [Option<i32>; 4]) -> u32 {
        if sides.iter().all(Option::is_none) {
            return 0;
        }
        chunkwake_protocol::components::intern(chunkwake_protocol::components::Extra {
            pot_decorations: Some(sides),
            ..Default::default()
        })
    }

    /// Таблица с функциями предмета (`enchant_randomly`, `set_damage`, …).
    /// Смерть моба этот вызов не задаёт: там остаётся `loot::roll`.
    pub(super) fn roll_with_modifiers<R: rand::Rng>(
        &self,
        ctx: &crate::loot::Ctx<'_>,
        state: Option<u32>,
        nbt: Option<&Compound>,
        rng: &mut R,
    ) -> Vec<crate::loot::LootDrop> {
        crate::loot::roll_with(
            &self.survival.loot,
            ctx,
            rng,
            &mut |function, name, count, damage, extra| {
                commands::loot_cmd::apply_block_drop(
                    self, function, name, count, damage, extra, state, nbt,
                )
            },
        )
    }

    /// Добыча таблицы сундуков в точке; `seed` 0 — случайная.
    pub(crate) fn table_loot(
        &self,
        table: &str,
        pos: Option<[i32; 3]>,
        nbt: Option<&Compound>,
        seed: i64,
    ) -> Vec<Stack> {
        let ctx = crate::loot::Ctx {
            prop: &|_| None,
            table,
            block: "",
            tool: None,
            level: &|_| 0,
            entity: None,
            killed_by_player: false,
            smelt: &|_| None,
            tagged: &|_| false,
            location: &|c| pos.is_some_and(|at| commands::loot_eval::location_holds(self, at, c)),
        };
        let state = pos.and_then(|p| self.block(p));
        let drops = if seed != 0 {
            use rand::SeedableRng;
            let mut rng = rand::rngs::StdRng::seed_from_u64(seed as u64);
            self.roll_with_modifiers(&ctx, state, nbt, &mut rng)
        } else {
            self.roll_with_modifiers(&ctx, state, nbt, &mut rand::thread_rng())
        };
        let mut loot = Vec::new();
        for drop in drops {
            for stack in self.drop_stacks(&drop, pos) {
                loot.push(stack);
            }
        }
        loot
    }
}
