//! Ломка блоков и инструмент.

use super::*;

/// Измерение и чанк, для которого считают структуры.
type WarmKey = (Dimension, (i32, i32));

/// Состояние фонового поиска структур: готовые и считаемые чанки миров.
#[derive(Default)]
pub(super) struct StructureWarm {
    ready: FastSet<WarmKey>,
    pending: FastSet<WarmKey>,
    /// Что посчитать: последний вопрос — первым.
    queue: Vec<(WarmKey, StructuresAtFn)>,
    /// Фоновый поток разбирает очередь.
    running: bool,
}

/// `BrushItem`: непрерывное использование щётки по блоку.
pub(super) struct BrushUse {
    pub(super) slot: usize,
    pub(super) pos: [i32; 3],
    pub(super) ticks: u32,
    pub(super) hits: u8,
}

/// Один мазок: новое число попаданий, `dusted` 0–3 и завершён ли блок.
pub(super) fn brush_progress(hits: u8) -> (u8, u8, bool) {
    let hits = hits.saturating_add(1);
    (hits, (hits / 3).min(3), hits >= 10)
}

/// Результат одного «мазка» (`BrushableBlockEntity.brush`).
pub(super) enum BrushHit {
    /// Блок не brushable.
    Miss,
    /// Промежуточное состояние: новый state, число попаданий и звук.
    Progress(u32, u8, &'static str),
    /// Десятое попадание: новый блок, дроп и звук.
    Done(u32, Vec<Stack>, &'static str),
}

/// Что прервало падение игрока на пути одного пакета.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct FallBreaks {
    /// Лестница, лианы, паутина, рыхлый снег, мёд: высота считается заново.
    pub reset: bool,
    /// Вода гасит падение целиком, лава — вдвое (`getFallDistanceMultiplier`).
    pub water: bool,
    pub lava: bool,
}

#[own_unit]
impl PlayPlan {
    pub(super) fn tool(&self, held: Slot) -> Option<chunkwake_data::tools::Tool> {
        let stack = held?;
        if let Some(spec) = chunkwake_protocol::components::get(stack.extra)
            .tool
            .as_ref()
        {
            return Some(resolved_tool(
                spec,
                |tag| self.survival.block_tags.get(tag).cloned(),
                chunkwake_protocol::components::block_protocol_name,
            ));
        }
        self.survival
            .tools
            .get(stack.item as usize)
            .and_then(|tool| tool.clone())
    }

    /// Правый клик: `Equippable.swapWithEquipmentSlot`. `false` — клик не про предмет.
    pub(super) fn equip_from_hand(
        &self,
        uuid: Uuid,
        inv: &mut survival::Inventory,
        hand: usize,
        mainhand: usize,
        creative: bool,
    ) -> EquipAttempt {
        let Some(held) = inv.slots[hand] else {
            return EquipAttempt::Pass;
        };
        let stored = chunkwake_protocol::components::get(held.extra);
        let slot_name = if let Some(eq) = stored.equippable.as_ref() {
            if !eq.swappable {
                return EquipAttempt::Pass;
            }
            let Some(name) = chunkwake_protocol::components::equipment_slot_name(eq.slot) else {
                return EquipAttempt::Pass;
            };
            name
        } else if let Some(name) = self
            .survival
            .items
            .get(held.item as usize)
            .and_then(|info| info.equip)
            .filter(|_| {
                // `swappable: false` у предмета по умолчанию.
                let item = self.item_name(held.item);
                !matches!(item, "minecraft:carved_pumpkin" | "minecraft:shield")
                    && !item.ends_with("_head")
                    && !item.ends_with("_skull")
            })
        {
            name
        } else {
            return EquipAttempt::Pass;
        };
        let sound = self.equip_sound(held.item, held.extra);
        let Some(dest) = player_equip_index(slot_name, mainhand) else {
            return EquipAttempt::Pass;
        };
        let worn = inv.slots[dest];
        let binding = worn.is_some_and(|stack| {
            chunkwake_protocol::components::stack_level(stack.extra, "minecraft:binding_curse") > 0
        });
        match equip_swap_plan(held, worn, creative, binding) {
            EquipPlan::Fail => EquipAttempt::Fail,
            EquipPlan::Swap {
                hand: next_hand,
                dest: next_dest,
                give_back,
            } => {
                // `PlayerSwapWithEquipmentSlotEvent`: отмена — клиенту прежние слоты.
                let cancelled = self
                    .sync_player_event(Event::SwapEquipment, uuid, || {
                        format!(
                            "{}\n{}\n{}",
                            equipment_slot_bukkit(slot_name),
                            self.slot_line(Some(held)),
                            self.slot_line(worn)
                        )
                    })
                    .is_some_and(|r| r == "c");
                if cancelled {
                    return EquipAttempt::Cancelled(vec![hand, dest]);
                }
                inv.slots[hand] = next_hand;
                inv.slots[dest] = Some(next_dest);
                let mut dropped = None;
                let mut full = false;
                if let Some(back) = give_back {
                    full = true;
                    dropped = inv.add_stack(back, self.max_stack(back.item));
                }
                let mut slots = vec![hand, dest];
                slots.sort_unstable();
                slots.dedup();
                EquipAttempt::Done {
                    sound,
                    network: equipment_network(dest),
                    dest,
                    slots,
                    full,
                    dropped,
                }
            }
        }
    }

    /// `Item.canDestroyBlock`: в креативе не ломает предмет, чей `tool` —
    /// свой или из описания (мечи, трезубец, булава) — это запрещает.
    pub(super) fn creative_can_break(&self, held: Slot) -> bool {
        self.tool(held).is_none_or(|tool| tool.creative)
    }

    pub(super) fn spawn_blocked(&self, uuid: Uuid, pos: [i32; 3]) -> bool {
        let radius = self.spawn_protection.load(Ordering::Relaxed);
        radius > 0 && self.op_level(uuid) == 0 && in_spawn(self.spawn, radius, pos)
    }

    pub(super) fn standing_in_water(&self, feet: [f64; 3]) -> bool {
        let p = [
            feet[0].floor() as i32,
            feet[1].floor() as i32,
            feet[2].floor() as i32,
        ];
        self.block(p).is_some_and(|s| {
            let n = self.state_name(s);
            n == "minecraft:water"
                || n == "minecraft:bubble_column"
                || self.survival.placement.prop(s, "waterlogged") == Some("true")
        })
    }

