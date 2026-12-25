//! Поршни в мире.

use super::*;

/// Движение одной сущности в пачке тика: кадр(ы) дельты и состояние для спавна.
pub(super) struct MoveItem {
    pub(super) e: EntityRef,
    pub(super) frame: Vec<u8>,
}

/// Состояние `minecraft:air`.
/// Контейнер для воронок: позиции частей, слоты подряд, печь ли, имя блока.
pub(super) struct Cont {
    pub(super) parts: Vec<[i32; 3]>,
    pub(super) slots: Vec<Slot>,
    pub(super) furnace: bool,
    pub(super) name: String,
}

/// Едущий блок (`PistonMovingBlockEntity`): одна клетка `moving_piston`.
#[derive(Clone)]
pub(super) struct Moving {
    pub(super) p: [i32; 3],
    /// Что встанет на место, доехав.
    pub(super) state: u32,
    pub(super) be: Option<BlockEntity>,
    /// Куда смотрит поршень и выдвигается ли он.
    pub(super) facing: usize,
    pub(super) extending: bool,
    /// Голова или основание самого поршня (`isSourcePiston`).
    pub(super) source: bool,
    /// Тик сервера, в который блок доедет.
    pub(super) due: u64,
}

/// `BlockEventData` поршня: 0 — выдвинуться, 1 — втянуться, 2 — втянуться,
/// бросив блок, который ещё едет.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct PistonEvent {
    p: [i32; 3],
    kind: u8,
    facing: usize,
    sticky: bool,
}

/// От создания `moving_piston` до посадки: первый тик блок-сущности
/// проходит в том же тике, посадка — на третьем.
const LAND_AFTER: u64 = 2;

#[own_unit]
impl PlayPlan {
    /// Направление поршня и липкий ли он; `None` — это не поршень.
    fn piston_at(&self, p: [i32; 3]) -> Option<(u32, usize, bool)> {
        let s = self.block(p)?;
        let name = self.state_name(s);
        if !crate::pistons::is_piston(name) {
            return None;
        }
        let sticky = name == "minecraft:sticky_piston";
        let facing = self.survival.placement.prop(s, "facing")?;
        let f = crate::redstone::DIRS.iter().position(|d| *d == facing)?;
        Some((s, f, sticky))
    }

    /// Правила поршней над миром, где клетка `gone` считается пустой.
    fn with_pistons<R>(
        &self,
        gone: Option<[i32; 3]>,
        run: impl FnOnce(&crate::pistons::Ctx<'_>, &crate::redstone::World<'_>) -> R,
    ) -> R {
        let pl = &self.survival.placement;
        let at = |q: [i32; 3]| {
            if Some(q) == gone {
                AIR
            } else {
                self.block(q).unwrap_or(AIR)
            }
        };
        let hardness = |st: u32| {
            self.survival
                .hardness
                .get(st as usize)
                .copied()
                .unwrap_or(0.0)
        };
        let w = crate::redstone::World {
            pl,
            at: &at,
            output: &|q| self.redstone_output(q),
            analog: &|q, d| self.analog_at(q, d),
            frame: &|q, d| self.item_frame_signal(q, d),
        };
        let c = crate::pistons::Ctx {
            pl,
            at: &at,
            hardness: &hardness,
            min_y: self.min_y(),
            max_y: self.min_y() + self.template().height() as i32 - 1,
        };
        run(&c, &w)
    }

    /// Поршень в `p`: нужно ли выдвинуться или втянуться (`checkIfExtend`).
    /// Само движение — событие блока, его разбирает [`Self::run_block_events`].
    pub(super) fn check_piston(&self, p: [i32; 3]) {
        let Some((s, f, sticky)) = self.piston_at(p) else {
            return;
        };
        let extended = self.survival.placement.prop(s, "extended") == Some("true");
        let should = self.with_pistons(None, |c, w| c.powered(w, p, f));
        if should == extended {
            return;
        }
        let kind = if should {
            if self
                .with_pistons(None, |c, _| crate::pistons::resolve(c, p, f, true))
                .is_none()
            {
                return;
            }
            0
        } else {
            let front = crate::redstone::step(crate::redstone::step(p, f), f);
            let now = self.server_ticks.load(Ordering::Relaxed);
            let handling = self.sim().handling_tick.load(Ordering::Relaxed);
            let riding =
                self.sim().piston_moves.lock().unwrap().iter().any(|m| {
                    m.p == front && m.facing == f && m.extending && (handling || now < m.due)
                });
            if riding { 2 } else { 1 }
        };
        let event = PistonEvent {
            p,
            kind,
            facing: f,
            sticky,
        };
        let mut queue = self.sim().block_events.lock().unwrap();
        if !queue.contains(&event) {
            queue.push_back(event);
            drop(queue);
            self.mark_work();
        }
    }

