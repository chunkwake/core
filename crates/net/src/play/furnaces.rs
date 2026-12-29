//! Печи и зельеварки.

use super::*;

/// Индекс печи в `FURNACES` по имени блока.
pub(super) fn furnace_kind(block: &str) -> Option<u8> {
    FURNACES.iter().position(|f| *f == block).map(|i| i as u8)
}

/// Печь в памяти: состояние и кто смотрит в её окно.
pub(super) struct FurnaceEntry {
    pub(super) f: Furnace,
    pub(super) viewers: Vec<Uuid>,
}

#[own_unit]
impl PlayPlan {
    /// Печь из памяти или из блок-сущности (`AbstractFurnaceBlockEntity.loadAdditional`).
    pub(super) fn with_furnace<R>(
        &self,
        pos: [i32; 3],
        f: impl FnOnce(&mut FurnaceEntry) -> R,
    ) -> Option<R> {
        let kind = self
            .block(pos)
            .and_then(|s| furnace_kind(self.state_name(s)));
        let fits = |e: &FurnaceEntry| kind.is_none_or(|kind| kind == e.f.kind);
        // Коптильня, вставшая на место печи, начинает с нуля.
        if !(self.sim().furnaces.lock().unwrap().get(&pos)).is_some_and(fits) {
            let kind = kind?;
            let mut fur = Furnace::new(kind);
            if let Some(be) = self.block_entity(pos) {
                let items = self.container_items(pos);
                fur.slots = [items[0], items[1], items[2]];
                let int = |k: &str| be.nbt.get(k).and_then(Tag::as_i64).unwrap_or(0) as i32;
                fur.cook = int("cooking_time_spent");
                fur.cook_total = int("cooking_total_time");
                fur.lit_remaining = int("lit_time_remaining");
                fur.lit_total = int("lit_total_time");
                if let Some(Tag::Compound(used)) = be.nbt.get("RecipesUsed") {
                    for (id, count) in used {
                        if let (Some(index), Some(n)) = (self.cook_index(id), count.as_i64()) {
                            fur.used.insert(index, n.max(0) as u32);
                        }
                    }
                }
                // У ванили опыт считается по списку, свой счёт есть не всегда.
                fur.xp = match be.nbt.get("chunkwake:experience") {
                    Some(Tag::Float(xp)) => *xp,
                    _ => {
                        let used = fur.used.iter();
                        used.map(|(&i, &n)| self.cook_experience(i) * n as f32)
                            .sum()
                    }
                };
                // Прежний свой формат.
                if let Some(Tag::List(list)) = be.nbt.get("chunkwake:recipes_used") {
                    for entry in list {
                        let Tag::Compound(entry) = entry else {
                            continue;
                        };
                        let Some(id) = entry.get("id").and_then(Tag::as_str) else {
                            continue;
                        };
                        let Some(count) = entry.get("count").and_then(Tag::as_i64) else {
                            continue;
                        };
                        if let Some(index) = self.cook_index(id) {
                            fur.used.insert(index, count.max(0) as u32);
                        }
                    }
                }
                if let Some(Tag::Float(s)) = be.nbt.get("speed_multiplier") {
                    fur.speed = *s;
                }
            }
            self.sim()
                .furnaces
                .lock()
                .unwrap()
                .entry(pos)
                .and_modify(|e| {
                    if e.f.kind != kind {
                        e.f = fur.clone();
                    }
                })
                .or_insert_with(|| FurnaceEntry {
                    f: fur.clone(),
                    viewers: Vec::new(),
                });
        }
        self.sim().furnaces.lock().unwrap().get_mut(&pos).map(f)
    }

    /// Блок-сущность печи заменили снаружи (`/setblock`, `/data`): прочитать
    /// заново, сохранив тех, кто смотрит в окно, и поставить в тик.
    pub(super) fn reload_furnace(&self, pos: [i32; 3]) {
        let old = self.sim().furnaces.lock().unwrap().remove(&pos);
        self.with_furnace(pos, |e| {
            e.viewers = old.map(|e| e.viewers).unwrap_or_default();
        });
        self.mark_work();
    }

