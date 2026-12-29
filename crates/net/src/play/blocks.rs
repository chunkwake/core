//! Блоки: чтение, правка и последствия правки.

use super::*;

/// Изменения одной секции за тик, готовый кадр.
pub(super) struct BlockItem {
    pub(super) dim: Dimension,
    pub(super) chunk: (i32, i32),
    pub(super) frame: Vec<u8>,
    /// Нефреймленный пакет: нужен для per-player clientbound-моста.
    pub(super) raw: Arc<Vec<u8>>,
}

/// `spawn-protection`: чебышёв от блока спавна строго меньше радиуса.
pub(super) fn in_spawn(spawn: [f64; 3], radius: i32, pos: [i32; 3]) -> bool {
    if radius <= 0 {
        return false;
    }
    let dx = (pos[0] - spawn[0].floor() as i32).abs();
    let dz = (pos[2] - spawn[2].floor() as i32).abs();
    dx.max(dz) < radius
}

#[own_unit]
impl PlayPlan {
    /// Ставит блок (мировые координаты) и рассылает `block_update`.
    /// `None` — позиция вне мира по высоте или чанк шума ещё не сгенерирован.
    /// Запись блока в конкретном измерении.
    ///
    /// `set_block` пишет в активное измерение; здесь оно переключается на
    /// время записи и возвращается назад. Переключение под замком: иначе
    /// параллельная генерация Ада увидела бы чужое измерение.
    pub(super) fn set_block_in(&self, dim: Dimension, pos: [i32; 3], state: u32) -> Option<u32> {
        // Только на этом потоке: общее измерение не трогается, иначе поток
        // чанков другого игрока на миг строил бы чужой мир.
        with_dim(dim, || self.set_block(pos, state))
    }

    /// `ServerLevel.sendBlockUpdated` по `navigatingMobs`: моб с путём рядом
    /// с изменённым блоком помечает навигацию на пересчёт.
    pub(super) fn wake_navigations(&self, at: [i32; 3]) {
        let Ok(mut mobs) = self.sim().mobs.try_lock() else {
            return;
        };
        for entry in mobs.values_mut() {
            let pos = entry.mob.pos;
            if entry.mob.nav.should_recompute(at, pos) {
                entry.mob.nav.request_recompute();
            }
        }
    }