    /// `ServerLevel.runBlockEvents`: события поршней, включая те, что
    /// появились по ходу; поршни вне тикающих чанков ждут.
    pub(super) fn run_block_events(&self) {
        if self.sim().block_events.lock().unwrap().is_empty() {
            return;
        }
        let ticking = self.block_ticking_set();
        let mut later = Vec::new();
        loop {
            let Some(e) = self.sim().block_events.lock().unwrap().pop_front() else {
                break;
            };
            if !ticking.is_empty() && !ticking.contains(&(e.p[0] >> 4, e.p[2] >> 4)) {
                later.push(e);
                continue;
            }
            let Some((s, f, sticky)) = self.piston_at(e.p) else {
                continue;
            };
            if sticky == e.sticky && self.trigger_piston(e, s, f) {
                let name = self.state_name(s);
                let block = self.survival.block_types.get(name).copied().unwrap_or(0);
                self.hub.send(
                    None,
                    play::block_event(self.ids.block_event, e.p, e.kind, e.facing as u8, block),
                );
            }
        }
        if !later.is_empty() {
            self.sim().block_events.lock().unwrap().extend(later);
            self.mark_work();
        }
    }

    /// `PistonBaseBlock.triggerEvent`; `true` — движение началось.
    fn trigger_piston(&self, e: PistonEvent, s: u32, f: usize) -> bool {
        use crate::pistons as ps;
        let pl = &self.survival.placement;
        let p = e.p;
        let powered = self.with_pistons(None, |c, w| c.powered(w, p, f));
        let extended = pl.with_prop(s, "extended", "true").unwrap_or(s);
        if powered && e.kind != 0 {
            self.set_block(p, extended);
            return false;
        }
        if !powered && e.kind == 0 {
            return false;
        }
        let head = crate::redstone::step(p, f);
        let front = crate::redstone::step(head, f);
        let volume = 0.5;
        if e.kind == 0 {
            let Some(plan) = self.with_pistons(None, |c, _| ps::resolve(c, p, f, true)) else {
                return false;
            };
            if self.piston_event(p, f, true, &plan.push) {
                return false;
            }
            let mut touched = self.move_blocks(p, &plan, f, true, e.sticky);
            self.set_block(p, extended);
            touched.extend_from_slice(&crate::redstone::around(p));
            self.redstone_update(&touched);
            let pitch = rand::random::<f32>() * 0.25 + 0.6;
            self.block_sound(None, "minecraft:block.piston.extend", p, volume, pitch);
            return true;
        }
        // Тянуть ли блок за головой: ещё едущий липкий поршень бросает.
        let front_state = self.block(front).unwrap_or(AIR);
        let pulls = e.sticky
            && e.kind == 1
            && front_state != AIR
            && self.state_name(front_state) != "minecraft:moving_piston"
            && self.with_pistons(None, |c, _| c.reaction(front_state)) == ps::Reaction::Normal;
        let plan = if pulls {
            // `moveBlocks` убирает голову до поиска: иначе она — неподвижный блок на пути.
            self.with_pistons(Some(head), |c, _| ps::resolve(c, p, f, false))
        } else {
            None
        };
        let moved = plan.as_ref().map_or(&[][..], |pl| &pl.push[..]);
        if self.piston_event(p, f, false, moved) {
            return false;
        }
        self.land_early(head);
        let base = pl.with_prop(s, "extended", "false").unwrap_or(s);
        self.start_moving(p, base, None, f, false, true, e.sticky);
        self.redstone_update(&crate::redstone::around(p));
        // Блок, который этот поршень ещё толкает, встаёт на место, и голову
        // тогда никто не снимает: её уже убрала посадка.
        let dropped = e.sticky
            && self
                .sim()
                .piston_moves
                .lock()
                .unwrap()
                .iter()
                .any(|m| m.p == front && m.facing == f && m.extending)
            && self.land_early(front);
        if !dropped {
            self.set_block(head, AIR);
            let mut touched = match plan {
                Some(plan) => self.move_blocks(p, &plan, f, false, e.sticky),
                None => Vec::new(),
            };
            touched.extend_from_slice(&crate::redstone::around(head));
            self.redstone_update(&touched);
        }
        let pitch = rand::random::<f32>() * 0.15 + 0.6;
        self.block_sound(None, "minecraft:block.piston.contract", p, volume, pitch);
        true
    }