    /// Рецепты, топливо и остатки для печи вида `kind`.
    pub(super) fn furnace_tick(&self, f: &mut Furnace, hooks: Option<&dyn furnace::Hooks>) -> bool {
        let k = f.kind;
        let recipe = |s: &Stack| self.cook_recipe(k, s);
        let fuel = |item: i32| {
            let f = self.survival.items.get(item as usize)?.fuel?;
            Some((f.burn[k as usize], f.speed[k as usize]))
        };
        let max = |item: i32| self.max_stack(item);
        let rem = |item: i32| self.craft_remainder(item);
        f.tick(&furnace::Env {
            hooks,
            recipe: &recipe,
            fuel: &fuel,
            max_stack: &max,
            remainder: &rem,
            sponge: self.sponge,
        })
    }

    /// Предметы печи из окна игрока `me`: сохранить и показать остальным.
    pub(super) fn set_furnace_slots(&self, pos: [i32; 3], slots: [Slot; 3], me: Uuid) {
        let k = self.with_furnace(pos, |e| e.f.kind).unwrap_or(0);
        let recipe = |s: &Stack| self.cook_recipe(k, s);
        let none = |_: i32| None;
        let max = |item: i32| self.max_stack(item);
        let rem = |_: i32| None;
        let env = furnace::Env {
            hooks: None,
            recipe: &recipe,
            fuel: &none,
            max_stack: &max,
            remainder: &rem,
            sponge: None,
        };
        let Some((fur, viewers, mut xp, taken, used)) = self.with_furnace(pos, |e| {
            // Результат забрали — опыт за всё сготовленное (`FurnaceResultSlot`).
            let before = e.f.slots[furnace::RESULT];
            let amount =
                before.map_or(0, |r| r.count) - slots[furnace::RESULT].map_or(0, |r| r.count);
            let item = before.filter(|_| amount > 0).map(|r| (r.item, amount));
            // Команда или плагин результат не «забирает»: опыт остаётся в печи.
            let taken = amount > 0 && !me.is_nil();
            let item = item.filter(|_| taken);
            e.f.set_slots(slots, &env);
            let (xp, used) = if taken {
                let used = std::mem::take(&mut e.f.used);
                (e.f.take_xp(rand::random()), used)
            } else {
                Default::default()
            };
            (e.f.clone(), e.viewers.clone(), xp, item, used)
        }) else {
            return;
        };
        // `awardUsedRecipesAndPopExperience`: открыть всё, что готовилось.
        let used: Vec<String> = used.keys().filter_map(|&i| self.cook_id(i)).collect();
        if !used.is_empty() {
            self.recipe_give(me, &used);
            let items: Vec<String> = slots
                .iter()
                .flatten()
                .map(|stack| self.item_name(stack.item).to_owned())
                .collect();
            for id in &used {
                self.advancement_recipe_crafted(me, id, &items);
            }
        }
        if let Some((item, amount)) = taken
            && let Some(changed) = self.sync_player_event(Event::FurnaceExtract, me, || {
                let [x, y, z] = pos;
                format!("{x} {y} {z} {} {amount} {xp}", self.item_name(item))
            })
            && let Ok(changed) = changed.trim().parse()
        {
            xp = changed;
        }
        if xp > 0
            && let Some((feet, _, _)) = self.player_at(me)
        {
            self.spawn_orbs_with(feet, xp, crate::orbs::REASON_FURNACE, Some(me), None);
        }
        self.contents_changed(pos);
        self.save_furnace(pos, &fur);
        let controls = self.controls.lock().unwrap();
        for v in viewers.iter().filter(|v| **v != me) {
            if let Some(tx) = controls.get(v) {
                let _ = tx.send(Control::Furnace(pos, fur.data(), true));
            }
        }
    }

    /// Записывает печь в блок-сущность (`saveAdditional`).
    /// Записывает в блок-сущность живое состояние печи или костра в `pos`:
    /// между событиями счётчики готовки меняются только в памяти.
    pub(super) fn store_cooking(&self, pos: [i32; 3]) {
        let furnace = self
            .sim()
            .furnaces
            .lock()
            .unwrap()
            .get(&pos)
            .map(|e| e.f.clone());
        if let Some(f) = furnace {
            self.save_furnace(pos, &f);
        }
        let campfire = self.sim().campfires.lock().unwrap().get(&pos).cloned();
        if let Some(c) = campfire
            && self.campfire_block(pos)
        {
            self.save_campfire(pos, &c, false);
        }
    }

