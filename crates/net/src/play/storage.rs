//! Регионы, генерация, сохранение и память.

use super::*;

#[own_unit]
impl PlayPlan {
    pub fn set_source(&self, source: Arc<dyn ChunkSource>) {
        let _ = self.source.set(source);
    }

    /// Пул генерации создаётся один раз и переживает сессии игроков.
    /// Пока пула нет (тесты без мира), генерация идёт прямо в сессии.
    pub fn set_gen_pool(&self, pool: Arc<crate::chunkgen::GenPool>) {
        let _ = self.gen_pool.set(pool);
    }

    /// Слабая ссылка на себя: задачам пула нужен `'static` доступ к плану.
    pub fn set_self_weak(self: &Arc<Self>) {
        let _ = self.self_weak.set(Arc::downgrade(self));
    }

    /// `World.save()`: сервер передаёт синхронный сейв, чтобы плагины
    /// (BlueMap, бэкапы) получали готовые файлы сразу после вызова.
    pub fn set_save_hook(&self, hook: Arc<SaveHook>) {
        *self.save_hook.lock().unwrap() = Some(hook);
    }

    /// Выполняет сейв до возврата; `None` - сервер не подключил хранилище
    /// (тогда остаётся фоновый autosave по `save_requested`).
    pub fn save_now(&self) -> Option<Result<usize, String>> {
        let hook = self.save_hook.lock().unwrap().clone();
        for &dim in self.dims.keys() {
            with_dim(dim, || {
                self.notify_event(Event::WorldSave, Uuid::nil(), String::new)
            });
        }
        match hook {
            Some(hook) => Some(hook(self)),
            None => {
                self.request_save();
                None
            }
        }
    }

