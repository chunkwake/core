//! Воронки.

use super::*;

/// Паузы воронок (`cooldownTime`) идут, только пока чанк тикает.
///
/// Очередь держит абсолютный срок, поэтому у чанка, ушедшего из симуляции,
/// запоминается тик остановки, а по возвращении сроки сдвигаются. Без этого
/// встречные воронки просыпались в одном тике и сбивались с ритма.
#[derive(Default)]
pub(super) struct HopperClock {
    /// Последний тик фазы воронок и набор чанков, который тогда тикал.
    last: u64,
    set: Arc<FastSet<(i32, i32)>>,
    stopped: FastMap<(i32, i32), u64>,
}

#[own_unit]
impl HopperClock {
    /// Остаток паузы воронки со сроком `due`.
    pub(super) fn left(&self, p: [i32; 3], due: u64, now: u64) -> u64 {
        let stop = self.stopped.get(&(p[0] >> 4, p[2] >> 4));
        due.saturating_sub(stop.copied().unwrap_or(now).min(now))
    }

    /// Чанк с воронками прочитан с диска: пауза ждёт первого тика чанка.
    pub(super) fn arrived(&mut self, c: (i32, i32), now: u64) {
        if !self.set.is_empty() && !self.set.contains(&c) {
            self.stopped.entry(c).or_insert(now);
        }
    }

    /// Новый тик: чанки, вышедшие из `set`, останавливаются, вернувшиеся идут дальше.
    fn turn(
        &mut self,
        now: u64,
        set: &Arc<FastSet<(i32, i32)>>,
        queue: &mut crate::ticks::TickQueue,
    ) {
        let stop = self.last + 1;
        // Измерение без игроков не тикает вовсе: стояли все.
        let slept = self.last != 0 && now > stop;
        self.last = now;
        if Arc::ptr_eq(&self.set, set) && !slept {
            return;
        }
        let ticks = |s: &FastSet<(i32, i32)>, c: &(i32, i32)| s.is_empty() || s.contains(c);
        let waiting: Vec<([i32; 3], u64)> = queue.iter().collect();
        let chunks: FastSet<(i32, i32)> = waiting
            .iter()
            .map(|(p, _)| (p[0] >> 4, p[2] >> 4))
            .collect();
        for c in &chunks {
            if ticks(&self.set, c) && (slept || !ticks(set, c)) {
                self.stopped.entry(*c).or_insert(stop);
            }
        }
        for (p, due) in waiting {
            let c = (p[0] >> 4, p[2] >> 4);
            let Some(&stop) = self.stopped.get(&c).filter(|_| ticks(set, &c)) else {
                continue;
            };
            // Срок поставили уже после остановки — он верный.
            let left = due.saturating_sub(stop);
            if left <= u64::from(crate::hoppers::COOLDOWN) {
                queue.schedule(p, now + left, true);
            }
        }
        self.stopped
            .retain(|c, _| chunks.contains(c) && !ticks(set, c));
        self.set = set.clone();
    }
}

#[own_unit]
impl PlayPlan {
    /// `TransferCooldown` воронок столбца `c` как в его записи.
    pub(super) fn stamp_hoppers(&self, now: u64, c: &mut ChunkColumn) {
        let hoppers = c.block_entities.iter_mut();
        let mut hoppers = hoppers
            .filter(|(_, be)| be.id == "minecraft:hopper")
            .peekable();
        if hoppers.peek().is_none() {
            return;
        }
        let queue = self.sim().hopper_ticks.lock().unwrap();
        let clock = self.sim().hopper_clock.lock().unwrap();
        for (p, be) in hoppers {
            let left = queue.due(*p).map_or(0, |at| clock.left(*p, at, now));
            be.nbt
                .insert("TransferCooldown".into(), Tag::Int(left as i32));
        }
    }