    /// То же для всех печей и костров измерения — перед записью чанков.
    pub(super) fn store_all_cooking(&self) {
        let mut at: Vec<[i32; 3]> = self
            .sim()
            .furnaces
            .lock()
            .unwrap()
            .keys()
            .copied()
            .collect();
        at.extend(self.sim().campfires.lock().unwrap().keys().copied());
        for pos in at {
            self.store_cooking(pos);
        }
    }

    pub(super) fn save_furnace(&self, pos: [i32; 3], f: &Furnace) {
        // Имя, замок и данные плагинов остаются как были.
        let mut nbt = self.block_entity(pos).map(|be| be.nbt).unwrap_or_default();
        nbt.remove("chunkwake:experience");
        nbt.insert("Items".into(), Tag::List(self.items_nbt(&f.slots)));
        nbt.insert("cooking_time_spent".into(), Tag::Short(f.cook as i16));
        nbt.insert("cooking_total_time".into(), Tag::Short(f.cook_total as i16));
        nbt.insert(
            "lit_time_remaining".into(),
            Tag::Short(f.lit_remaining as i16),
        );
        nbt.insert("lit_total_time".into(), Tag::Short(f.lit_total as i16));
        nbt.insert("speed_multiplier".into(), Tag::Float(f.speed));
        if f.xp > 0.0 {
            nbt.insert("chunkwake:experience".into(), Tag::Float(f.xp));
        }
        let used: Compound = f
            .used
            .iter()
            .filter_map(|(&index, &count)| Some((self.cook_id(index)?, Tag::Int(count as i32))))
            .collect();
        nbt.insert("RecipesUsed".into(), Tag::Compound(used));
        let id = FURNACES[f.kind as usize];
        self.set_block_entity(pos, Some(BlockEntity { id: id.into(), nbt }));
    }

    pub(super) fn brewing_data(&self, pos: [i32; 3]) -> [i32; 2] {
        let Some(be) = self.block_entity(pos) else {
            return [0, 0];
        };
        let value = |key: &str| be.nbt.get(key).and_then(Tag::as_i64).unwrap_or(0) as i32;
        [value("BrewTime"), value("Fuel")]
    }

    pub(super) fn brewing_stand(&self, pos: [i32; 3]) -> Option<crate::brewing::Stand> {
        if self.state_name(self.block(pos)?) != "minecraft:brewing_stand" {
            return None;
        }
        let mut stand = crate::brewing::Stand::default();
        let items = self.container_items(pos);
        stand.slots.copy_from_slice(&items[..5]);
        if let Some(be) = self.block_entity(pos) {
            stand.time = be.nbt.get("BrewTime").and_then(Tag::as_i64).unwrap_or(0) as i32;
            stand.fuel = be.nbt.get("Fuel").and_then(Tag::as_i64).unwrap_or(0) as i32;
            stand.total_time = be
                .nbt
                .get("chunkwake:total_brew_time")
                .and_then(Tag::as_i64)
                .map_or(400, |v| v.max(1) as i32);
            stand.ingredient = be
                .nbt
                .get("chunkwake:brewing_ingredient")
                .and_then(Tag::as_i64)
                .map(|v| v as i32)
                .or_else(|| {
                    (stand.time > 0)
                        .then(|| stand.slots[3].map(|s| s.item))
                        .flatten()
                });
        }
        Some(stand)
    }

    pub(super) fn save_brewing(&self, pos: [i32; 3], stand: &crate::brewing::Stand) {
        let mut nbt = self.block_entity(pos).map(|b| b.nbt).unwrap_or_default();
        nbt.insert("Items".into(), Tag::List(self.items_nbt(&stand.slots)));
        nbt.insert("BrewTime".into(), Tag::Short(stand.time as i16));
        nbt.insert("Fuel".into(), Tag::Byte(stand.fuel as i8));
        if stand.total_time != 400 {
            nbt.insert(
                "chunkwake:total_brew_time".into(),
                Tag::Int(stand.total_time),
            );
        } else {
            nbt.remove("chunkwake:total_brew_time");
        }
        if let Some(item) = stand.ingredient {
            nbt.insert("chunkwake:brewing_ingredient".into(), Tag::Int(item));
        } else {
            nbt.remove("chunkwake:brewing_ingredient");
        }
        self.set_block_entity(
            pos,
            Some(BlockEntity {
                id: "minecraft:brewing_stand".into(),
                nbt,
            }),
        );
        self.update_brewing_bottles(pos, &stand.slots);
    }

