//! Чанки: загрузка, снимки, свет, кадры для клиента.

use super::*;

/// Предел кэша кадров появления. Один кадр — сотня байт; ключ меняется с
/// каждой сменой позиции, поэтому кэш короткоживущий: важен только всплеск,
/// когда один игрок становится виден многим сразу.
pub(super) const SPAWN_CACHE_LIMIT: usize = 4096;

/// Замков загрузки регионов. Их немного, но каждый читается долго, поэтому
/// шардов заведомо больше, чем потоков генерации: потоки не ждут друг друга
/// на разных регионах.
pub(super) const REGION_SHARDS: usize = 16;

/// Шард замка для региона `(rx, rz)`.
pub(super) fn region_shard((rx, rz): (i32, i32)) -> usize {
    ((rx.wrapping_mul(73_856_093) ^ rz.wrapping_mul(19_349_663)) as u32 as usize) % REGION_SHARDS
}

/// Столбец с диска и его координаты.
pub type LoadedChunk = ((i32, i32), ChunkColumn);

/// Чанки региона 32×32 битами: `x + z * 32`.
pub type RegionBits = [u64; 16];

pub(super) fn has_chunk(bits: &RegionBits, (x, z): (i32, i32)) -> bool {
    let i = (x & 31) as usize + (z & 31) as usize * 32;
    bits[i / 64] >> (i % 64) & 1 != 0
}

pub(super) fn set_chunk(bits: &mut RegionBits, (x, z): (i32, i32), on: bool) {
    let i = (x & 31) as usize + (z & 31) as usize * 32;
    let bit = 1 << (i % 64);
    if on {
        bits[i / 64] |= bit;
    } else {
        bits[i / 64] &= !bit;
    }
}

/// Чанк `entities/*.mca`: координаты и NBT-корень.
pub type StoredEntities = ((i32, i32), Compound);

/// Мир, чанк и эпоха выгрузки ([`DimState::region_epoch`]).
pub(super) type ChunkKey = (usize, (i32, i32), u64);

thread_local! {
    /// Последний прочитанный чанк, к которому обращался поток: (мир, чанк).
    pub(super) static LAST_CHUNK: std::cell::Cell<Option<ChunkKey>> =
        const { std::cell::Cell::new(None) };
}

/// Правленые и загруженные столбцы: столбец и номер правки.
pub(super) type Columns = FastMap<(i32, i32), (ChunkColumn, u64)>;

#[chunkwake_units::own_unit]
impl DimState {
    /// Считает ли сейчас волна света чанк блока `(x, z)` или соседний с ним:
    /// свет блока доходит до соседних чанков, и волна его затёрла бы.
    pub(super) fn light_busy(&self, [x, z]: [i32; 2]) -> bool {
        self.lending.load(Ordering::Acquire) && near_lent(&self.lent.lock().unwrap(), x, z)
    }

    /// Переносит в `pending_light` точки (`y` от низа мира), которые заденут
    /// чанки идущей волны света. Зовётся под замком записи `edited`.
    pub(super) fn defer_busy_light(&self, points: &mut Vec<[i32; 3]>) {
        if !self.lending.load(Ordering::Acquire) {
            return;
        }
        let lent = self.lent.lock().unwrap();
        let busy: Vec<_> = points
            .extract_if(.., |p| near_lent(&lent, p[0], p[2]))
            .collect();
        drop(lent);
        if !busy.is_empty() {
            self.pending_light.lock().unwrap().extend(busy);
            self.light_waiting.store(true, Ordering::Release);
        }
    }

    /// Снимок чанков `ring` и их загруженных соседей для волны света: столбцы
    /// остаются в мире, а их свет до [`Self::commit_light`] никто не меняет.
    pub(super) fn lend_light(
        &self,
        ring: &[(i32, i32)],
    ) -> (LightColumns, FastMap<(i32, i32), u64>) {
        let mut columns = LightColumns::new();
        let mut revs = FastMap::default();
        let world = self.edited.read().unwrap();
        // Загруженные соседи тоже участвуют: свет должен прийти из них.
        for &(x, z) in ring {
            for (dx, dz) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)] {
                let pos = (x + dx, z + dz);
                if !columns.contains_key(&pos)
                    && let Some((column, rev)) = world.get(&pos)
                {
                    columns.insert(pos, column.light_snapshot());
                    revs.insert(pos, *rev);
                }
            }
        }
        // Отметка под замком чтения: правка света (замок записи) либо уже в
        // снимке, либо увидит отметку и подождёт.
        self.lent.lock().unwrap().extend(columns.keys().copied());
        self.lending.store(true, Ordering::Release);
        (columns, revs)
    }

    /// Записывает посчитанный свет в мир, поднимая ревизии затронутых
    /// столбцов и сбрасывая их кадры. Возвращает соседей, чей кадр уже уходил
    /// клиенту и должен быть переслан. `revs` — ревизии на момент снимка.
    pub(super) fn commit_light(
        &self,
        columns: &mut LightColumns,
        revs: &FastMap<(i32, i32), u64>,
        touched: &[(i32, i32)],
    ) -> Vec<(i32, i32)> {
        let mut world = self.edited.write().unwrap();
        let mut frames = self.chunk_frames.lock().unwrap();
        let mut dirty = self.dirty.lock().unwrap();
        let mut resent = Vec::new();
        for pos in touched {
            // Столбца уже нет (мир очистили) — записывать свет некуда.
            let (Some(lit), Some((column, rev))) = (columns.remove(pos), world.get_mut(pos)) else {
                continue;
            };
            // Блоки могли измениться, пока шёл расчёт: переносим только свет.
            // Свет самих правок ждёт в `pending_light`.
            column.sky_light = lit.sky_light;
            column.block_light = lit.block_light;
            let had = frames.remove(pos).is_some();
            let edited = revs.get(pos) != Some(&*rev);
            // Нетронутый чанк без кадра остаётся с ревизией 0: свет — не правка,
            // ради него чанк в автосохранение не идёт.
            if *rev != 0 || had {
                *rev += 1;
                dirty.insert(*pos);
            }
            if had || edited {
                resent.push(*pos);
            }
        }
        // Под замком записи: отложенный свет правок пойдёт поверх нового.
        self.lent.lock().unwrap().clear();
        self.lending.store(false, Ordering::Release);
        resent
    }
}

/// Столбцы, в которых считается волна света.
pub(super) type LightColumns = HashMap<(i32, i32), ChunkColumn>;