    /// Помечает чанк сущности к перезаписи в `entities/*.mca`.
    pub(crate) fn mark_entity_changed(&self, pos: [f64; 3]) {
        let key = ((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4);
        // Сущность живёт в уже загруженном чанке; диск нужен только без него.
        if !self.dim_state().edited.read().unwrap().contains_key(&key) {
            self.ensure_saved(key.0, key.1);
        }
        self.sim().entity_new.lock().unwrap().insert(key);
    }

    /// Гарантирует, что чанк `(x, z)` прочитан с диска, если он там есть.
    ///
    /// Читается один чанк, как в `ChunkMap`: раньше обращение к одному блоку
    /// поднимало весь регион 32×32, а выгрузка тут же снимала его обратно.
    /// Загрузка синхронна намеренно: `generate_chunk` должен видеть уже
    /// прочитанный столбец, иначе сгенерирует поверх сохранённого.
    pub(super) fn ensure_saved(&self, x: i32, z: i32) {
        let Some(source) = self.source.get() else {
            return;
        };
        let pos = (x, z);
        let dim = self.active_dim();
        let state = self.dim_state();
        // Последний прочитанный чанк потока — без замка. Измерение входит в
        // ключ: тот же чанк Ада — другой файл.
        let epoch = state.region_epoch.load(Ordering::Acquire);
        let me = (
            self as *const Self as usize + dim.slot() as usize,
            pos,
            epoch,
        );
        if LAST_CHUNK.with(|c| c.get() == Some(me)) {
            return;
        }
        self.open_region((x >> 5, z >> 5));
        // Повтор: прочитанное успела снять выгрузка.
        while state.unread(pos) == Some(true) {
            let mut reading = state.reading.lock().unwrap();
            while reading.contains(&pos) {
                reading = state.read_done.wait(reading).unwrap();
            }
            if state.unread(pos) == Some(true) {
                reading.insert(pos);
                drop(reading);
                self.read_saved(&**source, state, pos);
            }
        }
        LAST_CHUNK.with(|c| c.set(Some(me)));
    }

    /// Читает и вставляет чанк, занятый этим потоком в `reading`. Выгрузчик его
    /// не тронет: он пишет только столбцы из памяти, а этого там ещё нет.
    fn read_saved(&self, source: &dyn ChunkSource, state: &DimState, pos: (i32, i32)) {
        struct Done<'a>(&'a DimState, (i32, i32));
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                self.0.reading.lock().unwrap().remove(&self.1);
                self.0.read_done.notify_all();
            }
        }
        let _done = Done(state, pos);
        let key = self.active_dim().key();
        // Чанк без света приходит вместе с остальными чанками региона.
        let mut read = vec![pos];
        let mut installed = FastSet::default();
        match source.load_chunk_in(key, pos.0, pos.1) {
            Ok(columns) => {
                installed.extend(columns.iter().map(|(pos, _)| *pos));
                read.extend(installed.iter().copied());
                self.install_columns(columns);
            }
            Err(e) => tracing::error!("chunk {pos:?} of {key}: {e}"),
        }
        read.sort_unstable();
        read.dedup();
        state.arrive(&read);
        // Отметка после вставки: иначе сосед решил бы, что чанка нет вовсе, и
        // сгенерировал новый. Снятый выгрузкой за это время чанк остаётся
        // непрочитанным: она отмечает его под записью в `edited`.
        let world = state.edited.read().unwrap();
        let mut disk = state.disk.lock().unwrap();
        for pos in read {
            if installed.contains(&pos) && !world.contains_key(&pos) {
                continue;
            }
            if let Some(bits) = disk.get_mut(&(pos.0 >> 5, pos.1 >> 5)) {
                set_chunk(bits, pos, false);
            }
        }
    }

    /// Заголовок региона и его сущности: читаются один раз. Сущности ждут в
    /// `parked_mobs`, пока не прочтут их чанк.
    pub(super) fn open_region(&self, key: (i32, i32)) {
        let Some(source) = self.source.get() else {
            return;
        };
        let state = self.dim_state();
        if state.disk.lock().unwrap().contains_key(&key) {
            return;
        }
        // Замок своего шарда: разные регионы открываются параллельно, а один
        // и тот же — один раз.
        let _guard = self.region_load[region_shard(key)].lock().unwrap();
        if state.disk.lock().unwrap().contains_key(&key) {
            return;
        }
        let dim = self.active_dim().key();
        let mut bits = source
            .saved_chunks_in(dim, key.0, key.1)
            .unwrap_or_else(|e| {
                tracing::error!("region {key:?} of {dim}: {e}");
                RegionBits::default()
            });
        let homes = match source.load_entities_in(dim, key.0, key.1) {
            Ok(chunks) => self.park_saved(chunks),
            Err(e) => {
                tracing::error!("entities {key:?} of {dim}: {e}");
                Vec::new()
            }
        };
        for &pos in &homes {
            set_chunk(&mut bits, pos, true);
        }
        state.disk.lock().unwrap().insert(key, bits);
        // Столбец мог появиться раньше региона: его больше не прочтут.
        let world = state.edited.read().unwrap();
        let here: Vec<_> = homes
            .into_iter()
            .filter(|pos| world.contains_key(pos))
            .collect();
        drop(world);
        state.arrive(&here);
    }

    /// Читает с диска те чанки квадрата, где встречается `needle`: порталы и
    /// прочие точки интереса ищут и там, где чанки не загружены
    /// (`PoiManager.ensureLoadedAndValid`).
    pub(super) fn ensure_saved_with(&self, from: (i32, i32), to: (i32, i32), needle: &str) {
        let Some(source) = self.source.get() else {
            return;
        };
        let state = self.dim_state();
        for rx in from.0 >> 5..=to.0 >> 5 {
            for rz in from.1 >> 5..=to.1 >> 5 {
                self.open_region((rx, rz));
                let mut want = RegionBits::default();
                let mut any = false;
                for x in from.0.max(rx << 5)..=to.0.min((rx << 5) + 31) {
                    for z in from.1.max(rz << 5)..=to.1.min((rz << 5) + 31) {
                        if state.unread((x, z)) == Some(true) {
                            set_chunk(&mut want, (x, z), true);
                            any = true;
                        }
                    }
                }
                if !any {
                    continue;
                }
                match source.chunks_with_in(self.active_dim().key(), (rx, rz), &want, needle) {
                    Ok(found) => found.iter().for_each(|&(x, z)| self.ensure_saved(x, z)),
                    Err(e) => tracing::error!("region {rx} {rz}: {e}"),
                }
            }
        }
    }

    /// Вставляет прочитанные столбцы: только те, которых ещё нет,
    /// поэтому правка, сделанная до загрузки, не затирается диском.
    pub(super) fn install_columns(&self, columns: Vec<LoadedChunk>) {
        // Точки интереса и огонь ищутся до всякого замка: это до тысячи чанков
        // по 98 тыс. блоков. Под замком (даже чтения — рядом ждёт писатель)
        // такой обход останавливал тик на сотни миллисекунд.
        let scans: Vec<_> = columns
            .iter()
            .map(|(pos, column)| {
                (
                    self.collect_pois(pos.0, pos.1, column),
                    self.collect_fires(*pos, column),
                )
            })
            .collect();
        let mut fires = Vec::new();
        let mut world = self.dim_state().edited.write().unwrap();
        let mut cache = self.dim_state().chunk_frames.lock().unwrap();
        let mut found = Vec::new();
        let mut hoppers: Vec<([i32; 3], u64)> = Vec::new();
        // `PistonMovingBlockEntity`: восстановить недоехавшие поршни после
        // загрузки чанка (в т. ч. после крэша), как ванильный block entity tick.
        let mut piston_restore: Vec<Moving> = Vec::new();
        // `LevelChunkTicks`: тики, сохранённые в чанке (observer/repeater).
        let mut saved_ticks: Vec<crate::ticks::SavedTick> = Vec::new();
        let mut saved_fluids: Vec<crate::ticks::SavedTick> = Vec::new();
        // Сохранённые чанки уже сгенерированы: мобов при генерации им не положено.
        self.sim()
            .populated
            .lock()
            .unwrap()
            .extend(columns.iter().map(|(pos, _)| *pos));
        let mut saved = self.dim_state().saved.lock().unwrap();
        for ((pos, mut c), (pois, burning)) in columns.into_iter().zip(scans) {
            // Столбец уже в памяти (правка до загрузки или не выгружен):
            // диск его не затирает, и живые печи, проигрыватели не регистрируются заново.
            if world.contains_key(&pos) {
                continue;
            }
            // На диске ровно эта версия: выгрузке писать её незачем.
            saved.insert(pos, 0);
            hoppers.extend(
                c.block_entities
                    .iter()
                    .filter(|(_, be)| be.id == "minecraft:hopper")
                    .map(|(p, be)| {
                        let cooldown = be.nbt.get("TransferCooldown").and_then(Tag::as_i64);
                        (*p, cooldown.unwrap_or(0).max(1) as u64)
                    }),
            );
            found.extend(
                c.block_entities
                    .iter()
                    .filter(|(_, be)| FURNACES.contains(&be.id.as_str()))
                    .map(|(p, _)| *p),
            );
            self.sim().pending_jukeboxes.lock().unwrap().extend(
                c.block_entities
                    .iter()
                    .filter(|(_, be)| be.id == jukebox::JUKEBOX)
                    .map(|(p, _)| *p),
            );
            for (p, _) in c
                .block_entities
                .iter()
                .filter(|(_, be)| trial_blocks::ticks(&be.id))
            {
                self.adopt_trial_block(*p);
            }
            self.sim().daylight.lock().unwrap().extend(
                c.block_entities
                    .iter()
                    .filter(|(_, be)| be.id == "minecraft:daylight_detector")
                    .map(|(p, _)| *p),
            );
            for (p, be) in c
                .block_entities
                .iter()
                .filter(|(_, be)| be.id == crafter::CRAFTER)
            {
                self.adopt_crafter(*p, be);
            }
            self.sim().pending_campfires.lock().unwrap().extend(
                c.block_entities
                    .iter()
                    .filter(|(_, be)| be.id == "minecraft:campfire")
                    .map(|(p, _)| *p),
            );
            self.sim().pending_hives.lock().unwrap().extend(
                c.block_entities
                    .iter()
                    .filter(|(_, be)| mobs::hives::is_hive_entity(&be.id))
                    .map(|(p, _)| *p),
            );
            self.sim().pending_beacons.lock().unwrap().extend(
                c.block_entities
                    .iter()
                    .filter(|(_, be)| be.id == "minecraft:beacon")
                    .map(|(p, _)| *p),
            );
            self.sim().pending_conduits.lock().unwrap().extend(
                c.block_entities
                    .iter()
                    .filter(|(_, be)| be.id == "minecraft:conduit")
                    .map(|(p, _)| *p),
            );
            let min_y = self.min_y_of(self.active_dim());
            for (p, be) in c
                .block_entities
                .iter()
                .filter(|(_, be)| be.id == "minecraft:piston")
            {
                let ry = p[1] - min_y;
                if ry < 0 || ry as usize >= c.height() {
                    continue;
                }
                let local = c.block((p[0] & 15) as usize, ry as usize, (p[2] & 15) as usize);
                if self.state_name(local) != "minecraft:moving_piston" {
                    continue;
                }
                piston_restore.extend(self.moving_from_nbt(*p, &be.nbt));
            }
            saved_ticks.extend(std::mem::take(&mut c.saved_ticks));
            saved_fluids.extend(std::mem::take(&mut c.saved_fluids));
            // Пока мир закрыт для правок: иначе запись затёрла бы точку,
            // которую успели поставить сразу после вставки.
            self.store_pois(pos.0, pos.1, pois);
            fires.extend(burning);
            world.insert(pos, (c, 0));
            cache.remove(&pos);
        }
        drop(saved);
        drop(world);
        drop(cache);
        if !piston_restore.is_empty() {
            self.sim()
                .piston_moves
                .lock()
                .unwrap()
                .extend(piston_restore);
            self.mark_work();
        }
        self.adopt_ticks(&saved_ticks, &saved_fluids);
        for pos in fires {
            self.schedule(pos, crate::fire::TICK_DELAY);
        }
        self.sim().pending_furnaces.lock().unwrap().extend(found);
        // Чанк с диска: воронки встают в очередь на ближайший тик.
        {
            let now = self.server_ticks.load(std::sync::atomic::Ordering::Relaxed);
            let mut queue = self.sim().hopper_ticks.lock().unwrap();
            let mut clock = self.sim().hopper_clock.lock().unwrap();
            for (p, cooldown) in hoppers {
                clock.arrived((p[0] >> 4, p[2] >> 4), now);
                // Срок пережившей выгрузку воронки точнее записанного.
                queue.schedule(p, now + cooldown, false);
            }
        }
    }

    /// `ChunkMap.skipPlayer`: наблюдатель не ставит тикет, пока
    /// `spectators_generate_chunks` выключено. Остальные игроки — ставят.
    pub(super) fn viewer_may_generate(&self, viewer: Uuid) -> bool {
        if self.rule_flag("spectators_generate_chunks") {
            return true;
        }
        let live = self
            .live
            .lock()
            .unwrap()
            .get(&viewer)
            .map(|l| i32::from(l.game_mode));
        let mode = match live {
            Some(mode) => mode,
            None => self
                .hub
                .players
                .lock()
                .unwrap()
                .get(&viewer)
                .map(|p| p.entry.game_mode)
                .unwrap_or(0),
        };
        mode != 3
    }

    /// Колонка в обзоре игрока. Новый рельеф — только если игрок ставит тикет
    /// генерации. Чанк уже в памяти или на диске поднимается и без тикета.
    pub fn load_view_chunk(&self, viewer: Uuid, x: i32, z: i32) -> bool {
        // Плоский мир не держит столбцы в памяти: любой чанк — виртуальный
        // шаблон (+ площадка пустоты), он доступен сразу, без генерации.
        if !self.has_terrain() {
            self.materialize_void(x, z);
            return true;
        }
        if self.viewer_may_generate(viewer) {
            self.generate_chunk(x, z);
        } else if !self
            .dim_state()
            .edited
            .read()
            .unwrap()
            .contains_key(&(x, z))
        {
            self.ensure_saved(x, z);
        }
        self.dim_state()
            .edited
            .read()
            .unwrap()
            .contains_key(&(x, z))
    }

    /// Блоки чанка, если его ещё нет. `true` — столбец только что вставлен.
    /// Диск не затирается. Свет ставит [`Self::light_ring`], не этот вызов.
    pub(super) fn generate_chunk(&self, x: i32, z: i32) -> bool {
        // Столбец уже в памяти: диск не нужен.
        if self
            .dim_state()
            .edited
            .read()
            .unwrap()
            .contains_key(&(x, z))
        {
            return false;
        }
        self.ensure_saved(x, z);
        let Some(generate) = &self.terrain() else {
            return false;
        };
        let state = self.dim_state();
        if state.edited.read().unwrap().contains_key(&(x, z)) {
            return false;
        }
        // Генератор отдаёт чанк один раз. Пока первый поток считает для него
        // точки интереса и ещё не вставил в мир, второй получил бы `None` и
        // отправил игроку пустой шаблон: ждём первого.
        {
            let mut busy = state.generating.lock().unwrap();
            if busy.contains(&(x, z)) {
                while busy.contains(&(x, z)) {
                    busy = state.generated.wait(busy).unwrap();
                }
                return false;
            }
            if state.edited.read().unwrap().contains_key(&(x, z)) {
                return false;
            }
            busy.insert((x, z));
        }
        struct Done<'a>(&'a DimState, (i32, i32));
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                self.0.generating.lock().unwrap().remove(&self.1);
                self.0.generated.notify_all();
            }
        }
        let _done = Done(state, (x, z));
        let Some(mut column) = generate(x, z) else {
            // Чанк уже отдан: вызывающий возьмёт готовый столбец из мира.
            return false;
        };
        // Заготовка `from_blocks` — небо 15 везде. До пролива это не свет.
        let n = column.sections.len();
        column.sky_light = vec![chunkwake_world::light::LightLayer::Uniform(0); n];
        column.block_light = vec![chunkwake_world::light::LightLayer::Uniform(0); n];
        // Скан точек интереса — до замка: он только читает наш столбец.
        let list = self.collect_pois(x, z, &column);
        let fires = self.collect_fires((x, z), &column);
        // `LevelChunk.postProcessGeneration`: жидкость на стыках акифера и
        // родники текут, как только чанк стал полным.
        let fluids = std::mem::take(&mut column.fluid_posts);
        let block_ticks = std::mem::take(&mut column.block_ticks);
        let structure_entities = std::mem::take(&mut column.entities);
        let trials: Vec<[i32; 3]> = column
            .block_entities
            .iter()
            .filter(|(_, be)| trial_blocks::ticks(&be.id))
            .map(|(p, _)| *p)
            .collect();
        let hives: Vec<[i32; 3]> = column
            .block_entities
            .iter()
            .filter(|(_, be)| mobs::hives::is_hive_entity(&be.id))
            .map(|(p, _)| *p)
            .collect();
        let mut world = self.dim_state().edited.write().unwrap();
        if let std::collections::hash_map::Entry::Vacant(e) = world.entry((x, z)) {
            e.insert((column, 0));
            drop(world);
            for pos in trials {
                self.adopt_trial_block(pos);
            }
            for pos in hives {
                self.adopt_hive(pos);
            }
            self.dim_state()
                .chunk_frames
                .lock()
                .unwrap()
                .remove(&(x, z));
            self.store_pois(x, z, list);
            for pos in fires {
                self.schedule(pos, crate::fire::TICK_DELAY);
            }
            // Тики блоков от генерации (`simple_block` с `schedule_tick`):
            // прото-чанк хранит задержку 1, полный чанк ставит её от «сейчас».
            for pos in block_ticks {
                self.schedule(pos, 1);
            }
            self.notify_event(Event::ChunkPopulate, Uuid::nil(), || format!("{x} {z}"));
            if !structure_entities.is_empty() {
                self.queue_structure_entities(structure_entities);
            }
            if !fluids.is_empty() {
                let now = self.server_ticks.load(std::sync::atomic::Ordering::Relaxed);
                for pos in fluids {
                    self.schedule_fluid(pos, now);
                }
                self.mark_work();
            }
            true
        } else {
            false
        }
    }

    /// Чанк генератора активного измерения — основа для загрузки столбцов.
    pub fn template(&self) -> &ChunkColumn {
        // Оверворлд всегда есть: `build` его добавляет.
        self.dims
            .get(&self.active_dim())
            .or_else(|| self.dims.get(&Dimension::Overworld))
            .map(|d| &d.template)
            .expect("оверворлд есть всегда")
    }

    /// Шаблон конкретного измерения.
    pub(super) fn template_of(&self, dim: Dimension) -> Option<&ChunkColumn> {
        self.dims.get(&dim).map(|d| &d.template)
    }

    /// Сущности и тики текущего измерения.
    pub(crate) fn sim(&self) -> &DimSim {
        &self.dim_state().sim
    }

    /// Состояние измерения: активное, иначе оверворлд (он есть всегда).
    pub(crate) fn dim_state(&self) -> &DimState {
        let active = self.active_dim();
        self.dims
            .get(&active)
            .or_else(|| self.dims.get(&Dimension::Overworld))
            .expect("оверворлд есть всегда")
    }

    /// Минимум по Y активного измерения.
    pub(super) fn min_y(&self) -> i32 {
        self.min_y_of(self.active_dim())
    }

    /// Сид активного измерения: у динамического мира свой, у ванильных —
    /// общий сид уровня (`/seed` и `World.getSeed`).
    pub(super) fn active_seed(&self) -> i64 {
        match self.active_dim() {
            Dimension::Custom(_) => self
                .dim_state()
                .seed
                .load(std::sync::atomic::Ordering::Relaxed),
            _ => self.seed,
        }
    }

    /// Платформа void активного измерения.
    pub(super) fn void_platform(&self) -> Option<(u32, u32)> {
        self.dim_state().void_platform
    }

    /// Генератор активного измерения.
    pub(super) fn terrain(&self) -> Option<TerrainFn> {
        self.dim_state().terrain_fn()
    }

    /// Есть ли у активного измерения генерация: без замка в горячем пути.
    pub(super) fn has_terrain(&self) -> bool {
        self.dim_state().has_terrain()
    }

    /// `/locate biome` активного измерения.
    pub(super) fn locate_biome_fn(&self) -> Option<LocateFn> {
        self.dim_state().locate_biome_fn()
    }

    /// `/locate structure` активного измерения.
    pub(super) fn locate_structure_fn(&self) -> Option<LocateFn> {
        self.dim_state().locate_structure_fn()
    }

    /// Минимум по Y конкретного измерения.
    pub(super) fn min_y_of(&self, dim: Dimension) -> i32 {
        self.dims.get(&dim).map_or(0, |d| d.min_y)
    }

    /// Размеры мира в памяти по измерениям (`CHUNKWAKE_MEMSTATS`).
    pub fn trim_idle_generators(&self) {
        if self.gen_pool.get().is_some_and(|pool| pool.pending() != 0) {
            return;
        }
        for state in self.dims.values() {
            state.trim_idle_generator();
        }
    }

    /// Укладывает в памяти столбцы, вошедшие в мир с прошлого раза
    /// ([`chunkwake_world::ChunkColumn::pack`]); `true` — было что. Пока идёт
    /// генерация, ждёт: её остатки всё равно держат страницы.
    pub fn pack_columns(&self) -> bool {
        /// Столбцов за один захват мира: около 0,1 мс.
        const BATCH: usize = 8;
        if self.gen_pool.get().is_some_and(|pool| pool.pending() != 0) {
            return false;
        }
        let mut any = false;
        for state in self.dims.values() {
            let loose: Vec<(i32, i32)> = {
                let world = state.edited.read().unwrap();
                let loose = world.iter().filter(|(_, (column, _))| column.loose());
                loose.map(|(&at, _)| at).collect()
            };
            any |= !loose.is_empty();
            for batch in loose.chunks(BATCH) {
                let mut world = state.edited.write().unwrap();
                for at in batch {
                    if let Some((column, _)) = world.get_mut(at) {
                        column.pack();
                    }
                }
            }
        }
        any
    }

    pub fn mem_stats(&self) -> String {
        let mut out = String::new();
        for (dim, st) in &self.dims {
            let mut palettes = [0; 4];
            let (n, sec, light, be) = {
                let w = st.edited.read().unwrap();
                for (column, _) in w.values() {
                    let sizes = column.palette_sizes();
                    palettes.iter_mut().zip(sizes).for_each(|(a, n)| *a += n);
                }
                w.values().fold((0, 0, 0, 0), |(n, s, l, b), (c, _)| {
                    let (cs, cl, cb) = c.heap_bytes();
                    (n + 1, s + cs, l + cl, b + cb)
                })
            };
            let (frames, fbytes) = {
                let f = st.chunk_frames.lock().unwrap();
                (f.len(), f.values().map(|v| v.len()).sum::<usize>())
            };
            let pois = st.pois.lock().unwrap().len();
            let mobs = st.sim.mobs.lock().unwrap().len();
            let dropped = st.sim.dropped.lock().unwrap().len();
            let populated = st.sim.populated.lock().unwrap().len();
            let saved = st.saved.lock().unwrap().len();
            let entity_written = st.sim.entity_written.lock().unwrap().len();
            let entity_new = st.sim.entity_new.lock().unwrap().len();
            out += &format!(
                "{}: columns {n} (sections {} MB, light {} MB, block entities {be}, palettes {palettes:?}), frames {frames} ({} MB), pois {pois}, saved {saved}, mobs {mobs}, items {dropped}, populated {populated}, entity_written {entity_written}, entity_new {entity_new}; ",
                dim.key(),
                sec >> 20,
                light >> 20,
                fbytes >> 20
            );
        }
        out += &format!(
            "paletted sections alive {}",
            chunkwake_world::paletted_live()
        );
        out
    }

    /// Изменённые с последнего сохранения столбцы: копии и номера правок.
    /// После успешной записи передайте их в [`Self::mark_saved`].
    pub fn unsaved(&self) -> Vec<((i32, i32), ChunkColumn, u64)> {
        self.unsaved_in(self.active_dim())
    }

    /// То же для конкретного измерения.
    pub fn unsaved_in(&self, dim: Dimension) -> Vec<((i32, i32), ChunkColumn, u64)> {
        let Some(state) = self.dims.get(&dim) else {
            return Vec::new();
        };
        with_dim(dim, || {
            self.flush_light();
            self.store_all_cooking();
        });
        // Снимок очередей тиков до блокировок чанков (без инверсии).
        let now = self.server_ticks.load(std::sync::atomic::Ordering::Relaxed);
        let ticks = with_dim(dim, || self.pending_ticks());
        let world = state.edited.read().unwrap();
        let saved = state.saved.lock().unwrap();
        let dirty = state.dirty.lock().unwrap();
        let playing = state.sim.jukeboxes.lock().unwrap();
        // Только правленые после записи, а не все загруженные с диска.
        let out: Vec<_> = dirty
            .iter()
            .filter_map(|pos| Some((pos, world.get(pos)?)))
            .filter(|(pos, (_, rev))| saved.get(*pos) != Some(rev) && *rev != 0)
            .map(|(pos, (c, rev))| {
                let mut c = c.clone();
                ticks.stamp(*pos, &mut c);
                with_dim(dim, || self.stamp_hoppers(now, &mut c));
                jukebox::stamp_ticks(&mut c, &playing);
                (*pos, c, *rev)
            })
            .collect();
        out
    }

    pub fn set_player_source(&self, source: Arc<dyn PlayerSource>) {
        let _ = self.players_source.set(source);
    }

    /// Снимки остаются в памяти до подтверждения успешной записи.
    pub fn pending_player_saves(&self) -> Vec<(Uuid, PlayerSave)> {
        self.player_saves
            .lock()
            .unwrap()
            .iter()
            .map(|(id, save)| (*id, save.clone()))
            .collect()
    }

    pub fn mark_player_saved(&self, uuid: Uuid, written: &PlayerSave) {
        let mut pending = self.player_saves.lock().unwrap();
        acknowledge_player_save(&mut pending, uuid, written);
    }

    /// Выгоняет идущую сессию игрока `uuid` и ждёт, пока она уйдёт из списков
    /// (к этому моменту её снимок уже лежит в `player_saves`). `false` — старая
    /// сессия не завершилась за отведённое время: новую пускать нельзя.
    pub(super) async fn evict_session(&self, uuid: Uuid, reason: &str) -> bool {
        let online = |this: &Self| {
            this.controls.lock().unwrap().contains_key(&uuid)
                || this.hub.players.lock().unwrap().contains_key(&uuid)
        };
        if !online(self) {
            return true;
        }
        if let Some(tx) = self.controls.lock().unwrap().get(&uuid) {
            let _ = tx.send(Control::Kick(reason.to_owned()));
        }
        for _ in 0..100 {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            if !online(self) {
                return true;
            }
        }
        false
    }

    pub fn disconnect_all(&self) {
        self.shutting_down.store(true, Ordering::Release);
        for tx in self.controls.lock().unwrap().values() {
            let _ = tx.send(Control::Shutdown);
        }
    }

    /// Запомнить состояние игрока для следующего сохранения.
    pub(super) fn snapshot(&self, uuid: Uuid, st: &PlayerState) {
        let Some((pos, yaw, pitch)) = self.player_at(uuid) else {
            return;
        };
        let mut save = st.save(pos, yaw, pitch);
        self.complete_save(uuid, &mut save);
        save.stats = self.collect_stats(uuid);
        save.advancements = self.collect_advancement_progress(uuid);
        self.player_saves.lock().unwrap().insert(uuid, save);
    }

    /// Игрок в NBT, как его показывает `/data get entity`: собран из зеркала
    /// `live`, поэтому сессия не нужна.
    pub(super) fn player_nbt(&self, uuid: Uuid) -> Option<chunkwake_world::nbt::Compound> {
        use chunkwake_world::nbt::{Compound, Tag};
        let (pos, yaw, pitch) = self.player_at(uuid)?;
        let live = self.live.lock().unwrap().get(&uuid)?.clone();
        let mut st = PlayerState::default();
        st.inv.slots = live.slots;
        st.inv.selected = live.selected;
        self.pull_ender(uuid, &mut st.ender);
        st.vitals.health = live.health;
        st.vitals.food = live.food;
        st.vitals.saturation = live.saturation;
        st.vitals.exhaustion = live.exhaustion;
        st.vitals.effects.clone_from(&live.effects);
        st.game_mode = Some(live.game_mode);
        st.xp = live.xp;
        let mut save = st.save(pos, yaw, pitch);
        self.complete_save(uuid, &mut save);
        let effect = |id| self.effect_name(id);
        let mut root = crate::player_nbt::to_nbt(&save, &self.item_names, &effect);
        let id = uuid.as_u128();
        let words = [96, 64, 32, 0].map(|shift| (id >> shift) as u32 as i32);
        let flag = |on: bool| Tag::Byte(i8::from(on));
        let x = &live.extra;
        let asleep = x.sleep_ticks >= 0;
        // Стоящего держит земля: за тик тяготение успевает набрать это.
        let fall = if x.on_ground {
            -0.0784000015258789
        } else {
            0.0
        };
        let empty = root.get("equipment").and_then(Tag::as_compound);
        if empty.is_some_and(|gear| gear.is_empty()) {
            root.remove("equipment");
        }
        // `AttributeMap.save`: скорость ходьбы игрок создаёт сразу.
        let mut attributes = self.saved_attributes(uuid);
        let speed = "minecraft:movement_speed";
        if !attributes.iter().any(|(name, _)| name == speed) {
            let base = crate::attributes::AttrState {
                base: Some(survival::BASE_MOVEMENT_SPEED),
                ..Default::default()
            };
            attributes.insert(0, (speed.into(), base));
        }
        let attributes = attributes.iter().map(|(name, a)| (name.as_str(), 0.0, a));
        for (key, tag) in [
            ("UUID", Tag::IntArray(words.to_vec())),
            ("OnGround", flag(x.on_ground)),
            ("fall_distance", Tag::Double(x.fall.into())),
            // Не горит — `-getFireImmuneTicks()`.
            (
                "Fire",
                Tag::Short(if x.fire_ticks > 0 {
                    x.fire_ticks as i16
                } else {
                    -20
                }),
            ),
            (
                "Motion",
                Tag::List([0.0, fall, 0.0].map(Tag::Double).to_vec()),
            ),
            ("foodTickTimer", Tag::Int(x.food_timer as i32)),
            ("Score", Tag::Int(live.xp.score)),
            (
                "Brain",
                Tag::Compound(Compound::from([(
                    "memories".into(),
                    Tag::Compound(Compound::new()),
                )])),
            ),
            (
                "attributes",
                Tag::List(crate::attributes::to_nbt(attributes)),
            ),
            ("spawn_extra_particles_on_fall", flag(false)),
            ("current_impulse_context_reset_grace_time", Tag::Int(0)),
            ("Air", Tag::Short(x.air as i16)),
            ("Invulnerable", flag(x.flags & 1 != 0)),
            ("PortalCooldown", Tag::Int(0)),
            ("HurtTime", Tag::Short(0)),
            ("DeathTime", Tag::Short(0)),
            ("AbsorptionAmount", Tag::Float(x.absorption)),
            ("FallFlying", flag(x.gliding)),
            ("SleepTimer", Tag::Short(x.sleep_ticks.max(0) as i16)),
        ] {
            root.insert(key.into(), tag);
        }
        if x.frozen > 0 {
            root.insert("TicksFrozen".into(), Tag::Int(x.frozen as i32));
        }
        if x.flags & 0x40 != 0 {
            root.insert("Glowing".into(), flag(true));
        }
        if asleep {
            root.insert("sleeping_pos".into(), Tag::IntArray(x.bed.to_vec()));
        }
        if let Some(stack) = st.inv.slots[crate::player_nbt::HOTBAR + live.selected.min(8)]
            && let Some(item) = crate::player_nbt::stack_nbt(stack, &self.item_names)
        {
            root.insert("SelectedItem".into(), Tag::Compound(item));
        }
        Some(root)
    }

    /// То, чего нет в состоянии сессии: место смерти, измерение, умения.
    fn complete_save(&self, uuid: Uuid, save: &mut PlayerSave) {
        save.last_death = self.last_deaths.lock().unwrap().get(&uuid).cloned();
        save.raid_omen_position = self.raid_omen_pos.lock().unwrap().get(&uuid).copied();
        let tracker = self.warden_trackers.lock().unwrap().get(&uuid).copied();
        save.warden_tracker = tracker.unwrap_or_default().save();
        save.shoulders = self.saved_shoulders(uuid);
        save.seen_credits = self.seen_credits.lock().unwrap().contains(&uuid);
        save.bukkit_values = self
            .bukkit_values
            .lock()
            .unwrap()
            .get(&uuid)
            .filter(|c| !c.is_empty())
            .cloned();
        let dim = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map_or(Dimension::Overworld, |p| p.dimension);
        save.dimension = (dim != Dimension::Overworld).then(|| dim.key().to_owned());
        save.root_vehicle = self.root_vehicles.lock().unwrap().get(&uuid).cloned();
        save.abilities = Some(self.abilities(uuid));
        save.attributes = self.saved_attributes(uuid);
        let (recipes, highlight, settings) = self.collect_recipe_book(uuid);
        save.recipes = recipes;
        save.recipes_highlight = highlight;
        save.recipe_book_settings = settings;
        // `/spawnpoint` живёт отдельно от инвентаря: снимок не должен его стирать.
        match self.spawn_points.lock().unwrap().get(&uuid).copied() {
            Some(spawn) => {
                save.spawn = spawn.map(|s| s.pos);
                save.spawn_forced = spawn.is_none_or(|s| s.forced);
                save.spawn_dimension = spawn
                    .filter(|s| s.dim != Dimension::Overworld)
                    .map(|s| s.dim.key().to_owned());
                save.spawn_angle = spawn.map_or([0.0; 2], |s| s.angle);
            }
            None => {
                if let Some(prev) = self.player_saves.lock().unwrap().get(&uuid) {
                    save.spawn = prev.spawn;
                    save.spawn_forced = prev.spawn_forced;
                    save.spawn_dimension = prev.spawn_dimension.clone();
                    save.spawn_angle = prev.spawn_angle;
                }
            }
        }
    }

    pub fn mark_saved(&self, chunks: impl IntoIterator<Item = ((i32, i32), u64)>) {
        self.mark_saved_in(self.active_dim(), chunks)
    }

    /// То же для конкретного измерения.
    pub fn mark_saved_in(
        &self,
        dim: Dimension,
        chunks: impl IntoIterator<Item = ((i32, i32), u64)>,
    ) {
        let Some(state) = self.dims.get(&dim) else {
            return;
        };
        let world = state.edited.read().unwrap();
        let mut saved = state.saved.lock().unwrap();
        let mut dirty = state.dirty.lock().unwrap();
        for (pos, rev) in chunks {
            // Записана последняя правка — столбец чист; иначе ждёт следующего сейва.
            if world.get(&pos).is_some_and(|e| e.1 == rev) {
                dirty.remove(&pos);
            }
            saved.insert(pos, rev);
        }
    }
}

pub(super) fn acknowledge_player_save(
    pending: &mut FastMap<Uuid, PlayerSave>,
    uuid: Uuid,
    written: &PlayerSave,
) {
    if pending.get(&uuid) == Some(written) {
        pending.remove(&uuid);
    }
}