    /// `Entity.checkInsideBlocks` → `ServerPlayer.onInsideBlock`: блоки,
    /// пересекающиеся с хитбоксом игрока (0.6 × 1.8).
    pub(super) fn enter_block_stats(&self, uuid: Uuid, feet: [f64; 3]) {
        let (x0, x1) = (
            (feet[0] - 0.3).floor() as i32,
            (feet[0] + 0.3).floor() as i32,
        );
        let (y0, y1) = (feet[1].floor() as i32, (feet[1] + 1.8).floor() as i32);
        let (z0, z1) = (
            (feet[2] - 0.3).floor() as i32,
            (feet[2] + 0.3).floor() as i32,
        );
        let mut seen: Vec<String> = Vec::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    let Some(state) = self.block([x, y, z]) else {
                        continue;
                    };
                    let name = self.state_name(state);
                    // Воздух ничего не даёт, а называть его каждый шаг дорого.
                    if name.ends_with("air") || seen.iter().any(|s| s == name) {
                        continue;
                    }
                    seen.push(name.to_owned());
                    self.advancement_enter_block(uuid, name);
                }
            }
        }
    }

    /// `EffectsChangedTrigger`: активные эффекты игрока по имени и уровню.
    pub(super) fn effects_changed(&self, uuid: Uuid, v: &Vitals, source: Option<&str>) {
        let active: Vec<(&str, i32)> = v
            .effects
            .iter()
            .filter_map(|e| self.effect_name(e.id).map(|n| (n, i32::from(e.amplifier))))
            .collect();
        self.advancement_effects_changed(uuid, &active, source);
    }

    /// `ServerPlayer.tick` → `CriteriaTriggers.LOCATION`: раз в
    /// 20 тиков (`tickCount % 20`), у каждого игрока в свой тик.
    pub(super) fn tick_player_triggers(&self) {
        let now = self.server_ticks.load(Ordering::Relaxed);
        let players: Vec<(Uuid, [f64; 3], Dimension, bool)> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.collects && (now + p.entity_id as u64).is_multiple_of(20))
            .map(|p| (p.entry.uuid, p.pos, p.dimension, p.on_ground))
            .collect();
        for (uuid, pos, dim, on_ground) in players {
            with_dim(dim, || {
                let feet = [
                    pos[0].floor() as i32,
                    pos[1].floor() as i32,
                    pos[2].floor() as i32,
                ];
                let Some(biome) = self.biome_name_at(feet) else {
                    return;
                };
                // `SteppingOnPredicate`: только на земле, блок под ногами берётся
                // со смещением 0.2 (как `getOnPosLegacy`), иначе половинные
                // блоки (порошковый снег) дают соседний по y блок.
                let on = [feet[0], (pos[1] - 0.2).floor() as i32, feet[2]];
                let on_block = on_ground.then(|| self.block_name_at(on)).flatten();
                let live = self.live.lock().unwrap().get(&uuid).cloned();
                let (slots, selected) = match &live {
                    Some(live) => (&live.slots[..], live.selected),
                    None => (&[][..], 0),
                };
                let names = std::cell::OnceCell::new();
                let inside = |name: &str| {
                    names
                        .get_or_init(|| {
                            self.structures_at_fn()
                                .filter(|f| self.structures_warm(f, feet))
                                .map_or_else(HashSet::new, |f| f(feet))
                        })
                        .contains(name)
                };
                self.advancement_location(
                    uuid,
                    pos,
                    &biome,
                    on_block.as_deref(),
                    slots,
                    selected,
                    &inside,
                );
            });
        }
    }

    /// Готов ли ответ `StructuresAtFn` для чанка точки. Раскладка соседних
    /// структур и первая загрузка их шаблонов стоят до секунд, поэтому их
    /// считает фоновый поток, а спросивший (триггер `location`, появление
    /// мобов) приходит в другой раз. Поток один и живёт, пока есть очередь.
    pub(super) fn structures_warm(&self, at: &StructuresAtFn, pos: [i32; 3]) -> bool {
        const REMEMBER: usize = 16_384;
        let key = (self.active_dim(), (pos[0] >> 4, pos[2] >> 4));
        {
            let mut warm = self.structure_warm.lock().unwrap();
            if warm.ready.contains(&key) {
                return true;
            }
            if !warm.pending.insert(key) {
                return false;
            }
            warm.queue.push((key, at.clone()));
            if std::mem::replace(&mut warm.running, true) {
                return false;
            }
        }
        let warm = self.structure_warm.clone();
        let started = std::thread::Builder::new()
            .name("structures".into())
            .spawn(move || {
                super::background_priority();
                loop {
                    let next = {
                        let mut warm = warm.lock().unwrap();
                        let next = warm.queue.pop();
                        warm.running = next.is_some();
                        next
                    };
                    let Some((key, at)) = next else { return };
                    // Пачка мобов отходит от своей точки в соседние чанки.
                    let (cx, cz) = key.1;
                    for (dx, dz) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (dx, dz))) {
                        at([(cx + dx) * 16, 0, (cz + dz) * 16]);
                    }
                    let mut warm = warm.lock().unwrap();
                    warm.pending.remove(&key);
                    if warm.ready.len() >= REMEMBER {
                        warm.ready.clear();
                    }
                    warm.ready.insert(key);
                }
            });
        if started.is_err() {
            *self.structure_warm.lock().unwrap() = StructureWarm::default();
        }
        false
    }

    pub(super) fn environment_kind(&self, state: Option<u32>) -> u16 {
        let Some(state) = state else { return 0 };
        self.mob_cells()
            .get(state as usize)
            .map_or_else(|| self.environment_kind_of(state), |c| c.env)
    }

    /// [`Self::environment_kind`] по имени и свойствам: строит таблицу `mob_cells`.
    pub(super) fn environment_kind_of(&self, state: u32) -> u16 {
        let name = self.state_name(state);
        let waterlogged = self.survival.placement.prop(state, "waterlogged") == Some("true");
        let mut kind = crate::environment::block_kind(name, waterlogged);
        if name == "minecraft:sweet_berry_bush"
            && self.survival.placement.prop(state, "age") == Some("0")
        {
            kind &= !crate::environment::BERRIES;
        }
        let wall = crate::environment::suffocates(name).unwrap_or_else(|| {
            self.survival
                .block_tags
                .get("minecraft:causes_suffocation")
                .is_some_and(|tag| tag.contains(name))
                && crate::mobs::full_block(self.shape_at(Some(state), [0; 3]))
        });
        if wall {
            kind |= crate::environment::WALL;
        }
        if self.survival.placement.prop(state, "lit") == Some("true") {
            match name {
                "minecraft:campfire" => kind |= crate::environment::CAMPFIRE,
                "minecraft:soul_campfire" => kind |= crate::environment::SOUL_CAMPFIRE,
                _ => {}
            }
        }
        kind
    }

    /// `ServerPlayer.fallDamageResettingHack` и `checkInsideBlocks`: что на
    /// пути `from` → `to` прерывает падение игрока.
    pub(super) fn fall_breaks(&self, from: [f64; 3], to: [f64; 3]) -> FallBreaks {
        use crate::fluids::{Kind, state_fluid};
        let mut out = FallBreaks::default();
        let half = 0.6 / 2.0 - 1.0e-5;
        let low = |i: usize, pad: f64| (from[i].min(to[i]) - pad).floor() as i32;
        let high = |i: usize, pad: f64| (from[i].max(to[i]) + pad).floor() as i32;
        // `centerPassedThroughBlock`: клетку пересёк путь самих ног.
        let centre = |c: [i32; 3]| {
            let step = low(1, 0.0)..=high(1, 0.0);
            step.contains(&c[1])
                && [from, to]
                    .iter()
                    .any(|p| p[0].floor() as i32 == c[0] && p[2].floor() as i32 == c[2])
        };
        let feet = to.map(|v| v.floor() as i32);
        let table = self.step_table();
        self.with_world(|w| {
            for x in low(0, half)..=high(0, half) {
                for y in low(1, 0.0)..=high(1, 1.8 - 1.0e-5) {
                    for z in low(2, half)..=high(2, half) {
                        let c = [x, y, z];
                        let Some(s) = w.block(c).filter(|&s| s != AIR) else {
                            continue;
                        };
                        if let Some(f) = state_fluid(&self.survival.placement, s) {
                            // Вода считается и по пути (`touchedWhileMoving`),
                            // лава — только там, откуда шагнули.
                            let top = self.fluid_top(w, c, f);
                            out.water |= f.kind == Kind::Water && top > to[1];
                            out.lava |= f.kind == Kind::Lava
                                && top > from[1]
                                && f64::from(y) < from[1] + 1.8;
                        }
                        use crate::mobs::Grip;
                        out.reset |= match self.surface(Some(s)).grip {
                            Grip::Web | Grip::Berries | Grip::Bubbles { .. } => true,
                            Grip::Snow => c == feet,
                            // `HoneyBlock.isSlidingDown`.
                            Grip::Honey => {
                                to[1] - from[1] < -0.04 && to[1] <= f64::from(y) + 0.9375 - 1.0e-7
                            }
                            _ => table.climbable(s) && centre(c),
                        };
                    }
                }
            }
        });
        out
    }

    pub(super) fn landing_at(&self, feet: [f64; 3]) -> crate::mobs::Landing {
        let below = [
            feet[0].floor() as i32,
            (feet[1] - 0.2).floor() as i32,
            feet[2].floor() as i32,
        ];
        self.surface(self.block(below)).fall
    }

    /// `ItemStack.canBreakBlockInAdventureMode`: пустая рука и предмет без
    /// подходящего `can_break` блок не ломают.
    pub(super) fn adventure_can_break(&self, held: Slot, pos: [i32; 3]) -> bool {
        let Some(stack) = held else {
            return false;
        };
        self.adventure_item_matches(stack, pos, true)
    }

    /// `ItemStack.canPlaceOnBlockInAdventureMode`: кликнутый блок, не тот, что ставится.
    pub(super) fn adventure_can_place(&self, stack: Stack, pos: [i32; 3]) -> bool {
        self.adventure_item_matches(stack, pos, false)
    }

    pub(super) fn adventure_item_matches(
        &self,
        stack: Stack,
        pos: [i32; 3],
        break_block: bool,
    ) -> bool {
        let extra = chunkwake_protocol::components::get(stack.extra);
        let Some(pred) = (if break_block {
            extra.can_break.as_ref()
        } else {
            extra.can_place_on.as_ref()
        }) else {
            return false;
        };
        let Some(state) = self.block(pos) else {
            return false;
        };
        let Some(name) = self.survival.placement.name(state).map(str::to_owned) else {
            return false;
        };
        let id = self.survival.block_types.get(&name).copied();
        let props = self.survival.placement.props(state).to_vec();
        let tags = &self.survival.block_tags;
        chunkwake_protocol::components::adventure_matches(
            pred,
            &name,
            id,
            |key| {
                props
                    .iter()
                    .find(|(prop, _)| *prop == key)
                    .map(|&(_, value)| value)
            },
            |tag| tags.get(tag).is_some_and(|set| set.contains(name.as_str())),
        )
    }

    pub(super) fn state_name(&self, state: u32) -> &str {
        self.survival
            .block_names
            .get(state as usize)
            .map_or("minecraft:air", |n| &**n)
    }

    /// Предмет средней кнопки (`handlePickItemFromBlock`): блок в
    /// досягаемости, предмет — [`crate::clone_item`]. `include_data` — Ctrl в
    /// креативе: содержимое блок-сущности переходит в предмет.
    pub(super) fn clone_item(
        &self,
        uuid: Uuid,
        pos: [i32; 3],
        include_data: bool,
    ) -> Option<Stack> {
        let (feet, _, _) = self.player_at(uuid)?;
        // `isWithinBlockInteractionRange(pos, 1.0)`.
        if !block_reach(eye_of(feet), pos, self.block_interaction_range(uuid) + 1.0) {
            return None;
        }
        let state = self.block(pos)?;
        let prop = |k: &str| self.survival.placement.prop(state, k);
        let name = self.state_name(state).to_owned();
        let item = crate::clone_item::clone_item(&name, prop("type") == Some("sticky"))?;
        let mut stack = Stack::new(self.item_id(&item)?, 1);
        let shown = match name.as_str() {
            // `LightBlock.setLightOnStack`.
            "minecraft:light" => Some("level"),
            n if n.ends_with("copper_golem_statue") => Some("copper_golem_pose"),
            _ => None,
        };
        if let Some((key, value)) = shown.and_then(|k| Some((k, prop(k)?))) {
            stack.extra =
                chunkwake_protocol::components::intern(chunkwake_protocol::components::Extra {
                    block_state: Some(vec![(key.to_owned(), value.to_owned())]),
                    ..Default::default()
                });
        }
        // Знамя, ваза и статуя отдают своё и без `includeData`.
        let own = name.ends_with("_banner")
            || name == "minecraft:decorated_pot"
            || shown == Some("copper_golem_pose");
        if (own || include_data)
            && let Some(be) = self.block_entity(pos)
        {
            self.copy_block_entity(&mut stack, state, &be, include_data);
        }
        Some(stack)
    }

    /// `addBlockDataToItem`: компоненты блок-сущности ложатся на предмет, а
    /// остаток NBT — в `block_entity_data`.
    fn copy_block_entity(&self, stack: &mut Stack, state: u32, be: &BlockEntity, rest: bool) {
        let copy = serde_json::json!({
            "function": "minecraft:copy_components",
            "source": "block_entity",
        });
        let name = self.item_name(stack.item).to_owned();
        let (_, _, _, extra) = commands::loot_cmd::apply_block_drop(
            self,
            &copy,
            &name,
            1,
            0,
            stack.extra,
            Some(state),
            Some(&be.nbt),
        );
        stack.extra = extra;
        if !rest {
            return;
        }
        // `removeComponentsFromTag`: это уже перешло в компоненты.
        const MOVED: [&str; 14] = [
            "id",
            "components",
            "CustomName",
            "custom_name",
            "Items",
            "lock",
            "LootTable",
            "LootTableSeed",
            "patterns",
            "profile",
            "note_block_sound",
            "sherds",
            "bees",
            "Bees",
        ];
        let mut data = be.nbt.clone();
        data.retain(|k, _| !MOVED.contains(&k.as_str()));
        if data.is_empty() {
            return;
        }
        if let Some(kind) = chunkwake_protocol::components::block_entity_type_id(&be.id) {
            let mut extra = (*chunkwake_protocol::components::get(stack.extra)).clone();
            extra.block_entity_data = Some(chunkwake_protocol::components::BlockEntityData {
                kind,
                tag: crate::stack_nbt::compound_to_net(&data),
            });
            stack.extra = chunkwake_protocol::components::intern(extra);
        }
    }

    /// Центр сущности, с которой клиент просит взаимодействовать.
    ///
    /// `None` — это не сущность, которую ведёт Rust; такие пакеты обработчики
    /// всё равно молча пропускают, поэтому не отсекаем их заранее.
    pub(super) fn interact_entity_center(&self, target: i32) -> Option<[f64; 3]> {
        if let Some(player) = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .find(|p| p.entity_id == target)
        {
            return Some(player.pos);
        }
        if let Some(m) = self.sim().mobs.lock().unwrap().get(&target) {
            return Some(m.mob.pos);
        }
        if let Some(v) = self.sim().villagers.lock().unwrap().get(&target) {
            return Some(v.pos);
        }
        if let Some(b) = self.sim().boats.lock().unwrap().get(&target) {
            return Some(b.pos);
        }
        if let Some(c) = self.sim().minecarts.lock().unwrap().get(&target) {
            return Some(c.cart.pos);
        }
        if let Some(f) = self.sim().item_frames.lock().unwrap().get(&target) {
            return Some([
                f.pos[0] as f64 + 0.5,
                f.pos[1] as f64 + 0.5,
                f.pos[2] as f64 + 0.5,
            ]);
        }
        if let Some(p) = self.sim().paintings.lock().unwrap().get(&target) {
            return Some([
                p.pos[0] as f64 + 0.5,
                p.pos[1] as f64 + 0.5,
                p.pos[2] as f64 + 0.5,
            ]);
        }
        if let Some(s) = self.sim().armor_stands.lock().unwrap().get(&target) {
            return Some(s.pos);
        }
        if let Some((_, pos, _, _)) = self.plugin_prop(target) {
            return Some(pos);
        }
        self.sim().knots.lock().unwrap().get(&target).map(|k| k.pos)
    }

    /// `handlePickItemFromEntity`: по ID берётся `getPickResult` сущности и
    /// проверяется расстояние от глаз до её коробки, а не до центра.
    pub(super) fn clone_entity_item(&self, uuid: Uuid, target: i32) -> Option<Stack> {
        let (feet, _, _) = self.player_at(uuid)?;
        let eye = [feet[0], feet[1] + EYE_HEIGHT, feet[2]];
        let range = self.entity_interaction_range(uuid) + 3.0;
        let mob = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&target).and_then(|entry| {
                let mob = &entry.mob;
                let (width, height) = mob.species.info().size;
                let scale = if mob.is_baby() { 0.5 } else { 1.0 };
                let half = width * scale / 2.0;
                let pos = mob.pos;
                let name = format!("{}_spawn_egg", mob.species.info().name);
                Some((
                    Stack::new(self.item_id(&name)?, 1),
                    [
                        [pos[0] - half, pos[1], pos[2] - half],
                        [pos[0] + half, pos[1] + height * scale, pos[2] + half],
                    ],
                ))
            })
        };
        let boat = || {
            let boats = self.sim().boats.lock().unwrap();
            let boat = boats.get(&target)?;
            let half = boats::WIDTH / 2.0;
            let pos = boat.pos;
            Some((
                Stack::new(self.item_id(&boat.kind)?, 1),
                [
                    [pos[0] - half, pos[1], pos[2] - half],
                    [pos[0] + half, pos[1] + boats::HEIGHT, pos[2] + half],
                ],
            ))
        };
        let (item, bounds) = mob
            .or_else(boat)
            .or_else(|| {
                self.pick_minecart(target)
                    .map(|(item, bounds)| (Stack::new(item, 1), bounds))
            })
            .or_else(|| self.pick_item_frame(target))
            .or_else(|| self.pick_painting(target))
            .or_else(|| self.pick_armor_stand(target))
            .or_else(|| self.pick_attached(target))?;
        within_pick_range(eye, bounds, range).then_some(item)
    }

    /// Прогресс ломки за тик предметом в руке: вода у глаз и опора под ногами.
    pub(super) fn destroy_progress(
        &self,
        uuid: Uuid,
        state: u32,
        slots: &[Slot],
        hand: usize,
        v: &Vitals,
    ) -> f32 {
        let hardness = self
            .survival
            .hardness
            .get(state as usize)
            .copied()
            .unwrap_or(0.0);
        let requires = self
            .survival
            .requires_tool
            .get(state as usize)
            .copied()
            .unwrap_or(false);
        let in_water = self.player_at(uuid).is_some_and(|(feet, _, _)| {
            let eye = [
                feet[0].floor() as i32,
                (feet[1] + EYE_HEIGHT).floor() as i32,
                feet[2].floor() as i32,
            ];
            let name = self.state_name(self.block(eye).unwrap_or(AIR));
            name == "minecraft:water" || name == "minecraft:bubble_column"
        });
        let [efficiency, break_speed, submerged] = self.gear_attributes(
            uuid,
            [
                "minecraft:mining_efficiency",
                "minecraft:block_break_speed",
                "minecraft:submerged_mining_speed",
            ],
            slots,
            hand,
            &v.effects,
        );
        let amp = |name: &str| {
            self.survival
                .effects
                .get(name)
                .and_then(|&id| v.effect(id))
                .map(|e| e.amplifier)
        };
        let haste = amp("minecraft:haste").max(amp("minecraft:conduit_power"));
        let dig = survival::dig_multiplier(haste, amp("minecraft:mining_fatigue"));
        let tool = self.tool(slots[hand]);
        survival::destroy_progress(
            hardness,
            requires,
            tool.as_ref(),
            self.state_name(state),
            in_water,
            v.on_ground(),
            dig,
            survival::DigAttributes {
                efficiency: efficiency as f32,
                break_speed: break_speed as f32,
                submerged: submerged as f32,
            },
        )
    }

    /// Выпадет ли что-то из блока, сломанного предметом `held`.
    pub(super) fn drops_with(&self, state: u32, held: Slot) -> bool {
        let requires = self
            .survival
            .requires_tool
            .get(state as usize)
            .copied()
            .unwrap_or(false);
        let tool = self.tool(held);
        survival::correct_tool(requires, tool.as_ref(), self.state_name(state))
    }

    /// Ломка блока игроком: плагины, затем мир; `drops` — выпадает ли предмет.
    /// Ломка в выживании: дроп по инструменту, голод и износ инструмента.
    pub(super) async fn mine(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        pos: [i32; 3],
        block: u32,
        state: &mut PlayerState,
    ) -> Result<(), NetError> {
        let held = state.inv.held();
        let drops = self.drops_with(block, held).then_some(held);
        // Опыт за руду (`DropExperienceBlock.getExpDrop`): без шёлкового касания.
        let silk = held.map_or(0, |s| {
            chunkwake_protocol::components::stack_level(s.extra, "minecraft:silk_touch")
        });
        let exp = crate::xp::ore_range(self.state_name(block))
            .filter(|_| drops.is_some() && silk == 0)
            .map_or(0, |(lo, hi)| {
                rand::Rng::gen_range(&mut rand::thread_rng(), lo..=hi)
            });
        if !self.break_block(conn, uuid, pos, drops, exp).await? {
            return Ok(());
        }
        self.award_stat(uuid, "minecraft:mined", self.state_name(block), 1);
        self.exhaust(
            uuid,
            &mut state.vitals,
            survival::EXHAUSTION_BREAK,
            "BLOCK_MINED",
        );
        self.ice_broken(pos, block, held);
        // `ItemStack.mineBlock`: инструмент изнашивается, если блок ломается не мгновенно.
        let hardness = self
            .survival
            .hardness
            .get(block as usize)
            .copied()
            .unwrap_or(0.0);
        let slot = state.inv.held_slot();
        if hardness != 0.0
            && let Some(mut s) = held
            && let Some(tool) = self.tool(held)
        {
            let max = self
                .survival
                .items
                .get(s.item as usize)
                .map_or(0, |i| i.max_damage);
            // Прочность: износ с вероятностью 1/(lvl+1) на каждую единицу.
            let unbreaking =
                chunkwake_protocol::components::stack_level(s.extra, "minecraft:unbreaking");
            let wear = (0..tool.damage_per_block)
                .filter(|_| {
                    unbreaking == 0 || rand::random::<u32>().is_multiple_of(unbreaking as u32 + 1)
                })
                .count() as i32;
            if max > 0 && wear > 0 {
                s.damage += wear;
                if s.damage >= max {
                    self.award_stat(uuid, "minecraft:broken", self.item_name(s.item), 1);
                }
                state.inv.slots[slot] = (s.damage < max).then_some(s);
                let entity = self
                    .hub
                    .players
                    .lock()
                    .unwrap()
                    .get(&uuid)
                    .map(|p| p.entity_id);
                if let Some(entity) = entity.filter(|_| s.damage >= max) {
                    // `broadcastBreakEvent(MAINHAND)`: звук и осколки у всех.
                    self.hub.send(
                        None,
                        chunkwake_protocol::inventory::entity_event(
                            self.ids.entity_event,
                            entity,
                            chunkwake_protocol::inventory::ENTITY_EVENT_BREAK_MAINHAND,
                        ),
                    );
                }
                self.send_slots(conn, &mut state.inv, &[slot]).await?;
            }
        }
        Ok(())
    }

    /// Ломка блока игроком: плагины, затем мир; `drops` — выпадает ли предмет.
    /// `false` — плагин отменил.
    pub(super) async fn break_block(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        pos: [i32; 3],
        drops: Option<Slot>,
        exp: i32,
    ) -> Result<bool, NetError> {
        let answer = self.plugins_break(uuid, pos, exp).await;
        let now = self.block(pos).unwrap_or(AIR);
        // Отменено или плагин сам убрал блок: вернуть клиенту настоящий.
        let Some((exp, items)) = answer.filter(|_| now != AIR) else {
            conn.send(&play::block_update(self.ids.block_update, pos, now as i32))
                .await?;
            // `BlockEntity.getUpdatePacket`: клиент уже убрал блок у себя, и
            // надпись, узор или голова вернулись бы пустыми.
            let name = self.state_name(now);
            if (signs::sign_entity(name).is_some()
                || banners::banner_color(name).is_some()
                || is_skull_block(name))
                && let Some(be) = self.block_entity(pos)
                && let Some(&kind) = chunkwake_world::BLOCK_ENTITY_TYPES
                    .get()
                    .and_then(|types| types.get(&be.id))
            {
                let bytes = chunkwake_world::nbt::write_network(&be.nbt);
                conn.send(&play::block_entity_data(
                    self.ids.block_entity_data,
                    pos,
                    kind,
                    &bytes,
                ))
                .await?;
            }
            return Ok(false);
        };
        // `Block.playerWillDestroy`.
        if self
            .survival
            .block_tags
            .get("minecraft:guarded_by_piglins")
            .is_some_and(|t| t.contains(self.state_name(now)))
        {
            self.anger_piglins(uuid, false);
        }
        // Одна правка: тик не разошлёт промежуточные состояния соседей.
        self.wake_bed(pos);
        // Предмет в руке читаем до `world_edit`: канонический порядок —
        // `live` -> `world_edit`, иначе параллельный тик даёт deadlock.
        let held_shears = self.live.lock().unwrap().get(&uuid).is_some_and(|l| {
            self.item_name(l.slots[36 + l.selected].map_or(0, |s| s.item)) == "minecraft:shears"
        });
        let edit = self.world_edit.lock().unwrap();
        let left = self.block(pos).map_or(AIR, |s| self.remains(s));
        let Some(old) = self.set_block(pos, left) else {
            return Ok(false);
        };
        // Вторая половина двери, кровати, высокого растения. В креативе она
        // снимается молча (`preventDropFromBottomPart`), в выживании её
        // роняет волна обновлений — со своей таблицей добычи.
        let partner = self.survival.placement.partner(old).and_then(|o| {
            let p = [pos[0] + o[0], pos[1] + o[1], pos[2] + o[2]];
            self.block(p)
                .filter(|s| {
                    self.survival.placement.partner(*s).is_some()
                        && self.survival.placement.name(*s) == self.survival.placement.name(old)
                })
                .map(|s| (p, s))
        });
        if let Some((p, s)) = partner
            && drops.is_none()
        {
            self.set_block(p, self.remains(s));
        }
        // `DecoratedPotBlock.playerWillDestroy`: инструмент из
        // `breaks_decorated_pots` без шёлка трескает вазу до дропа.
        let loot_state = if self.state_name(old) == "minecraft:decorated_pot"
            && self.pot_tool_shatters(drops.flatten())
        {
            self.cracked_pot(old)
        } else {
            old
        };
        let unstable_tnt = self.state_name(old) == "minecraft:tnt"
            && self.survival.placement.prop(old, "unstable") == Some("true")
            && drops.is_some();
        // `playerWillDestroy` помечает нить разоружённой до снятия блока.
        // При пересчёте крюкам передаётся это состояние, хотя блок уже убран.
        let is_tripwire = chunkwake_world::has_rare(old, chunkwake_world::rare::TRIPWIRE);
        let disarmed_by_shears = is_tripwire && held_shears;
        if disarmed_by_shears {
            self.emit_vibration_from(
                [
                    pos[0] as f64 + 0.5,
                    pos[1] as f64 + 0.5,
                    pos[2] as f64 + 0.5,
                ],
                "minecraft:shear",
                uuid,
            );
        }
        // Сломан включённый рычаг или кнопка — сигнал пропадает.
        if self.survival.placement.prop(old, "powered") == Some("true") && {
            let n = self.state_name(old);
            crate::redstone::is_lever(n) || crate::redstone::is_button(n)
        } {
            self.update_power(old, pos);
        } else {
            self.wake(pos, old);
        }
        // `affectNeighborsAfterRemoval` передаёт крюкам снятую нить с
        // `powered=true`: обычный разрыв даёт импульс, ножницы — нет.
        if is_tripwire {
            let removed = if disarmed_by_shears {
                self.survival.placement.with_prop(old, "disarmed", "true")
            } else {
                Some(old)
            };
            if let Some(on) =
                removed.and_then(|s| self.survival.placement.with_prop(s, "powered", "true"))
            {
                self.update_tripwire_source(pos, on);
            }
        }
        // Крюк: цепь рушится, а включённый ещё и гасит соседей (`onRemoved`).
        if chunkwake_world::has_rare(old, chunkwake_world::rare::TRIPWIRE_HOOK) {
            self.tripwire_hook_removed(old, pos);
        }
        // `GameEvent.BLOCK_DESTROY` (частота 12).
        self.emit_vibration_from(
            [
                pos[0] as f64 + 0.5,
                pos[1] as f64 + 0.5,
                pos[2] as f64 + 0.5,
            ],
            "minecraft:block_destroy",
            uuid,
        );
        // Частицы и звук ломки — остальным (ломающий проиграл их сам).
        // Треснувшая ваза звучит как `decorated_pot_cracked`.
        self.hub.send(
            Some(uuid),
            play::level_event(
                self.ids.level_event,
                crate::sounds::DESTROY_BLOCK,
                pos,
                loot_state as i32,
                false,
            ),
        );
        self.unlink_chest(pos, old);
        let mut touched = self.update_connections(pos);
        touched.push(pos);
        if let Some((p, s)) = partner {
            // Без таблиц опор половину снимаем здесь: волна её не тронула.
            if self.block(p) == Some(s) {
                self.set_block(p, self.remains(s));
            }
            touched.push(p);
            touched.extend(self.update_connections(p));
        }
        drop(edit);
        // `TurtleEggBlock.playerDestroy`: рука бьёт одно яйцо из кладки.
        if drops.is_some() && self.state_name(old) == "minecraft:turtle_egg" {
            let pitch = 0.9 + rand::random::<f32>() * 0.2;
            self.block_sound(None, "minecraft:entity.turtle.egg_break", pos, 0.7, pitch);
            let eggs = self.survival.placement.prop(old, "eggs");
            let left = eggs.and_then(|v| v.parse::<u8>().ok()).unwrap_or(1) - 1;
            if left > 0
                && let Some(n) = (self.survival.placement).with_prop(old, "eggs", &left.to_string())
            {
                self.set_block(pos, n);
                // `decreaseEggs` повторяет частицы всем, и самому игроку.
                self.hub.send(
                    None,
                    play::level_event(self.ids.level_event, 2001, pos, old as i32, false),
                );
            }
        }
        if unstable_tnt {
            self.spawn_primed_tnt(
                [pos[0] as f64 + 0.5, pos[1] as f64, pos[2] as f64 + 0.5],
                crate::tnt::FUSE,
                Some(uuid.as_u128()),
            );
        }
        // До подтверждения ломки — иначе клиент откатит соседей (мигание).
        for p in touched {
            let s = self.block(p).unwrap_or(AIR);
            conn.send(&play::block_update(self.ids.block_update, p, s as i32))
                .await?;
        }
        // Печь: в блок-сущность её текущее содержимое.
        self.sim().comparators.lock().unwrap().remove(&pos);
        self.piston_broken(pos, old);
        self.sim().hopper_ticks.lock().unwrap().remove(pos);
        let removed = self.sim().furnaces.lock().unwrap().remove(&pos);
        if let Some(c) = self.sim().campfires.lock().unwrap().remove(&pos) {
            self.save_campfire(pos, &c, false);
        }
        self.store_hive(pos);
        if let Some(mut e) = removed {
            // Опыт за сготовленное — сферами на месте печи.
            let xp = e.f.take_xp(rand::random());
            if xp > 0 {
                self.spawn_orbs_with(
                    [
                        pos[0] as f64 + 0.5,
                        pos[1] as f64 + 0.5,
                        pos[2] as f64 + 0.5,
                    ],
                    xp,
                    crate::orbs::REASON_FURNACE,
                    Some(uuid),
                    None,
                );
            }
            self.save_furnace(pos, &e.f);
        }
        // Содержимое сундука — на землю.
        let be = self.block_entity(pos);
        // `BeehiveBlock.playerDestroy`: жильцы вылетают и злятся. Шёлковое
        // касание оставляет их на предмете.
        let silk = drops.flatten().is_some_and(|stack| {
            chunkwake_protocol::components::stack_level(stack.extra, "minecraft:silk_touch") > 0
        });
        if be.is_some() {
            // В творческом режиме (`playerWillDestroy`) улей падает с пчёлами.
            if self.is_hive(old) && !silk && drops.is_some() {
                self.empty_hive(pos, old, Some(uuid), true);
            }
            let center = [
                pos[0] as f64 + 0.5,
                pos[1] as f64 + 0.5,
                pos[2] as f64 + 0.5,
            ];
            self.jukebox_removed(pos, old);
            if items
                && self.rule_flag("block_drops")
                && crate::redstone::is_lectern(self.state_name(old))
                && let Some(book) = self.lectern_book(pos)
            {
                let vel = items::pop_velocity(rand::random(), rand::random());
                self.drop_item(center, vel, book, items::BLOCK_DELAY);
            }
            if items
                && self.rule_flag("block_drops")
                && !self.state_name(old).ends_with("shulker_box")
            {
                for s in self.container_items(pos).into_iter().flatten() {
                    self.drop_contents(pos, s);
                }
            }
            self.set_block_entity(pos, None);
            if crate::redstone::is_lectern(self.state_name(old)) {
                self.notify_lectern(pos);
            }
        }
        if self.is_hive(old) {
            if drops.is_none() && self.rule_flag("block_drops") {
                self.drop_whole_hive(pos, old, be.as_ref());
            } else if !silk {
                self.anger_bees_near(pos);
            }
        }
        if let Some(held) = drops.filter(|_| items && !unstable_tnt) {
            let loot = self.dress_container_loot(
                be.as_ref(),
                self.state_name(old),
                self.block_loot_at(
                    loot_state,
                    held,
                    be.as_ref().map(|b| &b.nbt),
                    None,
                    partner.is_some(),
                ),
            );
            let loot = self.dress_banner_loot(be.as_ref(), loot);
            for s in self.drop_item_event(uuid, pos, old, loot).await {
                self.pop_resource(pos, s);
            }
        }
        // `Block.popExperience`: опыт из события, даже в творческом режиме.
        if exp > 0 && self.rule_flag("block_drops") {
            self.spawn_orbs_with(
                [
                    pos[0] as f64 + 0.5,
                    pos[1] as f64 + 0.5,
                    pos[2] as f64 + 0.5,
                ],
                exp,
                crate::orbs::REASON_BLOCK_BREAK,
                Some(uuid),
                None,
            );
        }
        Ok(true)
    }

    /// `BeehiveBlock.playerWillDestroy`: сломанный в творческом режиме улей
    /// с мёдом или пчёлами остаётся предметом.
    fn drop_whole_hive(&self, pos: [i32; 3], old: u32, be: Option<&BlockEntity>) {
        let honey = self.survival.placement.prop(old, "honey_level");
        let honey = honey.unwrap_or("0");
        let bees = be.map(|be| crate::stack_nbt::hive_bees_in(&be.nbt));
        let bees = bees.unwrap_or_default();
        let Some(item) = self.item_id(self.state_name(old)) else {
            return;
        };
        if bees.is_empty() && honey == "0" {
            return;
        }
        let extra = chunkwake_protocol::components::intern(chunkwake_protocol::components::Extra {
            bees,
            block_state: Some(vec![("honey_level".into(), honey.into())]),
            ..Default::default()
        });
        let mut stack = Stack::new(item, 1);
        stack.extra = extra;
        let vel = items::pop_velocity(rand::random(), rand::random());
        self.drop_item(pos.map(f64::from), vel, stack, items::BLOCK_DELAY);
    }

    /// Ломает блок командой (`setblock destroy`, `fill destroy`): частицы и дроп.
    pub(crate) fn break_drops(&self, pos: [i32; 3]) {
        let Some(old) = self.block(pos) else { return };
        if self.state_name(old).ends_with(":air") {
            return;
        }
        self.hub.send(
            None,
            play::level_event(
                self.ids.level_event,
                crate::sounds::DESTROY_BLOCK,
                pos,
                old as i32,
                false,
            ),
        );
        let center = [
            pos[0] as f64 + 0.5,
            pos[1] as f64 + 0.5,
            pos[2] as f64 + 0.5,
        ];
        let be = self.block_entity(pos);
        if be.is_some() {
            self.jukebox_removed(pos, old);
            if self.rule_flag("block_drops") && !self.state_name(old).ends_with("shulker_box") {
                for stack in self.container_items(pos).into_iter().flatten() {
                    let vel = items::pop_velocity(rand::random(), rand::random());
                    self.drop_item(center, vel, stack, items::BLOCK_DELAY);
                }
            }
            self.set_block_entity(pos, None);
        }
        if block_drops::needs_breaker(self.state_name(old)) {
            return;
        }
        let loot = self.dress_container_loot(
            be.as_ref(),
            self.state_name(old),
            self.block_loot_at(old, None, be.as_ref().map(|b| &b.nbt), Some(pos), false),
        );
        for stack in self.dress_banner_loot(be.as_ref(), loot) {
            self.pop_resource(pos, stack);
        }
    }

    /// `BrushableBlockEntity.brush`: 10 «мазков», состояние `dusted` 0–3,
    /// на десятом блок превращается в песок/гравий и выдаёт `item`/`LootTable`.
    pub(super) fn brush_hit(&self, pos: [i32; 3], hits: u8) -> BrushHit {
        let Some(state) = self.block(pos) else {
            return BrushHit::Miss;
        };
        let name = self.state_name(state);
        let (next, sound) = match name {
            "minecraft:suspicious_sand" => ("minecraft:sand", "minecraft:item.brush.brushing.sand"),
            "minecraft:suspicious_gravel" => {
                ("minecraft:gravel", "minecraft:item.brush.brushing.gravel")
            }
            _ => return BrushHit::Miss,
        };
        let (hits, dusted, done) = brush_progress(hits);
        if done {
            let mut drops = Vec::new();
            if let Some(be) = self.block_entity(pos) {
                if let Some(Tag::Compound(item)) = be.nbt.get("item") {
                    if let Some(stack) = crate::stack_nbt::from_nbt(item, |n| self.item_id(n)) {
                        drops.push(stack);
                    }
                } else if let Some(table) = be.nbt.get("LootTable").and_then(Tag::as_str) {
                    let table = table.to_owned();
                    if self.survival.loot.table(&table).is_some() {
                        let seed = be
                            .nbt
                            .get("LootTableSeed")
                            .and_then(Tag::as_i64)
                            .unwrap_or(0);
                        let ctx = crate::loot::Ctx {
                            prop: &|_| None,
                            table: &table,
                            block: name,
                            tool: Some("minecraft:brush"),
                            level: &|_| 0,
                            entity: None,
                            killed_by_player: true,
                            smelt: &|_| None,
                            tagged: &|_| false,
                            location: &|_| false,
                        };
                        let state_id = Some(state);
                        let rolled = if seed != 0 {
                            use rand::SeedableRng;
                            let mut rng = rand::rngs::StdRng::seed_from_u64(seed as u64);
                            self.roll_with_modifiers(&ctx, state_id, Some(&be.nbt), &mut rng)
                        } else {
                            self.roll_with_modifiers(
                                &ctx,
                                state_id,
                                Some(&be.nbt),
                                &mut rand::thread_rng(),
                            )
                        };
                        for drop in rolled {
                            for stack in self.drop_stacks(&drop, Some(pos)) {
                                drops.push(stack);
                            }
                        }
                    }
                }
            }
            let next_state = self.survival.placement.default_state(next).unwrap_or(state);
            self.set_block(pos, next_state);
            self.set_block_entity(pos, None);
            return BrushHit::Done(
                next_state,
                drops,
                if next == "minecraft:sand" {
                    "minecraft:item.brush.brushing.sand.complete"
                } else {
                    "minecraft:item.brush.brushing.gravel.complete"
                },
            );
        }
        let dusted = dusted.to_string();
        let state = self
            .survival
            .placement
            .with_prop(state, "dusted", &dusted)
            .unwrap_or(state);
        if let Some(mut be) = self.block_entity(pos) {
            be.nbt
                .insert("chunkwake:brush_hits".into(), Tag::Int(i32::from(hits)));
            self.set_block_entity(pos, Some(be));
        }
        BrushHit::Progress(state, hits, sound)
    }

    /// `BlockBreakEvent`: опыт и выпадают ли предметы; `None` — отменено.
    /// Плагины не успели ответить — тоже отмена: Paper дождался бы запрета
    /// привата, а сломанный блок уже не вернуть.
    async fn plugins_break(&self, uuid: Uuid, pos: [i32; 3], exp: i32) -> Option<(i32, bool)> {
        let Some(rx) = self.hooks().and_then(|h| h.block_break(uuid, pos, exp)) else {
            return Some((exp, true));
        };
        match tokio::time::timeout(PLUGIN_TIMEOUT, rx).await {
            Ok(Ok(1)) => None,
            Ok(Ok(answer)) => Some((answer >> 2, answer & 2 == 0)),
            Ok(Err(_)) => Some((exp, true)),
            Err(_) => {
                tracing::warn!("plugins did not answer BlockBreak in {PLUGIN_TIMEOUT:?}");
                None
            }
        }
    }
}

/// `AABB.distanceToSqr`: ближайшая точка коробки к глазам игрока.
pub(super) fn within_pick_range(eye: [f64; 3], bounds: [[f64; 3]; 2], range: f64) -> bool {
    let distance_sq: f64 = (0..3)
        .map(|i| {
            let delta = if eye[i] < bounds[0][i] {
                bounds[0][i] - eye[i]
            } else if eye[i] > bounds[1][i] {
                eye[i] - bounds[1][i]
            } else {
                0.0
            };
            delta * delta
        })
        .sum();
    distance_sq < range * range
}