pub(super) fn near_lent(lent: &FastSet<(i32, i32)>, x: i32, z: i32) -> bool {
    let (cx, cz) = (x >> 4, z >> 4);
    (-1..=1).any(|dx| (-1..=1).any(|dz| lent.contains(&(cx + dx, cz + dz))))
}

thread_local! {
    /// `edited` активного измерения, уже читаемый этим потоком в `with_world`.
    /// Вложенный `block` из того же замыкания не берёт `RwLock` заново: если
    /// в этот момент ждёт писатель (`light_ring`, `install_region`), повторный
    /// `read` встал бы навсегда — поток держит read-guard и ждёт его же.
    pub(super) static HELD_WORLD: std::cell::Cell<Option<HeldColumns>> =
        const { std::cell::Cell::new(None) };
    static LOADED_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Пока жив, `set_block` этого потока не поднимает выгруженный чанк, а
/// пропускает правку. Нужен под замком сущностей: загрузка региона ждёт
/// выгрузчика (`region_load`), а тот — этих же сущностей.
pub(super) struct LoadedOnly(bool);

impl LoadedOnly {
    pub(super) fn enter() -> Self {
        Self(LOADED_ONLY.with(|c| c.replace(true)))
    }

    pub(super) fn active() -> bool {
        LOADED_ONLY.with(std::cell::Cell::get)
    }
}

impl Drop for LoadedOnly {
    fn drop(&mut self) {
        LOADED_ONLY.with(|c| c.set(self.0));
    }
}

/// Чей `edited` и в каком измерении читается: план, измерение, карта.
#[derive(Clone, Copy)]
pub(super) struct HeldColumns(
    pub(super) *const PlayPlan,
    pub(super) Dimension,
    pub(super) *const Columns,
);

/// Возвращает прежнее значение [`HELD_WORLD`] при выходе из `with_world`.
pub(super) struct HeldWorld(pub(super) Option<HeldColumns>);

impl Drop for HeldWorld {
    fn drop(&mut self) {
        HELD_WORLD.with(|c| c.set(self.0));
    }
}

/// Изменения блоков по секциям: (локальный индекс, состояние).
pub(super) type PendingBlocks = FastMap<(Dimension, [i32; 3]), Vec<(u16, u32)>>;

/// Синхронизация предмета за тик: ID, позиция, скорость, стоит ли на земле
/// и что из этого сменилось: место, скорость.
pub(super) type ItemSync = (i32, [f64; 3], [f64; 3], bool, (bool, bool));

/// Точка интереса: мировая позиция и тип.
///
/// Тип — `&'static str`: у ванили он общий для всех точек одного вида, а скан
/// нового чанка иначе аллоцировал бы строку на каждую найденную точку.
pub(super) type Poi = ([i32; 3], &'static str);

/// Платформа `the_void` поверх шаблона. `None` — чанк платформу не пересекает.
pub(super) fn stamp_void(
    template: &ChunkColumn,
    cx: i32,
    cz: i32,
    min_y: i32,
    stone: u32,
    cobble: u32,
    light: &LightTable,
) -> Option<ChunkColumn> {
    if !chunkwake_worldgen::void_platform_chunk(cx, cz) {
        return None;
    }
    let mut column = template.clone();
    let y = (chunkwake_worldgen::void_platform_y(min_y) - min_y) as usize;
    let x0 = cx * 16;
    let z0 = cz * 16;
    for lz in 0..16 {
        for lx in 0..16 {
            let x = x0 + lx;
            let z = z0 + lz;
            let Some(kind) = chunkwake_worldgen::void_platform_block(x, z) else {
                continue;
            };
            let state = match kind {
                chunkwake_worldgen::VoidPlatformBlock::Cobblestone => cobble,
                chunkwake_worldgen::VoidPlatformBlock::Stone => stone,
            };
            column.set_block(lx as usize, y, lz as usize, state);
        }
    }
    chunkwake_world::light::relight_column(&mut column, light);
    Some(column)
}

/// Мир только для чтения: загруженные столбцы, шаблон и правила плоского мира.
///
/// Держится на время фазы тика (см. [`PlayPlan::with_world`]): один
/// `RwLock::read` на тысячи чтений блока вместо замка на каждое.
pub struct WorldView<'a> {
    pub(super) columns: &'a Columns,
    pub(super) template: &'a ChunkColumn,
    pub(super) min_y: i32,
    pub(super) flat: bool,
    pub(super) void_platform: Option<(u32, u32)>,
    /// Последняя прочитанная секция и её координаты: сущность спрашивает
    /// десятки соседних клеток подряд. Мир под замком, поэтому она не устареет.
    last: std::cell::Cell<Option<([i32; 3], &'a chunkwake_world::Section)>>,
}

/// То же без памяти о последней секции: из этого каждый поток тика делает
/// свой [`WorldView`].
#[derive(Clone, Copy)]
pub(super) struct ViewSeed<'a> {
    pub(super) columns: &'a Columns,
    pub(super) template: &'a ChunkColumn,
    pub(super) min_y: i32,
    /// Плоский мир: отсутствующий столбец — это шаблон, а не «не загружено».
    pub(super) flat: bool,
    pub(super) void_platform: Option<(u32, u32)>,
}

impl<'a> ViewSeed<'a> {
    pub(super) fn view(self) -> WorldView<'a> {
        WorldView {
            columns: self.columns,
            template: self.template,
            min_y: self.min_y,
            flat: self.flat,
            void_platform: self.void_platform,
            last: std::cell::Cell::new(None),
        }
    }
}

/// Чанков в куске случайных тиков. Раздача по потокам стоит десятки
/// микросекунд, а чанк при штатных трёх выборках — доли одной, поэтому кусок
/// тем короче, чем больше `random_tick_speed`.
pub(super) fn random_tick_part(speed: usize) -> usize {
    (3 * 1024 / speed.max(1)).clamp(48, 1024)
}