    pub(super) fn update_brewing_bottles(&self, pos: [i32; 3], slots: &[Slot]) {
        let Some(mut state) = self.block(pos) else {
            return;
        };
        for i in 0..3 {
            let prop = format!("has_bottle_{i}");
            if let Some(next) = self.survival.placement.with_prop(
                state,
                &prop,
                if slots.get(i).is_some_and(Option::is_some) {
                    "true"
                } else {
                    "false"
                },
            ) {
                state = next;
            }
        }
        self.set_block(pos, state);
    }

    pub(super) fn brewing_potion(&self, stack: Stack) -> Option<i32> {
        if !matches!(
            self.item_name(stack.item),
            "minecraft:potion" | "minecraft:splash_potion" | "minecraft:lingering_potion"
        ) {
            return None;
        }
        let extra = chunkwake_protocol::components::get(stack.extra);
        crate::potions::contents(&extra, self.survival.potion_component)?.potion
    }

    /// Компоненты `extra` с зельем `potion` (`minecraft:water`) для `/give`;
    /// `None` — такого зелья нет.
    pub(super) fn with_potion(&self, extra: u32, potion: &str) -> Option<u32> {
        let id = self.survival.potions.iter().position(|n| n == potion)?;
        let mut extra = (*chunkwake_protocol::components::get(extra)).clone();
        extra.potion = Some(id as i32);
        extra.raw = None;
        Some(chunkwake_protocol::components::intern(extra))
    }

    pub(super) fn save_brewing_slots(&self, pos: [i32; 3], slots: [Slot; 5], me: Uuid) {
        let Some(mut stand) = self.brewing_stand(pos) else {
            return;
        };
        stand.slots = slots;
        self.save_brewing(pos, &stand);
        self.contents_changed(pos);
        for (id, tx) in self.controls.lock().unwrap().iter() {
            if *id != me {
                let _ = tx.send(Control::Brewing(pos, stand.data(), true));
            }
        }
    }

    pub(super) fn tick_brewing(&self) {
        let simulated = self.block_ticking_set();
        let positions: Vec<_> = {
            let world = self.dim_state().edited.read().unwrap();
            simulated
                .iter()
                .filter_map(|key| world.get(key))
                .flat_map(|(column, _)| {
                    column
                        .block_entities
                        .iter()
                        .filter(|(_, be)| be.id == "minecraft:brewing_stand")
                        .map(|(pos, _)| *pos)
                })
                .collect()
        };
        let Some(blaze) = self.item_id("minecraft:blaze_powder") else {
            return;
        };
        for pos in positions {
            let Some(mut stand) = self.brewing_stand(pos) else {
                continue;
            };
            let before = stand.slots;
            let was = (self.wants(Event::Brew)
                || self.wants(Event::BrewingStandFuel)
                || self.wants(Event::BrewingStart))
            .then(|| stand.clone());
            let (changed, mut leftover) = stand.tick(
                &self.survival.brewing,
                blaze,
                |stack| self.brewing_potion(stack),
                |_, item, potion| brewed_stack(item, potion),
                |item| self.craft_remainder(item),
            );
            if !changed {
                continue;
            }
            if let Some(was) = was {
                self.brewing_events(pos, &was, &mut stand, &mut leftover);
            }
            let items = before != stand.slots;
            self.save_brewing(pos, &stand);
            if items {
                self.contents_changed(pos);
            }
            if let Some(stack) = leftover {
                let from = [
                    pos[0] as f64 + 0.5,
                    pos[1] as f64 + 0.5,
                    pos[2] as f64 + 0.5,
                ];
                self.drop_item(
                    from,
                    items::pop_velocity(rand::random(), rand::random()),
                    stack,
                    Duration::ZERO,
                );
            }
            if stand.time == 0 && before != stand.slots {
                self.hub.send(
                    None,
                    play::level_event(self.ids.level_event, 1035, pos, 0, false),
                );
            }
            for tx in self.controls.lock().unwrap().values() {
                let _ = tx.send(Control::Brewing(pos, stand.data(), items));
            }
        }
    }

    pub(super) fn is_fuel(&self, item: i32) -> bool {
        self.survival
            .items
            .get(item as usize)
            .is_some_and(|i| i.fuel.is_some())
    }

