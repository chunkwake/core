//! Мобы и чанки: загрузка, выгрузка, сохранение.

use super::*;

pub(super) struct PackedMob {
    pub(super) chunk: (i32, i32),
    pub(super) ids: Vec<i32>,
    pub(super) nbt: Compound,
}

/// Мобы чанками: наездник лежит в `Passengers` маунта, не отдельной записью.
pub(super) fn pack_living(
    mobs: &FastMap<i32, MobEntry>,
    mut save: impl FnMut(&MobEntry) -> Compound,
) -> Vec<PackedMob> {
    let mut riders = FastMap::<i32, Vec<i32>>::default();
    let mut seated = FastSet::<i32>::default();
    for (&id, e) in mobs.iter() {
        if let Some(v) = e.vehicle
            && e.mob.alive()
            && mobs.get(&v).is_some_and(|mount| mount.mob.alive())
        {
            riders.entry(v).or_default().push(id);
            seated.insert(id);
        }
    }
    for ids in riders.values_mut() {
        sort_jockeys(mobs, ids);
    }
    let mut out = Vec::new();
    for (&id, e) in mobs.iter().filter(|(_, e)| {
        // Умирающий сохраняется с `DeathTime`; дракон доигрывает смерть в бою.
        let dying = e.mob.death_time > 0 && e.mob.species != Species::EnderDragon;
        (e.mob.alive() || dying) && !e.transient()
    }) {
        if seated.contains(&id) {
            continue;
        }
        let mut ids = Vec::new();
        let nbt = pack_tower(mobs, &riders, id, &mut ids, &mut save);
        out.push(PackedMob {
            chunk: mob_chunk(e.mob.pos),
            ids,
            nbt,
        });
    }
    out
}

/// Моб со всеми, кто на нём сидит, на любую высоту (`Entity.saveWithoutId`).
fn pack_tower(
    mobs: &FastMap<i32, MobEntry>,
    riders: &FastMap<i32, Vec<i32>>,
    id: i32,
    ids: &mut Vec<i32>,
    save: &mut impl FnMut(&MobEntry) -> Compound,
) -> Compound {
    ids.push(id);
    let e = &mobs[&id];
    let mut nbt = save(e);
    let mut list = Vec::new();
    for &rider in riders.get(&id).into_iter().flatten() {
        if ids.contains(&rider) {
            continue;
        }
        let mut rider = pack_tower(mobs, riders, rider, ids, save);
        // `Entity.saveWithoutId`: x и z — от скакуна.
        if let Some(Tag::List(pos)) = rider.get_mut("Pos")
            && let [x, _, z] = &mut pos[..]
        {
            *x = Tag::Double(e.mob.pos[0]);
            *z = Tag::Double(e.mob.pos[2]);
        }
        list.push(Tag::Compound(rider));
    }
    if !list.is_empty() {
        nbt.insert("Passengers".into(), Tag::List(list));
    }
    nbt
}

/// Мобы, снятые с карты на время выгрузки столбца. Если столбец всё же
/// остался (его правили, пока писали регион), записи возвращаются назад.
pub(in crate::play) enum UnloadedMob {
    Live {
        chunk: (i32, i32),
        nbt: Compound,
        entries: Vec<(i32, MobEntry)>,
    },
    Dead {
        chunk: (i32, i32),
        id: i32,
        entry: MobEntry,
    },
    Queued {
        chunk: (i32, i32),
        nbt: Compound,
        loaded: LoadedMob,
    },
}

#[own_unit]
impl PlayPlan {
    /// Сущности региона из `entities/*.mca`: ждут в `parked_mobs` чтения своего
    /// чанка. Возвращает чанки, где кто-то есть; они уже заселены.
    pub(in crate::play) fn park_saved(
        &self,
        chunks: Vec<((i32, i32), Compound)>,
    ) -> Vec<(i32, i32)> {
        // Дедуп по UUID: старые сохранения могли оставить моба в двух чанках,
        // а снятый выгрузкой или живой новее копии на диске.
        let mut known = self.known_mobs();
        let mut populated = self.sim().populated.lock().unwrap();
        let mut written = self.sim().entity_written.lock().unwrap();
        let mut parked = self.sim().parked_mobs.lock().unwrap();
        known.extend(parked.values().flatten().filter_map(compound_uuid));
        let mut homes = Vec::new();
        for (pos, mut root) in chunks {
            populated.insert(pos);
            let Some(Tag::List(list)) = root.remove("Entities") else {
                continue;
            };
            let mut fresh: Vec<Compound> = Vec::new();
            for e in list {
                if let Tag::Compound(c) = e
                    && compound_uuid(&c).is_none_or(|u| known.insert(u))
                {
                    fresh.push(c);
                }
            }
            if !fresh.is_empty() {
                written.insert(pos);
                homes.push(pos);
                parked.entry(pos).or_default().extend(fresh);
            }
        }
        homes
    }