impl<'a> WorldView<'a> {
    /// Тот же мир для другого потока.
    pub(super) fn seed(&self) -> ViewSeed<'a> {
        ViewSeed {
            columns: self.columns,
            template: self.template,
            min_y: self.min_y,
            flat: self.flat,
            void_platform: self.void_platform,
        }
    }

    /// Столбец, из которого читается свет: загруженный, а в плоском мире
    /// отсутствующий — это шаблон (с уже посчитанным светом), как и в [`Self::block`].
    /// Платформа `the_void` свет шаблона почти не меняет: над ней — то же небо.
    pub(super) fn light_column(&self, x: i32, z: i32) -> Option<&ChunkColumn> {
        match self.columns.get(&(x >> 4, z >> 4)) {
            Some((column, _)) => Some(column),
            None if self.flat => Some(self.template),
            None => None,
        }
    }

    /// Номер правки столбцов под телом шириной `width`: сменится, когда в них
    /// поменяют блок. Столбцы, которых нет, тоже входят в ответ.
    pub(super) fn revision(&self, pos: [f64; 3], width: f64) -> u64 {
        // Запас на соседние клетки, в которые заглядывает осмотр.
        let r = width / 2.0 + 1.0;
        let span = |c: f64| ((c - r).floor() as i32) >> 4..=((c + r).floor() as i32) >> 4;
        let mut sum = 0u64;
        for x in span(pos[0]) {
            for z in span(pos[2]) {
                let rev = self.columns.get(&(x, z)).map_or(0, |(_, rev)| rev + 1);
                sum = sum.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(rev);
            }
        }
        sum
    }

    /// Заранее тянет в кэш клетки, которые сейчас прочтут. Чтение блока — это
    /// цепочка из пяти обращений к памяти, а между тиками кэш остывает;
    /// здесь каждое звено запрашивается сразу для всей пачки.
    pub(super) fn prefetch(&self, cells: impl Iterator<Item = [i32; 3]>) {
        use chunkwake_world::prefetch;
        let mut found: Vec<(&ChunkColumn, usize, usize)> = Vec::with_capacity(cells.size_hint().0);
        found.extend(cells.filter_map(|[x, y, z]| {
            let ry = usize::try_from(y - self.min_y).ok()?;
            let (column, _) = self.columns.get(&(x >> 4, z >> 4))?;
            let cell = ((ry % 16) * 16 + (z & 15) as usize) * 16 + (x & 15) as usize;
            (ry / 16 < column.sections.len()).then_some((column, ry / 16, cell))
        }));
        for &(column, section, _) in &found {
            prefetch(&column.sections[section]);
        }
        for stage in 0..2 {
            for &(column, section, cell) in &found {
                column.sections[section].prefetch(stage, cell);
            }
        }
    }

    /// Небесный свет в клетке (`getBrightness(SKY)`): 0, если чанк не
    /// загружен или у мира нет неба.
    pub fn sky_light_at(&self, [x, y, z]: [i32; 3]) -> Option<u8> {
        let ry = y - self.min_y;
        if ry < 0 || ry as usize >= self.template.height() {
            return None;
        }
        let Some(column) = self.light_column(x, z) else {
            return Some(0);
        };
        if !column.has_skylight {
            return Some(0);
        }
        let section = ry as usize / 16;
        let layer = column.sky_light.get(section)?;
        let i = (ry as usize % 16) * 256 + (z & 15) as usize * 16 + (x & 15) as usize;
        Some(layer.get(i))
    }

    /// Блочный свет в клетке (`getLightFromBlocks`).
    pub fn block_light_at(&self, [x, y, z]: [i32; 3]) -> Option<u8> {
        let ry = y - self.min_y;
        if ry < 0 || ry as usize >= self.template.height() {
            return None;
        }
        let Some(column) = self.light_column(x, z) else {
            return Some(0);
        };
        let layer = column.block_light.get(ry as usize / 16)?;
        let i = (ry as usize % 16) * 256 + (z & 15) as usize * 16 + (x & 15) as usize;
        Some(layer.get(i))
    }

    /// Максимум небесного и блочного света с одним поиском столбца.
    pub(super) fn max_light_at(&self, [x, y, z]: [i32; 3]) -> u8 {
        let ry = y - self.min_y;
        if ry < 0 || ry as usize >= self.template.height() {
            return 0;
        }
        let Some(column) = self.light_column(x, z) else {
            return 0;
        };
        let section = ry as usize / 16;
        let cell = (ry as usize % 16) * 256 + (z & 15) as usize * 16 + (x & 15) as usize;
        let sky = if column.has_skylight {
            column.sky_light.get(section).map_or(0, |l| l.get(cell))
        } else {
            0
        };
        sky.max(column.block_light.get(section).map_or(0, |l| l.get(cell)))
    }

    /// ID биома блока (`Level.getBiome`).
    pub(crate) fn biome_at(&self, [x, y, z]: [i32; 3]) -> Option<u32> {
        let ry = y - self.min_y;
        if ry < 0 {
            return None;
        }
        let column = self
            .columns
            .get(&(x >> 4, z >> 4))
            .map(|(column, _)| column)
            .or_else(|| self.flat.then_some(self.template))?;
        let section = column.sections.get(ry as usize / 16)?;
        Some(section.biome_at((x & 15) as usize, ry as usize % 16, (z & 15) as usize))
    }

    /// Состояние блока; `y` — мировая координата. `None` — вне мира по
    /// высоте или чанк ещё не загружен (у шума).
    pub fn block(&self, [x, y, z]: [i32; 3]) -> Option<u32> {
        let ry = y - self.min_y;
        if ry < 0 || ry as usize >= self.template.height() {
            return None;
        }
        let (lx, lz) = ((x & 15) as usize, (z & 15) as usize);
        let key = [x >> 4, ry >> 4, z >> 4];
        let cell = ((ry as usize & 15) * 16 + lz) * 16 + lx;
        if let Some((at, section)) = self.last.get()
            && at == key
        {
            return Some(section.get(cell));
        }
        if let Some((column, _)) = self.columns.get(&(x >> 4, z >> 4)) {
            let section = &column.sections[ry as usize / 16];
            self.last.set(Some((key, section)));
            return Some(section.get(cell));
        }
        if !self.flat {
            return None;
        }
        Some(PlayPlan::flat_in(
            self.void_platform,
            self.min_y,
            self.template,
            x,
            y,
            z,
            lx,
            ry as usize,
            lz,
        ))
    }

    /// Высота над верхним блоком, прошедшим проверку, или низ пустого столбца.
    pub(super) fn top_matching(&self, x: i32, z: i32, matches: impl Fn(u32) -> bool) -> i32 {
        let column = self
            .column(x >> 4, z >> 4)
            .or_else(|| (self.flat && self.void_platform.is_none()).then_some(self.template));
        if let Some(column) = column {
            let xz = (z & 15) as usize * 16 + (x & 15) as usize;
            for (sy, section) in column
                .sections
                .iter()
                .take(self.template.sections.len())
                .enumerate()
                .rev()
            {
                let base_y = self.min_y + sy as i32 * 16;
                if let Some(state) = section.uniform_state() {
                    if matches(state) {
                        return base_y + 16;
                    }
                } else if let Some(y) = (0..16).rev().find(|&y| matches(section.get(y * 256 + xz)))
                {
                    return base_y + y as i32 + 1;
                }
            }
        } else if self.flat {
            // Синтетическая платформа пустоты берётся из WorldView::block.
            let max_y = self.min_y + self.template.height() as i32;
            if let Some(y) = (self.min_y..max_y)
                .rev()
                .find(|&y| self.block([x, y, z]).is_some_and(&matches))
            {
                return y + 1;
            }
        }
        self.min_y
    }

    /// Столбец по координатам чанка, если он загружен.
    pub fn column(&self, cx: i32, cz: i32) -> Option<&ChunkColumn> {
        self.columns.get(&(cx, cz)).map(|e| &e.0)
    }

    /// То же, но в плоском мире отсутствующий столбец — это шаблон.
    pub(super) fn column_or_flat(&self, cx: i32, cz: i32) -> Option<&ChunkColumn> {
        self.column(cx, cz)
            .or_else(|| self.flat.then_some(self.template))
    }

    /// Блок-сущность из снимка мира (без второго замка `edited`).
    pub(crate) fn block_entity_at(&self, pos: [i32; 3]) -> Option<&chunkwake_world::BlockEntity> {
        let key = (pos[0] >> 4, pos[2] >> 4);
        if let Some((column, _)) = self.columns.get(&key) {
            return column.block_entities.get(&pos);
        }
        if self.flat {
            return self.template.block_entities.get(&pos);
        }
        None
    }

    /// Обход блок-сущностей загруженного чанка (для поиска сундуков).
    pub(crate) fn for_each_block_entity_in_chunk(
        &self,
        cx: i32,
        cz: i32,
        mut f: impl FnMut([i32; 3], &chunkwake_world::BlockEntity),
    ) {
        if let Some((column, _)) = self.columns.get(&(cx, cz)) {
            for (&pos, be) in &column.block_entities {
                f(pos, be);
            }
        } else if self.flat {
            for (&pos, be) in &self.template.block_entities {
                if pos[0] >> 4 == cx && pos[2] >> 4 == cz {
                    f(pos, be);
                }
            }
        }
    }
}