    pub(super) fn set_block(&self, [x, y, z]: [i32; 3], state: u32) -> Option<u32> {
        let ry = y - self.min_y();
        if ry < 0 || ry as usize >= self.template().height() {
            return None;
        }
        if let Some(region) = FOLIA_EDIT.with(|c| c.borrow().as_ref().map(|c| c.region))
            && block_region([x, y, z]) != region
        {
            let old = self.block([x, y, z]);
            FOLIA_EDIT.with(|c| {
                if let Some(edit) = c.borrow_mut().as_mut() {
                    edit.queue.push(([x, y, z], state));
                }
            });
            return old;
        }
        let key = (x >> 4, z >> 4);
        let (lx, lz) = ((x & 15) as usize, (z & 15) as usize);
        // Колонка могла быть выгружена (`unload_far`) и лежать на диске:
        // поднимаем регион, иначе правка ляжет в шаблон и сотрёт всё, что
        // было сохранено в этом чанке (баг «запись из плагина пропала»).
        // Но только для отсутствующего столбца: у частично выгруженного
        // региона флаг `evicted` иначе перечитывал бы файл на каждую правку.
        if !self.dim_state().edited.read().unwrap().contains_key(&key) {
            if self.has_terrain() && LoadedOnly::active() {
                return None;
            }
            self.ensure_region(key.0, key.1);
        }
        // Чанк шума появится при отправке игроку, а не из тика.
        // В шумовом мире чанк появляется при первом обращении: `/setblock` и
        // портал должны работать до того, как чанк дойдёт до игрока.
        if self.has_terrain() && !self.dim_state().edited.read().unwrap().contains_key(&key) {
            self.generate_chunk(key.0, key.1);
            if !self.dim_state().edited.read().unwrap().contains_key(&key) {
                return None;
            }
        }
        self.materialize_void(key.0, key.1);
        let template = self.template();
        let (old, inserted) = {
            let mut world = self.dim_state().edited.write().unwrap();
            let inserted = !world.contains_key(&key);
            if inserted && self.has_terrain() {
                // Чанк выгрузили после проверки выше: шаблон на его месте
                // стёр бы сохранённое.
                drop(world);
                return self.set_block([x, y, z], state);
            }
            let (column, rev) = world.entry(key).or_insert_with(|| (template.clone(), 0));
            let old = column.set_block(lx, ry as usize, lz, state);
            if old == state {
                return Some(old);
            }
            // `LevelChunk.setBlockState`: блок сменил тип — старый block entity
            // (сундук/печь/табличка) больше не принадлежит этому блоку.
            if self.state_name(old) != self.state_name(state) {
                column.block_entities.remove(&[x, y, z]);
                if let Some(be) = block_editors::default_entity_for_state(self, state) {
                    column.block_entities.insert([x, y, z], be);
                }
            }
            *rev += 1;
            self.dim_state().dirty.lock().unwrap().insert(key);
            (old, inserted)
        };
        // Индекс сердец крикинга: `/setblock` и плагины подхватываются сразу,
        // не дожидаясь периодического поиска вокруг игроков.
        let old_heart = self.state_name(old) == "minecraft:creaking_heart";
        let new_heart = self.state_name(state) == "minecraft:creaking_heart";
        if old_heart || new_heart {
            let mut hearts = self.sim().creaking_hearts.lock().unwrap();
            if new_heart {
                let now = self.game_time.load(Ordering::Relaxed);
                hearts.insert(
                    [x, y, z],
                    now + crate::mobs::creaking_heart_interval(rand::random()),
                );
            } else {
                hearts.remove(&[x, y, z]);
            }
        }
        let (was, now) = (self.state_name(old), self.state_name(state));
        if was != now && (trial_blocks::ticks(was) || trial_blocks::ticks(now)) {
            self.trial_block_changed([x, y, z]);
        }
        // `ServerLevel.sendBlockUpdated`: изменилась форма коллизии — мобы с
        // путём рядом с блоком пересчитают его на ближайшем тике.
        if self.shape_at(Some(old), [x, y, z]) != self.shape_at(Some(state), [x, y, z]) {
            self.wake_navigations([x, y, z]);
        }
        // `LevelChunk.setBlockState`: старый маяк больше не актуален, даже
        // если блок-сущность ещё не успели удалить.
        let beacon = self.state_name(state) == "minecraft:beacon";
        self.sim().beacons.lock().unwrap().remove(&[x, y, z]);
        if beacon {
            self.sim().pending_beacons.lock().unwrap().push([x, y, z]);
        }
        let conduit = self.state_name(state) == "minecraft:conduit";
        self.sim().conduits.lock().unwrap().remove(&[x, y, z]);
        if conduit {
            self.sim().pending_conduits.lock().unwrap().push([x, y, z]);
        }
        // Блок изменился: регистратор секции пересоберётся при следующей вибрации.
        self.sim().sculk_sections.lock().unwrap().remove(&[
            x.div_euclid(16),
            y.div_euclid(16),
            z.div_euclid(16),
        ]);
        if inserted {
            if let Some((column, _)) = self.dim_state().edited.read().unwrap().get(&key) {
                let list = self.collect_pois(key.0, key.1, column);
                self.store_pois(key.0, key.1, list);
            }
        } else {
            self.note_poi([x, y, z], state);
        }
        if self.light.same_light(old, state) {
            // Кадр чанка кэшируется без сверки ревизии: иначе клиент получит старый блок.
            self.dim_state().chunk_frames.lock().unwrap().remove(&key);
        } else if DEFER_LIGHT.get() || self.dim_state().light_busy([x, z]) {
            let state = self.dim_state();
            state.chunk_frames.lock().unwrap().remove(&key);
            let waiting = {
                let mut pending = state.pending_light.lock().unwrap();
                pending.push([x, ry, z]);
                state.light_waiting.store(true, Ordering::Release);
                pending.len()
            };
            if waiting >= LIGHT_BATCH {
                self.flush_light();
            }
        } else {
            // Свет доходит до соседних чанков, но читает только загруженное:
            // это вызывается и из тика, диск тут ждать нельзя.
            // BFS света одного блока короче копии девяти столбцов: прямо под замком.
            let platform = self.void_platform();
            let min_y = self.min_y();
            let template = self.template();
            let light = &self.light;
            let make = |cx: i32, cz: i32| {
                let (stone, cobble) = platform?;
                stamp_void(template, cx, cz, min_y, stone, cobble, light)
            };
            let mut world = self.dim_state().edited.write().unwrap();
            // Под той же блокировкой: chunk_frame не вставит устаревший кадр.
            let mut frames = self.dim_state().chunk_frames.lock().unwrap();
            // Высота — у самого столбца, а не у активного измерения: при
            // переключении измерений они могут разойтись (Ад 128, оверворлд
            // 384), и движок читал бы секции за границей.
            let engine_height = world
                .get(&key)
                .map_or_else(|| self.template().height(), |c| c.0.height());
            let mut access = WorldLight::new(
                &mut world,
                (!self.has_terrain()).then_some(template),
                platform.is_some().then_some(&make as _),
            );
            Engine::new(&mut access, &self.light, engine_height).block_changed([x, ry, z]);
            let touched = std::mem::take(&mut access.touched);
            drop(access);
            self.dim_state()
                .dirty
                .lock()
                .unwrap()
                .extend(touched.iter().copied());
            write_light(&mut world, &mut frames, key, None, touched);
        }
        let local = ((x & 15) << 8 | (z & 15) << 4 | (y & 15)) as u16;
        self.pending_blocks
            .lock()
            .unwrap()
            .entry((self.active_dim(), [x >> 4, y >> 4, z >> 4]))
            .or_default()
            .push((local, state));
        self.after_block_change([x, y, z], old, state);
        Some(old)
    }