    /// UUID мобов в мире и в очереди на вход в него.
    fn known_mobs(&self) -> std::collections::HashSet<u128> {
        let mut known = std::collections::HashSet::new();
        register_queued_mobs(&mut known, &self.sim().mobs_loaded.lock().unwrap());
        known.extend(self.sim().mobs.lock().unwrap().values().map(|e| e.mob.uuid));
        known
    }

    /// Одна сущность из `Entities` или из `parked_mobs`. `false` — дубль UUID
    /// или не разобрали.
    pub(in crate::play) fn queue_saved_entity(
        &self,
        c: &Compound,
        known: &mut std::collections::HashSet<u128>,
    ) -> bool {
        self.queue_saved(c, known).is_some()
    }

    /// То же; возвращает UUID, под которым сущность найдёт
    /// [`Self::command_target`]. Седоки появляются сами и садятся следом.
    pub(in crate::play) fn queue_saved(
        &self,
        c: &Compound,
        known: &mut std::collections::HashSet<u128>,
    ) -> Option<Uuid> {
        let named = passengers::with_rider_uuids(c);
        let c = named.as_ref().unwrap_or(c);
        let native = || compound_uuid(c).map(Uuid::from_u128).unwrap_or_default();
        // Своих седоков лодка и вагонетка сажают сами (`load_riders`).
        if self.load_boat(c) || self.load_minecart(c) {
            self.keep_loaded_nbt(c);
            return Some(native());
        }
        let hung = self
            .load_item_frame(c)
            .or_else(|| self.load_painting(c))
            .or_else(|| self.load_armor_stand(c))
            .map(entity_uuid)
            .or_else(|| self.load_villager(c).then(native));
        if hung.is_some() {
            self.keep_loaded_nbt(c);
        }
        if let Some(key) = hung.or_else(|| self.load_loose_id(c).map(entity_uuid)) {
            self.board_saved(key, c, known, &[]);
            return Some(key);
        }
        let mut m = mob_from_nbt_with_blocks(
            c,
            &self.survival.effects,
            &self.survival.item_ids,
            &self.survival.block_defaults,
        )?;
        if !known.insert(m.uuid) {
            return None;
        }
        self.keep_known_raid(&mut m);
        let riders = saved_jockeys(
            m.species,
            c,
            |tag| {
                mob_from_nbt_with_blocks(
                    tag,
                    &self.survival.effects,
                    &self.survival.item_ids,
                    &self.survival.block_defaults,
                )
            },
            |uuid| known.insert(uuid),
        );
        let uuid = Uuid::from_u128(m.uuid);
        let seated: Vec<u128> = riders.iter().map(|r| r.mob.uuid).collect();
        self.board_saved(uuid, c, known, &seated);
        self.sim()
            .mobs_loaded
            .lock()
            .unwrap()
            .push((MobEntry::saved(m, c), riders));
        Some(uuid)
    }

    /// Сущности генерации: сырой NBT в очередь тика и пометка чанков для
    /// `entities/*.mca` (`entity_new`). Поток генерации не трогает `mobs`.
    pub(crate) fn queue_structure_entities(&self, entities: Vec<Compound>) {
        if entities.is_empty() {
            return;
        }
        let mut chunks = Vec::new();
        for nbt in &entities {
            if let Some(chunk) = structure_entity_chunk(nbt) {
                chunks.push(chunk);
            }
        }
        self.sim()
            .structure_entities
            .lock()
            .unwrap()
            .extend(entities);
        {
            let mut new = self.sim().entity_new.lock().unwrap();
            for chunk in chunks {
                new.insert(chunk);
            }
        }
        self.mark_work();
    }