/// Мир для пересчёта света. Плоский мир подставляет шаблон, нормальный —
/// отсутствующий чанк просто не виден, чтобы не засветить рельеф травой.
pub(super) struct WorldLight<'a> {
    pub(super) world: &'a mut Columns,
    pub(super) fallback: Option<&'a ChunkColumn>,
    pub(super) touched: FastSet<(i32, i32)>,
    /// Последний записанный столбец: BFS пишет в один подряд, без лишних вставок.
    pub(super) last: Option<(i32, i32)>,
    /// Платформа void: столбец, если чанк не равен плоскому шаблону.
    pub(super) special: Option<&'a dyn Fn(i32, i32) -> Option<ChunkColumn>>,
    /// Последний найденный в `world` столбец. BFS света почти всё время
    /// ходит внутри одного чанка, а каждый сосед — это два-три поиска в
    /// карте: на запись блока они были заметной долей всего пересчёта.
    ///
    /// Указатель взят из `get_mut` и живёт, пока карта не меняет состав:
    /// любая вставка в `world` идёт через [`Self::insert`], которая его
    /// сбрасывает. Удалений здесь нет.
    pub(super) cached: Option<((i32, i32), std::ptr::NonNull<ChunkColumn>)>,
}

impl<'a> WorldLight<'a> {
    pub(super) fn new(
        world: &'a mut Columns,
        fallback: Option<&'a ChunkColumn>,
        special: Option<&'a dyn Fn(i32, i32) -> Option<ChunkColumn>>,
    ) -> Self {
        Self {
            world,
            fallback,
            touched: FastSet::default(),
            last: None,
            special,
            cached: None,
        }
    }

    /// Вставка в `world`: карта может переложить столбцы, кэш сбрасывается.
    pub(super) fn insert(&mut self, key: (i32, i32), column: ChunkColumn) {
        self.cached = None;
        self.world.insert(key, (column, 0));
    }

    /// Столбец из `world` через кэш; `None` — в карте его нет.
    pub(super) fn lookup(&mut self, key: (i32, i32)) -> Option<std::ptr::NonNull<ChunkColumn>> {
        if let Some((k, ptr)) = self.cached
            && k == key
        {
            return Some(ptr);
        }
        let ptr = std::ptr::NonNull::from(&mut self.world.get_mut(&key)?.0);
        self.cached = Some((key, ptr));
        Some(ptr)
    }

    /// Платформа void, если её ещё нет в мире: свет должен видеть камень, не воздух.
    pub(super) fn ensure_special(&mut self, cx: i32, cz: i32) {
        let Some(make) = self.special else {
            return;
        };
        if self.world.contains_key(&(cx, cz)) {
            return;
        }
        let Some(column) = make(cx, cz) else {
            return;
        };
        self.touched.insert((cx, cz));
        self.last = Some((cx, cz));
        self.insert((cx, cz), column);
    }
}

impl LightAccess for WorldLight<'_> {
    fn column(&mut self, cx: i32, cz: i32) -> Option<&ChunkColumn> {
        if let Some(ptr) = self.lookup((cx, cz)) {
            // SAFETY: см. `cached` — указатель из `get_mut` этой же карты,
            // вставок после него не было; ссылка живёт не дольше `&mut self`.
            return Some(unsafe { ptr.as_ref() });
        }
        self.ensure_special(cx, cz);
        if let Some(ptr) = self.lookup((cx, cz)) {
            // SAFETY: как выше.
            return Some(unsafe { ptr.as_ref() });
        }
        self.fallback
    }
    fn column_mut(&mut self, cx: i32, cz: i32) -> Option<&mut ChunkColumn> {
        let ptr = match self.lookup((cx, cz)) {
            Some(ptr) => ptr,
            None => {
                self.ensure_special(cx, cz);
                match self.lookup((cx, cz)) {
                    Some(ptr) => ptr,
                    None => {
                        let template = self.fallback?;
                        self.touched.insert((cx, cz));
                        self.last = Some((cx, cz));
                        self.insert((cx, cz), template.clone());
                        self.lookup((cx, cz))?
                    }
                }
            }
        };
        if self.last != Some((cx, cz)) {
            self.touched.insert((cx, cz));
            self.last = Some((cx, cz));
        }
        // SAFETY: как в `column`; `&mut self` исключает другие ссылки на столбец.
        Some(unsafe { &mut *ptr.as_ptr() })
    }
}