    /// `moving_piston` с направлением и типом. Липким бывает только сам
    /// поршень (голова и основание), толкаемые блоки — всегда обычные.
    fn moving_state(&self, f: usize, sticky: bool) -> Option<u32> {
        let pl = &self.survival.placement;
        let d = *self
            .survival
            .block_defaults
            .get("minecraft:moving_piston")?;
        pl.with_prop(d, "facing", crate::redstone::DIRS[f])
            .and_then(|d| pl.with_prop(d, "type", if sticky { "sticky" } else { "normal" }))
    }

    /// Поставить в `p` `moving_piston`, который станет `state`. Прежнее
    /// незаконченное движение в эту клетку уже не приедет.
    #[allow(clippy::too_many_arguments)]
    fn start_moving(
        &self,
        p: [i32; 3],
        state: u32,
        be: Option<BlockEntity>,
        facing: usize,
        extending: bool,
        source: bool,
        sticky: bool,
    ) {
        let Some(moving) = self.moving_state(facing, source && sticky) else {
            return;
        };
        let due = self.server_ticks.load(Ordering::Relaxed) + LAND_AFTER;
        let entry = Moving {
            p,
            state,
            be,
            facing,
            extending,
            source,
            due,
        };
        self.set_block(p, moving);
        // Полный NBT пишем сами: иначе после сохранения и загрузки чанка
        // `moving_piston` останется навсегда.
        self.put_block_entity(p, Some(self.moving_be(&entry, 0.0)));
        let mut moves = self.sim().piston_moves.lock().unwrap();
        moves.retain(|m| m.p != p);
        moves.push(entry);
        drop(moves);
        self.mark_work();
    }

    /// NBT `PistonMovingBlockEntity`; переносимая блок-сущность — своим ключом.
    fn moving_be(&self, m: &Moving, progress: f32) -> BlockEntity {
        let mut nbt = Compound::new();
        nbt.insert("blockState".into(), self.state_to_nbt(m.state));
        nbt.insert("facing".into(), Tag::Byte(m.facing as i8));
        nbt.insert("progress".into(), Tag::Float(progress));
        nbt.insert("extending".into(), Tag::Byte(i8::from(m.extending)));
        nbt.insert("source".into(), Tag::Byte(i8::from(m.source)));
        if let Some(carried) = &m.be {
            nbt.insert(
                "chunkwake:carried_id".into(),
                Tag::String(carried.id.clone()),
            );
            nbt.insert(
                "chunkwake:carried".into(),
                Tag::Compound(carried.nbt.clone()),
            );
        }
        BlockEntity {
            id: "minecraft:piston".into(),
            nbt,
        }
    }

    /// Блок в движении из файла чанка. Доехавшему до половины остаётся на
    /// тик меньше.
    pub(super) fn moving_from_nbt(&self, p: [i32; 3], nbt: &Compound) -> Option<Moving> {
        let state = match nbt.get("blockState") {
            Some(tag) => self.state_from_nbt(tag)?,
            None => self.parse_state(nbt.get("chunkwake:state")?.as_str()?)?,
        };
        let num = |key: &str| nbt.get(key).and_then(Tag::as_i64).unwrap_or(0);
        let be = match (
            nbt.get("chunkwake:carried_id"),
            nbt.get("chunkwake:carried"),
        ) {
            (Some(Tag::String(id)), Some(Tag::Compound(nbt))) => Some(BlockEntity {
                id: id.clone(),
                nbt: nbt.clone(),
            }),
            _ => None,
        };
        let half = matches!(nbt.get("progress"), Some(Tag::Float(v)) if *v >= 0.5);
        let left = if half { 2 } else { 3 };
        Some(Moving {
            p,
            state,
            be,
            facing: num("facing").clamp(0, 5) as usize,
            extending: num("extending") != 0,
            source: num("source") != 0,
            due: self.server_ticks.load(Ordering::Relaxed) + left,
        })
    }

