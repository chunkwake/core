//! Костры.

use super::*;

/// Рецепт костра, скопированный на время события.
pub(super) struct CampOffer {
    pub(super) id: String,
    pub(super) experience: f32,
    pub(super) time: i32,
    pub(super) result: Stack,
}

#[own_unit]
impl PlayPlan {
    /// Рецепт костра для предмета.
    pub(super) fn campfire_offer(&self, input: &Stack) -> Option<CampOffer> {
        let (id, result, time, experience) = self.campfire_recipe(input)?;
        Some(CampOffer {
            id,
            experience,
            time,
            result,
        })
    }

    pub(super) fn campfire_block(&self, pos: [i32; 3]) -> bool {
        matches!(
            self.state_name(self.block(pos).unwrap_or(0)),
            "minecraft:campfire" | "minecraft:soul_campfire"
        )
    }

    pub(super) fn campfire_room(&self, pos: [i32; 3]) -> bool {
        self.with_campfire(pos, |c| c.has_room()).unwrap_or(false)
    }

    /// Костёр из памяти или из блок-сущности. Нет блока — `None`.
    pub(super) fn with_campfire<R>(
        &self,
        pos: [i32; 3],
        f: impl FnOnce(&mut crate::campfire::Campfire) -> R,
    ) -> Option<R> {
        if !self.campfire_block(pos) {
            return None;
        }
        if !self.sim().campfires.lock().unwrap().contains_key(&pos) {
            self.sim()
                .campfires
                .lock()
                .unwrap()
                .insert(pos, self.load_campfire(pos));
        }
        self.sim().campfires.lock().unwrap().get_mut(&pos).map(f)
    }

    pub(super) fn load_campfire(&self, pos: [i32; 3]) -> crate::campfire::Campfire {
        let mut c = crate::campfire::Campfire::new();
        let Some(be) = self.block_entity(pos) else {
            return c;
        };
        let items = self.container_items(pos);
        for (slot, item) in c.slots.iter_mut().zip(items.iter()) {
            *slot = *item;
        }
        let copy = |src: Option<&[i32]>, dst: &mut [i32]| {
            for (i, &v) in src.unwrap_or(&[]).iter().take(dst.len()).enumerate() {
                dst[i] = v;
            }
        };
        copy(
            be.nbt.get("CookingTimes").and_then(Tag::as_int_array),
            &mut c.progress,
        );
        copy(
            be.nbt.get("CookingTotalTimes").and_then(Tag::as_int_array),
            &mut c.total,
        );
        if let Some(bytes) = be.nbt.get("Paper.StopCooking").and_then(Tag::as_byte_array) {
            for (i, &b) in bytes.iter().take(c.stopped.len()).enumerate() {
                c.stopped[i] = b != 0;
            }
        }
        c
    }

    pub(super) fn save_campfire(&self, pos: [i32; 3], c: &crate::campfire::Campfire, sync: bool) {
        let mut nbt = Compound::new();
        nbt.insert("Items".into(), Tag::List(self.items_nbt(&c.slots)));
        nbt.insert("CookingTimes".into(), Tag::IntArray(c.progress.to_vec()));
        nbt.insert("CookingTotalTimes".into(), Tag::IntArray(c.total.to_vec()));
        nbt.insert(
            "Paper.StopCooking".into(),
            Tag::ByteArray(c.stopped.iter().map(|&s| i8::from(s)).collect()),
        );
        self.set_block_entity(
            pos,
            Some(BlockEntity {
                id: "minecraft:campfire".into(),
                nbt: nbt.clone(),
            }),
        );
        if sync {
            self.send_campfire(pos, &nbt);
        }
    }

    pub(super) fn send_campfire(&self, pos: [i32; 3], nbt: &Compound) {
        let Some(types) = chunkwake_world::BLOCK_ENTITY_TYPES.get() else {
            return;
        };
        let Some(&kind) = types.get("minecraft:campfire") else {
            return;
        };
        let bytes = chunkwake_world::nbt::write_network(nbt);
        self.hub.send(
            None,
            play::block_entity_data(self.ids.block_entity_data, pos, kind, &bytes),
        );
    }