    /// Тик печей: горение, готовка, свойство `lit` блока, окна смотрящих.
    pub(super) fn tick_furnaces(&self) {
        let pending = std::mem::take(&mut *self.sim().pending_furnaces.lock().unwrap());
        for pos in pending {
            self.with_furnace(pos, |_| ());
        }
        self.furnace_pass(None);
        self.sim().early_furnaces.lock().unwrap().clear();
    }

    /// Тик всех печей или одной `only`, которой пора раньше общей очереди.
    pub(super) fn furnace_pass(&self, only: Option<[i32; 3]>) {
        let early = {
            let mut early = self.sim().early_furnaces.lock().unwrap();
            if let Some(p) = only
                && !early.insert(p)
            {
                return;
            }
            early.clone()
        };
        let mut done = Vec::new();
        // Со слушателями событий печи тикают по одной вне общего замка.
        let evented = self.furnace_listeners();
        let mut deferred = Vec::new();
        {
            let mut map = self.sim().furnaces.lock().unwrap();
            if map.is_empty() {
                return;
            }
            let simulated = self.block_ticking_set();
            let mut step = |pos: [i32; 3], e: &mut FurnaceEntry| {
                // Печь вне симуляции стоит: без топлива время не идёт.
                if !simulated.is_empty() && !simulated.contains(&(pos[0] >> 4, pos[2] >> 4)) {
                    return true;
                }
                let was_lit = e.f.lit();
                // Погасшая печь без топлива и предметов ничего не делает:
                // `furnace_tick` строит `Env` с четырьмя замыканиями и гоняет
                // весь `Furnace::tick`. Проверка `idle` до него снимает эту
                // работу с каждой пустой печи каждый тик.
                let idle = e.f.idle();
                if idle {
                    // Смотреть в пустую печь нечего, но окно должно жить.
                    if e.viewers.is_empty() {
                        return false;
                    }
                    done.push((pos, e.f.clone(), false, false, false, e.viewers.clone()));
                    return true;
                }
                if evented {
                    deferred.push(pos);
                    return true;
                }
                let before = e.f.slots;
                let changed = self.furnace_tick(&mut e.f, None);
                let items = before != e.f.slots;
                let active = !e.f.idle();
                if changed || active || !e.viewers.is_empty() {
                    done.push((
                        pos,
                        e.f.clone(),
                        was_lit != e.f.lit(),
                        changed,
                        items,
                        e.viewers.clone(),
                    ));
                }
                active || !e.viewers.is_empty()
            };
            match only {
                Some(p) => {
                    if let Some(mut e) = map.remove(&p)
                        && step(p, &mut e)
                    {
                        map.insert(p, e);
                    }
                }
                None => map.retain(|&p, e| early.contains(&p) || step(p, e)),
            }
        }
        for pos in deferred {
            let Some((before, viewers)) = self
                .sim()
                .furnaces
                .lock()
                .unwrap()
                .get(&pos)
                .map(|e| (e.f.clone(), e.viewers.clone()))
            else {
                continue;
            };
            let mut f = before.clone();
            let hooks = world_events::FurnaceEvents { plan: self, pos };
            let changed = self.furnace_tick(&mut f, Some(&hooks));
            {
                let mut map = self.sim().furnaces.lock().unwrap();
                // Пока ждали плагины, печь могли переложить: тогда тик пропадает.
                let Some(e) = map.get_mut(&pos).filter(|e| e.f == before) else {
                    continue;
                };
                e.f = f.clone();
            }
            let items = before.slots != f.slots;
            if changed || !f.idle() || !viewers.is_empty() {
                done.push((
                    pos,
                    f.clone(),
                    before.lit() != f.lit(),
                    changed,
                    items,
                    viewers,
                ));
            }
        }
        let controls = self.controls.lock().unwrap();
        for (pos, f, _, _, items, viewers) in &done {
            for v in viewers {
                if let Some(tx) = controls.get(v) {
                    let _ = tx.send(Control::Furnace(*pos, f.data(), *items));
                }
            }
        }
        drop(controls);
        for (pos, _, _, _, items, _) in &done {
            if *items {
                self.contents_changed(*pos);
            }
        }
        for (pos, f, flip, changed, _, _) in done {
            if flip
                && let Some(s) = self.block(pos)
                && let Some(&lit) = self.survival.furnace_lit.get(&s)
            {
                self.set_block(pos, lit);
            }
            if changed || f.idle() {
                self.save_furnace(pos, &f);
            }
        }
    }
}