    /// `moveBlocks`: ломает хрупкие, освобождает старые места, ставит
    /// `moving_piston` на новые (и на место головы). Возвращает места, чьих
    /// соседей надо обновить.
    fn move_blocks(
        &self,
        p: [i32; 3],
        plan: &crate::pistons::Plan,
        facing: usize,
        extending: bool,
        sticky: bool,
    ) -> Vec<[i32; 3]> {
        let dir = if extending { facing } else { facing ^ 1 };
        for &d in plan.destroy.iter().rev() {
            if let Some(ds) = self.block(d) {
                self.pop_block_by(d, ds, Some(crate::redstone::step(d, dir ^ 1)));
            }
        }
        let rows: Vec<_> = plan
            .push
            .iter()
            .map(|&q| {
                (
                    crate::redstone::step(q, dir),
                    self.block(q).unwrap_or(AIR),
                    self.block_entity(q),
                )
            })
            .collect();
        for (to, state, be) in rows.iter().rev() {
            self.start_moving(*to, *state, be.clone(), facing, extending, false, sticky);
        }
        let head = crate::redstone::step(p, facing);
        if extending {
            let pl = &self.survival.placement;
            let ty = if sticky { "sticky" } else { "normal" };
            let state = self
                .survival
                .block_defaults
                .get("minecraft:piston_head")
                .and_then(|&d| pl.with_prop(d, "facing", crate::redstone::DIRS[facing]))
                .and_then(|d| pl.with_prop(d, "type", ty))
                .and_then(|d| pl.with_prop(d, "short", "false"));
            if let Some(state) = state {
                self.start_moving(head, state, None, facing, true, true, sticky);
            }
        }
        for &q in &plan.push {
            if !rows.iter().any(|r| r.0 == q) && !(extending && q == head) {
                self.set_block(q, AIR);
                self.put_block_entity(q, None);
            }
        }
        let mut touched = Vec::new();
        for &q in plan.destroy.iter().chain(plan.push.iter().rev()) {
            touched.extend_from_slice(&crate::redstone::around(q));
        }
        if extending {
            touched.extend_from_slice(&crate::redstone::around(head));
        }
        touched
    }

    /// Тик едущих блоков: кто доехал — встаёт, по одному и с обновлением
    /// соседей, в порядке начала движения.
    pub(super) fn finish_moves(&self, now: u64) {
        let (due, half): (Vec<Moving>, Vec<Moving>) = {
            let mut moves = self.sim().piston_moves.lock().unwrap();
            if moves.is_empty() {
                return;
            }
            let (due, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut *moves)
                .into_iter()
                .partition(|m| m.due <= now);
            *moves = keep;
            let half = moves.iter().filter(|m| m.due == now + 1).cloned().collect();
            (due, half)
        };
        // Половина пути: столько `saveAdditional` запишет до следующего тика.
        for m in half {
            if self.is_moving(m.p) {
                self.put_block_entity(m.p, Some(self.moving_be(&m, 0.5)));
            }
        }
        for m in due {
            self.land(&m, m.state);
        }
    }

    /// `PistonMovingBlockEntity.finalTick`: блок, ещё едущий в `p`, встаёт
    /// сразу, а голова или основание поршня исчезает. `true` — он там ехал.
    fn land_early(&self, p: [i32; 3]) -> bool {
        let found = {
            let mut moves = self.sim().piston_moves.lock().unwrap();
            let i = moves.iter().position(|m| m.p == p);
            i.map(|i| moves.remove(i))
        };
        let Some(m) = found else { return false };
        self.land(&m, if m.source { AIR } else { m.state });
        true
    }

    fn is_moving(&self, p: [i32; 3]) -> bool {
        self.block(p)
            .is_some_and(|s| self.state_name(s) == "minecraft:moving_piston")
    }