    pub(super) fn campfire_start_arg(
        &self,
        pos: [i32; 3],
        held: Stack,
        offer: &CampOffer,
    ) -> String {
        let result = offer.result;
        format!(
            "{} {} {}\n{} {} {}\n{}\n{}",
            pos[0],
            pos[1],
            pos[2],
            offer.id,
            offer.experience,
            offer.time,
            crate::stack_nbt::to_line(result, self.item_name(result.item)),
            crate::stack_nbt::to_line(held, self.item_name(held.item)),
        )
    }

    pub(super) fn campfire_time(reply: Option<String>, fallback: i32) -> i32 {
        reply
            .and_then(|r| r.trim().parse().ok())
            .unwrap_or(fallback)
            .max(0)
    }

    pub(super) fn campfire_start_sync(&self, pos: [i32; 3], held: Stack, offer: &CampOffer) -> i32 {
        let reply = self.sync_event(Event::CampfireStart, || {
            self.campfire_start_arg(pos, held, offer)
        });
        Self::campfire_time(reply, offer.time)
    }

    /// Кладёт одну штуку, если есть рецепт и свободный слот. Креатив не проверяет.
    pub(super) fn campfire_place(&self, pos: [i32; 3], held: Stack, time: i32) -> bool {
        let placed = self
            .with_campfire(pos, |c| c.place(held, time))
            .unwrap_or(false);
        if placed {
            let snap = self.sim().campfires.lock().unwrap().get(&pos).cloned();
            if let Some(c) = snap {
                self.save_campfire(pos, &c, true);
            }
        }
        placed
    }

    /// Правый клик едой. `true` — штука легла на костёр (вызывающий тратит её).
    pub(super) async fn feed_campfire(
        &self,
        uuid: Uuid,
        pos: [i32; 3],
        held: Stack,
        _creative: bool,
    ) -> bool {
        if !self.campfire_block(pos) {
            return false;
        }
        let Some(offer) = self.campfire_offer(&held) else {
            return false;
        };
        if !self.campfire_room(pos) {
            return false;
        }
        let reply = self
            .plugin_event(Event::CampfireStart, uuid, || {
                self.campfire_start_arg(pos, held, &offer)
            })
            .await;
        let time = Self::campfire_time(reply, offer.time);
        self.campfire_place(pos, held, time)
    }

    /// `RandomSource.triangle(0, 0.11485000171139836)` по X/Z, Y = 0.2.
    pub(super) fn campfire_velocity() -> [f64; 3] {
        const SPREAD: f64 = 0.11485000171139836;
        let tri = || {
            let (a, b): (f64, f64) = (rand::random(), rand::random());
            (a - b) * SPREAD
        };
        [tri(), 0.2, tri()]
    }

    pub(super) fn drop_campfire_result(&self, pos: [i32; 3], stack: Stack) {
        let center = [
            pos[0] as f64 + 0.5,
            pos[1] as f64 + 0.5,
            pos[2] as f64 + 0.5,
        ];
        let mut rng = rand::thread_rng();
        let single = stack.count <= 1;
        for n in
            crate::campfire::split_counts(stack.count, || rand::Rng::gen_range(&mut rng, 10..31))
        {
            // Одна штука — подброс сундука. Стопка режется, и у кусков
            // `triangle` как у `ItemEntity` в патче Paper.
            let vel = if single {
                items::pop_velocity(rand::random(), rand::random())
            } else {
                Self::campfire_velocity()
            };
            self.drop_item(center, vel, Stack { count: n, ..stack }, items::BLOCK_DELAY);
        }
    }

    pub(super) fn cook_arg(
        &self,
        pos: [i32; 3],
        source: Stack,
        result: Stack,
        offer: Option<&CampOffer>,
    ) -> String {
        let (id, exp, time) =
            offer.map_or(("-", 0.0, 0), |o| (o.id.as_str(), o.experience, o.time));
        format!(
            "{} {} {}\n{id} {exp} {time}\n{}\n{}",
            pos[0],
            pos[1],
            pos[2],
            crate::stack_nbt::to_line(source, self.item_name(source.item)),
            crate::stack_nbt::to_line(result, self.item_name(result.item)),
        )
    }