/// Записывает свет и сбрасывает кадры. Номер правки растёт у каждого
/// затронутого столбца, включая свой: сжатие кадра идёт без замка.
/// `computed == None` — BFS уже правил `world`.
pub(super) fn write_light(
    world: &mut Columns,
    frames: &mut FastMap<(i32, i32), Frame>,
    key: (i32, i32),
    computed: Option<HashMap<(i32, i32), ChunkColumn>>,
    touched: FastSet<(i32, i32)>,
) {
    let mut touched = touched;
    touched.insert(key);
    for pos in touched {
        frames.remove(&pos);
        if let Some(map) = computed.as_ref() {
            let Some(column) = map.get(&pos).cloned() else {
                continue;
            };
            if let Some(e) = world.get_mut(&pos) {
                e.0 = column;
                e.1 += 1;
            } else {
                world.insert(pos, (column, 1));
            }
        } else if let Some(e) = world.get_mut(&pos) {
            e.1 += 1;
        }
    }
}

/// `PoiManager`: occupancy сбрасывается при исчезновении/смене типа POI;
/// смена `occupied` у кровати тип не меняет — claim сохраняется.
pub(super) fn poi_kind_changed(old: Option<&str>, new: Option<&str>) -> bool {
    old != new
}

/// Видна ли сущность из чанка `center` при дальности `r` чанков.
/// `ChunkTrackingView.isWithinDistance(.., includeOuterChunksAdjacentToViewBorder = true)`:
/// круг радиуса `r` плюс кайма в 2 чанка. Так ванила решает, какие чанки у
/// игрока (`isChunkTracked`): отправка, сущности и блоки в них; квадрат
/// `r + 1` — описанный вокруг.
pub(super) fn in_view(center: (i32, i32), r: i32, (x, z): (i32, i32)) -> bool {
    let d = |a: i32, c: i32| i64::from(((a - c).abs() - 2).max(0));
    let (dx, dz) = (d(x, center.0), d(z, center.1));
    dx * dx + dz * dz < i64::from(r) * i64::from(r)
}

/// Чанк, в котором лежит позиция.
/// VarInt-id пакета в начале сырых данных (id + payload).
pub(super) fn packet_id(data: &[u8]) -> Option<i32> {
    let mut value = 0i32;
    let mut shift = 0;
    for &b in data.iter().take(5) {
        value |= ((b & 0x7f) as i32) << shift;
        if b & 0x80 == 0 {
            return Some(value);
        }
        shift += 7;
    }
    None
}