    /// Одна сущность структуры (`EntitySpawnReason.STRUCTURE`): жители,
    /// вагонетки, рамки и прочее — штатными загрузчиками; мобы — через
    /// `spawn_mob_final_saved` с `finalizeSpawn` и NBT шаблона.
    pub(in crate::play) fn spawn_structure_entity_tag(&self, nbt: &Compound) {
        if self.load_boat(nbt)
            || self.load_minecart(nbt)
            || self.load_item_frame(nbt).is_some()
            || self.load_painting(nbt).is_some()
            || self.load_armor_stand(nbt).is_some()
            || self.load_villager(nbt)
        {
            return;
        }
        let Some(id) = nbt.get("id").and_then(Tag::as_str) else {
            return;
        };
        let Some(species) = Species::from_name(id) else {
            return;
        };
        let Ok(pos): Result<[f64; 3], _> = list_f64(nbt.get("Pos")).try_into() else {
            return;
        };
        if !pos.iter().all(|v| v.is_finite()) {
            return;
        }
        let yaw = list_f64(nbt.get("Rotation"))
            .first()
            .copied()
            .unwrap_or(0.0) as f32;
        self.spawn_mob_final_saved(
            species,
            pos,
            yaw,
            false,
            Some("STRUCTURE"),
            true,
            Some(nbt),
            |m| {
                self.apply_mob_nbt(m, nbt);
            },
        );
    }

    /// Впускает в мир сущности прочитанных чанков. Зовут без замков.
    pub(in crate::play) fn admit_arrived(&self) {
        let arrived = std::mem::take(&mut *self.sim().arrived.lock().unwrap());
        for pos in arrived {
            // Чанк успели выгрузить: его сущности дождутся следующего чтения.
            if self.dim_state().unread(pos) != Some(true) {
                self.requeue_parked(pos);
            }
        }
    }

    /// Чанк прочитан: его сущности возвращаются в мир. Мобы остаются в
    /// `parked_mobs`, пока тик не заберёт их из очереди, прочие сразу в мире.
    fn requeue_parked(&self, pos: (i32, i32)) {
        let saved = self.sim().parked_mobs.lock().unwrap().get(&pos).cloned();
        let Some(saved) = saved else {
            return;
        };
        let mut known = self.known_mobs();
        for c in &saved {
            self.queue_saved_entity(c, &mut known);
        }
        let mut queued = std::collections::HashSet::new();
        register_queued_mobs(&mut queued, &self.sim().mobs_loaded.lock().unwrap());
        let mut parked = self.sim().parked_mobs.lock().unwrap();
        if let Some(list) = parked.get_mut(&pos) {
            list.retain(|c| compound_uuid(c).is_some_and(|u| queued.contains(&u)));
            if list.is_empty() {
                parked.remove(&pos);
            }
        }
    }