    /// `BlockCookEvent`: отмена, пустой результат или замена стопки.
    pub(super) fn cook_finish(
        &self,
        pos: [i32; 3],
        source: Stack,
        result: Stack,
    ) -> crate::campfire::Finish {
        let offer = self.campfire_offer(&source);
        let reply = self.sync_event(Event::Cook, || {
            self.cook_arg(pos, source, result, offer.as_ref())
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => crate::campfire::Finish::Cancel,
            Some("e") => crate::campfire::Finish::Drop(None),
            Some(s) => {
                let Some(rest) = s.strip_prefix("i ") else {
                    return crate::campfire::Finish::Drop(Some(result));
                };
                let stack = crate::stack_nbt::from_line(rest, |n| self.item_id(n));
                crate::campfire::Finish::Drop(stack)
            }
            None => crate::campfire::Finish::Drop(Some(result)),
        }
    }

    /// Тик костров: горящий готовит, погасший остывает.
    pub(super) fn tick_campfires(&self) {
        let pending = std::mem::take(&mut *self.sim().pending_campfires.lock().unwrap());
        for pos in pending {
            if self.campfire_block(pos) {
                self.with_campfire(pos, |_| ());
            }
        }
        let simulated = self.block_ticking_set();
        let positions: Vec<[i32; 3]> = self
            .sim()
            .campfires
            .lock()
            .unwrap()
            .keys()
            .copied()
            .collect();
        for pos in positions {
            if !simulated.is_empty() && !simulated.contains(&(pos[0] >> 4, pos[2] >> 4)) {
                continue;
            }
            self.tick_campfire(pos);
        }
    }

    pub(super) fn tick_campfire(&self, pos: [i32; 3]) {
        if !self.campfire_block(pos) {
            let gone = self.sim().campfires.lock().unwrap().remove(&pos);
            if let Some(c) = gone {
                self.save_campfire(pos, &c, false);
            }
            return;
        }
        let lit = self
            .block(pos)
            .is_some_and(|s| self.survival.placement.prop(s, "lit") == Some("true"));
        if !lit {
            let (snap, settled) = {
                let mut map = self.sim().campfires.lock().unwrap();
                let Some(c) = map.get_mut(&pos) else {
                    return;
                };
                let before = c.progress;
                c.tick_cool();
                // Остывший слот пишем в NBT, иначе перезапуск вернёт старый прогресс.
                let settled = before
                    .iter()
                    .zip(c.progress.iter())
                    .any(|(&was, &now)| was > 0 && now == 0);
                let snap = c.clone();
                if !c.active() {
                    map.remove(&pos);
                }
                (snap, settled)
            };
            if !snap.active() || settled {
                self.save_campfire(pos, &snap, true);
            }
            return;
        }
        {
            let mut map = self.sim().campfires.lock().unwrap();
            if let Some(c) = map.get_mut(&pos) {
                c.begin_tick();
            }
        }
        let mut changed = false;
        loop {
            let ready = {
                let mut map = self.sim().campfires.lock().unwrap();
                let Some(c) = map.get_mut(&pos) else {
                    return;
                };
                c.next_lit(|s| self.campfire_recipe(s).map(|r| r.1))
            };
            let crate::campfire::Action::Ready {
                slot,
                source,
                result,
            } = ready
            else {
                break;
            };
            let done = self.cook_finish(pos, source, result);
            let cancel = done == crate::campfire::Finish::Cancel;
            let mut map = self.sim().campfires.lock().unwrap();
            let Some(c) = map.get_mut(&pos) else {
                return;
            };
            if c.slots
                .get(slot)
                .and_then(|s| *s)
                .is_some_and(|s| s.item == source.item)
            {
                if let Some(stack) = c.finish(slot, done) {
                    drop(map);
                    self.drop_campfire_result(pos, stack);
                    changed = true;
                } else if !cancel {
                    changed = true;
                }
            }
            if cancel {
                break;
            }
        }
        let snap = self.sim().campfires.lock().unwrap().get(&pos).cloned();
        if let Some(c) = snap {
            if changed || !c.active() {
                self.save_campfire(pos, &c, true);
            }
            if !c.active() {
                self.sim().campfires.lock().unwrap().remove(&pos);
            }
        }
    }
}
