//! Какие чанки тикают.

use super::*;

/// Чанк за краем мира: держит набор непустым, пока живых чанков нет.
pub(super) const NOWHERE: (i32, i32) = (1 << 26, 1 << 26);

#[own_unit]
impl PlayPlan {
    /// Пересобирает набор чанков, которые тикают: квадрат радиуса
    /// `simulation-distance` вокруг каждого игрока. Зовётся раз в тик, но
    /// набор пересобирается только когда состав изменился: сравнение идёт по
    /// позициям игроков (чанк + радиус), а не по всему набору.
    pub(super) fn refresh_simulated(&self) {
        let r = self.world_distances(self.active_dim())[1];
        // Ключ состава: чанки игроков и `/forceload`. Дешёвая проверка «ничего не изменилось».
        let dim = self.active_dim();
        let mut key: Vec<(i32, i32)> = {
            let players = self.hub.players.lock().unwrap();
            players
                .values()
                .filter(|p| p.dimension == dim)
                .map(|p| chunk_of(p.pos))
                .collect()
        };
        key.sort_unstable();
        let mut forced: Vec<(i32, i32)> =
            self.sim().forced.lock().unwrap().iter().copied().collect();
        forced.sort_unstable();
        // Столбцы читаются и выгружаются между тиками: счёт выдаёт перемену.
        let state = self.dim_state();
        let seen = (
            state.edited.read().unwrap().len(),
            state
                .region_epoch
                .load(std::sync::atomic::Ordering::Acquire),
        );
        let mut last = self.sim().simulated_key.lock().unwrap();
        if last.as_ref().is_some_and(|(lr, lk, lf, absent)| {
            *lr == r && lk == &key && lf == &forced && absent.is_none_or(|was| was == seen)
        }) {
            return;
        }
        let mut set = FastSet::default();
        {
            let players = self.hub.players.lock().unwrap();
            for p in players.values().filter(|p| p.dimension == dim) {
                chunk_square(chunk_of(p.pos), r, &mut set);
            }
        }
        set.extend(forced.iter().copied());
        // `ChunkLevel`: тикет 31 (entity ticking) даёт соседям уровень 32
        // (block ticking). Без кольца redstone/поршни/observer'ы на границе
        // симуляции замирают, хотя у Paper работают.
        let mut block = set.clone();
        for &(cx, cz) in set.iter() {
            chunk_square((cx, cz), 1, &mut block);
        }
        // `ServerLevel.isPositionEntityTicking`: чанк, которого ещё нет в
        // памяти, не живёт. Без этого после возвращения игрока лодки и
        // вагонетки проваливались сквозь непрочитанные с диска блоки.
        let absent = {
            let disk = state.disk.lock().unwrap().clone();
            let world = state.edited.read().unwrap();
            let flat = !self.has_terrain();
            let here = |c: &(i32, i32)| {
                let unread = || {
                    disk.get(&(c.0 >> 5, c.1 >> 5))
                        .is_some_and(|bits| has_chunk(bits, *c))
                };
                world.contains_key(c) || flat && !unread()
            };
            let all = block.len();
            block.retain(here);
            set.retain(here);
            block.len() < all
        };
        // В пустом измерении не живёт ничего. Столбцы его выгружены, а лодки
        // и вагонетки остаются в памяти: без этого они падали сквозь мир,
        // как только уходил последний игрок. Без диска (тесты, лаборатория)
        // выгрузки нет, и пустой набор по-прежнему значит «тикает всё».
        let deserted = set.is_empty() && self.source.get().is_some();
        if absent || deserted {
            // Пустой набор значит «фильтра нет»: тикало бы всё подряд.
            set.insert(NOWHERE);
            block.insert(NOWHERE);
        }
        *last = Some((r, key, forced, absent.then_some(seen)));
        drop(last);
        *self.dim_state().simulated.lock().unwrap() = Arc::new(set);
        *self.dim_state().block_ticking.lock().unwrap() = Arc::new(block);
    }