    /// Содержимое контейнера в `p` для воронок и выбрасывателей.
    pub(super) fn cont_get(&self, p: [i32; 3]) -> Option<Cont> {
        // `HopperBlockEntity.getContainerAt`: блок-контейнер, иначе
        // вагонетка с инвентарём в этой клетке.
        self.block_cont(p)
            .or_else(|| self.minecart_cont_at(p))
            .or_else(|| self.boat_cont_at(p))
    }

    pub(super) fn block_cont(&self, p: [i32; 3]) -> Option<Cont> {
        if cart_of(p).is_some() {
            return None;
        }
        let name = self.state_name(self.block(p)?).to_owned();
        // Проигрыватель — контейнер на один слот (`JukeboxBlockEntity`).
        if name == jukebox::JUKEBOX {
            return Some(Cont {
                parts: vec![p],
                slots: vec![self.jukebox_record(p)],
                furnace: false,
                name,
            });
        }
        if furnace_kind(&name).is_some() {
            let slots = self.with_furnace(p, |e| e.f.slots)?;
            return Some(Cont {
                parts: vec![p],
                slots: slots.to_vec(),
                furnace: true,
                name,
            });
        }
        container_entity(&name)?;
        let mut parts = vec![p];
        // Двойной сундук: правая половина первой (`CompoundContainer`).
        if let Some((other, right)) = self.chest_partner(p) {
            if right {
                parts.push(other)
            } else {
                parts.insert(0, other)
            }
        }
        let slots = parts
            .iter()
            .flat_map(|&q| self.container_items(q))
            .collect();
        Some(Cont {
            parts,
            slots,
            furnace: false,
            name,
        })
    }

    /// Записать контейнер и показать изменения тем, у кого он открыт.
    pub(super) fn cont_put(&self, c: &Cont) {
        if c.name == jukebox::JUKEBOX {
            let item = c.slots[0];
            if item != self.jukebox_record(c.parts[0]) {
                self.jukebox_set_item(c.parts[0], item);
            }
            return;
        }
        if c.furnace {
            if let [a, b, r] = c.slots[..] {
                self.set_furnace_slots(c.parts[0], [a, b, r], Uuid::nil());
            }
            return;
        }
        let n = c.slots.len() / c.parts.len();
        for (i, &p) in c.parts.iter().enumerate() {
            self.save_container(p, &c.slots[i * n..(i + 1) * n]);
        }
        let controls = self.controls.lock().unwrap();
        for tx in controls.values() {
            for &p in &c.parts {
                let _ = tx.send(Control::ContainerChanged(p));
            }
        }
    }