    /// Заселяет новый чанк (`NaturalSpawner.spawnMobsForChunkGeneration`), один раз.
    pub(in crate::play) fn populate_chunk(&self, cx: i32, cz: i32) {
        if self.sim().populated.lock().unwrap().contains(&(cx, cz)) {
            return;
        }
        // Чанк с диска уже заселён, и чтение это отметит.
        if !self
            .dim_state()
            .edited
            .read()
            .unwrap()
            .contains_key(&(cx, cz))
        {
            self.ensure_saved(cx, cz);
        }
        // Рельефа ещё нет: не сажать мобов на плоский шаблон (они оказывались
        // в океане, когда настоящий чанк приходил позже).
        let skip = {
            let world = self.dim_state().edited.read().unwrap();
            match world.get(&(cx, cz)) {
                Some((column, _)) => Some(column.skip_initial_mobs),
                None if self.terrain().is_some() => None,
                None => Some(false),
            }
        };
        // `FlatLevelSource.spawnOriginalMobs` пуст: в плоском мире начальных
        // мобов нет.
        let skip = skip.map(|s| s || self.terrain().is_none());
        let Some(skip) = skip else { return };
        if skip {
            // Кастомный генератор запретил начальных мобов
            // (`ChunkGenerator.shouldGenerateMobs`): чанк считается
            // заселённым, чтобы тик/повторная загрузка их не досыпали.
            self.sim().populated.lock().unwrap().insert((cx, cz));
            return;
        }
        if !self.sim().populated.lock().unwrap().insert((cx, cz)) {
            return;
        }
        self.sim().entity_new.lock().unwrap().insert((cx, cz));
        // Список `creature` биома в центре чанка; океан и реки — пустые.
        // Неизвестные виды остаются в весах, их группа просто пропускается.
        let (chance, list): (f32, Vec<SpawnEntry>) = match self
            .chunk_biome(cx, cz)
            .and_then(|b| self.survival.creature_spawns.get(b as usize))
        {
            Some(b) => (
                b.chance,
                b.entries
                    .iter()
                    .map(|(n, w, lo, hi)| (Species::from_name(n), *w, *lo, *hi))
                    .collect(),
            ),
            None if self.survival.creature_spawns.is_empty() => (
                CREATURE_GEN_CHANCE,
                PLAINS_CREATURES
                    .iter()
                    .map(|&(s, w, c)| (Some(s), w, c, c))
                    .collect(),
            ),
            None => return,
        };
        let total: u32 = list.iter().map(|c| c.1).sum();
        if total == 0 {
            return;
        }
        let mut rng = rand::thread_rng();
        use rand::Rng;
        while rng.r#gen::<f32>() < chance {
            let mut pick = rng.gen_range(0..total);
            let &(species, _, lo, hi) = list
                .iter()
                .find(|c| {
                    let hit = pick < c.1;
                    pick = pick.saturating_sub(c.1);
                    hit
                })
                .unwrap_or(&list[0]);
            let count = rng.gen_range(lo..=hi.max(lo));
            let Some(species) = species else { continue };
            let (mut x, mut z) = (
                cx * 16 + rng.gen_range(0..16),
                cz * 16 + rng.gen_range(0..16),
            );
            let (x0, z0) = (x, z);
            for i in 0..count {
                // До четырёх попыток на моба; неудача двигает точку на ±4.
                for _ in 0..4 {
                    let at = self.with_world(|w| self.animal_place_on_top(w, species, x, z));
                    if let Some([_, y, _]) = at {
                        // Рамка не выходит за чанк.
                        let width = species.size().0;
                        let inside = |v: i32, c: i32| {
                            let lo = f64::from(c * 16);
                            f64::from(v).clamp(lo + width, lo + 16.0 - width)
                        };
                        let pos = [inside(x, cx), f64::from(y), inside(z, cz)];
                        // `AgeableMobGroupData(0.05)`: кроме первого в группе —
                        // 5 % детёнышей.
                        self.spawn_mob(
                            species,
                            pos,
                            rng.r#gen::<f32>() * 360.0,
                            i > 0 && rng.r#gen::<f64>() < 0.05,
                            Some("CHUNK_GEN"),
                        );
                    }
                    let mut step = || rng.gen_range(0..5) - rng.gen_range(0..5);
                    x += step();
                    z += step();
                    while x >> 4 != cx || z >> 4 != cz {
                        x = x0 + step();
                        z = z0 + step();
                    }
                    if at.is_some() {
                        break;
                    }
                }
            }
        }
    }

    /// Биом (сетевой ID) в центре чанка на высоте поверхности.
    pub(super) fn chunk_biome(&self, cx: i32, cz: i32) -> Option<u32> {
        let y = self.top_solid(cx * 16 + 8, cz * 16 + 8)?;
        let world = self.dim_state().edited.read().unwrap();
        let column = world.get(&(cx, cz)).map_or(self.template(), |e| &e.0);
        let ry = ((y - self.min_y()).max(0) as usize).min(column.sections.len() * 16 - 1);
        Some(column.sections[ry / 16].biome_at(8, ry % 16, 8))
    }

    /// `animals_spawnable_on` / `EatBlockGoal`: блок травы (любое состояние).
    pub(super) fn is_grass(&self, pos: [i32; 3]) -> bool {
        self.block(pos)
            .is_some_and(|s| chunkwake_world::has_flag(s, chunkwake_world::flags::GRASS))
    }

    /// Верхний непрозрачный для спавна блок столбца. Один проход по столбцу
    /// под одним замком: `block()` на каждый из 384 блоков брал мьютекс и
    /// пересчитывал ключ, а при заселении чанка это делается на каждую попытку.
    pub(super) fn top_solid(&self, x: i32, z: i32) -> Option<i32> {
        let world = self.dim_state().edited.read().unwrap();
        let key = (x >> 4, z >> 4);
        let template = self.template();
        let column = world.get(&key).map_or(template, |e| &e.0);
        let sky = |s: u32| {
            !matches!(
                self.state_name(s),
                "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air" | ""
            )
        };
        let (lx, lz) = ((x & 15) as usize, (z & 15) as usize);
        let height = template.height();
        (0..height)
            .rev()
            .find(|&ry| sky(column.block(lx, ry, lz)))
            .map(|ry| ry as i32 + self.min_y())
    }

    /// Чанки `entities/*.mca` измерения `dim` к записи. Измерение задаётся явно:
    /// поток сохранения не знает «текущего» мира, а общее активное измерение
    /// меняется при каждом переходе игрока — сущности Ада уходили в файлы
    /// оверворлда и затирали его списки.
    pub fn unsaved_entities_in(&self, dim: Dimension) -> Vec<((i32, i32), Vec<Compound>)> {
        with_dim(dim, || self.unsaved_entities())
    }

    /// После записи сущностей измерения `dim`.
    pub fn mark_entities_saved_in(&self, dim: Dimension, saved: &[((i32, i32), Vec<Compound>)]) {
        with_dim(dim, || self.mark_entities_saved(saved));
    }

    /// Чанки, где на прошлом сохранении были сущности.
    pub fn entity_chunks_written_in(&self, dim: Dimension) -> Vec<(i32, i32)> {
        with_dim(dim, || {
            self.sim()
                .entity_written
                .lock()
                .unwrap()
                .iter()
                .copied()
                .collect()
        })
    }

    /// Чанки `entities/*.mca` к записи: где есть мобы, где они были и новые заселённые.
    pub fn unsaved_entities(&self) -> Vec<((i32, i32), Vec<Compound>)> {
        let out = self.collect_entities();
        if self.source.get().is_none() {
            return out;
        }
        // Регион, где ещё не читали ни одного блока, с диска не поднят. Запись
        // затёрла бы лежащих там, а поздняя загрузка удвоила бы записанных.
        let mut absent: Vec<(i32, i32)> = {
            let disk = self.dim_state().disk.lock().unwrap();
            out.iter()
                .map(|((x, z), _)| (x >> 5, z >> 5))
                .filter(|key| !disk.contains_key(key))
                .collect()
        };
        if absent.is_empty() {
            return out;
        }
        absent.sort_unstable();
        absent.dedup();
        for key in absent {
            self.open_region(key);
        }
        self.collect_entities()
    }

    fn collect_entities(&self) -> Vec<((i32, i32), Vec<Compound>)> {
        let mut by_chunk: HashMap<(i32, i32), Vec<Compound>> = HashMap::new();
        // Прочитанные с диска, но ещё не вошедшие в тик. Очередь раньше
        // `mobs`: перешедший между чтениями попадёт в обе и отсеется по UUID.
        let queued: Vec<_> = self
            .sim()
            .mobs_loaded
            .lock()
            .unwrap()
            .iter()
            .map(|(e, riders)| (chunk_of(e.mob.pos), self.pack_loaded_nbt(e, riders)))
            .collect();
        let mobs = self.sim().mobs.lock().unwrap();
        let mut seen = std::collections::HashSet::new();
        for packed in pack_living(&mobs, |e| self.mob_entry_nbt(e)) {
            note_uuids(&packed.nbt, &mut seen);
            by_chunk.entry(packed.chunk).or_default().push(packed.nbt);
        }
        // Снятые вместе со столбцом мобы ещё не в `mobs`, но писать их надо
        // тем же проходом: иначе следующий сейв затрёт чанк пустым списком.
        {
            let parked = self.sim().parked_mobs.lock().unwrap();
            for (pos, list) in parked.iter() {
                for c in list {
                    if compound_uuid(c).is_some_and(|u| seen.contains(&u)) {
                        continue;
                    }
                    note_uuids(c, &mut seen);
                    by_chunk.entry(*pos).or_default().push(c.clone());
                }
            }
        }
        drop(mobs);
        for (pos, c) in queued {
            if compound_uuid(&c).is_some_and(|u| seen.contains(&u)) {
                continue;
            }
            note_uuids(&c, &mut seen);
            by_chunk.entry(pos).or_default().push(c);
        }
        self.prune_registry();
        for (pos, mut c) in self
            .boats_nbt()
            .into_iter()
            .chain(self.minecarts_nbt())
            .chain(self.item_frames_nbt())
            .chain(self.paintings_nbt())
            .chain(self.armor_stands_nbt())
            .chain(self.villagers_nbt())
            .chain(self.loose_nbt())
        {
            if !self.finish_saved(&mut c) {
                continue;
            }
            by_chunk.entry(pos).or_default().push(c);
        }
        for &pos in self.sim().entity_written.lock().unwrap().iter() {
            by_chunk.entry(pos).or_default();
        }
        for &pos in self.sim().entity_new.lock().unwrap().iter() {
            by_chunk.entry(pos).or_default();
        }
        Self::nest_riders(&mut by_chunk, &self.saved_rides());
        by_chunk.into_iter().collect()
    }

    /// UUID мобов мира и очереди загрузки.
    pub(in crate::play) fn known_uuids(&self) -> std::collections::HashSet<u128> {
        let mut known = std::collections::HashSet::new();
        register_queued_mobs(&mut known, &self.sim().mobs_loaded.lock().unwrap());
        known.extend(self.sim().mobs.lock().unwrap().values().map(|e| e.mob.uuid));
        known
    }

    /// После записи: запомнить, где теперь лежат мобы.
    pub fn mark_entities_saved(&self, saved: &[((i32, i32), Vec<Compound>)]) {
        let mut written = self.sim().entity_written.lock().unwrap();
        written.clear();
        written.extend(saved.iter().filter(|(_, l)| !l.is_empty()).map(|(p, _)| *p));
        let mut new = self.sim().entity_new.lock().unwrap();
        for (p, _) in saved {
            new.remove(p);
        }
    }

    pub(in crate::play) fn mob_entry_nbt(&self, e: &MobEntry) -> Compound {
        let mut nbt = mob_to_nbt_with_blocks(
            &e.mob,
            &self.survival.effects,
            &self.item_names,
            &self.survival.block_names,
        );
        let env = &e.environment;
        nbt.insert(
            "Fire".into(),
            Tag::Short(env.burning.min(i16::MAX as u32) as i16),
        );
        nbt.insert("Air".into(), Tag::Short(env.air as i16));
        if env.frozen > 0 {
            nbt.insert("TicksFrozen".into(), Tag::Int(env.frozen as i32));
        }
        nbt.insert("fall_distance".into(), Tag::Double(e.fall));
        nbt.insert(
            "DeathTime".into(),
            Tag::Short(
                e.mob
                    .death_time
                    .saturating_sub(u16::from(e.mob.just_died > 0)) as i16,
            ),
        );
        if !e.tags.is_empty() {
            nbt.insert(
                "Tags".into(),
                Tag::List(e.tags.iter().cloned().map(Tag::String).collect()),
            );
        }
        if let Some(pdc) = &e.pdc {
            nbt.insert("BukkitValues".into(), Tag::Compound(pdc.clone()));
        }
        if let Some(reason) = &e.spawn_reason {
            nbt.insert("Paper.SpawnReason".into(), Tag::String(reason.to_string()));
        }
        if let Some(shared) = &e.shared {
            // Имя вида новее: его могли сменить биркой.
            let own = nbt.get("CustomName").cloned();
            shared.write(&mut nbt);
            let text = |t: Option<&Tag>| t.map(signs::plain);
            if text(own.as_ref()) != text(shared.name.as_ref()) {
                match own {
                    Some(own) => nbt.insert("CustomName".into(), own),
                    None => nbt.remove("CustomName"),
                };
            }
        }
        nbt
    }

    /// Моб, прошедший через своё сохранение (`Entity.restoreFrom`): всё, что
    /// живёт только в памяти, — цели, путь, обиды — остаётся в старом мире.
    pub(in crate::play) fn reborn_mob(&self, e: MobEntry) -> MobEntry {
        let nbt = self.mob_entry_nbt(&e);
        let Some(mob) = mob_from_nbt_with_blocks(
            &nbt,
            &self.survival.effects,
            &self.survival.item_ids,
            &self.survival.block_defaults,
        ) else {
            return e;
        };
        let mut fresh = MobEntry::saved(mob, &nbt);
        fresh.set_vehicle(e.vehicle);
        fresh.vehicle_seat = e.vehicle_seat;
        fresh
    }

    pub(super) fn pack_loaded_nbt(&self, mount: &MobEntry, riders: &[MobEntry]) -> Compound {
        let mut nbt = self.mob_entry_nbt(mount);
        if !riders.is_empty() {
            nbt.insert(
                "Passengers".into(),
                Tag::List(
                    riders
                        .iter()
                        .map(|r| Tag::Compound(self.mob_entry_nbt(r)))
                        .collect(),
                ),
            );
        }
        nbt
    }

    /// Забирает мобов столбцов, которые выгрузка собирается снять.
    /// В `parked_mobs` они попадают только после `finish_unloaded_mobs`.
    pub(in crate::play) fn take_unloaded_mobs(
        &self,
        sim: &DimSim,
        revs: &[((i32, i32), u64)],
    ) -> Vec<UnloadedMob> {
        let chunks: FastSet<(i32, i32)> = revs.iter().map(|(p, _)| *p).collect();
        if chunks.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        {
            let mut queued = sim.mobs_loaded.lock().unwrap();
            let pending = std::mem::take(&mut *queued);
            for item in pending {
                let chunk = mob_chunk(item.0.mob.pos);
                if chunks.contains(&chunk) {
                    let nbt = self.pack_loaded_nbt(&item.0, &item.1);
                    out.push(UnloadedMob::Queued {
                        chunk,
                        nbt,
                        loaded: item,
                    });
                } else {
                    queued.push(item);
                }
            }
        }
        let loose = Self::loose_ids(sim);
        let mut mobs = sim.mobs.lock().unwrap();
        let packed = pack_living(&mobs, |e| self.mob_entry_nbt(e));
        let mut pull = Vec::new();
        let mut live = Vec::new();
        for packed in packed {
            // Лодка и вагонетка остаются в памяти, и пассажир остаётся с ними:
            // поднятый с диска он получил бы новый номер и стоял бы рядом.
            let rides = mobs
                .get(&packed.ids[0])
                .is_some_and(|e| e.vehicle.is_some());
            // То же с дисплеем или стойкой: они выгрузку переживают в памяти.
            let rides = rides || packed.ids.iter().any(|id| loose.contains(id));
            if rides || !chunks.contains(&packed.chunk) {
                continue;
            }
            pull.extend(packed.ids.iter().copied());
            live.push(packed);
        }
        let mut pulled: FastMap<i32, MobEntry> = FastMap::default();
        for id in pull {
            if let Some(e) = mobs.remove(&id) {
                pulled.insert(id, e);
            }
        }
        let dead: Vec<i32> = mobs
            .iter()
            .filter(|(_, e)| {
                (!e.mob.alive() || e.transient()) && chunks.contains(&mob_chunk(e.mob.pos))
            })
            .map(|(id, _)| *id)
            .collect();
        for id in dead {
            if let Some(entry) = mobs.remove(&id) {
                let chunk = mob_chunk(entry.mob.pos);
                out.push(UnloadedMob::Dead { chunk, id, entry });
            }
        }
        drop(mobs);
        for packed in live {
            let entries = packed
                .ids
                .into_iter()
                .filter_map(|id| pulled.remove(&id).map(|e| (id, e)))
                .collect();
            out.push(UnloadedMob::Live {
                chunk: packed.chunk,
                nbt: packed.nbt,
                entries,
            });
        }
        out
    }

    /// Оставляет NBT снятых мобов для сейва либо возвращает их, если столбец уцелел.
    pub(in crate::play) fn finish_unloaded_mobs(
        &self,
        sim: &DimSim,
        taken: Vec<UnloadedMob>,
        skipped: &FastSet<(i32, i32)>,
    ) {
        if taken.is_empty() {
            return;
        }
        let mut back_queue = Vec::new();
        let mut back_live = Vec::new();
        let mut park: FastMap<(i32, i32), Vec<Compound>> = FastMap::default();
        for item in taken {
            match item {
                UnloadedMob::Queued { chunk, nbt, loaded } => {
                    if skipped.contains(&chunk) {
                        back_queue.push(loaded);
                    } else {
                        park.entry(chunk).or_default().push(nbt);
                    }
                }
                UnloadedMob::Dead { chunk, id, entry } => {
                    if skipped.contains(&chunk) {
                        back_live.push((id, entry));
                    }
                }
                UnloadedMob::Live {
                    chunk,
                    nbt,
                    entries,
                } => {
                    if skipped.contains(&chunk) {
                        back_live.extend(entries);
                    } else {
                        park.entry(chunk).or_default().push(nbt);
                    }
                }
            }
        }
        if !back_queue.is_empty() {
            sim.mobs_loaded.lock().unwrap().extend(back_queue);
        }
        if !back_live.is_empty() {
            let mut mobs = sim.mobs.lock().unwrap();
            for (id, entry) in back_live {
                mobs.insert(id, entry);
            }
        }
        if !park.is_empty() {
            let mut parked = sim.parked_mobs.lock().unwrap();
            for (chunk, list) in park {
                parked.insert(chunk, list);
            }
        }
    }
}