    /// `ChunkMap.isPositionTicking` для отложенных тиков: чанк тикает, если
    /// он в симуляции, а он сам и восемь соседей загружены (у ванили тикает
    /// только чанк со статусом FULL у всего кольца соседей). Иначе тик
    /// жидкости на краю писал бы в несгенерированного соседа — и тик сам
    /// генерировал бы его, замирая на десятки миллисекунд на каждый.
    ///
    /// Держит `edited` на чтение, пока живёт: брать раньше замка очереди и
    /// отпускать до самих тиков (они пишут в мир).
    pub(super) fn ticking_check(&self) -> impl FnMut((i32, i32)) -> bool + '_ {
        let simulated = self.block_ticking_set();
        // Плоский и пустой мир: чанка может не быть в `edited`, но он есть.
        let flat = !self.has_terrain();
        let world = self.dim_state().edited.read().unwrap();
        let mut memo: FastMap<(i32, i32), bool> = FastMap::default();
        move |c: (i32, i32)| {
            if !simulated.is_empty() && !simulated.contains(&c) {
                return false;
            }
            if flat {
                return true;
            }
            *memo.entry(c).or_insert_with(|| {
                (-1..=1).all(|dx| (-1..=1).all(|dz| world.contains_key(&(c.0 + dx, c.1 + dz))))
            })
        }
    }

    /// Наступившие тики очереди `queue` в тикающих чанках; отложенные чанки,
    /// которые снова тикают, возвращаются в очередь.
    pub(super) fn take_ticking(
        &self,
        queue: &Mutex<crate::ticks::TickQueue>,
        now: u64,
    ) -> Vec<[i32; 3]> {
        let mut ticking = self.ticking_check();
        let mut list = queue.lock().unwrap();
        if list.is_empty() {
            return Vec::new();
        }
        list.unpark(&mut ticking);
        list.take_due_in(now, |p| ticking((p[0] >> 4, p[2] >> 4)))
    }

    /// Набор симулируемых чанков для чтения: атомарная прибавка вместо клона.
    pub(super) fn simulated_set(&self) -> Arc<FastSet<(i32, i32)>> {
        self.dim_state().simulated.lock().unwrap().clone()
    }

    /// Моб внутри симуляции. Пустой набор — фильтр ещё не задан, как у тика
    /// мобов: тогда видны все, иначе плиты и растяжки не смотрят дальних.
    pub(super) fn mob_is_simulated(&self, simulated: &FastSet<(i32, i32)>, pos: [f64; 3]) -> bool {
        simulated.is_empty()
            || simulated.contains(&((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4))
    }

    /// Чанки с тикающими блоками: `simulated` плюс кольцо соседей.
    pub(super) fn block_ticking_set(&self) -> Arc<FastSet<(i32, i32)>> {
        self.dim_state().block_ticking.lock().unwrap().clone()
    }

    /// Сколько чанков в наборе — для тестов и `/tps`.
    pub fn simulated_chunks(&self) -> usize {
        self.dim_state().simulated.lock().unwrap().len()
    }

    /// Задать набор напрямую: тесты и загрузка без игроков.
    ///
    /// Ставит флаг работы: иначе тик решил бы, что делать нечего, и не
    /// запустил бы подсистемы (лаборатория и тесты не имеют игроков).
    pub fn set_simulated(&self, chunks: impl IntoIterator<Item = (i32, i32)>) {
        let set: FastSet<(i32, i32)> = chunks.into_iter().collect();
        let mut block = set.clone();
        for &(cx, cz) in set.iter() {
            chunk_square((cx, cz), 1, &mut block);
        }
        *self.dim_state().simulated.lock().unwrap() = Arc::new(set);
        *self.dim_state().block_ticking.lock().unwrap() = Arc::new(block);
        // Прямая установка обходит `refresh_simulated`, поэтому ключ состава
        // сбрасывается: иначе следующий тик решил бы, что набор уже верный.
        *self.sim().simulated_key.lock().unwrap() = None;
        self.mark_work();
    }

    /// `f` по пачке на `workers` потоках, результат в исходном порядке.
    #[cfg(test)]
    pub(super) fn map_limited<T, R>(
        items: &[T],
        workers: usize,
        f: impl Fn(&T) -> R + Sync,
    ) -> Vec<R>
    where
        T: Sync,
        R: Send,
    {
        let workers = workers.max(1).min(items.len().max(1));
        if workers <= 1 || items.len() <= 1 {
            return items.iter().map(f).collect();
        }
        let mut out = Vec::with_capacity(items.len());
        std::thread::scope(|scope| {
            let mut joins = Vec::with_capacity(workers);
            for batch in items.chunks(items.len().div_ceil(workers)) {
                joins.push(scope.spawn(|| {
                    background_priority();
                    batch.iter().map(&f).collect::<Vec<_>>()
                }));
            }
            for join in joins {
                out.extend(join.join().expect("chunk wave"));
            }
        });
        out
    }
}
