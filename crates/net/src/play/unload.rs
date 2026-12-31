//! Выгрузка столбцов вдали от игроков (`ChunkMap` у ванили).
//!
//! Раньше каждый сгенерированный или прочитанный столбец жил в `edited` до
//! остановки сервера: полёт на обзоре 32 за минуту набирал 13 тыс. столбцов
//! и больше гигабайта секций и света. Теперь столбец за пределом обзора
//! всех игроков (с запасом) пишется на диск, если там его ещё нет, и
//! уходит из памяти; следующее обращение прочтёт его заново.

use super::*;

/// Запас вокруг обзора: соседи края ещё нужны свету и потоку отправки.
const KEEP_MARGIN: i32 = 3;

/// Столбец к записи перед выгрузкой.
pub type UnloadWrite = ((i32, i32), ChunkColumn);

#[own_unit]
impl PlayPlan {
    /// Столько кадров может понадобиться игрокам измерения с запасом для края обзора.
    pub(super) fn chunk_frame_limit(&self, dim: Dimension) -> usize {
        let r = self.view_radius.load(Ordering::Relaxed).max(2) + KEEP_MARGIN;
        let side = (2 * r + 1) as usize;
        let players = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.dimension == dim)
            .count();
        (players * side * side).max(64)
    }

    /// Чанки, которые выгрузка не трогает: квадрат обзора с запасом вокруг
    /// каждого игрока измерения, симулируемые чанки и `/forceload`: последние
    /// попадут в симуляцию только со следующим тиком.
    fn keep_test(&self, dim: Dimension) -> impl Fn((i32, i32)) -> bool + use<> {
        let r = self.view_radius.load(Ordering::Relaxed).max(2) + KEEP_MARGIN;
        let centers: Vec<(i32, i32)> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.dimension == dim)
            .map(|p| {
                (
                    (p.pos[0].floor() as i32) >> 4,
                    (p.pos[2].floor() as i32) >> 4,
                )
            })
            .collect();
        let simulated = self
            .dims
            .get(&dim)
            .map(|s| s.simulated.lock().unwrap().clone());
        let forced = self
            .dims
            .get(&dim)
            .map(|s| s.sim.forced.lock().unwrap().clone());
        let arena = self.fight_holds(dim);
        move |c: (i32, i32)| {
            centers
                .iter()
                .any(|o| (c.0 - o.0).abs() <= r && (c.1 - o.1).abs() <= r)
                || simulated.as_ref().is_some_and(|s| s.contains(&c))
                || forced.as_ref().is_some_and(|s| s.contains(&c))
                || (arena && c.0.abs().max(c.1.abs()) <= end_fight::ARENA)
        }
    }

    /// Выгружает далёкие столбцы измерения `dim`. `write` пишет на диск те,
    /// чьей версии там нет (сгенерированные и правленые после сейва), и
    /// возвращает ошибку — тогда регион остаётся в памяти. Каждый регион
    /// идёт под замком своего шарда загрузки: чтение того же региона не
    /// застанет файл до записи, а столбцы ещё в памяти. Возвращает число
    /// выгруженных столбцов.
    ///
    /// `pause_saves` не даёт автосейву записать столбец между снимком и
    /// `write`. Пока плагины отвечают на `EntitiesUnloadEvent`, свободны оба
    /// замка: их поток может сам сохранять, грузить или создавать мир.
    pub fn unload_far<'a>(
        &self,
        dim: Dimension,
        pause_saves: &dyn Fn() -> std::sync::MutexGuard<'a, ()>,
        write: &dyn Fn(&[UnloadWrite]) -> Result<(), String>,
    ) -> usize {
        let keep = self.keep_test(dim);
        if let Some(state) = self.dims.get(&dim) {
            state
                .chunk_frames
                .lock()
                .unwrap()
                .retain(|pos, _| keep(*pos));
        }
        // Без диска выгруженное не вернуть.
        if self.source.get().is_none() {
            return 0;
        }
        let Some(state) = self.dims.get(&dim) else {
            return 0;
        };
        let keep = self.keep_test(dim);
        let mut regions: FastMap<(i32, i32), Vec<(i32, i32)>> = FastMap::default();
        for pos in state.edited.read().unwrap().keys() {
            if !keep(*pos) {
                regions
                    .entry((pos.0 >> 5, pos.1 >> 5))
                    .or_default()
                    .push(*pos);
            }
        }
        let mut total = 0;
        for (region, list) in regions {
            let paused = pause_saves();
            let guard = self.region_load[region_shard(region)].lock().unwrap();
            // Игрок мог подойти, пока шли предыдущие регионы.
            let keep = self.keep_test(dim);
            with_dim(dim, || self.flush_light());
            let ticks = with_dim(dim, || self.pending_ticks());
            let now = self.server_ticks.load(Ordering::Relaxed);
            let (writes, revs) = {
                let world = state.edited.read().unwrap();
                let saved = state.saved.lock().unwrap();
                let playing = state.sim.jukeboxes.lock().unwrap();
                let lent = state.lent.lock().unwrap();
                let mut writes = Vec::new();
                let mut revs = Vec::new();
                for pos in list {
                    // Волна света ещё не записала ему свет: снимем в другой раз.
                    if lent.contains(&pos) {
                        continue;
                    }
                    let Some((column, rev)) = world.get(&pos) else {
                        continue;
                    };
                    if keep(pos) {
                        continue;
                    }
                    // Тики ждут и в неправленом чанке: после перезапуска
                    // механизм без них стоит.
                    if saved.get(&pos) != Some(rev) || ticks.has(pos) {
                        let mut c = column.clone();
                        ticks.stamp(pos, &mut c);
                        with_dim(dim, || self.stamp_hoppers(now, &mut c));
                        jukebox::stamp_ticks(&mut c, &playing);
                        writes.push((pos, c));
                    }
                    revs.push((pos, *rev));
                }
                (writes, revs)
            };
            if revs.is_empty() {
                continue;
            }
            if !writes.is_empty()
                && let Err(e) = write(&writes)
            {
                tracing::error!("unload region {region:?}: {e}");
                continue;
            }
            drop(writes);
            // Обработчик может читать мир и поднять чанк этого же региона: ему
            // нужен тот же шард. Правки за время события заметит сверка ревизий.
            drop(guard);
            drop(paused);
            with_dim(dim, || self.entities_unload_event(&revs));
            let _paused = pause_saves();
            let _guard = self.region_load[region_shard(region)].lock().unwrap();
            total += self.unload_commit(state, region, &revs);
            with_dim(dim, || {
                self.notify_event(Event::ChunkUnload, uuid::Uuid::nil(), || {
                    let lines: Vec<String> =
                        revs.iter().map(|((x, z), _)| format!("{x} {z}")).collect();
                    lines.join("\n")
                });
            });
        }
        total
    }

    /// `EntitiesUnloadEvent`: мобы ещё в мире, плагин может прочитать их и убрать.
    fn entities_unload_event(&self, revs: &[((i32, i32), u64)]) {
        if !self.wants(Event::EntitiesUnload) {
            return;
        }
        let mut lines: FastMap<(i32, i32), Vec<i32>> =
            revs.iter().map(|(pos, _)| (*pos, Vec::new())).collect();
        for (&id, e) in self.sim().mobs.lock().unwrap().iter() {
            let at = (
                (e.mob.pos[0].floor() as i32) >> 4,
                (e.mob.pos[2].floor() as i32) >> 4,
            );
            if e.mob.alive()
                && let Some(list) = lines.get_mut(&at)
            {
                list.push(id);
            }
        }
        self.sync_event(Event::EntitiesUnload, || {
            let line = |((x, z), ids): (&(i32, i32), &Vec<i32>)| {
                let mut out = format!("{x} {z}");
                for &id in ids {
                    out.push(' ');
                    out.push_str(&self.event_entity(id));
                }
                out
            };
            lines.iter().map(line).collect::<Vec<_>>().join("\n")
        });
    }

    /// Снимает записанные столбцы, если их не правили за время записи.
    fn unload_commit(
        &self,
        state: &DimState,
        region: (i32, i32),
        revs: &[((i32, i32), u64)],
    ) -> usize {
        // Мобы снимаются до столбца и без замка `edited`: порядок `mobs` → `edited`.
        let taken = self.take_unloaded_mobs(&state.sim, revs);
        let (n, skipped) = {
            let mut world = state.edited.write().unwrap();
            state.region_epoch.fetch_add(1, Ordering::AcqRel);
            let mut disk = state.disk.lock().unwrap();
            let mut frames = state.chunk_frames.lock().unwrap();
            let mut saved = state.saved.lock().unwrap();
            let mut dirty = state.dirty.lock().unwrap();
            let mut pois = state.pois.lock().unwrap();
            let mut announced = state.announced.lock().unwrap();
            let lent = state.lent.lock().unwrap();
            // Тикет могли поставить, пока столбец писался на диск.
            let forced = state.sim.forced.lock().unwrap();
            let mut skipped = FastSet::default();
            let mut n = 0;
            for &(pos, rev) in revs {
                if lent.contains(&pos)
                    || forced.contains(&pos)
                    || world.get(&pos).is_none_or(|e| e.1 != rev)
                {
                    skipped.insert(pos);
                    continue;
                }
                // Отметка до снятия и под тем же замком: читатель, не нашедший
                // столбца, уже увидит чанк непрочитанным.
                if let Some(bits) = disk.get_mut(&region) {
                    set_chunk(bits, pos, true);
                }
                world.remove(&pos);
                frames.remove(&pos);
                saved.remove(&pos);
                dirty.remove(&pos);
                pois.remove(&pos);
                announced.remove(&pos);
                n += 1;
            }
            // Таблицы после дальнего полёта не держат место под все его чанки.
            if world.capacity() > 1024 && world.len() < world.capacity() / 8 {
                world.shrink_to_fit();
                frames.shrink_to_fit();
                saved.shrink_to_fit();
                dirty.shrink_to_fit();
                pois.shrink_to_fit();
                announced.shrink_to_fit();
            }
            (n, skipped)
        };
        self.finish_unloaded_mobs(&state.sim, taken, &skipped);
        n
    }
}