    /// `InventoryMoveItemEvent`: `None` — отменено, иначе предмет (плагин может заменить).
    pub(super) fn move_event(
        &self,
        from: &Cont,
        to: &Cont,
        source_first: bool,
        item: Stack,
    ) -> Option<Stack> {
        let reply = self.sync_event(Event::MoveItem, || {
            let (a, b) = (from.parts[0], to.parts[0]);
            format!(
                "{} {} {} {} {} {} {} {} {} {}",
                a[0],
                a[1],
                a[2],
                from.name,
                b[0],
                b[1],
                b[2],
                to.name,
                u8::from(source_first),
                crate::stack_nbt::to_line(item, self.item_name(item.item))
            )
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            Some(r) if r.starts_with("i ") => {
                crate::stack_nbt::from_line(&r[2..], |n| self.item_id(n))
                    .map(|s| Stack { count: 1, ..s })
                    .or(Some(item))
            }
            _ => Some(item),
        }
    }

    /// Контейнер рядом с воронкой и `HopperInventorySearchEvent`: плагин
    /// может отменить поиск или указать другой блок.
    fn hopper_search(&self, hopper: [i32; 3], at: [i32; 3], kind: &str) -> Option<Cont> {
        let found = self.cont_get(at);
        if !self.wants(Event::HopperInventorySearch) {
            return found;
        }
        let reply = self.sync_event(Event::HopperInventorySearch, || {
            format!(
                "{} {} {kind} {}",
                world_events::xyz(hopper),
                world_events::xyz(at),
                found.as_ref().map_or("-", |c| c.name.as_str())
            )
        });
        match reply.as_deref() {
            Some("-") => None,
            Some(r) if !r.is_empty() => {
                let mut f = r.split(' ').filter_map(|v| v.parse::<i32>().ok());
                match (f.next(), f.next(), f.next()) {
                    (Some(x), Some(y), Some(z)) => self.cont_get([x, y, z]),
                    _ => found,
                }
            }
            _ => found,
        }
    }

    /// `PrepareHopperTransferEvent`: биты запрещённых слотов чужого
    /// контейнера (приёмника при отдаче, источника при заборе).
    fn hopper_prepare(&self, from: &Cont, to: &Cont, push: bool) -> u64 {
        if !self.wants(Event::HopperPrepare) || from.slots.iter().all(Option::is_none) {
            return 0;
        }
        self.sync_event(Event::HopperPrepare, || {
            format!(
                "{} {} {} {} {}",
                world_events::xyz(from.parts[0]),
                from.name,
                world_events::xyz(to.parts[0]),
                to.name,
                u8::from(push)
            )
        })
        .and_then(|r| r.trim().parse::<u64>().ok())
        .unwrap_or(0)
    }

    /// Тик воронок (`HopperBlockEntity.pushItemsTick`).
    ///
    /// Перенос удался — пауза 8 тиков, срок держит `TickQueue`. Не удался —
    /// ваниль пробует снова каждый тик; здесь такая воронка засыпает и
    /// пробует, только когда рядом что-то изменилось: ответ был бы тем же.
    pub(super) fn tick_hoppers(&self) {
        let now = self.server_ticks.load(Ordering::Relaxed);
        let sim = self.sim();
        let ticking = self.block_ticking_set();
        {
            let mut queue = sim.hopper_ticks.lock().unwrap();
            let mut clock = sim.hopper_clock.lock().unwrap();
            clock.turn(now, &ticking, &mut queue);
        }
        let mut idle = std::mem::take(&mut *sim.idle_hoppers.lock().unwrap());
        if idle.is_empty() && sim.hopper_ticks.lock().unwrap().is_empty() {
            return;
        }
        // Воронка вне симуляции не переносит: срок остаётся на месте.
        let mut ready = self.take_ticking(&sim.hopper_ticks, now);
        if !idle.is_empty() {
            self.wake_hoppers(&mut idle, &mut ready);
        }
        {
            let order = sim.ticker_order.lock().unwrap();
            if !order.1.is_empty() {
                ready.sort_by_key(|p| order.1.get(p).copied().unwrap_or(0));
            }
        }
        for p in ready {
            // `None` — воронки здесь больше нет: срок не возвращаем.
            let Some(moved) = self.hopper_step(p) else {
                continue;
            };
            if moved {
                sim.hopper_ticks.lock().unwrap().schedule(
                    p,
                    now + u64::from(crate::hoppers::COOLDOWN),
                    true,
                );
            } else if self
                .block(p)
                .is_some_and(|s| self.survival.placement.prop(s, "enabled") != Some("false"))
            {
                let stamp = {
                    let world = self.dim_state().edited.read().unwrap();
                    self.hopper_stamp(&world, p)
                };
                idle.push((p, stamp));
            }
        }
        if !idle.is_empty() || !sim.hopper_ticks.lock().unwrap().is_empty() {
            self.mark_work();
        }
        sim.idle_hoppers.lock().unwrap().append(&mut idle);
    }

    /// Номера правок чанка воронки и чанка, в который она смотрит.
    fn hopper_stamp(&self, world: &Columns, p: [i32; 3]) -> [u64; 2] {
        let rev = |q: [i32; 3]| world.get(&(q[0] >> 4, q[2] >> 4)).map_or(0, |c| c.1);
        // Воронка не на краю чанка смотрит в него же.
        let inner = |v: i32| (1..15).contains(&(v & 15));
        if inner(p[0]) && inner(p[2]) {
            return [rev(p); 2];
        }
        let to = self
            .block(p)
            .and_then(|s| self.survival.placement.prop(s, "facing"))
            .and_then(|v| crate::redstone::DIRS.iter().position(|d| *d == v))
            .unwrap_or(0);
        [rev(p), rev(crate::redstone::step(p, to))]
    }

    /// Переносит из `idle` в `ready` воронки, вокруг которых что-то
    /// изменилось: блок или контейнер в чанке, предмет сверху, вагонетка.
    fn wake_hoppers(&self, idle: &mut Vec<([i32; 3], [u64; 2])>, ready: &mut Vec<[i32; 3]>) {
        let sim = self.sim();
        // Вагонетки и лодки с сундуком ездят, а плагин ждёт событие поиска
        // каждый тик.
        let always = !sim.minecarts.lock().unwrap().is_empty()
            || !sim.boats.lock().unwrap().is_empty()
            || self.wants(Event::HopperInventorySearch);
        let simulated = self.block_ticking_set();
        let drops: FastSet<(i32, i32)> = {
            let by_chunk = sim.dropped_by_chunk.lock().unwrap();
            by_chunk
                .iter()
                .filter(|(_, ids)| !ids.is_empty())
                .map(|(c, _)| *c)
                .collect()
        };
        let world = self.dim_state().edited.read().unwrap();
        let queue = sim.hopper_ticks.lock().unwrap();
        let due: FastSet<[i32; 3]> = ready.iter().copied().collect();
        idle.retain(|&(p, stamp)| {
            // Её уже поставили в очередь: сигнал или соседняя воронка.
            if due.contains(&p) || queue.contains(p) {
                return false;
            }
            let c = (p[0] >> 4, p[2] >> 4);
            if !simulated.is_empty() && !simulated.contains(&c) {
                return true;
            }
            // Предмет достаёт до воронки и из-за края чанка.
            let item = !drops.is_empty()
                && [(-1, -1), (-1, 1), (1, -1), (1, 1)]
                    .iter()
                    .any(|(dx, dz)| drops.contains(&((p[0] + dx) >> 4, (p[2] + dz) >> 4)));
            if !always && !item && self.hopper_stamp(&world, p) == stamp {
                return true;
            }
            ready.push(p);
            false
        });
    }

    /// `TransferCooldown` воронки сейчас: в блок-сущности он не обновляется.
    pub(super) fn hopper_cooldown(&self, p: [i32; 3]) -> i32 {
        let now = self.server_ticks.load(Ordering::Relaxed);
        let queue = self.sim().hopper_ticks.lock().unwrap();
        let clock = self.sim().hopper_clock.lock().unwrap();
        queue.due(p).map_or(0, |at| clock.left(p, at, now) as i32)
    }

    /// Куда в контейнер `t` с грани `face` можно положить `st`
    /// (`canPlaceItemThroughFace`/`canPlaceItem`) и сколько в слоте предела.
    pub(super) fn insert_target(&self, t: &Cont, st: Stack, face: usize) -> (Vec<usize>, i32) {
        use crate::hoppers as hp;
        let max = self.max_stack(st.item);
        if t.name == jukebox::JUKEBOX {
            // `canPlaceItem`: пластинка и только в пустой.
            let ok = t.slots[0].is_none() && self.is_jukebox_disc(Some(st));
            return (if ok { vec![0] } else { Vec::new() }, 1);
        }
        if t.name == crafter::CRAFTER {
            return (self.crafter_allowed(t.parts[0], &t.slots, st), max);
        }
        if t.name == "minecraft:chiseled_bookshelf" {
            // `ChiseledBookShelfBlockEntity.acceptsItemType`:
            // только `#minecraft:bookshelf_books`, по одному в слот.
            let book = self
                .survival
                .item_tags
                .get("minecraft:bookshelf_books")
                .is_some_and(|tag| tag.contains(self.item_name(st.item)));
            return (if book { (0..6).collect() } else { Vec::new() }, 1);
        }
        if t.name == "minecraft:brewing_stand" {
            let item = self.item_name(st.item);
            let bottle = matches!(
                item,
                "minecraft:potion"
                    | "minecraft:splash_potion"
                    | "minecraft:lingering_potion"
                    | "minecraft:glass_bottle"
            );
            let slots = if face == 1 {
                if self
                    .survival
                    .brewing
                    .recipes
                    .keys()
                    .any(|key| key.2 == st.item)
                {
                    vec![3]
                } else {
                    Vec::new()
                }
            } else if face == 0 {
                Vec::new()
            } else if item == "minecraft:blaze_powder" {
                vec![4]
            } else if bottle {
                (0..3).collect()
            } else {
                Vec::new()
            };
            return (slots, if bottle { 1 } else { max });
        }
        (
            hp::insert_slots(t.furnace, t.slots.len(), face, self.is_fuel(st.item)),
            max,
        )
    }

    /// `HopperBlockEntity.tryMoveItems`: отдать один предмет вперёд, взять один
    /// сверху (из контейнера или с земли). `None` — воронки здесь больше нет.
    pub(super) fn hopper_step(&self, p: [i32; 3]) -> Option<bool> {
        use crate::hoppers as hp;
        let s = self.block(p)?;
        if !chunkwake_world::has_extra(s, chunkwake_world::extra::HOPPER) {
            return None;
        }
        let pl = &self.survival.placement;
        if pl.prop(s, "enabled") == Some("false") {
            return Some(false);
        }
        let mut me = self.cont_get(p)?;
        let mut moved = false;
        let f = pl
            .prop(s, "facing")
            .and_then(|v| crate::redstone::DIRS.iter().position(|d| *d == v))
            .unwrap_or(0);
        self.furnace_before(p, crate::redstone::step(p, f));
        self.furnace_before(p, crate::redstone::step(p, 1));
        moved |= f == 0 && self.hopper_compost(p, &mut me);
        // Отдать: первый непустой слот, что влезает в цель.
        if me.slots.iter().any(Option::is_some)
            && let Some(mut t) = self.hopper_search(p, crate::redstone::step(p, f), "DESTINATION")
        {
            let denied = self.hopper_prepare(&me, &t, true);
            for i in 0..me.slots.len() {
                let Some(st) = me.slots[i] else { continue };
                let (mut allowed, cap) = self.insert_target(&t, st, f ^ 1);
                allowed.retain(|&slot| !slot_denied(denied, slot));
                let slot_max = |_: i32| cap;
                let mut trial = t.slots.clone();
                if !hp::insert_one(&mut trial, &allowed, st, slot_max) {
                    continue;
                }
                let one = Stack { count: 1, ..st };
                let Some(item) = self.move_event(&me, &t, true, one) else {
                    break;
                };
                if item == one {
                    t.slots = trial;
                } else if !hp::insert_one(&mut t.slots, &allowed, item, slot_max) {
                    break;
                }
                hp::take_one(&mut me.slots, i);
                if t.name == "minecraft:hopper" && t.slots.iter().flatten().count() == 1 {
                    // Пустая воронка, получив предмет, ждёт 8 тиков, считая
                    // этот: 8, если свой тик ещё впереди, иначе 7.
                    let now = self.server_ticks.load(Ordering::Relaxed);
                    self.sim().hopper_ticks.lock().unwrap().schedule(
                        t.parts[0],
                        now + u64::from(hp::COOLDOWN) - 1,
                        true,
                    );
                    self.mark_work();
                }
                self.cont_put(&t);
                moved = true;
                break;
            }
        }
        // Взять сверху.
        let full = me
            .slots
            .iter()
            .all(|s| s.is_some_and(|s| s.count >= self.max_stack(s.item)));
        let above = crate::redstone::step(p, 1);
        if !full {
            if let Some(level) = self
                .block(above)
                .filter(|&b| self.state_name(b) == "minecraft:composter")
                .and_then(|b| pl.prop(b, "level"))
            {
                moved |= level == "8" && self.hopper_empty_composter(above, &mut me);
            } else if let Some(mut a) = self.hopper_search(p, above, "SOURCE") {
                moved |= self.hopper_pull(&mut a, &mut me);
            } else if !self
                .block(above)
                .is_some_and(|b| (0..6).all(|d| pl.sturdy(b, d)))
            {
                moved |= self.hopper_suck(p, &mut me, |d| crate::hoppers::in_suck_area(p, d));
            }
        }
        if moved {
            self.cont_put(&me);
        }
        Some(moved)
    }

    /// Печь старше воронки тикает до неё (`Level.blockEntityTickers` идёт в
    /// порядке появления), а общий тик печей — после всех воронок.
    fn furnace_before(&self, hopper: [i32; 3], at: [i32; 3]) {
        let older = {
            let order = self.sim().ticker_order.lock().unwrap();
            match (order.1.get(&at), order.1.get(&hopper)) {
                (Some(a), Some(b)) => a < b,
                _ => false,
            }
        };
        if older
            && self
                .block(at)
                .is_some_and(|s| furnace_kind(self.state_name(s)).is_some())
        {
            self.furnace_pass(Some(at));
        }
    }

    /// `ComposterBlock.InputContainer`: воронка сверху кормит компостер.
    fn hopper_compost(&self, p: [i32; 3], me: &mut Cont) -> bool {
        let at = crate::redstone::step(p, 0);
        let Some(s) = self
            .block(at)
            .filter(|&s| self.state_name(s) == "minecraft:composter")
        else {
            return false;
        };
        if matches!(self.survival.placement.prop(s, "level"), Some("7" | "8")) {
            return false;
        }
        for i in 0..me.slots.len() {
            let Some(st) = me.slots[i].filter(|st| self.compost_percent(st.item) > 0) else {
                continue;
            };
            let to = Cont {
                parts: vec![at],
                slots: vec![None],
                furnace: false,
                name: "minecraft:composter".into(),
            };
            let one = Stack { count: 1, ..st };
            if self.move_event(me, &to, true, one).is_none() {
                return false;
            }
            let Some(raised) = self.add_compost(at, s, st, None) else {
                return false;
            };
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, 1500, at, i32::from(raised), false),
            );
            crate::hoppers::take_one(&mut me.slots, i);
            return true;
        }
        false
    }

    /// `ComposterBlock.OutputContainer`: костная мука уходит в воронку снизу.
    fn hopper_empty_composter(&self, at: [i32; 3], me: &mut Cont) -> bool {
        let Some(meal) = self.item_id("minecraft:bone_meal") else {
            return false;
        };
        let one = Stack::new(meal, 1);
        let all: Vec<usize> = (0..me.slots.len()).collect();
        let mut trial = me.slots.clone();
        if !crate::hoppers::insert_one(&mut trial, &all, one, |i| self.max_stack(i)) {
            return false;
        }
        let from = Cont {
            parts: vec![at],
            slots: vec![Some(one)],
            furnace: false,
            name: "minecraft:composter".into(),
        };
        if self.move_event(&from, me, false, one).is_none() {
            return false;
        }
        me.slots = trial;
        if let Some(n) = self
            .block(at)
            .and_then(|s| self.survival.placement.with_prop(s, "level", "0"))
        {
            self.set_block(at, n);
            self.wake_near(at);
        }
        true
    }

    /// Взять один предмет из контейнера `a` в воронку `me`
    /// (`HopperBlockEntity.suckInItems`, ветка с контейнером сверху).
    pub(super) fn hopper_pull(&self, a: &mut Cont, me: &mut Cont) -> bool {
        use crate::hoppers as hp;
        let max = |item: i32| self.max_stack(item);
        let all: Vec<usize> = (0..me.slots.len()).collect();
        // `JukeboxBlockEntity.canTakeItem`: только если у воронки есть пустой слот.
        if a.name == jukebox::JUKEBOX && me.slots.iter().all(Option::is_some) {
            return false;
        }
        let source_slots = if a.name == "minecraft:brewing_stand" {
            vec![0, 1, 2, 3]
        } else {
            hp::extract_slots(a.furnace, a.slots.len())
        };
        let denied = self.hopper_prepare(a, me, false);
        for i in source_slots {
            if slot_denied(denied, i) {
                continue;
            }
            let Some(st) = a.slots[i] else { continue };
            // `ShulkerBoxBlockEntity.canPlaceItemThroughFace`: шалкер
            // нельзя положить в шалкер.
            if me.name.ends_with("shulker_box") && self.item_name(st.item).ends_with("shulker_box")
            {
                continue;
            }
            if a.name == "minecraft:brewing_stand"
                && i == 3
                && self.item_name(st.item) != "minecraft:glass_bottle"
            {
                continue;
            }
            if a.furnace && i == 1 && self.item_name(st.item) != "minecraft:bucket" {
                continue;
            }
            let mut trial = me.slots.clone();
            if !hp::insert_one(&mut trial, &all, st, max) {
                continue;
            }
            if self
                .move_event(a, me, false, Stack { count: 1, ..st })
                .is_none()
            {
                break;
            }
            me.slots = trial;
            hp::take_one(&mut a.slots, i);
            self.cont_put(a);
            return true;
        }
        false
    }

    /// Воронка втягивает предметы с земли над собой (`addItem(container, ItemEntity)`);
    /// `p` — клетка для событий плагинов, `inside` — попадает ли предмет в зону.
    pub(super) fn hopper_suck(
        &self,
        p: [i32; 3],
        me: &mut Cont,
        inside: impl Fn([f64; 3]) -> bool,
    ) -> bool {
        // Область всасывания — чуть больше блока, то есть 1–2 чанка.
        let center = [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5];
        let found: Vec<(i32, Stack)> = self
            .drops_near(center, 1)
            .into_iter()
            .filter(|(_, d)| inside(d.pos))
            .map(|(id, d)| (id, d.stack))
            .collect();
        let mut any = false;
        for (id, st) in found {
            if self
                .sync_event(Event::HopperPickup, || {
                    format!(
                        "{} {} {} {id} {}",
                        p[0],
                        p[1],
                        p[2],
                        crate::stack_nbt::to_line(st, self.item_name(st.item))
                    )
                })
                .is_some_and(|r| r.trim() == "c")
            {
                continue;
            }
            let left = crate::hoppers::insert_all(&mut me.slots, st, |i| self.max_stack(i));
            if left == st.count {
                continue;
            }
            any = true;
            let mut dropped = self.sim().dropped.lock().unwrap();
            if left == 0 {
                dropped.remove(&id);
                drop(dropped);
                self.mark_drops_dirty();
                self.hub.remove_tracked(&[id]);
            } else if let Some(d) = dropped.get_mut(&id) {
                d.stack.count = left;
                let stack = d.stack;
                drop(dropped);
                self.hub.send_about(
                    id,
                    chunkwake_protocol::inventory::set_entity_item(
                        self.ids.set_entity_data,
                        id,
                        Some(stack),
                    ),
                );
            }
        }
        any
    }
}

/// Бит слота в маске `PrepareHopperTransferEvent`.
fn slot_denied(mask: u64, slot: usize) -> bool {
    slot < 64 && mask >> slot & 1 != 0
}