    /// Разливает отложенный свет правок плагинов в активном измерении. Зовётся
    /// в начале тика и перед чтением света наружу: кадр чанка, сохранение,
    /// запрос плагина. Без работы — одна атомарная проверка.
    pub(super) fn flush_light(&self) {
        let state = self.dim_state();
        if !state.light_waiting.load(Ordering::Acquire) {
            return;
        }
        let mut points = {
            let mut pending = state.pending_light.lock().unwrap();
            state.light_waiting.store(false, Ordering::Release);
            std::mem::take(&mut *pending)
        };
        points.sort_unstable();
        points.dedup();
        let platform = self.void_platform();
        let min_y = self.min_y();
        let template = self.template();
        let light = &self.light;
        let make = |cx: i32, cz: i32| {
            let (stone, cobble) = platform?;
            stamp_void(template, cx, cz, min_y, stone, cobble, light)
        };
        let mut world = state.edited.write().unwrap();
        // Под замком записи: новая волна света отсюда уже не начнётся.
        state.defer_busy_light(&mut points);
        // Столбец выгрузили: его свет уже сохранён или пересчитается при чтении.
        points.retain(|p| world.contains_key(&(p[0] >> 4, p[2] >> 4)));
        let Some(first) = points.first().map(|p| (p[0] >> 4, p[2] >> 4)) else {
            return;
        };
        let mut frames = state.chunk_frames.lock().unwrap();
        let mut access = WorldLight::new(
            &mut world,
            (!self.has_terrain()).then_some(template),
            platform.is_some().then_some(&make as _),
        );
        Engine::new(&mut access, light, template.height()).blocks_changed(&points);
        let touched = std::mem::take(&mut access.touched);
        drop(access);
        state.dirty.lock().unwrap().extend(touched.iter().copied());
        write_light(&mut world, &mut frames, first, None, touched);
    }