    /// Настоящий блок вместо `moving_piston`.
    fn land(&self, m: &Moving, state: u32) {
        if !self.is_moving(m.p) {
            return;
        }
        self.set_block(m.p, state);
        self.put_block_entity(m.p, m.be.clone().filter(|_| state != AIR));
        let mut touched = crate::redstone::around(m.p).to_vec();
        touched.extend(self.settle_block(m.p));
        self.redstone_update(&touched);
    }

    /// Есть ли что делать [`Self::settle_block`]: заливка большой области
    /// не должна обходить блоки, которым соседи безразличны.
    pub(super) fn settles(&self, state: u32) -> bool {
        chunkwake_world::has_flag(state, chunkwake_world::flags::OBSERVER)
            || self.is_kind(state, kinds::LEAVES)
            || self.survival.placement.connects(state)
            || self.state_name(state).ends_with("rail")
            || self.state_name(state).ends_with("campfire")
    }

    /// `Block.updateFromNeighbourShapes` и `onPlace` поставленного блока: то,
    /// что он делает по соседям сам, без их изменений. Возвращает места, чьих
    /// соседей надо обновить.
    pub(super) fn settle_block(&self, p: [i32; 3]) -> Vec<[i32; 3]> {
        let Some(s) = self.block(p) else {
            return Vec::new();
        };
        let mut touched = Vec::new();
        let pl = &self.survival.placement;
        if chunkwake_world::has_flag(s, chunkwake_world::flags::OBSERVER) {
            if pl.prop(s, "powered") != Some("true") {
                self.schedule(p, 2);
            } else if !self.sim().redstone_ticks.lock().unwrap().contains(p)
                && let Some(off) = pl.with_prop(s, "powered", "false")
            {
                // `ObserverBlock.onPlace`: включён, а своего тика нет.
                self.set_block(p, off);
                let back = self.with_pistons(None, |_, w| w.observer_back(p));
                touched.extend_from_slice(&crate::redstone::around(back));
            }
            return touched;
        }
        if self.is_kind(s, kinds::LEAVES) {
            self.schedule(p, 1);
        }
        for q in self.update_connections(p) {
            touched.extend_from_slice(&crate::redstone::around(q));
        }
        // `BaseRailBlock.onPlace` → `updateDir`: форма нового рельса и соседей.
        if self.state_name(s).ends_with("rail") {
            for (q, st) in pl.rails(p, &|q| self.block(q).unwrap_or(AIR)) {
                self.set_block(q, st);
                touched.extend_from_slice(&crate::redstone::around(q));
            }
        }
        touched
    }

    /// `BlockPistonExtendEvent` / `BlockPistonRetractEvent`; `true` — отменено.
    pub(super) fn piston_event(
        &self,
        p: [i32; 3],
        f: usize,
        extend: bool,
        moved: &[[i32; 3]],
    ) -> bool {
        self.sync_event(Event::Piston, || {
            let list: Vec<String> = moved
                .iter()
                .map(|q| format!("{},{},{}", q[0], q[1], q[2]))
                .collect();
            format!(
                "{} {} {} {} {} {}",
                p[0],
                p[1],
                p[2],
                crate::redstone::DIRS[f],
                u8::from(extend),
                list.join(";")
            )
        })
        .is_some_and(|r| r.trim() == "c")
    }

    /// Сломана голова поршня — ломается и основание; сломано выдвинутое основание — исчезает голова.
    pub(super) fn piston_broken(&self, pos: [i32; 3], old: u32) {
        let pl = &self.survival.placement;
        let name = self.state_name(old);
        let Some(f) = pl
            .prop(old, "facing")
            .and_then(|v| crate::redstone::DIRS.iter().position(|d| *d == v))
        else {
            return;
        };
        if name == "minecraft:piston_head" {
            let base = crate::redstone::step(pos, f ^ 1);
            if let Some(b) = self.block(base)
                && crate::pistons::is_piston(self.state_name(b))
                && pl.prop(b, "extended") == Some("true")
            {
                self.pop_block(base, b);
            }
        } else if crate::pistons::is_piston(name) && pl.prop(old, "extended") == Some("true") {
            let head = crate::redstone::step(pos, f);
            if self
                .block(head)
                .is_some_and(|h| self.state_name(h) == "minecraft:piston_head")
            {
                self.set_block(head, AIR);
            }
        }
    }
}