pub(super) fn chunk_of(pos: [f64; 3]) -> (i32, i32) {
    ((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4)
}

/// Квадрат чанков радиуса `r` вокруг `center` — как `chunks_around`, но без порядка.
pub(super) fn chunk_square(center: (i32, i32), r: i32, out: &mut FastSet<(i32, i32)>) {
    for x in (center.0 - r)..=(center.0 + r) {
        for z in (center.1 - r)..=(center.1 + r) {
            out.insert((x, z));
        }
    }
}

/// Сколько отложенных точек света копится, прежде чем поток плагина разольёт
/// их сам: иначе массовая правка легла бы одной паузой на тик.
pub(super) const LIGHT_BATCH: usize = 4096;

thread_local! {
    pub(super) static FOLIA_EDIT: std::cell::RefCell<Option<FoliaEditCtx>> =
        const { std::cell::RefCell::new(None) };
}

/// Сосед по горизонтальному направлению N0 E1 S2 W3.
pub(super) fn offset([x, y, z]: [i32; 3], dir: u8) -> [i32; 3] {
    match dir {
        0 => [x, y, z - 1],
        1 => [x + 1, y, z],
        2 => [x, y, z + 1],
        _ => [x - 1, y, z],
    }
}

#[own_unit]
impl PlayPlan {
    /// Загружает колонку из региона (или генератора) в `edited`.
    /// `generate: false` не создаёт отсутствующий чанк (`Chunk.load(false)`).
    /// `true` - колонка доступна для чтения и тика.
    pub(crate) fn ensure_chunk(&self, x: i32, z: i32, generate: bool) -> bool {
        // Рельеф уже вставлен волной. Мобы — после него, не на плоском шаблоне.
        // Диск нужен только когда столбца нет в памяти.
        if !self
            .dim_state()
            .edited
            .read()
            .unwrap()
            .contains_key(&(x, z))
        {
            self.ensure_saved(x, z);
        }
        let missing = !self
            .dim_state()
            .edited
            .read()
            .unwrap()
            .contains_key(&(x, z));
        if missing && self.has_terrain() {
            if !generate {
                return false;
            }
            self.generate_chunk(x, z);
        }
        self.populate_chunk(x, z);
        // Платформа void не в общем шаблоне: после диска, чтобы сохранённый чанк победил.
        self.materialize_void(x, z);
        self.dim_state()
            .edited
            .read()
            .unwrap()
            .contains_key(&(x, z))
    }

    /// `Chunk.getChunkSnapshot(...)`: полный снимок загруженной колонки.
    ///
    /// Формат (little-endian): `CWS1`, x/z/minY/height, fullTime, flags,
    /// палитра block states + индексы, палитра биомов (имя + температура) +
    /// индексы, свет (sky/block по 2048 на секцию) и heightmap.
    pub(crate) fn load_chunk(&self, x: i32, z: i32, generate: bool) -> bool {
        // Сначала диск: flat-чанк мог быть сохранён плагином/WorldEdit.
        if !self
            .dim_state()
            .edited
            .read()
            .unwrap()
            .contains_key(&(x, z))
        {
            self.ensure_saved(x, z);
        }
        if !self.has_terrain() {
            let template = self.template().clone();
            let mut world = self.dim_state().edited.write().unwrap();
            world.entry((x, z)).or_insert((template, 0));
            drop(world);
            self.dim_state()
                .chunk_frames
                .lock()
                .unwrap()
                .remove(&(x, z));
        }
        self.ensure_chunk(x, z, generate)
    }

    pub(super) fn chunk_snapshot(&self, cx: i32, cz: i32, flags: u8) -> Option<Vec<u8>> {
        let state = self.dim_state();
        let world = state.edited.read().unwrap();
        let (column, _) = world.get(&(cx, cz))?;
        let min_y = self.min_y_of(self.active_dim());
        let height = column.height() as i32;
        let sections = height as usize / 16;
        let mut out = Vec::with_capacity(1 << 18);
        out.extend_from_slice(b"CWS1");
        out.extend_from_slice(&cx.to_le_bytes());
        out.extend_from_slice(&cz.to_le_bytes());
        out.extend_from_slice(&min_y.to_le_bytes());
        out.extend_from_slice(&height.to_le_bytes());
        out.extend_from_slice(&self.game_time.load(Ordering::Relaxed).to_le_bytes());
        out.extend_from_slice(&(flags as u32).to_le_bytes());

        // Block states: палитра + u16-индексы (сжатие всё равно уберёт повтор).
        let mut palette: Vec<u32> = Vec::new();
        let mut palette_index: HashMap<u32, u16> = HashMap::new();
        let mut indices: Vec<u16> = Vec::with_capacity(height as usize * 256);
        for ry in 0..height {
            for z in 0..16 {
                for x in 0..16 {
                    let s = column.block(x, ry as usize, z);
                    let i = *palette_index.entry(s).or_insert_with(|| {
                        let i = palette.len() as u16;
                        palette.push(s);
                        i
                    });
                    indices.push(i);
                }
            }
        }
        out.extend_from_slice(&(palette.len() as u16).to_le_bytes());
        for &s in &palette {
            let name = self.state_string(s);
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
        }
        for &i in &indices {
            out.extend_from_slice(&i.to_le_bytes());
        }

        // Биомы: по одному на блок; палитра содержит имя и temperature.
        let mut biomes: Vec<u32> = Vec::new();
        let mut biome_index: HashMap<u32, u16> = HashMap::new();
        let mut biome_cells: Vec<u16> = Vec::with_capacity(sections * 4096);
        if flags & 0b110 != 0 {
            for section in column.sections.iter().take(sections) {
                for cell in 0..4096 {
                    let id = section.biome.get(cell);
                    let i = *biome_index.entry(id).or_insert_with(|| {
                        let i = biomes.len() as u16;
                        biomes.push(id);
                        i
                    });
                    biome_cells.push(i);
                }
            }
        }
        out.extend_from_slice(&(biomes.len() as u16).to_le_bytes());
        for &id in &biomes {
            let name = self
                .survival
                .biome_names
                .get(id as usize)
                .cloned()
                .unwrap_or_else(|| "minecraft:plains".into());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            let temp = self
                .survival
                .weather_biomes
                .get(id as usize)
                .map_or(0.5, |w| w.temperature);
            out.extend_from_slice(&(temp as f32).to_le_bytes());
        }
        for &i in &biome_cells {
            out.extend_from_slice(&i.to_le_bytes());
        }

        // `getRawBiomeTemperature` — температура конкретного блока с
        // высотной поправкой (`Biome.getTemperature`), не базовая температура.
        if flags & 0b110 != 0 {
            let sea_level = self.login.spawn.sea_level;
            for ry in 0..height {
                let section = column.sections.get(ry as usize / 16);
                for z in 0..16 {
                    for x in 0..16 {
                        let biome = section.map_or(0, |s| s.biome_at(x, ry as usize % 16, z));
                        let weather = self
                            .survival
                            .weather_biomes
                            .get(biome as usize)
                            .copied()
                            .unwrap_or_default();
                        let t = chunkwake_worldgen::feature::height_adjusted_temperature(
                            weather.temperature as f32,
                            weather.frozen,
                            [cx * 16 + x as i32, min_y + ry, cz * 16 + z as i32],
                            sea_level,
                        );
                        out.extend_from_slice(&t.to_le_bytes());
                    }
                }
            }
        }

        // Свет: ванильный порядок `(y%16)*256 + z*16 + x`, две заявки в байт.
        if flags & 0b1000 != 0 {
            for si in 0..sections {
                let sky = column.sky_light.get(si);
                let block = column.block_light.get(si);
                for i in (0..4096).step_by(2) {
                    let lo = sky.map_or(15, |l| l.get(i)) & 15;
                    let hi = sky.map_or(15, |l| l.get(i + 1)) & 15;
                    out.push(lo | (hi << 4));
                }
                for i in (0..4096).step_by(2) {
                    let lo = block.map_or(0, |l| l.get(i)) & 15;
                    let hi = block.map_or(0, |l| l.get(i + 1)) & 15;
                    out.push(lo | (hi << 4));
                }
            }
        }

        // Heightmap: `Heightmap.MOTION_BLOCKING.getHighestTaken` = first - 1.
        if flags & 0b1 != 0 {
            let maps = column.client_heightmaps();
            let blocking = &maps[1];
            for z in 0..16 {
                for x in 0..16 {
                    let h = blocking[z * 16 + x];
                    let y = if h == 0 { -1 } else { min_y + h as i32 - 1 };
                    out.extend_from_slice(&(y as i16).to_le_bytes());
                }
            }
        }

        let encoded = chunkwake_world::anvil::Codec::Deflate.encode(&out);
        Some(encoded[1..].to_vec())
    }

    /// Сжатый кадр чанка из кэша (кодируется при первом запросе).
    pub(super) fn chunk_frame(&self, x: i32, z: i32) -> Frame {
        self.flush_light();
        if let Some(f) = self.dim_state().chunk_frames.lock().unwrap().get(&(x, z)) {
            return f.clone();
        }
        // Рельеф уже вставлен волной. Мобы — после него, не на плоском шаблоне.
        self.ensure_chunk(x, z, true);
        // Под блокировкой — только дешёвый клон (секции за Arc);
        // кодирование и сжатие — вне её.
        let read = || {
            self.dim_state()
                .edited
                .read()
                .unwrap()
                .get(&(x, z))
                .cloned()
        };
        // Свет чанка ещё считается: кадр нужен уже с ним, а не с нулевым.
        self.wait_light(self.dim_state(), (x, z));
        let mut snapshot = read();
        // Выгрузка могла снять столбец после проверки региона: регион
        // помечен, повторный запрос прочтёт его с диска.
        if snapshot.is_none() && self.has_terrain() {
            self.generate_chunk(x, z);
            snapshot = read();
        }
        let edited = snapshot.map(|(c, rev)| (c.encode_body(), rev));
        let (body, rev) = match &edited {
            Some((body, rev)) => (body.as_slice(), *rev),
            None => {
                if self.has_terrain() {
                    // Шаблон в шумовом мире — пустой столбец: клиент увидит
                    // дыру. Кэшировать такой кадр нельзя (ниже), а в журнал —
                    // чтобы гонку было видно.
                    tracing::warn!(
                        "chunk ({x}, {z}) is missing from the world, sending an empty one"
                    );
                }
                (self.chunk_body.as_slice(), 0)
            }
        };
        let packet = play::level_chunk_with_light(self.ids.level_chunk_with_light, x, z, body);
        let mut frame = self.hub.frame(&packet);
        // Кадр чанка живёт в кэше долго, а `Hub::frame` резервирует под
        // несжатый размер: ~45 КБ ёмкости на ~9 КБ данных. Один realloc на
        // сжатие чанка дешевле, чем пятикратный перерасход на тысячах кадров.
        frame.shrink_to_fit();
        let frame = Arc::new(frame);
        // В кэш — только если чанк не изменили, пока мы его сжимали.
        let limit = self.chunk_frame_limit(self.active_dim());
        let world = self.dim_state().edited.read().unwrap();
        // Шаблон — только в плоском мире: в шумовом это пустой столбец из
        // гонки, и из кэша он уходил бы снова и снова.
        let cacheable = match (&edited, world.get(&(x, z))) {
            (Some(_), Some(e)) => e.1 == rev,
            (None, None) => !self.has_terrain(),
            _ => false,
        };
        if cacheable {
            let mut cache = self.dim_state().chunk_frames.lock().unwrap();
            if cache.len() >= limit {
                // Восьмая часть в порядке хеша (по сути случайная): без обрыва,
                // когда весь кэш разом пересжимается для всех игроков.
                let old: Vec<_> = cache.keys().take((limit / 8).max(1)).copied().collect();
                for k in old {
                    cache.remove(&k);
                }
            }
            cache.insert((x, z), frame.clone());
        }
        frame
    }

    /// Столбец платформы void, если этот чанк её пересекает.
    pub(super) fn void_column(&self, cx: i32, cz: i32) -> Option<ChunkColumn> {
        let (stone, cobble) = self.void_platform()?;
        stamp_void(
            self.template(),
            cx,
            cz,
            self.min_y(),
            stone,
            cobble,
            &self.light,
        )
    }

    /// После чтения региона: платформа, если диск её не принёс.
    pub(super) fn materialize_void(&self, cx: i32, cz: i32) {
        if self.void_platform().is_none() || !chunkwake_worldgen::void_platform_chunk(cx, cz) {
            return;
        }
        if self
            .dim_state()
            .edited
            .read()
            .unwrap()
            .contains_key(&(cx, cz))
        {
            return;
        }
        let Some(column) = self.void_column(cx, cz) else {
            return;
        };
        let list = self.collect_pois(cx, cz, &column);
        self.dim_state()
            .edited
            .write()
            .unwrap()
            .entry((cx, cz))
            .or_insert((column, 0));
        self.store_pois(cx, cz, list);
    }

    /// Блок плоского мира, которого ещё нет в `edited`: шаблон или платформа.
    /// Живёт только в [`WorldView`]: прямой путь через `self` больше не нужен
    /// и брал бы замок мира.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn flat_in(
        void_platform: Option<(u32, u32)>,
        min_y: i32,
        template: &ChunkColumn,
        x: i32,
        y: i32,
        z: i32,
        lx: usize,
        ry: usize,
        lz: usize,
    ) -> u32 {
        if let Some((stone, cobble)) = void_platform
            && y == chunkwake_worldgen::void_platform_y(min_y)
            && let Some(kind) = chunkwake_worldgen::void_platform_block(x, z)
        {
            return match kind {
                chunkwake_worldgen::VoidPlatformBlock::Cobblestone => cobble,
                chunkwake_worldgen::VoidPlatformBlock::Stone => stone,
            };
        }
        template.block(lx, ry, lz)
    }

    /// Точки интереса столбца: обход один раз при установке чанка.
    ///
    /// Имя и тип точки берутся только у найденного блока: у остальных
    /// проверка — один `&` по таблице флагов состояния. Однородная секция
    /// (воздух, камень) пропускается целиком: в обычном столбце это почти
    /// весь объём, а типовых точек в нём нет.
    pub(super) fn collect_pois(&self, cx: i32, cz: i32, column: &ChunkColumn) -> Vec<Poi> {
        let mut found = Vec::new();
        for (si, section) in column.sections.iter().enumerate() {
            // Палитра секции короткая: блоки перебираются, только если искать есть что.
            if section.is_uniform()
                || !section.any_state(|s| chunkwake_world::poi_kind_bits(s) != 0)
            {
                continue;
            }
            let mut i = 0usize;
            section.for_each(|state| {
                let index = i;
                i += 1;
                if chunkwake_world::poi_kind_bits(state) == 0 {
                    return;
                }
                let Some(kind) = self.poi_kind(state) else {
                    return;
                };
                let x = index & 15;
                let y = si * 16 + (index >> 8);
                let z = (index >> 4) & 15;
                found.push((
                    [
                        cx * 16 + x as i32,
                        self.min_y() + y as i32,
                        cz * 16 + z as i32,
                    ],
                    kind,
                ));
            });
        }
        found
    }

    /// `PoiTypes.forState`. Домом служит только изголовье (`part=head`): иначе
    /// на одну кровать селились бы двое жителей.
    pub(super) fn poi_kind(&self, state: u32) -> Option<&'static str> {
        poi::of_block(self.state_name(state)).filter(|kind| {
            *kind != "minecraft:home" || self.survival.placement.prop(state, "part") == Some("head")
        })
    }

    /// Записывает точки интереса столбца в индекс.
    pub(super) fn store_pois(&self, cx: i32, cz: i32, list: Vec<Poi>) {
        let mut map = self.dim_state().pois.lock().unwrap();
        if list.is_empty() {
            map.remove(&(cx, cz));
        } else {
            map.insert((cx, cz), list);
        }
    }

    /// Одна клетка после `/setblock`: чанк уже проиндексирован целиком.
    pub(super) fn note_poi(&self, pos: [i32; 3], state: u32) {
        let key = (pos[0] >> 4, pos[2] >> 4);
        let new_kind = self.poi_kind(state);
        let mut map = self.dim_state().pois.lock().unwrap();
        let list = map.entry(key).or_default();
        let old_kind = list.iter().find(|(at, _)| *at == pos).map(|(_, k)| *k);
        list.retain(|(at, _)| *at != pos);
        if let Some(kind) = new_kind {
            list.push((pos, kind));
        }
        if list.is_empty() {
            map.remove(&key);
        }
        // `PoiManager`: occupancy сбрасывается, когда POI исчез/сменил тип;
        // смена `occupied` у кровати тип не меняет — claim сохраняется.
        if poi_kind_changed(old_kind, new_kind) {
            self.dim_state().poi_claims.lock().unwrap().remove(&pos);
        }
    }

    /// Ближайшая точка интереса среди уже загруженных чанков. Радиус — 256 чанков.
    pub(crate) fn locate_poi(&self, name: &str, origin: [i32; 3]) -> Option<[i32; 3]> {
        let types = poi::query(&self.poi_tags, name)?;
        let (cx, cz) = (origin[0] >> 4, origin[2] >> 4);
        let map = self.dim_state().pois.lock().unwrap();
        let mut best: Option<([i32; 3], i64)> = None;
        for ((x, z), list) in map.iter() {
            if (x - cx).abs() > 256 || (z - cz).abs() > 256 {
                continue;
            }
            for (pos, kind) in list {
                if !types.contains(*kind) {
                    continue;
                }
                let dist = (pos[0] as i64 - origin[0] as i64).pow(2)
                    + (pos[1] as i64 - origin[1] as i64).pow(2)
                    + (pos[2] as i64 - origin[2] as i64).pow(2);
                if best.is_none_or(|(_, d)| dist < d) {
                    best = Some((*pos, dist));
                }
            }
        }
        best.map(|(pos, _)| pos)
    }

    /// Мир только для чтения на время фазы: один `RwLock::read` вместо замка
    /// в каждом `block()`.
    ///
    /// Тик мобов читает блоки тысячами (коробки коллизий — по 2–5 на моба в
    /// каждом из десятков блоков), и замок на каждое чтение стоил дороже
    /// самого поиска в карте. Здесь набор столбцов берётся один раз, а внутри
    /// это уже обычные заимствования.
    ///
    /// Порядок замков не меняется: вызывающий сначала берёт свой замок
    /// (мобы, предметы, стрелы), потом мир — как было с `block()`.
    pub(super) fn with_world<R>(&self, f: impl FnOnce(&WorldView<'_>) -> R) -> R {
        let dim = self.active_dim();
        // Вложенный `with_world`/`block` на этом потоке: замок уже читается.
        if let Some(HeldColumns(plan, held, ptr)) = HELD_WORLD.with(std::cell::Cell::get)
            && std::ptr::eq(plan, self as *const PlayPlan)
            && held == dim
        {
            // SAFETY: указатель взят из живого `RwLockReadGuard` выше по стеку;
            // пока он не отпущен, карту не может изменить ни один писатель.
            let columns: &Columns = unsafe { &*ptr };
            let view = ViewSeed {
                columns,
                template: self.template(),
                min_y: self.min_y(),
                flat: !self.has_terrain(),
                void_platform: self.void_platform(),
            }
            .view();
            return f(&view);
        }
        let columns = self.dim_state().edited.read().unwrap();
        let ptr: *const Columns = &*columns;
        let held = HeldColumns(self as *const PlayPlan, dim, ptr);
        let previous = HELD_WORLD.with(|c| c.replace(Some(held)));
        let _held = HeldWorld(previous);
        let view = ViewSeed {
            columns: &columns,
            template: self.template(),
            min_y: self.min_y(),
            flat: !self.has_terrain(),
            void_platform: self.void_platform(),
        }
        .view();
        f(&view)
    }

    pub(super) async fn send_batch(
        &self,
        conn: &mut Connection,
        frames: &[Frame],
    ) -> Result<(), NetError> {
        // Заголовки пачки кодируются один раз на пачку, а не через `hub.frame`
        // на каждый вызов: при включённом сжатии это два лишних zlib-потока.
        // Ёмкость считается сразу — кадры собираются без роста буфера.
        let start = self
            .hub
            .frame(&play::chunk_batch_start(self.ids.chunk_batch_start));
        let end = self.hub.frame(&play::chunk_batch_finished(
            self.ids.chunk_batch_finished,
            frames.len() as i32,
        ));
        let mut out = Vec::with_capacity(
            start.len() + end.len() + frames.iter().map(|f| f.len()).sum::<usize>(),
        );
        out.extend_from_slice(&start);
        for f in frames {
            out.extend_from_slice(f);
        }
        out.extend_from_slice(&end);
        conn.send_owned_frames(out).await
    }

    /// Светит кольцо и пересылает тех, чей кадр уже уходил клиенту.
    ///
    /// Волна считает по снимку: копия столбца — это счётчики ссылок на секции
    /// и слои света, данные копируются только там, где свет изменился. Сами
    /// столбцы остаются в мире. Раньше их вынимали на всё время расчёта, и тик,
    /// которому понадобился такой чанк, стоял сотни миллисекунд.
    pub(super) fn light_ring(&self, ring: &[(i32, i32)]) {
        let resent = {
            let _light = self.light_lock.lock().unwrap();
            let state = self.dim_state();
            let (mut columns, revs) = state.lend_light(ring);
            let origins: HashSet<(i32, i32)> = ring.iter().copied().collect();
            let touched = chunkwake_world::light::spread_wave(&mut columns, &origins, &self.light);
            state.commit_light(&mut columns, &revs, &touched)
        };
        for (nx, nz) in resent {
            self.hub.send_ready(self.chunk_frame(nx, nz));
        }
    }
}

/// Чанки квадрата радиуса `r` вокруг `c`, ближние первыми, кроме попадающих в `skip`.
pub(super) fn chunks_around(
    c: (i32, i32),
    r: i32,
    skip: Option<((i32, i32), i32)>,
) -> Vec<(i32, i32)> {
    // Описанный квадрат `r + 1`, из него — круг `in_view`.
    let b = r + 1;
    let mut coords: Vec<(i32, i32)> = (-b..=b)
        .flat_map(|dx| (-b..=b).map(move |dz| (c.0 + dx, c.1 + dz)))
        .filter(|&p| in_view(c, r, p))
        .filter(|&p| !skip.is_some_and(|(s, sr)| in_view(s, sr, p)))
        .collect();
    coords.sort_by_key(|&(x, z)| (x - c.0).pow(2) + (z - c.1).pow(2));
    coords
}