    /// Последствия смены блока `old` → `state` в `p`: наблюдатели, жидкости,
    /// огонь, листва соседей, кровать. Общая часть [`Self::set_block`] и
    /// [`Self::set_blocks`].
    pub(super) fn after_block_change(&self, [x, y, z]: [i32; 3], old: u32, state: u32) {
        self.sim().edits.fetch_add(1, Ordering::Relaxed);
        // `CarvedPumpkinBlock.onPlace`: тыква/фонарь на блоках железа.
        let pumpkin = matches!(
            self.state_name(state),
            "minecraft:carved_pumpkin" | "minecraft:jack_o_lantern"
        );
        if pumpkin && self.state_name(old) != self.state_name(state) {
            self.try_spawn_golem([x, y, z]);
        }
        let (fire_new, fire_old) = (
            self.is_kind(state, kinds::FIRE),
            self.is_kind(old, kinds::FIRE),
        );
        // Соседи читаются один раз на наблюдателей, огонь и листву.
        let mut neighbours: [Option<u32>; 6] =
            std::array::from_fn(|d| self.block(crate::redstone::step([x, y, z], d)));
        if self.wants(Event::BlockPhysics) {
            self.physics_event([x, y, z], &mut neighbours);
        }
        self.observe_with([x, y, z], &neighbours);
        self.wake_fluids([x, y, z]);
        if fire_new {
            self.schedule(
                [x, y, z],
                crate::fire::TICK_DELAY + rand::random::<u64>() % 10,
            );
        } else if fire_old {
            self.sim().redstone_ticks.lock().unwrap().remove([x, y, z]);
        }
        if self.state_name(old) != self.state_name(state) {
            self.track_ticker([x, y, z], old, state);
        }
        // `ComposterBlock.onPlace`: полный компостер дозревает через секунду,
        // кто бы его ни поставил.
        if self.state_name(state) == "minecraft:composter"
            && self.survival.placement.prop(state, "level") == Some("7")
        {
            self.schedule([x, y, z], 20);
        }
        // `BeaconBlockEntity.setRemoved`: снятый маяк гаснет вслух.
        if self.state_name(old) == "minecraft:beacon"
            && self.state_name(state) != "minecraft:beacon"
        {
            let sound = "minecraft:block.beacon.deactivate";
            self.block_sound(None, sound, [x, y, z], 1.0, 1.0);
        }
        // `FrogspawnBlock.onPlace`: случайная задержка вылупления, есть вода
        // снизу или нет: без неё икра исчезнет в свой тик или от соседа.
        // Снятая икра больше не ждёт своего тика: в ванили запись `LevelChunkTicks` для
        // неё отсеивается по типу блока, а у нас очередь ключуется позицией.
        let frogspawn = self.state_name(state) == "minecraft:frogspawn";
        let was_frogspawn = self.state_name(old) == "minecraft:frogspawn";
        if frogspawn {
            let delay = crate::mobs::frogspawn_hatch_delay(rand::random());
            self.enqueue_tick([x, y, z], delay, true);
        } else if was_frogspawn {
            self.sim().redstone_ticks.lock().unwrap().remove([x, y, z]);
            self.mark_work();
        }
        // `LeavesBlock.updateShape` нового блока; сменившей расстояние листве
        // свой тик не нужен.
        if self.is_kind(state, kinds::LEAVES) && !self.is_kind(old, kinds::LEAVES) {
            self.schedule([x, y, z], 1);
        }
        // `FrostedIceBlock.onPlace` идёт и при смене возраста: после каждой
        // стадии лёд отдыхает те же 60–120 тиков.
        if state != old && self.state_name(state) == "minecraft:frosted_ice" {
            self.schedule([x, y, z], rand::random::<u64>() % 61 + 60);
        }
        if state != old && (self.is_kind(state, kinds::SHELF) || self.is_kind(old, kinds::SHELF)) {
            self.relink_shelves([x, y, z], old, state);
        }
        // `ScaffoldingBlock.onPlace`.
        if self.is_kind(state, kinds::SCAFFOLD) {
            self.schedule([x, y, z], 1);
        }
        for (d, n) in neighbours.iter().enumerate() {
            let Some(n) = *n else { continue };
            let next = crate::redstone::step([x, y, z], d);
            if (!fire_old || !fire_new) && self.is_kind(n, kinds::FIRE) {
                self.reschedule(next, 1);
            }
            if self.is_kind(n, kinds::LEAVES) {
                self.leaves_shape(next, n, state);
            }
            if self.is_kind(n, kinds::SCAFFOLD) {
                self.schedule(next, 1);
            }
        }
        // `FarmlandBlock.updateShape(Direction.UP)`: солидный блок сверху
        // (не из `#maintains_farmland`) откладывает возврат грядки в землю.
        let below = [x, y - 1, z];
        if self
            .block(below)
            .is_some_and(|s| self.state_name(s) == "minecraft:farmland")
            && crate::soil::farmland_cover_breaks(
                self.survival.placement.solid(state),
                self.state_name(state),
            )
        {
            self.schedule(below, 1);
        }
        // `BushBlock.updateShape`: культура над изменившимся блоком теряет
        // грядку — отложенный `tick` сломает её с дропом.
        let above = [x, y + 1, z];
        if self
            .block(above)
            .is_some_and(|s| crate::soil::needs_farmland_support(self.state_name(s)))
            && self.state_name(state) != "minecraft:farmland"
        {
            self.schedule(above, 1);
        }
        if self.is_kind(old, kinds::BED)
            && (self.state_name(old) != self.state_name(state)
                || self.survival.placement.prop(old, "part")
                    != self.survival.placement.prop(state, "part"))
        {
            self.wake_bed_state([x, y, z], old);
        }
        // `BannerBlock.updateShape`/`WallBannerBlock.updateShape`: знамя без
        // опоры ломается (`destroyBlock`) с сохранением узоров и имени.
        for (banner, _) in
            banners::unsupported_after(&self.survival.placement, [x, y, z], state, |q| {
                self.block(q)
            })
        {
            self.pop_banner(banner);
        }
    }

