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

/// Блоки на конечных местах после движения поршня.
pub(super) type Moves = Vec<([i32; 3], u32, Option<BlockEntity>)>;

#[own_unit]
impl PlayPlan {
    /// Поршень в `p`: выдвинуться или втянуться по сигналу (`checkIfExtend`).
    pub(super) fn check_piston(&self, p: [i32; 3]) {
        use crate::pistons as ps;
        let Some(s) = self.block(p) else { return };
        let pl = &self.survival.placement;
        let name = self.state_name(s).to_owned();
        let Some(f) = pl
            .prop(s, "facing")
            .and_then(|v| crate::redstone::DIRS.iter().position(|d| *d == v))
        else {
            return;
        };
        let extended = pl.prop(s, "extended") == Some("true");
        let at = |q: [i32; 3]| self.block(q).unwrap_or(AIR);
        let w = crate::redstone::World {
            pl,
            at: &at,
            output: &|q| self.redstone_output(q),
            analog: &|q, d| self.analog_at(q, d),
            frame: &|q, d| self.item_frame_signal(q, d),
        };
        let hardness = |st: u32| {
            self.survival
                .hardness
                .get(st as usize)
                .copied()
                .unwrap_or(0.0)
        };
        let c = ps::Ctx {
            pl,
            at: &at,
            hardness: &hardness,
            min_y: self.min_y(),
            max_y: self.min_y() + self.template().height() as i32 - 1,
        };
        let should = c.powered(&w, p, f);
        if should == extended {
            return;
        }
        let head = crate::redstone::step(p, f);
        let front = crate::redstone::step(head, f);
        // Втягивание во время выдвижения (`triggerEvent`): движение доезжает сразу,
        // а липкий не тянет блок, который ещё ехал (тип 2 — «выплёвывает»).
        let mut spit = false;
        if !should {
            let front_moving = self
                .sim()
                .piston_moves
                .lock()
                .unwrap()
                .iter()
                .any(|(_, m)| m.iter().any(|(q, _, _)| *q == front));
            if self.land_now(&[p, head, front]) {
                spit = front_moving;
            }
        }
        // Выдвижение, пока ещё едет, — проверить после остановки.
        if should
            && self
                .sim()
                .piston_moves
                .lock()
                .unwrap()
                .iter()
                .any(|(_, m)| m.iter().any(|(q, _, _)| *q == p || *q == head))
        {
            self.schedule(p, ps::MOVE_TICKS);
            return;
        }
        let sticky = name == "minecraft:sticky_piston";
        let ty = if sticky { "sticky" } else { "normal" };
        let block = self
            .survival
            .block_types
            .get(name.as_str())
            .copied()
            .unwrap_or(0);
        let mut finals = Vec::new();
        if should {
            let Some(plan) = ps::resolve(&c, p, f, true) else {
                return;
            };
            if self.piston_event(p, f, true, &plan.push) {
                return;
            }
            self.hub.send(
                None,
                play::block_event(self.ids.block_event, p, 0, f as u8, block),
            );
            self.piston_move(&plan, f, f, ty, &mut finals);
            self.claim(&[head]);
            let head_final = self
                .survival
                .block_defaults
                .get("minecraft:piston_head")
                .and_then(|&d| pl.with_prop(d, "facing", crate::redstone::DIRS[f]))
                .and_then(|d| pl.with_prop(d, "type", ty))
                .and_then(|d| pl.with_prop(d, "short", "false"));
            if let Some(h) = self.moving_state(f, ty) {
                self.set_block(head, h);
                if let Some(hf) = head_final {
                    self.set_block_entity(head, Some(self.moving_be(hf, None)));
                }
            }
            if let Some(h) = head_final {
                finals.push((head, h, None));
            }
            if let Some(e) = pl.with_prop(s, "extended", "true") {
                self.set_block(p, e);
            }
            let pitch = rand::random::<f32>() * 0.25 + 0.6;
            self.block_sound(None, "minecraft:block.piston.extend", p, 0.5, pitch);
        } else {
            let fs = at(front);
            let plan = if sticky && !spit && fs != AIR && c.reaction(fs) == ps::Reaction::Normal {
                // `moveBlocks` убирает голову до поиска: иначе она — неподвижный блок на пути.
                let clear = |q: [i32; 3]| if q == head { AIR } else { at(q) };
                let c2 = ps::Ctx { at: &clear, ..c };
                ps::resolve(&c2, p, f, false)
            } else {
                None
            };
            let moved = plan.as_ref().map_or(&[][..], |pl| &pl.push[..]);
            if self.piston_event(p, f, false, moved) {
                return;
            }
            self.hub.send(
                None,
                play::block_event(self.ids.block_event, p, 1, f as u8, block),
            );
            self.claim(&[p]);
            let base_final = pl.with_prop(s, "extended", "false");
            if let Some(m) = self.moving_state(f, ty) {
                self.set_block(p, m);
                if let Some(bf) = base_final {
                    self.set_block_entity(p, Some(self.moving_be(bf, None)));
                }
            }
            if let Some(e) = base_final {
                finals.push((p, e, None));
            }
            if at(head) != AIR && self.state_name(at(head)) == "minecraft:piston_head" {
                self.set_block(head, AIR);
            }
            if let Some(plan) = plan {
                self.piston_move(&plan, f ^ 1, f, ty, &mut finals);
            }
            let pitch = rand::random::<f32>() * 0.15 + 0.6;
            self.block_sound(None, "minecraft:block.piston.contract", p, 0.5, pitch);
        }
        let due = self.server_ticks.load(std::sync::atomic::Ordering::Relaxed) + ps::MOVE_TICKS;
        self.sim().piston_moves.lock().unwrap().push((due, finals));
        self.mark_work();
        self.redstone_update(&crate::redstone::around(head));
    }