    /// Блок-сущности, чей порядок или срок тика ведёт сам мир.
    fn track_ticker(&self, p: [i32; 3], old: u32, state: u32) {
        if crate::redstone::is_sculk_shrieker(self.state_name(old)) {
            self.shrieker_removed(p, old);
        }
        let ticks = |s: u32| {
            chunkwake_world::has_extra(s, chunkwake_world::extra::HOPPER)
                || furnace_kind(self.state_name(s)).is_some()
        };
        if ticks(state) {
            let mut order = self.sim().ticker_order.lock().unwrap();
            order.0 += 1;
            let next = order.0;
            order.1.insert(p, next);
        } else if ticks(old) {
            self.sim().ticker_order.lock().unwrap().1.remove(&p);
        }
        if self.state_name(state) == "minecraft:daylight_detector" {
            self.sim().daylight.lock().unwrap().insert(p);
            self.mark_work();
        }
    }

    pub(crate) fn set_blocks(&self, list: &[([i32; 3], u32)]) -> Vec<Option<u32>> {
        let min_y = self.min_y();
        let height = self.template().height();
        let inside = |y: i32| y - min_y >= 0 && ((y - min_y) as usize) < height;
        let mut keys: Vec<(i32, i32)> = list
            .iter()
            .filter(|(p, _)| inside(p[1]))
            .map(|(p, _)| (p[0] >> 4, p[2] >> 4))
            .collect();
        keys.sort_unstable();
        keys.dedup();
        let mut ready: FastSet<(i32, i32)> = FastSet::default();
        for key in keys {
            if !self.dim_state().edited.read().unwrap().contains_key(&key) {
                self.ensure_region(key.0, key.1);
            }
            if self.has_terrain() && !self.dim_state().edited.read().unwrap().contains_key(&key) {
                self.generate_chunk(key.0, key.1);
                if !self.dim_state().edited.read().unwrap().contains_key(&key) {
                    continue;
                }
            }
            self.materialize_void(key.0, key.1);
            ready.insert(key);
        }
        let template = self.template();
        let mut olds = vec![None; list.len()];
        let mut changed = Vec::new();
        let mut lit = Vec::new();
        let mut inserted: FastSet<(i32, i32)> = FastSet::default();
        let mut stale: FastSet<(i32, i32)> = FastSet::default();
        let mut late = Vec::new();
        {
            let mut world = self.dim_state().edited.write().unwrap();
            let mut dirty = self.dim_state().dirty.lock().unwrap();
            for (i, &([x, y, z], state)) in list.iter().enumerate() {
                let key = (x >> 4, z >> 4);
                if !inside(y) || !ready.contains(&key) {
                    continue;
                }
                let ry = (y - min_y) as usize;
                let fresh = !world.contains_key(&key);
                if fresh && self.has_terrain() {
                    // Чанк успели выгрузить: правка пойдёт отдельно, с загрузкой.
                    late.push((i, [x, y, z], state));
                    continue;
                }
                let (column, rev) = world.entry(key).or_insert_with(|| (template.clone(), 0));
                let old = column.set_block((x & 15) as usize, ry, (z & 15) as usize, state);
                olds[i] = Some(old);
                if old == state {
                    continue;
                }
                if self.state_name(old) != self.state_name(state) {
                    column.block_entities.remove(&[x, y, z]);
                    if let Some(be) = block_editors::default_entity_for_state(self, state) {
                        column.block_entities.insert([x, y, z], be);
                    }
                }
                if fresh {
                    inserted.insert(key);
                }
                *rev += 1;
                dirty.insert(key);
                stale.insert(key);
                changed.push(i);
                if !self.light.same_light(old, state) {
                    lit.push([x, ry as i32, z]);
                }
            }
        }
        for (i, pos, state) in late {
            olds[i] = self.set_block(pos, state);
        }
        if changed.is_empty() {
            return olds;
        }
        for &key in &inserted {
            if let Some((column, _)) = self.dim_state().edited.read().unwrap().get(&key) {
                let list = self.collect_pois(key.0, key.1, column);
                self.store_pois(key.0, key.1, list);
            }
        }
        for &i in &changed {
            let (p, state) = list[i];
            if !inserted.contains(&(p[0] >> 4, p[2] >> 4)) {
                self.note_poi(p, state);
            }
        }
        {
            let platform = self.void_platform();
            let light = &self.light;
            let make = |cx: i32, cz: i32| {
                let (stone, cobble) = platform?;
                stamp_void(template, cx, cz, min_y, stone, cobble, light)
            };
            let mut world = self.dim_state().edited.write().unwrap();
            // Под той же блокировкой: chunk_frame не вставит устаревший кадр.
            let mut frames = self.dim_state().chunk_frames.lock().unwrap();
            for key in &stale {
                frames.remove(key);
            }
            self.dim_state().defer_busy_light(&mut lit);
            if !lit.is_empty() {
                let mut access = WorldLight::new(
                    &mut world,
                    (!self.has_terrain()).then_some(template),
                    platform.is_some().then_some(&make as _),
                );
                Engine::new(&mut access, &self.light, height).blocks_changed(&lit);
                let touched = std::mem::take(&mut access.touched);
                drop(access);
                self.dim_state()
                    .dirty
                    .lock()
                    .unwrap()
                    .extend(touched.iter().copied());
                let first = (lit[0][0] >> 4, lit[0][2] >> 4);
                write_light(&mut world, &mut frames, first, None, touched);
            }
        }
        {
            let dim = self.active_dim();
            let mut pending = self.pending_blocks.lock().unwrap();
            for &i in &changed {
                let ([x, y, z], state) = list[i];
                let local = ((x & 15) << 8 | (z & 15) << 4 | (y & 15)) as u16;
                pending
                    .entry((dim, [x >> 4, y >> 4, z >> 4]))
                    .or_default()
                    .push((local, state));
            }
        }
        for &i in &changed {
            let (p, state) = list[i];
            self.after_block_change(p, olds[i].unwrap_or(AIR), state);
        }
        olds
    }

    /// Наблюдатели, смотрящие на изменённый блок, дают импульс через 2 тика.
    /// Соседи уже прочитаны (порядок `redstone::step`).
    pub(super) fn observe_with(&self, changed: [i32; 3], neighbours: &[Option<u32>; 6]) {
        for (d, s) in neighbours.iter().enumerate() {
            let n = crate::redstone::step(changed, d);
            let Some(s) = *s else { continue };
            if !chunkwake_world::has_flag(s, chunkwake_world::flags::OBSERVER) {
                continue;
            }
            let pl = &self.survival.placement;
            if pl.prop(s, "powered") != Some("true")
                && crate::redstone::watching(d, pl.prop(s, "facing").unwrap_or(""))
            {
                self.schedule(n, 2);
            }
        }
    }

    /// Одно чтение блока: берёт замок мира (в тике лучше [`Self::with_world`],
    /// где замок один на всю фазу). Читает активное измерение.
    #[inline]
    pub(super) fn block(&self, p: [i32; 3]) -> Option<u32> {
        self.block_in(self.active_dim(), p)
    }

    /// Дождаться, пока `light_ring` запишет свет этого чанка. Только для кадров
    /// клиенту: тик и плагины читают блоки, не дожидаясь света.
    ///
    /// Замок не реентерабельный, но тот, кто держит `light_lock`, сюда за
    /// таким чанком не придёт: кадры собираются уже после волны.
    pub(super) fn wait_light(&self, state: &DimState, key: (i32, i32)) {
        if state.lending.load(std::sync::atomic::Ordering::Acquire)
            && state.lent.lock().unwrap().contains(&key)
        {
            drop(self.light_lock.lock().unwrap());
        }
    }