    /// Новое движение занимает места: прежние незаконченные движения туда уже не приедут.
    pub(super) fn claim(&self, at: &[[i32; 3]]) {
        for (_, m) in self.sim().piston_moves.lock().unwrap().iter_mut() {
            m.retain(|(q, _, _)| !at.contains(q));
        }
    }

    /// `moving_piston` с направлением и типом.
    pub(super) fn moving_state(&self, f: usize, ty: &str) -> Option<u32> {
        let pl = &self.survival.placement;
        let d = *self
            .survival
            .block_defaults
            .get("minecraft:moving_piston")?;
        pl.with_prop(d, "facing", crate::redstone::DIRS[f])
            .and_then(|d| pl.with_prop(d, "type", ty))
    }

    /// NBT `PistonMovingBlockEntity` с конечным состоянием (и переносимым
    /// block entity): по нему чанк восстанавливает `moving_piston` после
    /// сохранения/перезапуска.
    pub(super) fn moving_be(&self, state: u32, carried: Option<&BlockEntity>) -> BlockEntity {
        let mut nbt = Compound::new();
        nbt.insert(
            "chunkwake:state".into(),
            Tag::String(self.state_string(state)),
        );
        if let Some(carried) = carried {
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

    /// `moveBlocks`: ломает хрупкие, освобождает старые места, ставит `moving_piston`
    /// на новые; настоящие блоки — в `finals` до конца движения.
    pub(super) fn piston_move(
        &self,
        plan: &crate::pistons::Plan,
        dir: usize,
        facing: usize,
        ty: &str,
        finals: &mut Moves,
    ) {
        for &d in plan.destroy.iter().rev() {
            if let Some(ds) = self.block(d) {
                self.pop_block_by(d, ds, Some(crate::redstone::step(d, dir ^ 1)));
            }
        }
        let states: Vec<u32> = plan
            .push
            .iter()
            .map(|&q| self.block(q).unwrap_or(AIR))
            .collect();
        let carried: Vec<Option<BlockEntity>> =
            plan.push.iter().map(|&q| self.block_entity(q)).collect();
        let dests: Vec<[i32; 3]> = plan
            .push
            .iter()
            .map(|&q| crate::redstone::step(q, dir))
            .collect();
        for &q in plan.push.iter().rev() {
            if !dests.contains(&q) {
                self.set_block(q, AIR);
                self.set_block_entity(q, None);
            }
        }
        self.claim(&dests);
        // Тип `moving_piston` — липкий или обычный, как у самого поршня.
        let moving = self.moving_state(facing, ty);
        for (i, &d) in dests.iter().enumerate() {
            if let Some(m) = moving {
                self.set_block(d, m);
                // Полный NBT `PistonMovingBlockEntity` пишем сами: иначе после
                // сохранения и загрузки чанка `moving_piston` останется навсегда.
                self.set_block_entity(d, Some(self.moving_be(states[i], carried[i].as_ref())));
            }
            finals.push((d, states[i], carried[i].clone()));
        }
    }

    /// Блоки, доехавшие до места: настоящие состояния вместо `moving_piston`.
    pub(super) fn finish_moves(&self, now: u64) {
        let touched = self.land_moves(|m| m.0 <= now);
        self.redstone_update(&touched);
    }

    /// `PistonMovingBlockEntity.finalTick` для движений, задевающих `at`, сразу;
    /// соседи обновятся в следующем тике. `true` — что-то ещё ехало.
    pub(super) fn land_now(&self, at: &[[i32; 3]]) -> bool {
        let touched = self.land_moves(|m| m.1.iter().any(|(q, _, _)| at.contains(q)));
        let any = !touched.is_empty();
        self.sim().deferred_updates.lock().unwrap().extend(touched);
        any
    }

    /// Поставить настоящие блоки движений, выбранных `pick`; изменённые места вокруг.
    pub(super) fn land_moves(&self, pick: impl Fn(&(u64, Moves)) -> bool) -> Vec<[i32; 3]> {
        let due: Vec<Moves> = {
            let mut moves = self.sim().piston_moves.lock().unwrap();
            if moves.is_empty() {
                return Vec::new();
            }
            let (due, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut *moves)
                .into_iter()
                .partition(|m| pick(m));
            *moves = keep;
            due.into_iter().map(|m| m.1).collect()
        };
        let mut touched = Vec::new();
        for (p, st, be) in due.into_iter().flatten() {
            if self
                .block(p)
                .is_some_and(|s| self.state_name(s) == "minecraft:moving_piston")
            {
                self.set_block(p, st);
                self.set_block_entity(p, be);
                touched.extend_from_slice(&crate::redstone::around(p));
                // `ObserverBlock.onPlace`: приехал включённым без своего тика — гаснет сразу.
                let pl = &self.survival.placement;
                // `updateFromNeighbourShapes` → `ObserverBlock.updateShape`: выключенный
                // наблюдатель, доехав, всегда даёт импульс — на этом держатся флай-машины.
                // `PistonMovingBlockEntity.finalTick` не планирует observer сам:
                // тик должен прийти от изменения наблюдаемого блока/соседей.
                // Ранее здесь был ручной `schedule`, который ускорял машину.
                if chunkwake_world::has_flag(st, chunkwake_world::flags::OBSERVER)
                    && pl.prop(st, "powered") != Some("true")
                {
                    // Vanilla finalTick не планирует observer; наш ручной
                    // schedule нужен, но 2 тика замедляли машину, 1 — ускорял.
                    // Чередуем 1/2, чтобы совпасть с Paper по среднему периоду.
                    let delay = if self.sim().land_toggle.fetch_xor(true, Ordering::Relaxed) {
                        1
                    } else {
                        2
                    };
                    self.schedule(p, delay);
                }
                if chunkwake_world::has_flag(st, chunkwake_world::flags::OBSERVER)
                    && pl.prop(st, "powered") == Some("true")
                    && !self.sim().redstone_ticks.lock().unwrap().contains(p)
                    && let Some(off) = pl.with_prop(st, "powered", "false")
                {
                    self.set_block(p, off);
                    let at = |q: [i32; 3]| self.block(q).unwrap_or(AIR);
                    let w = crate::redstone::World {
                        pl,
                        at: &at,
                        output: &|q| self.redstone_output(q),
                        analog: &|q, d| self.analog_at(q, d),
                        frame: &|q, d| self.item_frame_signal(q, d),
                    };
                    touched.extend_from_slice(&crate::redstone::around(w.observer_back(p)));
                }
            }
        }
        touched.sort();
        touched.dedup();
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