    /// Чтение блока в конкретном измерении (`Level.getBlockState`).
    #[inline]
    pub(super) fn block_in(&self, dim: Dimension, p: [i32; 3]) -> Option<u32> {
        let state = self.dims.get(&dim)?;
        let [x, y, z] = p;
        let ry = y - state.min_y;
        if ry < 0 || ry as usize >= state.template.height() {
            return None;
        }
        let (lx, lz) = ((x & 15) as usize, (z & 15) as usize);
        // Под `with_world` карта уже читается этим потоком: второй `read`
        // может встать за ждущим писателем, поэтому берём тот же снимок.
        if let Some(HeldColumns(plan, held, ptr)) = HELD_WORLD.with(std::cell::Cell::get)
            && std::ptr::eq(plan, self as *const PlayPlan)
            && held == dim
        {
            // SAFETY: см. `with_world`: guard жив выше по стеку.
            let columns: &Columns = unsafe { &*ptr };
            if let Some((column, _)) = columns.get(&(x >> 4, z >> 4)) {
                return Some(column.block(lx, ry as usize, lz));
            }
            if state.has_terrain() {
                return None;
            }
            return Some(Self::flat_in(
                state.void_platform,
                state.min_y,
                &state.template,
                x,
                y,
                z,
                lx,
                ry as usize,
                lz,
            ));
        }
        {
            let columns = state.edited.read().unwrap();
            if let Some((column, _)) = columns.get(&(x >> 4, z >> 4)) {
                return Some(column.block(lx, ry as usize, lz));
            }
        }
        if state.has_terrain() {
            return None;
        }
        Some(Self::flat_in(
            state.void_platform,
            state.min_y,
            &state.template,
            x,
            y,
            z,
            lx,
            ry as usize,
            lz,
        ))
    }

    /// Компонент без опоры выпадает предметом (`canSurvive` → `destroyBlock`).
    pub(super) fn pop_block(&self, p: [i32; 3], s: u32) {
        self.pop_block_by(p, s, None);
    }

    /// `destroyBlock(pos, false)`: блок ломается без дропа.
    pub(super) fn shatter(&self, p: [i32; 3], s: u32) {
        if self.wants(Event::BlockDestroy) && self.destroy_event(p, s).is_none() {
            return;
        }
        self.clear_broken(p, s);
        self.wake_near(p);
    }

    fn clear_broken(&self, p: [i32; 3], s: u32) {
        self.set_block(p, self.remains(s));
        self.hub.send(
            None,
            play::level_event(
                self.ids.level_event,
                crate::sounds::DESTROY_BLOCK,
                p,
                s as i32,
                false,
            ),
        );
    }

    /// То же с блоком-виновником (поршень, жидкость): у него своё событие.
    pub(super) fn pop_block_by(&self, p: [i32; 3], s: u32, source: Option<[i32; 3]>) {
        let mut drops = true;
        if source.is_none() && self.wants(Event::BlockDestroy) {
            match self.destroy_event(p, s) {
                Some(d) => drops = d,
                None => return,
            }
        }
        let be = self.block_entity(p);
        self.clear_broken(p, s);
        let mut loot = self.block_loot_at(s, None, be.as_ref().map(|b| &b.nbt), Some(p), false);
        if let Some(source) = source {
            loot = self.break_block_block_event(p, source, loot);
        }
        drops &= !block_drops::needs_breaker(self.state_name(s));
        for st in loot.into_iter().filter(|_| drops) {
            self.pop_resource(p, st);
        }
    }

    /// Заборы, стены и стёкла вокруг `pos` (и он сам) пересчитывают соединения
    /// (`updateShape` соседей).
    /// Возвращает изменённые блоки.
    pub(super) fn update_connections(&self, pos: [i32; 3]) -> Vec<[i32; 3]> {
        let mut changed = Vec::new();
        let pl = &self.survival.placement;
        let at = |p: [i32; 3], d: usize| {
            let o = crate::placement::step(d);
            [p[0] + o[0], p[1] + o[1], p[2] + o[2]]
        };
        for p in [
            pos,
            at(pos, 2),
            at(pos, 3),
            at(pos, 4),
            at(pos, 5),
            at(pos, 0),
        ] {
            let Some(s) = self.block(p).filter(|&s| pl.connects(s)) else {
                continue;
            };
            let side = |d| self.block(at(p, d)).unwrap_or(AIR);
            let new = pl.connect(s, [side(2), side(3), side(4), side(5)], side(1));
            if new != s {
                self.set_block(p, new);
                changed.push(p);
            }
        }
        // `CampfireBlock.updateShape`/`getStateForPlacement`: сигнальный
        // дым — над стогом сена.
        for p in [pos, at(pos, 1)] {
            let Some(s) = self.block(p) else { continue };
            if !matches!(
                self.state_name(s),
                "minecraft:campfire" | "minecraft:soul_campfire"
            ) {
                continue;
            }
            let hay = self
                .block(at(p, 0))
                .is_some_and(|b| self.state_name(b) == "minecraft:hay_block");
            if let Some(new) = pl.with_prop(s, "signal_fire", if hay { "true" } else { "false" })
                && new != s
            {
                self.set_block(p, new);
                changed.push(p);
            }
        }
        changed
    }

    /// `SkullBlockEntity.applyImplicitComponents`: `note_block_sound` и
    /// `custom_name` из компонентов головы попадают в блок-сущность.
    /// `getUpdatePacket` черепа есть всегда, поэтому данные уходят клиентам.
    pub(super) fn place_skull(&self, pos: [i32; 3], item: Slot) {
        let e = item.map_or_else(Default::default, |s| {
            (*chunkwake_protocol::components::get(s.extra)).clone()
        });
        let mut nbt = Compound::new();
        if let Some(sound) = &e.note_block_sound {
            nbt.insert("note_block_sound".into(), Tag::String(sound.clone()));
        }
        if let Some(name) = &e.custom_name {
            nbt.insert(
                "custom_name".into(),
                crate::stack_nbt::json_to_tag(&crate::stack_nbt::text_json(name)),
            );
        }
        if let Some(profile) = &e.profile {
            nbt.insert("profile".into(), crate::stack_nbt::profile_tag(profile));
        }
        self.set_block_entity(
            pos,
            Some(BlockEntity {
                id: "minecraft:skull".into(),
                nbt: nbt.clone(),
            }),
        );
        if let Some(&kind) = chunkwake_world::BLOCK_ENTITY_TYPES
            .get()
            .and_then(|t| t.get("minecraft:skull"))
        {
            let bytes = chunkwake_world::nbt::write_network(&nbt);
            self.hub.send(
                None,
                play::block_entity_data(self.ids.block_entity_data, pos, kind, &bytes),
            );
        }
    }
}
