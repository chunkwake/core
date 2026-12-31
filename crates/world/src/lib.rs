//! chunkwake-world — чанки и их сетевое кодирование (формат 26.3).

pub mod anvil;
mod biomes;
pub mod light;
pub mod nbt;
mod region_codec;

pub use biomes::{BiomePalette, Biomes, spread, spread_alone, zoom};
use chunkwake_protocol::Writer;
use chunkwake_protocol::codec::var_int_len;
use light::LightLayer;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock};

/// Блок-сущность (сундук, бочка…): `id` и NBT как в Anvil (без `id`/`x`/`y`/`z`).
#[derive(Clone, Debug, PartialEq)]
pub struct BlockEntity {
    pub id: String,
    pub nbt: nbt::Compound,
}

/// `BlockEntity.getUpdateTag`: что о блок-сущности знает клиент. `None` —
/// пустой тег (сундуки, печи, командные блоки): содержимое игроку не показывают.
pub fn update_tag(be: &BlockEntity) -> Option<nbt::Compound> {
    let keep = |keys: &[&str]| {
        be.nbt
            .iter()
            .filter(|(k, _)| keys.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    };
    let drop = |key: &str| {
        be.nbt
            .iter()
            .filter(|(k, _)| k.as_str() != key && k.as_str() != "PublicBukkitValues")
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    };
    Some(match be.id.strip_prefix("minecraft:")? {
        // `saveCustomOnly`
        "sign"
        | "hanging_sign"
        | "banner"
        | "beacon"
        | "conduit"
        | "creaking_heart"
        | "skull"
        | "jigsaw"
        | "structure_block"
        | "test_block"
        | "test_instance_block"
        | "end_gateway" => drop(""),
        "mob_spawner" => drop("SpawnPotentials"),
        "campfire" => bare_items(keep(&["Items"])),
        "shelf" => bare_items(keep(&["Items", "align_items_to_bottom"])),
        "decorated_pot" => keep(&["sherds"]),
        "brushable_block" => keep(&["item", "hit_direction"]),
        "trial_spawner" => keep(&["spawn_data", "next_mob_spawns_at"]),
        "vault" => keep(&["shared_data"]),
        _ => return None,
    })
}

/// `DataVersion` в стопках нужен только нашим файлам.
fn bare_items(mut tag: nbt::Compound) -> nbt::Compound {
    if let Some(nbt::Tag::List(items)) = tag.get_mut("Items") {
        for item in items {
            if let nbt::Tag::Compound(item) = item {
                item.remove("DataVersion");
            }
        }
    }
    tag
}

/// Номера `block_entity_type` по имени (ставятся при старте): нужны пакету чанка.
pub static BLOCK_ENTITY_TYPES: OnceLock<HashMap<String, i32>> = OnceLock::new();

/// Сколько бит нужно, чтобы записать значения `0..n`.
pub fn bits_for(n: usize) -> u32 {
    usize::BITS - n.saturating_sub(1).leading_zeros()
}

/// Упаковка как в `SimpleBitStorage`: значения не пересекают границы long,
/// младшие биты — первое значение.
pub fn pack(values: &[u32], bits: u32) -> Vec<u64> {
    let per_long = (64 / bits) as usize;
    values
        .chunks(per_long)
        .map(|chunk| {
            chunk
                .iter()
                .enumerate()
                .fold(0u64, |acc, (i, &v)| acc | (v as u64) << (i as u32 * bits))
        })
        .collect()
}

/// Каждый long `SimpleBitStorage` для `n` значений `at(0..n)`.
/// Расклад тот же, что у [`pack`]: частичный последний long дополнен нулями.
pub(crate) fn emit_packed(
    n: usize,
    bits: u32,
    mut at: impl FnMut(usize) -> u32,
    mut emit: impl FnMut(u64),
) {
    let per_long = (64 / bits) as usize;
    let mut i = 0;
    while i < n {
        let mut acc = 0u64;
        let mut slot = 0;
        while slot < per_long && i < n {
            acc |= u64::from(at(i)) << (slot as u32 * bits);
            slot += 1;
            i += 1;
        }
        emit(acc);
    }
}

/// Одно значение: бит на запись = 0, палитра из одной записи, без long-массива.
fn write_single(w: &mut Writer, state: u32) {
    w.u8(0).var_int(state as i32);
}

/// Блоки секции в формате paletted container.
fn write_block_container(w: &mut Writer, section: &Section, global_bits: u32) {
    let p = match &section.storage {
        Storage::Single(state) => {
            write_single(w, *state);
            return;
        }
        Storage::Paletted(p) => p,
    };
    if p.palette.len() <= 256 {
        let (palette, rank) = p.first_seen_palette();
        if palette.len() == 1 {
            write_single(w, palette[0]);
            return;
        }
        let bits = bits_for(palette.len()).max(4);
        w.u8(bits as u8).var_int(palette.len() as i32);
        for state in palette {
            w.var_int(state as i32);
        }
        p.idx.emit_remapped(&rank, bits, |long| {
            w.buf.extend_from_slice(&long.to_be_bytes());
        });
        return;
    }
    w.u8(global_bits as u8);
    emit_packed(
        4096,
        global_bits,
        |i| p.palette[p.idx.get(i)],
        |long| w.buf.extend_from_slice(&long.to_be_bytes()),
    );
}

/// Просит процессор заранее принести `value` целиком в кэш. Только подсказка:
/// на поведение не влияет.
#[inline]
pub fn prefetch<T>(value: &T) {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
        let start = std::ptr::from_ref(value).cast::<i8>();
        for at in (0..size_of::<T>().max(1)).step_by(64) {
            // SAFETY: `at` меньше размера `T`; подсказка память не читает.
            unsafe { _mm_prefetch::<_MM_HINT_T0>(start.add(at)) };
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = value;
}

/// Индексы палитры: полбайта до 16 записей, байт до 256, иначе u16.
#[derive(Clone, Debug)]
enum Indices {
    Nibble(Box<[u8; 2048]>),
    Narrow(Box<[u8; 4096]>),
    Wide(Box<[u16; 4096]>),
}

impl Indices {
    #[inline]
    fn get(&self, i: usize) -> usize {
        match self {
            Indices::Nibble(a) => ((a[i / 2] >> (4 * (i % 2))) & 0xf) as usize,
            Indices::Narrow(a) => a[i] as usize,
            Indices::Wide(a) => a[i] as usize,
        }
    }

    /// Переводит внутренние индексы и пишет long-массив для палитры секции.
    fn emit_remapped(&self, rank: &[u16], bits: u32, emit: impl FnMut(u64)) {
        if bits == 4
            && let Indices::Nibble(pairs) = self
        {
            // Два 4-битных индекса уже хранятся в одном байте. Переводим
            // каждый и пакуем по восемь пар на long, как шестнадцать клеток.
            emit_packed(
                pairs.len(),
                8,
                |i| {
                    let pair = pairs[i];
                    let lo = u32::from(rank[(pair & 0xf) as usize]);
                    let hi = u32::from(rank[(pair >> 4) as usize]);
                    lo | (hi << 4)
                },
                emit,
            );
        } else {
            emit_packed(4096, bits, |i| u32::from(rank[self.get(i)]), emit);
        }
    }

    fn set(&mut self, i: usize, value: usize) {
        match self {
            Indices::Nibble(a) => {
                let shift = 4 * (i % 2);
                a[i / 2] = (a[i / 2] & !(0xf << shift)) | ((value as u8) << shift);
            }
            Indices::Narrow(a) => a[i] = value as u8,
            Indices::Wide(a) => a[i] = value as u16,
        }
    }
}

/// Живые неоднородные секции процесса (замер памяти, `memstats`).
static PALETTED_LIVE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// Сколько неоднородных секций сейчас живо во всём процессе: в мире,
/// генераторе, кадрах и где угодно ещё.
pub fn paletted_live() -> i64 {
    PALETTED_LIVE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Неоднородная секция: палитра, число блоков каждой записи и индексы.
#[derive(Debug)]
struct Paletted {
    palette: Vec<u32>,
    counts: Vec<u16>,
    idx: Indices,
}

impl Clone for Paletted {
    fn clone(&self) -> Self {
        PALETTED_LIVE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self {
            palette: self.palette.clone(),
            counts: self.counts.clone(),
            idx: self.idx.clone(),
        }
    }
}

impl Drop for Paletted {
    fn drop(&mut self) {
        PALETTED_LIVE.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

impl Paletted {
    /// Новая секция в счёте [`paletted_live`].
    fn counted(palette: Vec<u32>, counts: Vec<u16>, idx: Indices) -> Self {
        PALETTED_LIVE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self {
            palette,
            counts,
            idx,
        }
    }

    /// Палитра в порядке первого появления и перевод старых индексов в новые.
    fn first_seen_palette(&self) -> (Vec<u32>, Vec<u16>) {
        let mut first = vec![u16::MAX; self.palette.len()];
        let mut seen = self.palette.len();
        match &self.idx {
            Indices::Nibble(a) => {
                for (pair_index, &pair) in a.iter().enumerate() {
                    let lo = (pair & 0xf) as usize;
                    if first[lo] == u16::MAX {
                        first[lo] = (pair_index * 2) as u16;
                        seen -= 1;
                        if seen == 0 {
                            break;
                        }
                    }
                    let hi = (pair >> 4) as usize;
                    if first[hi] == u16::MAX {
                        first[hi] = (pair_index * 2 + 1) as u16;
                        seen -= 1;
                        if seen == 0 {
                            break;
                        }
                    }
                }
            }
            Indices::Narrow(a) => {
                for (i, &s) in a.iter().enumerate() {
                    if first[s as usize] == u16::MAX {
                        first[s as usize] = i as u16;
                        seen -= 1;
                        if seen == 0 {
                            break;
                        }
                    }
                }
            }
            Indices::Wide(a) => {
                for (i, &s) in a.iter().enumerate() {
                    if first[s as usize] == u16::MAX {
                        first[s as usize] = i as u16;
                        seen -= 1;
                        if seen == 0 {
                            break;
                        }
                    }
                }
            }
        }
        let mut rank = vec![0u16; self.palette.len()];
        let mut slots: Vec<u32> = (0..self.palette.len() as u32).collect();
        slots.sort_unstable_by_key(|&s| first[s as usize]);
        let mut ordered = Vec::with_capacity(self.palette.len());
        for (new, &old) in slots.iter().enumerate() {
            rank[old as usize] = new as u16;
            ordered.push(self.palette[old as usize]);
        }
        (ordered, rank)
    }

    fn entry(&mut self, state: u32) -> usize {
        if let Some(i) = self.palette.iter().position(|&p| p == state) {
            return i;
        }
        // Переиспользуем запись, которой больше нет в секции.
        if let Some(i) = self.counts.iter().position(|&c| c == 0) {
            self.palette[i] = state;
            return i;
        }
        self.palette.push(state);
        self.counts.push(0);
        if self.palette.len() > 16
            && let Indices::Nibble(_) = &self.idx
        {
            let mut narrow = Box::new([0u8; 4096]);
            for (i, slot) in narrow.iter_mut().enumerate() {
                *slot = self.idx.get(i) as u8;
            }
            self.idx = Indices::Narrow(narrow);
        }
        if self.palette.len() > 256
            && let Indices::Narrow(a) = &self.idx
        {
            let mut wide = Box::new([0u16; 4096]);
            for (w, &n) in wide.iter_mut().zip(a.iter()) {
                *w = n as u16;
            }
            self.idx = Indices::Wide(wide);
        }
        self.palette.len() - 1
    }
}

#[derive(Clone, Debug)]
enum Storage {
    Single(u32),
    Paletted(Arc<Paletted>),
}

/// Секция 16×16×16: состояния блоков и биомы, индекс `(y*16+z)*16+x`.
/// Однородная — одно значение; иначе палитра с индексами u8/u16 за `Arc`:
/// клон столбца не копирует блоки, запись копирует только свою секцию.
#[derive(Clone, Debug)]
pub struct Section {
    storage: Storage,
    non_air: u16,
    pub biome: Biomes,
}

impl PartialEq for Section {
    fn eq(&self, other: &Self) -> bool {
        self.biome == other.biome && self.blocks() == other.blocks()
    }
}

impl Section {
    pub fn filled(state: u32, biome: u32) -> Self {
        Self {
            storage: Storage::Single(state),
            non_air: if state == AIR { 0 } else { 4096 },
            biome: Biomes::Single(biome),
        }
    }

    /// Однородная секция со своими биомами.
    pub fn with_biomes(state: u32, biome: Biomes) -> Self {
        Self {
            biome,
            ..Self::filled(state, 0)
        }
    }

    /// Биом блока по локальным `x, y, z` в 0..16.
    pub fn biome_at(&self, x: usize, y: usize, z: usize) -> u32 {
        self.biome.get((y * 16 + z) * 16 + x)
    }

    /// Из полного массива 4096 состояний (сжимается, если однородный).
    pub fn from_blocks(blocks: Vec<u32>, biome: u32) -> Self {
        assert_eq!(blocks.len(), 4096);
        Self::from_states(biome, |i| blocks[i])
    }

    /// 4096 состояний одним проходом. `get(i)` равен `at(i)`, одно значение — `filled`.
    pub(crate) fn from_states(biome: u32, mut at: impl FnMut(usize) -> u32) -> Self {
        // Палитра секции — единицы элементов (камень, воздух, вода, руда),
        // поэтому линейный `position` по `Vec` дешевле хэша; вырожденные
        // секции одного состояния отсекаются ниже отдельным проходом.
        let mut palette = Vec::new();
        let mut counts = Vec::new();
        let mut idx = Box::new([0u16; 4096]);
        let mut non_air = 0u16;
        let first = at(0);
        let mut uniform = true;
        for (i, slot) in idx.iter_mut().enumerate() {
            let state = if i == 0 { first } else { at(i) };
            if state != first {
                uniform = false;
            }
            if state != AIR {
                non_air += 1;
            }
            let s = match palette.iter().position(|&p| p == state) {
                Some(s) => s,
                None => {
                    palette.push(state);
                    counts.push(0usize);
                    palette.len() - 1
                }
            };
            counts[s] += 1;
            *slot = s as u16;
        }
        if uniform {
            return Self::filled(first, biome);
        }
        let indices = if palette.len() <= 16 {
            let mut nibble = Box::new([0u8; 2048]);
            for (i, &src) in idx.iter().enumerate() {
                nibble[i / 2] |= (src as u8) << (4 * (i % 2));
            }
            Indices::Nibble(nibble)
        } else if palette.len() <= 256 {
            let mut narrow = Box::new([0u8; 4096]);
            for (dst, &src) in narrow.iter_mut().zip(idx.iter()) {
                *dst = src as u8;
            }
            Indices::Narrow(narrow)
        } else {
            Indices::Wide(idx)
        };
        Self {
            storage: Storage::Paletted(Arc::new(Paletted::counted(
                palette,
                counts.into_iter().map(|c| c as u16).collect(),
                indices,
            ))),
            non_air,
            biome: Biomes::Single(biome),
        }
    }

    #[inline]
    pub fn get(&self, i: usize) -> u32 {
        match &self.storage {
            Storage::Single(b) => *b,
            Storage::Paletted(p) => p.palette[p.idx.get(i)],
        }
    }

    pub fn is_uniform(&self) -> bool {
        matches!(self.storage, Storage::Single(_))
    }

    /// Шаг `stage` подготовки к `get(cell)`: 0 — описание палитры, 1 — сама
    /// палитра и номер клетки. Шаги зовут по очереди для пачки клеток.
    pub fn prefetch(&self, stage: usize, cell: usize) {
        let Storage::Paletted(p) = &self.storage else {
            return;
        };
        if stage == 0 {
            return prefetch(&**p);
        }
        if let Some(state) = p.palette.first() {
            prefetch(state);
        }
        match &p.idx {
            Indices::Nibble(a) => prefetch(&a[cell / 2]),
            Indices::Narrow(a) => prefetch(&a[cell]),
            Indices::Wide(a) => prefetch(&a[cell]),
        }
    }

    /// Есть ли в секции хоть одно состояние, прошедшее `f`: по палитре, а не
    /// по 4096 клеткам (`LevelChunkSection.isRandomlyTicking` у ванили — тот
    /// же вопрос, только со счётчиком).
    pub fn any_state(&self, mut f: impl FnMut(u32) -> bool) -> bool {
        match &self.storage {
            Storage::Single(b) => f(*b),
            Storage::Paletted(p) => p
                .palette
                .iter()
                .zip(&p.counts)
                .any(|(&s, &c)| c > 0 && f(s)),
        }
    }

    /// Сколько клеток секции прошли `f`, по счётчикам палитры.
    pub fn count_state(&self, mut f: impl FnMut(u32) -> bool) -> u16 {
        match &self.storage {
            Storage::Single(b) => u16::from(f(*b)) * 4096,
            Storage::Paletted(p) => {
                let rows = p.palette.iter().zip(&p.counts);
                rows.filter(|&(&s, &c)| c > 0 && f(s))
                    .map(|(_, &c)| c)
                    .sum()
            }
        }
    }

    /// Случайная из `count` клеток, прошедших `f`; все равновероятны.
    /// `cell()` даёт равномерный номер клетки (0..4096).
    pub fn pick_state(
        &self,
        count: u16,
        f: impl Fn(u32) -> bool,
        mut cell: impl FnMut() -> usize,
    ) -> Option<(usize, u32)> {
        /// С этого числа угадывать дешевле, чем обходить секцию.
        const GUESS: u16 = 16;
        if count == 0 {
            return None;
        }
        if count >= GUESS {
            loop {
                let i = cell();
                let state = self.get(i);
                if f(state) {
                    return Some((i, state));
                }
            }
        }
        let nth = loop {
            let n = cell() & 15;
            if n < usize::from(count) {
                break n;
            }
        };
        let cells = (0..4096).map(|i| (i, self.get(i)));
        cells.filter(|&(_, state)| f(state)).nth(nth)
    }

    /// Случайная выборка `draws` клеток (`ServerLevel.tickChunk`): `cell()`
    /// даёт номер клетки (0..4096), `hit(i, state)` зовётся по порядку
    /// выборки для каждой клетки, чьё состояние прошло `ticks`. То же, что
    /// `get(cell())` в цикле, но `ticks` спрашивается по палитре один раз, а не
    /// на каждую выборку, и клетка читается прямо из индексов.
    pub fn sample(
        &self,
        draws: usize,
        ticks: impl Fn(u32) -> bool,
        mut cell: impl FnMut() -> usize,
        mut hit: impl FnMut(usize, u32),
    ) {
        match &self.storage {
            Storage::Single(state) => {
                if ticks(*state) {
                    for _ in 0..draws {
                        hit(cell(), *state);
                    }
                }
            }
            Storage::Paletted(p) => {
                // При штатных 3 выборках и длинной палитре строить маску по
                // всем состояниям дороже, чем спросить `ticks` у выбранной
                // клетки. Маска оправдана, когда выборок больше палитры
                // (`randomTickSpeed` 4096), и тогда она одна на вызов.
                let by_mask = draws > p.palette.len();
                if !by_mask {
                    match &p.idx {
                        Indices::Nibble(a) => {
                            for _ in 0..draws {
                                let i = cell() & 4095;
                                let slot = ((a[i >> 1] >> ((i & 1) * 4)) & 0xf) as usize;
                                let state = p.palette[slot];
                                if ticks(state) {
                                    hit(i, state);
                                }
                            }
                        }
                        Indices::Narrow(a) => {
                            for _ in 0..draws {
                                let i = cell() & 4095;
                                let state = p.palette[a[i] as usize];
                                if ticks(state) {
                                    hit(i, state);
                                }
                            }
                        }
                        Indices::Wide(a) => {
                            for _ in 0..draws {
                                let i = cell() & 4095;
                                let state = p.palette[a[i] as usize];
                                if ticks(state) {
                                    hit(i, state);
                                }
                            }
                        }
                    }
                    return;
                }
                let mask: Vec<bool> = p
                    .palette
                    .iter()
                    .zip(&p.counts)
                    .map(|(&s, &c)| c > 0 && ticks(s))
                    .collect();
                match &p.idx {
                    Indices::Nibble(a) => {
                        let mut small = [false; 16];
                        for (slot, &m) in small.iter_mut().zip(&mask) {
                            *slot = m;
                        }
                        for _ in 0..draws {
                            let i = cell() & 4095;
                            let slot = ((a[i >> 1] >> ((i & 1) * 4)) & 0xf) as usize;
                            if small[slot] {
                                hit(i, p.palette[slot]);
                            }
                        }
                    }
                    Indices::Narrow(a) => {
                        for _ in 0..draws {
                            let i = cell() & 4095;
                            let slot = a[i] as usize;
                            if mask[slot] {
                                hit(i, p.palette[slot]);
                            }
                        }
                    }
                    Indices::Wide(a) => {
                        for _ in 0..draws {
                            let i = cell() & 4095;
                            let slot = a[i] as usize;
                            if mask[slot] {
                                hit(i, p.palette[slot]);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Ставит состояние, возвращает прежнее. O(1), кроме роста палитры.
    pub fn set(&mut self, i: usize, state: u32) -> u32 {
        let old = self.get(i);
        if old == state {
            return old;
        }
        self.non_air = (self.non_air as i32 + (state != AIR) as i32 - (old != AIR) as i32) as u16;
        if let Storage::Single(b) = self.storage {
            self.storage = Storage::Paletted(Arc::new(Paletted::counted(
                vec![b],
                vec![4096],
                Indices::Nibble(Box::new([0; 2048])),
            )));
        }
        let Storage::Paletted(arc) = &mut self.storage else {
            unreachable!()
        };
        let p = Arc::make_mut(arc);
        let from = p.idx.get(i);
        let to = p.entry(state);
        p.counts[from] -= 1;
        p.counts[to] += 1;
        p.idx.set(i, to);
        if p.counts[to] == 4096 {
            self.storage = Storage::Single(state);
        }
        old
    }

    /// Все 4096 состояний.
    pub fn blocks(&self) -> Vec<u32> {
        match &self.storage {
            Storage::Single(b) => vec![*b; 4096],
            Storage::Paletted(p) => (0..4096).map(|i| p.palette[p.idx.get(i)]).collect(),
        }
    }

    /// Перебирает состояния секции подряд, без копии в `Vec`.
    ///
    /// Обход `for i in 0..4096 { s.get(i) }` на каждую клетку проверяет
    /// `Single`/`Paletted` и границы среза; здесь вид хранения выбирается
    /// один раз, а палитра и индексы берутся напрямую. На скан столбца
    /// (98 тыс. блоков) и на кодирование чанка это основной цикл.
    pub fn for_each(&self, mut f: impl FnMut(u32)) {
        match &self.storage {
            Storage::Single(state) => {
                for _ in 0..4096 {
                    f(*state);
                }
            }
            Storage::Paletted(p) => match &p.idx {
                Indices::Nibble(a) => {
                    for &pair in a.iter() {
                        f(p.palette[(pair & 0xf) as usize]);
                        f(p.palette[(pair >> 4) as usize]);
                    }
                }
                Indices::Narrow(a) => {
                    for &i in a.iter() {
                        f(p.palette[i as usize]);
                    }
                }
                Indices::Wide(a) => {
                    for &i in a.iter() {
                        f(p.palette[i as usize]);
                    }
                }
            },
        }
    }

    pub fn non_air(&self) -> usize {
        self.non_air as usize
    }

    /// Секция из одного состояния, включая воздух.
    pub fn uniform_state(&self) -> Option<u32> {
        match &self.storage {
            Storage::Single(state) => Some(*state),
            Storage::Paletted(_) => None,
        }
    }

    /// Блоки с жидкостью (`LevelChunkSection.fluidCount`): вода, лава и
    /// затопленные. Без таблицы [`set_fluid_states`] — ноль.
    fn fluids(&self) -> u16 {
        let Some(table) = FLUID_STATES.get() else {
            return 0;
        };
        self.fluids_with(table)
    }

    /// Счёт жидкостей по палитре и счётчикам записей — без обхода 4096 клеток.
    fn fluids_with(&self, table: &[bool]) -> u16 {
        let is = |s: u32| table.get(s as usize).copied().unwrap_or(false);
        match &self.storage {
            Storage::Single(s) => {
                if is(*s) {
                    4096
                } else {
                    0
                }
            }
            Storage::Paletted(p) => {
                if self.non_air == 0 {
                    return 0;
                }
                let count: u32 = p
                    .palette
                    .iter()
                    .zip(&p.counts)
                    .filter(|(s, _)| is(**s))
                    .map(|(_, c)| u32::from(*c))
                    .sum();
                count.min(4096) as u16
            }
        }
    }
}

static FLUID_STATES: std::sync::OnceLock<Vec<bool>> = std::sync::OnceLock::new();

/// Бит класса `OCEAN_FLOOR` в таблице [`HEIGHT_CLASS`]: «дно» без воды и листвы.
///
/// Три младших бита (1, 2, 4) — это `WORLD_SURFACE`, `MOTION_BLOCKING` и
/// `MOTION_BLOCKING_NO_LEAVES`, которые уходят клиенту. `OCEAN_FLOOR` клиенту
/// не нужен, но обязателен в файле: без него BlueMap не находит поверхность.
pub const OCEAN_FLOOR: u8 = 1 << 3;

/// Биты класса карты высот по ID состояния.
static HEIGHT_CLASS: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();

/// Таблица классов для карт высот. Без неё все карты совпадают с
/// «любой не-воздух»: так устроены тесты, пока сервер не загрузил теги.
pub fn set_height_classes(table: Vec<u8>) {
    let _ = HEIGHT_CLASS.set(table);
}

/// Таблица «в состоянии есть жидкость» по ID состояния: клиент 26.x читает
/// число таких блоков в секции и по нему решает, есть ли в ней жидкость.
pub fn set_fluid_states(table: Vec<bool>) {
    let _ = FLUID_STATES.set(table);
}

/// Биты карты высот состояния. Без таблицы не-воздух считается поверхностью.
pub fn height_bits(state: u32) -> u8 {
    HEIGHT_CLASS
        .get()
        .and_then(|table| table.get(state as usize).copied())
        .unwrap_or(if state == AIR { 0 } else { 1 })
}

/// В состоянии есть жидкость (вода, лава, водолаз).
pub fn is_fluid_state(state: u32) -> bool {
    FLUID_STATES
        .get()
        .and_then(|table| table.get(state as usize).copied())
        .unwrap_or(false)
}

/// Биты класса состояния: то, что тик спрашивает у блоков миллионы раз.
///
/// Имя состояния — это `String`, и каждое `state_name(s) == "minecraft:torch"`
/// в редстоуне, свете и коллизиях моба тянет срез строки из таблицы и
/// сравнение. Таблица флагов считается один раз при старте (по именам),
/// после чего проверка — один `&` по индексу состояния.
pub mod flags {
    /// `minecraft:air` / `cave_air` / `void_air`.
    pub const AIR: u8 = 1 << 0;
    /// Непустой и не заменяемый: моб на нём стоит, предмет о него бьётся.
    pub const SOLID: u8 = 1 << 1;
    /// `minecraft:observer` — реагирует на изменение соседа.
    pub const OBSERVER: u8 = 1 << 2;
    /// `minecraft:grass_block` — овца съедает в землю.
    pub const GRASS: u8 = 1 << 3;
    /// Смывается жидкостью (трава, факелы, снег, культуры).
    pub const REPLACEABLE: u8 = 1 << 4;
    /// `minecraft:redstone_wire`.
    pub const WIRE: u8 = 1 << 5;
    /// Красный факел во всех вариантах.
    pub const TORCH: u8 = 1 << 6;
    /// Дверь, люк или калитка — открывается сигналом.
    pub const OPENABLE: u8 = 1 << 7;
}

/// Второй байт флагов: редкие проверки, которым не хватило первого.
///
/// Отдельная таблица, а не расширение `u8`: первый байт читается в самых
/// горячих циклах, и раздувать его ради нажимных плит не стоит.
pub mod extra {
    /// Нажимная плита (`*_pressure_plate`).
    pub const PLATE: u8 = 1 << 0;
    /// Утяжелённая плита — пересчитывает силу каждый тик.
    pub const WEIGHTED_PLATE: u8 = 1 << 1;
    /// Каменная плита: жмётся только живыми, не предметами.
    pub const LIVING_PLATE: u8 = 1 << 2;
    /// Воронка.
    pub const HOPPER: u8 = 1 << 3;
}

/// Третий байт флагов: совсем редкие проверки.
///
/// Второй байт кончился (`DAYLIGHT` занял последний бит), а растяжке нужна
/// проверка в цикле тика, где имя блока — это срез строки из таблицы на
/// каждом блоке. Отдельный байт дешевле, чем расширение двух первых.
pub mod rare {
    /// Нить растяжки (`minecraft:tripwire`).
    pub const TRIPWIRE: u8 = 1 << 0;
    /// Крюк растяжки (`minecraft:tripwire_hook`).
    pub const TRIPWIRE_HOOK: u8 = 1 << 1;
    /// Сенсор скалка, обычный или калиброванный: `stepOn` в тике проверяется
    /// под каждой сущностью, и сравнение имени там было заметно.
    pub const SCULK_SENSOR: u8 = 1 << 2;
}

/// Таблица [`rare`] заполнена (сервер собран через `world_setup`). Без неё
/// вызывающий обязан проверять по имени.
pub fn rare_flags_ready() -> bool {
    RARE_FLAGS.get().is_some()
}

static RARE_FLAGS: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();

/// Заполняет третий байт флагов.
pub fn set_rare_flags(table: Vec<u8>) {
    let _ = RARE_FLAGS.set(table);
}

/// Третий байт флагов состояния. Нет таблицы — ноль.
pub fn rare_flags(state: u32) -> u8 {
    RARE_FLAGS
        .get()
        .and_then(|table| table.get(state as usize).copied())
        .unwrap_or(0)
}

/// Есть ли у состояния флаг из [`rare`].
pub fn has_rare(state: u32, flag: u8) -> bool {
    rare_flags(state) & flag != 0
}

static EXTRA_FLAGS: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();

/// Заполняет второй байт флагов (плиты, воронка).
pub fn set_extra_flags(table: Vec<u8>) {
    let _ = EXTRA_FLAGS.set(table);
}

/// Второй байт флагов состояния. Нет таблицы — ноль.
pub fn extra_flags(state: u32) -> u8 {
    EXTRA_FLAGS
        .get()
        .and_then(|table| table.get(state as usize).copied())
        .unwrap_or(0)
}

/// Есть ли у состояния флаг из [`extra`].
pub fn has_extra(state: u32, flag: u8) -> bool {
    extra_flags(state) & flag != 0
}

/// Биты «состояние — точка интереса» (`PoiTypes` 26.3).
///
/// Тип точки нужен редко (скан нового чанка, `/setblock`), но этот скан
/// обходит весь столбец — 384 × 256 блоков. Имя блока и `String` на каждом
/// блоке там стоили дороже самого поиска, поэтому тип кодируется битом:
/// проверка — один `&`, а строка берётся только у найденной точки.
pub mod poi_bits {
    /// Арморщик, мясник, картограф, священник, фермер, рыбак, лучник,
    /// кожевник, библиотекарь, камнерез, пастух, кузнец инструментов,
    /// оружейник.
    pub const JOB: u16 = 1 << 0;
    /// Колокол (`meeting`).
    pub const MEETING: u16 = 1 << 1;
    /// Улей (`beehive`), включая `bee_nest`.
    pub const BEEHIVE: u16 = 1 << 2;
    /// Изголовье кровати (`home`).
    pub const HOME: u16 = 1 << 3;
    /// Остальные: незер-портал, лодстоун, громоотвод.
    pub const OTHER: u16 = 1 << 4;
}

static POI_BITS: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();

/// Заполняет таблицу видов точек интереса по ID состояния.
///
/// Считается один раз при сборке мира, рядом с [`set_state_flags`]: те же
/// имена, что и в `poi::of_block`, только один раз за старт, а не за блок.
pub fn set_poi_bits(table: Vec<u16>) {
    let _ = POI_BITS.set(table);
}

/// Виды точек интереса у состояния: биты из [`poi_bits`]. Нет таблицы — ноль.
pub fn poi_kind_bits(state: u32) -> u16 {
    POI_BITS
        .get()
        .and_then(|table| table.get(state as usize).copied())
        .unwrap_or(0)
}

static STATE_FLAGS: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();

/// Заполняет таблицу флагов по именам состояний (индекс — ID состояния).
///
/// Зовётся один раз при сборке мира; без таблицы флаги считаются нулевыми,
/// то есть «ничего особенного», и все прежние проверки по именам остаются
/// верными — просто медленнее.
pub fn set_state_flags(table: Vec<u8>) {
    let _ = STATE_FLAGS.set(table);
}

/// Флаги состояния. Нет таблицы — ноль.
pub fn state_flags(state: u32) -> u8 {
    STATE_FLAGS
        .get()
        .and_then(|table| table.get(state as usize).copied())
        .unwrap_or(0)
}

/// Есть ли у состояния флаг из [`flags`].
pub fn has_flag(state: u32, flag: u8) -> bool {
    state_flags(state) & flag != 0
}

/// Столбец чанка. Считается, что воздух — состояние 0 (`minecraft:air`).
#[derive(Clone, Debug)]
pub struct ChunkColumn {
    pub sections: Vec<Section>,
    /// Бит для прямой (глобальной) палитры блоков: ceil(log2(число состояний)).
    pub global_block_bits: u32,
    pub global_biome_bits: u32,
    pub has_skylight: bool,
    /// Свет по секциям мира (без секций над/под миром).
    pub sky_light: Vec<LightLayer>,
    pub block_light: Vec<LightLayer>,
    /// Блок-сущности по мировым координатам.
    pub block_entities: BTreeMap<[i32; 3], BlockEntity>,
    /// Жидкость, которую надо тикнуть, когда столбец войдёт в мир
    /// (`postProcessGeneration` и `fluid_ticks` прото-чанка генератора).
    pub fluid_posts: Vec<[i32; 3]>,
    /// Блоки, которым генерация поставила тик (`scheduleTick` фичи
    /// `simple_block` с `schedule_tick`): сервер тикнет их через 1 тик.
    pub block_ticks: Vec<[i32; 3]>,
    /// Запланированные block ticks, попавшие в сохранение (`LevelChunkTicks`):
    /// позиция, остаток тиков до срабатывания и приоритет.
    pub saved_ticks: Vec<([i32; 3], u64, i8)>,
    /// То же для жидкостей (`fluid_ticks`).
    pub saved_fluids: Vec<([i32; 3], u64, i8)>,
    /// Сущности, созданные генерацией чанка (`StructureTemplate.placeEntities`
    /// и мобы кусков структур). Сервер разбирает их при вставке столбца в мир;
    /// в сохранение чанка они не попадают и после переноса пусты.
    pub entities: Vec<nbt::Compound>,
    /// Не заселять чанк начальными мобами при генерации: кастомный
    /// `ChunkGenerator.shouldGenerateMobs` вернул false.
    pub skip_initial_mobs: bool,
    /// Запомненные ответы [`ChunkColumn::sections_with`].
    pub marks: SectionMarks,
    /// Запомненные высоты [`ChunkColumn::top_surface`].
    pub surface: Surface,
}

/// Карта высот `WORLD_SURFACE`, которая заполняется по мере вопросов: ноль —
/// не считали, 1 — столбец пуст, иначе высота + 2.
#[derive(Debug, Default)]
pub struct Surface(std::sync::OnceLock<Box<[std::sync::atomic::AtomicU16; 256]>>);

impl Clone for Surface {
    /// Копия столбца считает свои высоты заново, если они ей понадобятся.
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// Постоянные признаки состояний, по которым столбец запоминает свои секции.
#[derive(Clone, Copy, Debug)]
pub enum Mark {
    /// Есть блок портала.
    Portal,
    /// Есть скалк-сенсор или скалк-крикун.
    Sculk,
    /// Есть черепашьи яйца.
    TurtleEgg,
    /// Есть блоки, отпугивающие пиглинов или хоглинов.
    Repellent,
}

/// Маски секций по [`Mark`]; ноль — ещё не посчитано или блок сменился.
#[derive(Debug, Default)]
pub struct SectionMarks([std::sync::atomic::AtomicU64; 4], Packed, TickingCells);

/// Секции с тикающими клетками и сколько их там
/// ([`ChunkColumn::ticking_cells`]).
type TickingCells = std::sync::OnceLock<Box<[(u8, u16)]>>;

/// Сколько раз столбец пробовали уложить ([`ChunkColumn::pack`]); копия
/// лежит в других местах, поэтому начинает сначала.
#[derive(Debug, Default)]
struct Packed(u8);

impl SectionMarks {
    /// Маска посчитана. Секций в столбце с маской не больше 63.
    const KNOWN: u64 = 1 << 63;

    fn forget(&mut self) {
        for mark in &mut self.0 {
            *mark.get_mut() = 0;
        }
        self.2.take();
    }
}

impl Clone for SectionMarks {
    fn clone(&self) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
        let marks = self.0.each_ref().map(|m| AtomicU64::new(m.load(Relaxed)));
        Self(marks, Packed::default(), self.2.clone())
    }
}

const AIR: u32 = 0;

impl Section {
    /// Куча секции (индексы, палитры, кэш сети) для замера памяти.
    pub fn heap_bytes(&self) -> usize {
        let blocks = match &self.storage {
            Storage::Single(_) => 0,
            Storage::Paletted(p) => {
                let idx = match &p.idx {
                    Indices::Nibble(_) => 2048,
                    Indices::Narrow(_) => 4096,
                    Indices::Wide(_) => 8192,
                };
                idx + p.palette.capacity() * 4 + p.counts.capacity() * 2
            }
        };
        let biomes = match &self.biome {
            Biomes::Single(_) => 0,
            Biomes::Paletted(p) => 64 + p.palette().len() * 4 + p.data().len() * 8,
        };
        blocks + biomes
    }
}

impl ChunkColumn {
    /// Копия для расчёта света: секции и слои света без блок-сущностей,
    /// тиков и мобов. Секции и слои лежат за `Arc`, сами данные не копируются.
    pub fn light_snapshot(&self) -> Self {
        Self {
            sections: self.sections.clone(),
            sky_light: self.sky_light.clone(),
            block_light: self.block_light.clone(),
            global_block_bits: self.global_block_bits,
            global_biome_bits: self.global_biome_bits,
            has_skylight: self.has_skylight,
            block_entities: BTreeMap::new(),
            fluid_posts: Vec::new(),
            block_ticks: Vec::new(),
            saved_ticks: Vec::new(),
            saved_fluids: Vec::new(),
            entities: Vec::new(),
            skip_initial_mobs: self.skip_initial_mobs,
            marks: self.marks.clone(),
            surface: Surface::default(),
        }
    }

    /// Сколько проходов ждать, пока чужие ссылки на секции отпустят.
    const PACK_TRIES: u8 = 4;

    /// Столбец ещё не уложен.
    pub fn loose(&self) -> bool {
        self.marks.1.0 < Self::PACK_TRIES
    }

    /// Перекладывает секции и свет в свежие блоки памяти.
    ///
    /// Генерация раздаёт их вперемешку с временными данными десятка потоков:
    /// временное освобождалось, а страница оставалась занятой ради одной
    /// секции. Копии подряд занимают страницы целиком, старые уходят системе.
    pub fn pack(&mut self) {
        fn renew<T: Clone>(shared: &mut Arc<T>) -> bool {
            let own = Arc::strong_count(shared) == 1;
            if own {
                *shared = Arc::new(T::clone(shared));
            }
            own
        }
        let mut done = true;
        for section in &mut self.sections {
            if let Storage::Paletted(p) = &mut section.storage {
                done &= renew(p);
            }
            if let Biomes::Paletted(p) = &mut section.biome {
                done &= renew(p);
            }
        }
        for layer in self.sky_light.iter_mut().chain(&mut self.block_light) {
            if let light::LightLayer::Full(cells) = layer {
                done &= renew(cells);
            }
        }
        let tries = &mut self.marks.1.0;
        *tries = if done { Self::PACK_TRIES } else { *tries + 1 };
    }

    /// Сколько секций с палитрой до 2, 4, 16 состояний и длиннее.
    pub fn palette_sizes(&self) -> [usize; 4] {
        let mut out = [0; 4];
        for section in &self.sections {
            if let Storage::Paletted(p) = &section.storage {
                out[match p.palette.len() {
                    ..=2 => 0,
                    3..=4 => 1,
                    5..=16 => 2,
                    _ => 3,
                }] += 1;
            }
        }
        out
    }

    /// Куча столбца для замера памяти: секции, свет, блок-сущности (грубо).
    pub fn heap_bytes(&self) -> (usize, usize, usize) {
        let sections: usize = self.sections.iter().map(Section::heap_bytes).sum();
        let light = self
            .sky_light
            .iter()
            .chain(&self.block_light)
            .filter(|l| matches!(l, light::LightLayer::Full(_)))
            .count()
            * 2048;
        (sections, light, self.block_entities.len())
    }

    /// Плоский мир: слои снизу вверх `(состояние, толщина)`, начиная с `min_y`.
    pub fn flat(
        layers: &[(u32, usize)],
        sections: usize,
        biome: u32,
        global_block_bits: u32,
        global_biome_bits: u32,
        has_skylight: bool,
    ) -> Self {
        let mut column: Vec<u32> = layers
            .iter()
            .flat_map(|&(s, n)| std::iter::repeat_n(s, n))
            .collect();
        column.resize(sections * 16, AIR);
        let sections = (0..sections)
            .map(|i| {
                let base = i * 16;
                let state = column[base];
                if column[base..base + 16].iter().all(|&s| s == state) {
                    Section::filled(state, biome)
                } else {
                    Section::from_states(biome, |idx| column[base + idx / 256])
                }
            })
            .collect();
        let n = column.len() / 16;
        // До `light::relight_column` — небо всюду (как раньше), блочного нет.
        Self {
            sections,
            global_block_bits,
            global_biome_bits,
            has_skylight,
            sky_light: vec![LightLayer::Uniform(if has_skylight { 15 } else { 0 }); n],
            block_light: vec![LightLayer::Uniform(0); n],
            block_entities: BTreeMap::new(),
            fluid_posts: Vec::new(),
            block_ticks: Vec::new(),
            saved_ticks: Vec::new(),
            saved_fluids: Vec::new(),
            entities: Vec::new(),
            skip_initial_mobs: false,
            marks: SectionMarks::default(),
            surface: Surface::default(),
        }
    }

    /// То же, но с готовыми биомами секций снизу вверх ([`spread`]).
    pub fn from_blocks_with_biomes(
        states: &[u32],
        biomes: Vec<Biomes>,
        global_block_bits: u32,
        global_biome_bits: u32,
        has_skylight: bool,
    ) -> Self {
        let mut c = Self::from_blocks(
            states,
            0,
            global_block_bits,
            global_biome_bits,
            has_skylight,
        );
        for (section, biome) in c.sections.iter_mut().zip(biomes) {
            section.biome = biome;
        }
        c
    }

    /// Столбец из состояний длины `высота * 256`. Индекс `((y * 16 + z) * 16 + x)`,
    /// `y` от низа мира — тот же порядок, что у `Generator::fill`. Одинаковая
    /// секция сжимается. Свет до вызова `light::relight_column` — полное небо.
    pub fn from_blocks(
        states: &[u32],
        biome: u32,
        global_block_bits: u32,
        global_biome_bits: u32,
        has_skylight: bool,
    ) -> Self {
        assert!(
            !states.is_empty() && states.len().is_multiple_of(4096),
            "from_blocks: expected full sections, got {}",
            states.len()
        );
        let n = states.len() / 4096;
        let sections = states
            .chunks(4096)
            .map(|sec| {
                let state = sec[0];
                if sec.iter().all(|&s| s == state) {
                    Section::filled(state, biome)
                } else {
                    Section::from_blocks(sec.to_vec(), biome)
                }
            })
            .collect();
        Self {
            sections,
            global_block_bits,
            global_biome_bits,
            has_skylight,
            sky_light: vec![LightLayer::Uniform(if has_skylight { 15 } else { 0 }); n],
            block_light: vec![LightLayer::Uniform(0); n],
            block_entities: BTreeMap::new(),
            fluid_posts: Vec::new(),
            block_ticks: Vec::new(),
            saved_ticks: Vec::new(),
            saved_fluids: Vec::new(),
            entities: Vec::new(),
            skip_initial_mobs: false,
            marks: SectionMarks::default(),
            surface: Surface::default(),
        }
    }

    /// Состояние блока; `y` — от низа мира (0..height), `x`/`z` — 0..16.
    pub fn block(&self, x: usize, y: usize, z: usize) -> u32 {
        self.sections[y / 16].get(((y % 16) * 16 + z) * 16 + x)
    }

    /// Ставит блок, возвращает прежнее состояние.
    pub fn set_block(&mut self, x: usize, y: usize, z: usize, state: u32) -> u32 {
        let old = self.sections[y / 16].set(((y % 16) * 16 + z) * 16 + x, state);
        if old != state {
            self.marks.forget();
            if let Some(cells) = self.surface.0.get_mut() {
                *cells[z * 16 + x].get_mut() = 0;
            }
        }
        old
    }

    /// Секции со случайно тикающими клетками и число этих клеток.
    ///
    /// Запоминается до первой смены блока. По числу видно, попала ли выборка
    /// (`count` из 4096) в тикающий блок, без чтения самой секции: попадает
    /// одна из десятков. `ticks` обязан быть одним и тем же всё время работы.
    pub fn ticking_cells(&self, ticks: impl Fn(u32) -> bool) -> &[(u8, u16)] {
        self.marks.2.get_or_init(|| {
            let sections = self.sections.iter().enumerate();
            let counted = sections.map(|(i, s)| (i as u8, s.count_state(&ticks)));
            counted.filter(|&(_, n)| n > 0).collect()
        })
    }

    /// Номера секций, где есть состояние с признаком `mark`.
    ///
    /// Ответ запоминается до первой смены блока: тик спрашивает его у сотен
    /// столбцов, а обход палитр всех секций — это тысячи промахов кэша.
    /// `is` обязан быть одним и тем же для данного `mark` всё время работы.
    pub fn sections_with(
        &self,
        mark: Mark,
        is: impl Fn(u32) -> bool,
    ) -> impl Iterator<Item = usize> {
        use std::sync::atomic::Ordering::Relaxed;
        let slot = &self.marks.0[mark as usize];
        let mut mask = slot.load(Relaxed);
        let mut rest = Vec::new();
        if mask & SectionMarks::KNOWN == 0 {
            let found = (0..self.sections.len()).filter(|&i| self.sections[i].any_state(&is));
            if self.sections.len() < 64 {
                mask = found.fold(SectionMarks::KNOWN, |m, i| m | 1 << i);
                slot.store(mask, Relaxed);
            } else {
                // Мир выше 1008 блоков: маска не помещается, считаем каждый раз.
                rest = found.collect();
            }
        }
        mask &= !SectionMarks::KNOWN;
        std::iter::from_fn(move || {
            let i = (mask != 0).then(|| mask.trailing_zeros() as usize)?;
            mask &= mask - 1;
            Some(i)
        })
        .chain(rest)
    }

    /// Биом блока. `x`/`z` — 0..16, `y` — от низа мира. Возвращает прежний id.
    pub fn set_biome(&mut self, x: usize, y: usize, z: usize, biome: u32) -> u32 {
        let section = &mut self.sections[y / 16];
        let index = (y % 16 * 16 + z) * 16 + x;
        let old = section.biome.get(index);
        section.biome.set(index, biome);
        old
    }

    /// Биомы секций в том виде, в каком их ждёт пакет `chunks_biomes`.
    pub fn encode_biomes(&self) -> Vec<u8> {
        let mut data = Writer::new();
        for section in &self.sections {
            section.biome.write(&mut data, self.global_biome_bits);
        }
        data.buf
    }

    pub fn height(&self) -> usize {
        self.sections.len() * 16
    }

    /// Верхний не-воздушный блок столбца `(x, z)` (0..16), как `WORLD_SURFACE`.
    /// Ответ запоминается до смены блока в этом же столбце.
    pub fn top_surface(&self, x: usize, z: usize) -> Option<usize> {
        use std::sync::atomic::{AtomicU16, Ordering::Relaxed};
        let cells = self
            .surface
            .0
            .get_or_init(|| Box::new([const { AtomicU16::new(0) }; 256]));
        let cell = &cells[z * 16 + x];
        match cell.load(Relaxed) {
            0 => {
                let top = self.find_surface(x, z);
                cell.store(top.map_or(1, |y| y as u16 + 2), Relaxed);
                top
            }
            1 => None,
            y => Some(usize::from(y) - 2),
        }
    }

    /// Подсказка кэшу перед [`Self::top_surface`].
    pub fn prefetch_surface(&self, x: usize, z: usize) {
        if let Some(cells) = self.surface.0.get() {
            prefetch(&cells[z * 16 + x]);
        }
    }

    /// Однородные секции пропускаются, у палитровых ищется только этот столбец.
    fn find_surface(&self, x: usize, z: usize) -> Option<usize> {
        for (si, section) in self.sections.iter().enumerate().rev() {
            match &section.storage {
                Storage::Single(state) => {
                    if height_bits(*state) & 1 != 0 {
                        return Some(si * 16 + 15);
                    }
                }
                Storage::Paletted(_) => {
                    for ly in (0..16).rev() {
                        if height_bits(section.get(ly * 256 + z * 16 + x)) & 1 != 0 {
                            return Some(si * 16 + ly);
                        }
                    }
                }
            }
        }
        None
    }

    /// Высота столбца: y верхнего непустого блока - min_y + 1 (0 — пустой).
    /// Целиком пустая секция пропускается, целиком занятая закрывает все ещё
    /// пустые столбцы. Ноль в результате значит «блок не найден», найденная
    /// высота всегда ≥ 1.
    fn heightmap(&self) -> Vec<u32> {
        let [surface] = self.classified_heightmaps([vec![0; 256]], |_| 1);
        surface
    }

    /// Три клиентские карты: поверхность, движение, движение без листвы.
    /// Без таблицы классов лист считается землёй, и миникарта рисует пещеру.
    pub fn client_heightmaps(&self) -> [Vec<u32>; 3] {
        if let Some(class) = HEIGHT_CLASS.get() {
            return self
                .classified_heightmaps([vec![0; 256], vec![0; 256], vec![0; 256]], |state| {
                    class.get(state as usize).copied().unwrap_or(0)
                });
        }
        let hm = self.heightmap();
        [hm.clone(), hm.clone(), hm]
    }

    /// Четыре карты высот для NBT при сохранении: `WORLD_SURFACE`,
    /// `OCEAN_FLOOR`, `MOTION_BLOCKING`, `MOTION_BLOCKING_NO_LEAVES`.
    ///
    /// Клиенту уходят только три (без `OCEAN_FLOOR`), но в файле нужны все
    /// четыре: их читают BlueMap, редакторы карт и ванильные инструменты.
    /// Без этого раздела BlueMap не рисует чанк вообще — проверено на мире,
    /// где его не было ни у одного из 1303 чанков, и карта оставалась пустой.
    ///
    /// `OCEAN_FLOOR` — отдельный класс: в нём нет ни воды, ни листвы, поэтому
    /// бит со значением 8 в таблице (`set_height_classes`) отвечает за него.
    pub fn heightmaps_for_save(&self) -> [Vec<u32>; 4] {
        let Some(class) = HEIGHT_CLASS.get() else {
            let surface = self.heightmap();
            return [surface.clone(), surface.clone(), surface.clone(), surface];
        };
        // Классы расположены по битам таблицы, порядок полей NBT другой.
        let [surface, blocking, no_leaves, ocean] = self
            .classified_heightmaps(std::array::from_fn(|_| vec![0; 256]), |state| {
                class.get(state as usize).copied().unwrap_or(0)
            });
        [surface, ocean, blocking, no_leaves]
    }

    fn classified_heightmaps<const N: usize>(
        &self,
        mut out: [Vec<u32>; N],
        class_of: impl Fn(u32) -> u8,
    ) -> [Vec<u32>; N] {
        fn scan_section<const N: usize>(
            si: usize,
            out: &mut [Vec<u32>; N],
            pending: &mut [usize; N],
            bits_at: impl Fn(usize) -> u8,
        ) {
            for local_y in (0..16).rev() {
                if pending.iter().all(|&n| n == 0) {
                    break;
                }
                let base = local_y * 256;
                let h = (si * 16 + local_y + 1) as u32;
                // Индекс xz адресует все карты и секцию.
                #[allow(clippy::needless_range_loop)]
                for xz in 0..256 {
                    let bits = bits_at(base + xz);
                    if bits == 0 {
                        continue;
                    }
                    for kind in 0..N {
                        if bits & (1 << kind) == 0 || out[kind][xz] != 0 {
                            continue;
                        }
                        out[kind][xz] = h;
                        pending[kind] -= 1;
                    }
                }
            }
        }
        let mut pending = [256usize; N];
        let bits_of = |state: u32| if state == AIR { 0 } else { class_of(state) };
        for si in (0..self.sections.len()).rev() {
            if pending.iter().all(|&n| n == 0) {
                break;
            }
            let section = &self.sections[si];
            if let Some(state) = section.uniform_state() {
                let bits = bits_of(state);
                if bits == 0 {
                    continue;
                }
                let h = (si * 16 + 16) as u32;
                for kind in 0..N {
                    if bits & (1 << kind) == 0 {
                        continue;
                    }
                    for hgt in &mut out[kind] {
                        if *hgt == 0 {
                            *hgt = h;
                            pending[kind] -= 1;
                        }
                    }
                }
                continue;
            }
            if section.non_air() == 0 {
                continue;
            }
            let Storage::Paletted(p) = &section.storage else {
                unreachable!()
            };
            let classes: Vec<u8> = p.palette.iter().map(|&state| bits_of(state)).collect();
            match &p.idx {
                Indices::Nibble(a) => scan_section(si, &mut out, &mut pending, |i| {
                    classes[((a[i >> 1] >> ((i & 1) << 2)) & 0xf) as usize]
                }),
                Indices::Narrow(a) => {
                    scan_section(si, &mut out, &mut pending, |i| classes[a[i] as usize])
                }
                Indices::Wide(a) => {
                    scan_section(si, &mut out, &mut pending, |i| classes[a[i] as usize])
                }
            }
        }
        out
    }

    /// Тело `level_chunk_with_light` после координат: ChunkData + LightData.
    pub fn encode_body(&self) -> Vec<u8> {
        let mut w = Writer::new();
        // Heightmaps: map<VarInt тип, long[]>; клиенту нужны типы с Usage.CLIENT.
        // Листва входит только в WORLD_SURFACE. Иначе миникарта считает игрока
        // под землёй и рисует пещеру по нулевому блочному свету.
        let bits = bits_for(self.height() + 1);
        const KINDS: [i32; 3] = [1, 4, 5];
        w.var_int(3);
        for (kind, hm) in KINDS.into_iter().zip(self.client_heightmaps()) {
            let packed = pack(&hm, bits);
            w.var_int(kind).var_int(packed.len() as i32);
            for l in packed {
                w.buf.extend_from_slice(&l.to_be_bytes());
            }
        }

        // Секции: short блоков, short жидкостей (26.x), блоки, биомы.
        let mut data = Writer::new();
        data.buf
            .reserve(self.sections.len().saturating_mul(2048 + 64));
        for s in &self.sections {
            data.u16(s.non_air() as u16).u16(s.fluids());
            // Кодируется каждый раз, без кэша в секции: кэш держал копию
            // 2–4 КиБ на секцию у каждого столбца в памяти (треть столбца),
            // а при подгрузке кадр собирается один раз и сам кэшируется.
            write_block_container(&mut data, s, self.global_block_bits);
            s.biome.write(&mut data, self.global_biome_bits);
        }
        w.byte_array(&data.buf);
        // Блок-сущности: упакованные x/z, y, тип и NBT.
        // Сундуку клиенту данные не нужны. Костру нужны `Items`, иначе еда не видна.
        let types = BLOCK_ENTITY_TYPES.get();
        let known: Vec<(&BlockEntity, i32, [i32; 3])> = self
            .block_entities
            .iter()
            .filter_map(|(pos, be)| Some((be, *types?.get(&be.id)?, *pos)))
            .collect();
        w.var_int(known.len() as i32);
        for (be, kind, [x, y, z]) in known {
            w.u8(((x & 15) << 4 | (z & 15)) as u8)
                .u16(y as i16 as u16)
                .var_int(kind);
            match update_tag(be) {
                Some(tag) => w.buf.extend(nbt::write_network(&tag)),
                None => {
                    w.u8(10).u8(0);
                }
            }
        }

        self.write_light_data(&mut w);
        w.buf
    }

    fn write_light_data(&self, w: &mut Writer) {
        let sky_above = LightLayer::Uniform(15);
        let dark = LightLayer::Uniform(0);
        let sky = if self.has_skylight {
            PacketLight::new(&self.sky_light, &sky_above)
        } else {
            PacketLight {
                present: Vec::new(),
                empty: bit_set(self.sky_light.len() + 2),
                lit: Vec::new(),
            }
        };
        let block = PacketLight::new(&self.block_light, &dark);
        // В 26.3 BitSet кодируется как byte array (BitSet::toByteArray).
        for mask in [&sky.present, &block.present, &sky.empty, &block.empty] {
            w.byte_array(mask);
        }
        const LAYER_BYTES: i32 = 2048;
        let sky_count = sky.lit.len() as i32;
        let block_count = block.lit.len() as i32;
        w.buf.reserve_exact(
            (sky.lit.len() + block.lit.len()) * (var_int_len(LAYER_BYTES) + LAYER_BYTES as usize)
                + var_int_len(sky_count)
                + var_int_len(block_count),
        );
        for lit in [sky.lit, block.lit] {
            w.var_int(lit.len() as i32);
            for l in lit {
                w.var_int(LAYER_BYTES);
                l.write_bytes(&mut w.buf);
            }
        }
    }
}

struct PacketLight<'a> {
    present: Vec<u8>,
    empty: Vec<u8>,
    lit: Vec<&'a LightLayer>,
}

impl<'a> PacketLight<'a> {
    fn new(layers: &'a [LightLayer], above: &'a LightLayer) -> Self {
        // Бит 0 — тёмная секция под миром, последний бит — секция над миром.
        let bytes = (layers.len() + 2).div_ceil(8);
        let mut present = vec![0; bytes];
        let mut empty = vec![0; bytes];
        let mut lit = Vec::new();
        empty[0] = 1;
        for (i, layer) in (1..).zip(layers.iter().chain(std::iter::once(above))) {
            let mask = if layer.is_zero() {
                &mut empty
            } else {
                lit.push(layer);
                &mut present
            };
            mask[i / 8] |= 1 << (i % 8);
        }
        for mask in [&mut present, &mut empty] {
            // BitSet::toByteArray без хвостовых нулей.
            while mask.last() == Some(&0) {
                mask.pop();
            }
        }
        Self {
            present,
            empty,
            lit,
        }
    }
}

/// `java.util.BitSet::toByteArray` для битов `0..n`: little-endian, без хвостовых нулей.
fn bit_set(n: usize) -> Vec<u8> {
    (0..n.div_ceil(8))
        .map(|i| match n - i * 8 {
            8.. => 0xff,
            bits => (1u8 << bits) - 1,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chunkwake_protocol::{Reader, Writer};

    #[test]
    fn bits_and_packing() {
        assert_eq!(bits_for(1), 0);
        assert_eq!(bits_for(2), 1);
        assert_eq!(bits_for(4), 2);
        assert_eq!(bits_for(5), 3);
        assert_eq!(bits_for(385), 9);
        // 9 бит: 7 значений на long, без переноса через границу.
        let packed = pack(&[1; 8], 9);
        assert_eq!(packed.len(), 2);
        assert_eq!(packed[1], 1);
        assert_eq!(bit_set(26), [0xff, 0xff, 0xff, 0x03]);
        assert_eq!(bit_set(16), [0xff, 0xff]);
    }

    #[test]
    fn packet_light_without_sky_keeps_block_arrays_in_mask_order() {
        let mut column = ChunkColumn::flat(&[], 8, 7, 15, 7, false);
        column.sky_light[0] = LightLayer::Uniform(15);
        column.block_light[0] = LightLayer::Uniform(2);
        column.block_light[7] = LightLayer::Uniform(5);

        let mut w = Writer::new();
        column.write_light_data(&mut w);
        let mut r = Reader::new(&w.buf);
        for expected in [&[][..], &[0x02, 0x01], &[0xff, 0x03], &[0xfd, 0x02]] {
            let len = r.var_int().unwrap() as usize;
            assert_eq!(r.bytes(len).unwrap(), expected);
        }
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 2);
        for expected in [0x22, 0x55] {
            assert_eq!(r.var_int().unwrap(), 2048);
            assert_eq!(r.bytes(2048).unwrap(), &[expected; 2048]);
        }
        assert!(r.remaining().is_empty());
    }

    #[test]
    fn from_blocks_follows_fill_order_and_blocks_sky() {
        // Одна секция. Камень (1) в (x=1, y=3, z=2), остальное воздух.
        let mut states = vec![0u32; 4096];
        states[((3 * 16 + 2) * 16 + 1) as usize] = 1;
        let mut c = ChunkColumn::from_blocks(&states, 7, 4, 2, true);
        assert_eq!(c.block(1, 3, 2), 1);
        assert_eq!(c.block(0, 0, 0), 0);
        assert_eq!(c.sections[0].biome, Biomes::Single(7));
        assert!(!c.sections[0].is_uniform());
        let air = ChunkColumn::from_blocks(&[0; 4096], 7, 4, 2, true);
        assert!(air.sections[0].is_uniform());
        // 0 — воздух, небо проходит; 1 — камень, небо стоит.
        let table = light::LightTable::new([(0, 1, true), (0, 15, false)]);
        light::relight_column(&mut c, &table);
        let at = |x: i32, y: i32, z: i32| {
            c.light(light::Kind::Sky)[0].get(((((y & 15) << 8) | (z << 4) | x) as usize) & 4095)
        };
        assert_eq!(at(1, 4, 2), 15);
        assert_eq!(at(1, 3, 2), 0);
        assert_eq!(at(0, 0, 0), 15);
    }

    #[test]
    fn mixed_biomes_survive_network_and_anvil() {
        let mut biomes = vec![Biomes::Single(1); 24];
        // Третья секция (y 32..47), блок (x=1, z=2, y=3) — пустыня.
        biomes[2].set((3 * 16 + 2) * 16 + 1, 9);
        let states = vec![0u32; 24 * 4096];
        let c = ChunkColumn::from_blocks_with_biomes(&states, biomes, 15, 7, true);
        assert_eq!(c.sections[0].biome, Biomes::Single(1));
        assert_eq!(c.sections[2].biome_at(1, 3, 2), 9);
        assert_eq!(c.sections[2].biome_at(0, 0, 0), 1);
        // Сеть: в теле чанка у третьей секции палитра из двух биомов.
        let body = c.encode_body();
        let mut r = Reader::new(&body);
        let maps = r.var_int().unwrap();
        for _ in 0..maps {
            r.var_int().unwrap();
            let n = r.var_int().unwrap() as usize;
            r.bytes(n * 8).unwrap();
        }
        let len = r.var_int().unwrap() as usize;
        let data = r.bytes(len).unwrap().to_vec();
        let mut d = Reader::new(&data);
        for _ in 0..2 {
            d.u16().unwrap();
            d.u16().unwrap();
            skip_block_container(&mut d);
            skip_biome_container(&mut d);
        }
        d.u16().unwrap();
        d.u16().unwrap();
        skip_block_container(&mut d);
        // Третья секция: палитра 1|9 и 64 записи.
        assert_eq!(d.u8().unwrap(), 1, "one bit per biome cell");
        assert_eq!(d.var_int().unwrap(), 2);
        assert_eq!(d.var_int().unwrap(), 1);
        assert_eq!(d.var_int().unwrap(), 9);
    }

    /// Пропуск контейнера блоков секции (4..8 бит, палитра или глобальная).
    fn skip_block_container(r: &mut Reader<'_>) {
        let bits = r.u8().unwrap();
        if bits == 0 {
            r.var_int().unwrap();
            return;
        }
        if bits <= 8 {
            let n = r.var_int().unwrap() as usize;
            for _ in 0..n {
                r.var_int().unwrap();
            }
            let longs = 4096usize.div_ceil(64 / bits as usize);
            r.bytes(longs * 8).unwrap();
        } else {
            let longs = 4096usize.div_ceil(64 / bits as usize);
            r.bytes(longs * 8).unwrap();
        }
    }

    fn skip_biome_container(r: &mut Reader<'_>) {
        let bits = r.u8().unwrap();
        if bits == 0 {
            r.var_int().unwrap();
            return;
        }
        if bits <= 8 {
            let n = r.var_int().unwrap() as usize;
            for _ in 0..n {
                r.var_int().unwrap();
            }
        }
        let longs = 64usize.div_ceil(64 / bits as usize);
        r.bytes(longs * 8).unwrap();
    }

    #[test]
    fn flat_chunk_layout() {
        // bedrock, 2×dirt, grass; 24 секции (overworld).
        let c = ChunkColumn::flat(&[(88, 1), (10, 2), (9, 1)], 24, 7, 15, 7, true);
        assert_eq!(c.heightmap()[0], 4);
        let body = c.encode_body();
        let mut r = Reader::new(&body);

        assert_eq!(r.var_int().unwrap(), 3, "heightmaps");
        for _ in 0..3 {
            r.var_int().unwrap();
            let n = r.var_int().unwrap() as usize;
            assert_eq!(n, 256usize.div_ceil(7));
            r.bytes(n * 8).unwrap();
        }
        let len = r.var_int().unwrap() as usize;
        let mut s = Reader::new(r.bytes(len).unwrap());
        // Нижняя секция: 4 слоя → косвенная палитра на 4 бита.
        assert_eq!(s.u16().unwrap(), 4 * 256);
        assert_eq!(s.u16().unwrap(), 0);
        assert_eq!(s.u8().unwrap(), 4);
        assert_eq!(s.var_int().unwrap(), 4); // bedrock, dirt, grass, air
        for _ in 0..4 {
            s.var_int().unwrap();
        }
        s.bytes(256 * 8).unwrap(); // 4096 значений × 4 бита
        assert_eq!((s.u8().unwrap(), s.var_int().unwrap()), (0, 7), "biome");
        // Остальные 23 секции — один воздух.
        for _ in 1..24 {
            assert_eq!(s.u16().unwrap(), 0);
            s.u16().unwrap();
            assert_eq!((s.u8().unwrap(), s.var_int().unwrap()), (0, 0));
            assert_eq!((s.u8().unwrap(), s.var_int().unwrap()), (0, 7));
        }
        assert!(s.remaining().is_empty());
        assert_eq!(r.var_int().unwrap(), 0, "block entities");
        // Небо в секциях 0..=24 (бит 0 — под миром, тёмная), блочного света нет.
        for expect in [
            &[0xfe, 0xff, 0xff, 0x03][..],
            &[],
            &[0x01],
            &[0xff, 0xff, 0xff, 0x03],
        ] {
            let n = r.var_int().unwrap() as usize;
            assert_eq!(r.bytes(n).unwrap(), expect, "light mask");
        }
        assert_eq!(r.var_int().unwrap(), 25, "sky arrays");
        for _ in 0..25 {
            assert_eq!(r.var_int().unwrap(), 2048);
            r.bytes(2048).unwrap();
        }
        assert_eq!(r.var_int().unwrap(), 0, "block light arrays");
        assert!(r.remaining().is_empty());
    }

    /// Старый кодировщик: эталон байтов, с которым сверяется путь без массива на 4096.
    fn legacy_container(w: &mut Writer, values: &[u32], min_bits: u32, global_bits: u32) {
        let mut palette: Vec<u32> = Vec::new();
        for &v in values {
            if !palette.contains(&v) {
                palette.push(v);
                if palette.len() > 256 {
                    break;
                }
            }
        }
        if palette.len() == 1 {
            w.u8(0).var_int(palette[0] as i32);
            return;
        }
        let indirect_bits = bits_for(palette.len()).max(min_bits);
        let data = if palette.len() <= 256 && indirect_bits <= 8 {
            w.u8(indirect_bits as u8).var_int(palette.len() as i32);
            for &p in &palette {
                w.var_int(p as i32);
            }
            let idx: Vec<u32> = values
                .iter()
                .map(|v| palette.iter().position(|p| p == v).unwrap() as u32)
                .collect();
            pack(&idx, indirect_bits)
        } else {
            w.u8(global_bits as u8);
            pack(values, global_bits)
        };
        for l in data {
            w.buf.extend_from_slice(&l.to_be_bytes());
        }
    }

    fn section_bytes(body: &[u8]) -> Vec<u8> {
        let mut r = Reader::new(body);
        let maps = r.var_int().unwrap();
        for _ in 0..maps {
            r.var_int().unwrap();
            let n = r.var_int().unwrap() as usize;
            r.bytes(n * 8).unwrap();
        }
        let len = r.var_int().unwrap() as usize;
        r.bytes(len).unwrap().to_vec()
    }

    fn legacy_sections(c: &ChunkColumn) -> Vec<u8> {
        let mut w = Writer::new();
        for s in &c.sections {
            w.u16(s.non_air() as u16).u16(0);
            legacy_container(&mut w, &s.blocks(), 4, c.global_block_bits);
            legacy_container(&mut w, &s.biome.cells(), 1, c.global_biome_bits);
        }
        w.buf
    }

    fn assert_sections_match(c: &ChunkColumn) {
        assert_eq!(section_bytes(&c.encode_body()), legacy_sections(c));
    }

    #[test]
    fn containers_match_expanded_scan() {
        assert_sections_match(&ChunkColumn::flat(
            &[(88, 1), (10, 2), (9, 1)],
            24,
            7,
            15,
            7,
            true,
        ));

        // Слот состояния 1 обнуляется и занимается заново: внутренний порядок
        // палитры (0, 1, 2, 3) не совпадает с первым появлением (3, 2, 1, 0).
        let mut reused = ChunkColumn::flat(&[], 1, 7, 15, 6, false);
        reused.set_block(0, 0, 0, 1);
        reused.set_block(1, 0, 0, 2);
        reused.set_block(0, 0, 0, 3);
        reused.set_block(2, 0, 0, 1);
        assert_sections_match(&reused);

        // Ровно 256 состояний — ещё косвенная палитра на 8 бит.
        let mut indirect = ChunkColumn::flat(&[], 1, 3, 15, 6, false);
        for i in 0..255 {
            indirect.set_block(i % 16, 0, i / 16, (i + 1) as u32);
        }
        assert_sections_match(&indirect);

        // 257 состояний — прямая палитра, в long'ах сами id.
        let mut direct = ChunkColumn::flat(&[], 1, 3, 9, 6, false);
        for i in 0..256 {
            direct.set_block(i % 16, 0, i / 16, (i + 1) as u32);
        }
        assert_sections_match(&direct);
    }

    /// Старый поклеточный проход: эталон тех же 256 высот.
    fn legacy_heightmap(c: &ChunkColumn) -> Vec<u32> {
        (0..256)
            .map(|xz| {
                (0..c.height())
                    .rev()
                    .find(|&y| c.sections[y / 16].get((y % 16) * 256 + xz) != AIR)
                    .map_or(0, |y| y as u32 + 1)
            })
            .collect()
    }

    #[test]
    fn heightmap_skips_uniform_sections() {
        let flat = ChunkColumn::flat(&[(88, 1), (10, 2), (9, 1)], 24, 7, 15, 7, true);
        let hm = flat.heightmap();
        assert_eq!(hm, legacy_heightmap(&flat));
        assert!(hm.iter().all(|&h| h == 4));

        // Верхняя секция смешанная, нижняя целиком камень.
        // Уже найденная высота не затирается высотой сплошной секции.
        let mut c = ChunkColumn::flat(&[(1, 16)], 2, 0, 4, 1, false);
        c.set_block(0, 16, 0, 2);
        c.set_block(1, 31, 0, 2);
        let hm = c.heightmap();
        assert_eq!(hm, legacy_heightmap(&c));
        assert_eq!(hm[0], 17);
        assert_eq!(hm[1], 32);
        assert_eq!(hm[2], 16);

        let mut mixed = ChunkColumn::flat(&[], 2, 0, 4, 1, false);
        mixed.set_block(3, 5, 4, 9);
        mixed.set_block(3, 20, 4, 9);
        let hm = mixed.heightmap();
        assert_eq!(hm, legacy_heightmap(&mixed));
        assert_eq!(hm[4 * 16 + 3], 21);
        assert_eq!(hm[0], 0);
    }

    #[test]
    fn classified_heightmaps_distinguish_leaves_water_and_ground() {
        let mut c = ChunkColumn::flat(&[(1, 4)], 2, 0, 4, 1, false);
        c.set_block(0, 10, 0, 2);
        c.set_block(0, 7, 0, 3);
        let [surface, blocking, no_leaves, ocean] =
            c.classified_heightmaps(std::array::from_fn(|_| vec![0; 256]), |state| match state {
                1 => 0b111 | OCEAN_FLOOR,
                2 => 0b001,
                3 => 0b111,
                _ => 0,
            });
        assert_eq!(surface[0], 11, "листва входит в поверхность");
        assert_eq!(blocking[0], 8, "вода входит в карту движения");
        assert_eq!(no_leaves[0], 8);
        assert_eq!(ocean[0], 4, "дно находит камень под водой");
        assert_eq!(surface[1], 4);
    }

    /// Запомненные ответы столбца не переживают смену блока и копию.
    #[test]
    fn column_answers_follow_block_changes() {
        let mut c = ChunkColumn::from_blocks(&[0; 24 * 4096], 0, 15, 7, true);
        let marked = |c: &ChunkColumn| {
            let is = |s| s == 7;
            c.sections_with(Mark::Sculk, is).collect::<Vec<_>>()
        };
        assert_eq!((marked(&c), c.top_surface(3, 5)), (vec![], None));
        c.set_block(3, 100, 5, 7);
        c.set_block(4, 200, 5, 7);
        assert_eq!((marked(&c), c.top_surface(3, 5)), (vec![6, 12], Some(100)));
        assert_eq!(
            (c.top_surface(4, 5), c.top_surface(5, 3)),
            (Some(200), None)
        );
        let copy = c.clone();
        c.set_block(3, 100, 5, 0);
        assert_eq!((marked(&c), c.top_surface(3, 5)), (vec![12], None));
        assert_eq!(
            (marked(&copy), copy.top_surface(3, 5)),
            (vec![6, 12], Some(100))
        );
        // Мир выше 63 секций отвечает так же, просто без запоминания.
        let mut tall = ChunkColumn::from_blocks(&vec![0; 254 * 4096], 0, 15, 7, true);
        tall.set_block(0, 4063, 0, 7);
        assert_eq!(
            (marked(&tall), tall.top_surface(0, 0)),
            (vec![253], Some(4063))
        );
    }

    #[test]
    fn sample_matches_get() {
        // Все три ширины индексов и однородная секция: `sample` обязан дать
        // ровно те клетки и состояния, что `get` на тех же номерах.
        for kinds in [1u32, 5, 40, 600] {
            let blocks: Vec<u32> = (0..4096u32).map(|i| (i * 7919) % kinds).collect();
            let section = Section::from_blocks(blocks.clone(), 0);
            let ticks = |s: u32| s % 3 == 1;
            let cells: Vec<usize> = (0..5000usize).map(|k| (k * 2654435761) % 4096).collect();
            let mut next = cells.iter().copied();
            let mut got = Vec::new();
            section.sample(
                cells.len(),
                ticks,
                || next.next().unwrap(),
                |i, s| got.push((i, s)),
            );
            let want: Vec<(usize, u32)> = cells
                .iter()
                .map(|&i| (i, section.get(i)))
                .filter(|&(_, s)| ticks(s))
                .collect();
            assert_eq!(got, want, "kinds {kinds}");
        }
    }

    #[test]
    fn sample_small_draws_matches_get() {
        // При малом числе выборок маска по палитре не строится — сверяем
        // ветку «ticks на клетку» для нибблов, байтов и широких индексов.
        for kinds in [2u32, 5, 40, 600] {
            let blocks: Vec<u32> = (0..4096u32).map(|i| (i * 7919) % kinds).collect();
            let section = Section::from_blocks(blocks, 0);
            let ticks = |s: u32| s % 3 == 1;
            let cells = [0usize, 1, 137, 2048, 4095];
            let mut next = cells.iter().copied();
            let mut got = Vec::new();
            section.sample(
                cells.len(),
                ticks,
                || next.next().unwrap(),
                |i, s| got.push((i, s)),
            );
            let want: Vec<(usize, u32)> = cells
                .iter()
                .map(|&i| (i, section.get(i)))
                .filter(|&(_, s)| ticks(s))
                .collect();
            assert_eq!(got, want, "kinds {kinds}");
        }
    }

    /// Жребий по числу тикающих клеток даёт то же распределение, что чтение
    /// случайной клетки: каждая тикающая попадается одинаково часто.
    #[test]
    fn ticking_cells_and_pick_state_are_uniform() {
        let mut c = ChunkColumn::from_blocks(&[0; 24 * 4096], 0, 15, 7, true);
        let ticks = |s: u32| s == 7 || s == 9;
        assert!(c.ticking_cells(ticks).is_empty());
        for x in 0..5 {
            c.set_block(x, 100, 3, 7);
        }
        for i in 0..40 {
            c.set_block(i % 16, 200 + i / 16, 0, 9);
        }
        c.set_block(9, 100, 3, 1);
        assert_eq!(c.ticking_cells(ticks), [(6, 5), (12, 40)]);
        c.set_block(0, 100, 3, 0);
        assert_eq!(c.ticking_cells(ticks), [(6, 4), (12, 40)]);
        let mut seed = 1u64;
        let mut cell = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 40) as usize & 4095
        };
        for (sy, count) in [(6usize, 4u16), (12, 40)] {
            let section = &c.sections[sy];
            let mut hits = std::collections::HashMap::new();
            for _ in 0..usize::from(count) * 1000 {
                let (i, state) = section.pick_state(count, ticks, &mut cell).unwrap();
                assert_eq!(section.get(i), state);
                assert!(ticks(state));
                *hits.entry(i).or_insert(0u32) += 1;
            }
            assert_eq!(hits.len(), usize::from(count), "попались все клетки");
            assert!(hits.values().all(|n| (800..1200).contains(n)), "{hits:?}");
        }
        assert_eq!(c.sections[0].pick_state(0, ticks, &mut cell), None);
    }

    #[test]
    fn fluids_count_matches_cells_for_all_index_widths() {
        let mut table = vec![false; 700];
        for state in (2..700).step_by(7) {
            table[state] = true;
        }
        let uniform = Section::filled(9, 0);
        assert_eq!(uniform.fluids_with(&table), 4096);
        assert_eq!(Section::filled(AIR, 0).fluids_with(&table), 0);
        for kinds in [5u32, 40, 600] {
            let blocks: Vec<u32> = (0..4096u32).map(|i| (i * 7919) % kinds).collect();
            let mut section = Section::from_blocks(blocks.clone(), 0);
            let want = blocks
                .iter()
                .filter(|&&s| table.get(s as usize).copied().unwrap_or(false))
                .count() as u16;
            assert_eq!(section.fluids_with(&table), want, "kinds {kinds}");
            // После записи счётчики палитры обязаны остаться согласованными.
            section.set(17, 2);
            section.set(18, AIR);
            let mut changed = blocks;
            changed[17] = 2;
            changed[18] = AIR;
            let want = changed
                .iter()
                .filter(|&&s| table.get(s as usize).copied().unwrap_or(false))
                .count() as u16;
            assert_eq!(section.fluids_with(&table), want, "kinds {kinds} set");
        }
    }

    #[test]
    fn from_states_matches_sets() {
        let stepwise = |blocks: &[u32]| {
            let mut s = Section::filled(blocks[0], 7);
            for (i, &b) in blocks.iter().enumerate() {
                s.set(i, b);
            }
            s
        };
        let mut blocks = vec![0u32; 4096];
        blocks[0] = 3;
        blocks[1] = 2;
        blocks[2] = 1;
        blocks[100] = 3;
        let built = Section::from_blocks(blocks.clone(), 7);
        let step = stepwise(&blocks);
        assert_eq!(built, step);
        assert_eq!(built.non_air(), step.non_air());

        for (i, block) in blocks.iter_mut().take(300).enumerate() {
            *block = (i + 1) as u32;
        }
        let built = Section::from_blocks(blocks.clone(), 7);
        let step = stepwise(&blocks);
        assert_eq!(built, step);
        assert_eq!(built.non_air(), step.non_air());
    }

    #[test]
    fn nibble_grows_without_changing_states_or_palette_order() {
        let blocks: Vec<u32> = (0..4096).map(|i| (i % 16) as u32).collect();
        let mut section = Section::from_blocks(blocks.clone(), 0);
        assert!(
            matches!(&section.storage, Storage::Paletted(p) if matches!(&p.idx, Indices::Nibble(_)))
        );
        assert_eq!(section.blocks(), blocks);
        assert!(section.heap_bytes() >= 2048);
        section.set(1, 16);
        assert!(
            matches!(&section.storage, Storage::Paletted(p) if matches!(&p.idx, Indices::Narrow(_)))
        );
        for state in 17..257 {
            section.set(state as usize, state);
        }
        assert!(
            matches!(&section.storage, Storage::Paletted(p) if matches!(&p.idx, Indices::Wide(_)))
        );
        let mut scanned = Vec::new();
        section.for_each(|state| scanned.push(state));
        assert_eq!(scanned, section.blocks());
        let Storage::Paletted(p) = &section.storage else {
            unreachable!();
        };
        let (palette, rank) = p.first_seen_palette();
        let indices: Vec<_> = scanned
            .iter()
            .map(|state| palette.iter().position(|v| v == state).unwrap() as u32)
            .collect();
        let bits = bits_for(palette.len());
        let mut packed = Vec::new();
        p.idx.emit_remapped(&rank, bits, |long| packed.push(long));
        assert_eq!(packed, pack(&indices, bits));
    }
}

#[cfg(test)]
mod edit_tests {
    use super::*;

    #[test]
    fn set_and_compact() {
        let mut c = ChunkColumn::flat(&[(88, 1), (10, 2), (9, 1)], 24, 7, 15, 7, true);
        assert_eq!(
            c.sections[1],
            Section::filled(AIR, 7),
            "пустая секция однородна"
        );
        assert_eq!(c.block(3, 3, 5), 9);
        assert_eq!(c.set_block(3, 3, 5, AIR), 9);
        assert_eq!(c.block(3, 3, 5), AIR);
        assert_eq!(c.set_block(0, 20, 0, 1), AIR);
        assert!(!c.sections[1].is_uniform());
        c.set_block(0, 20, 0, AIR);
        assert!(c.sections[1].is_uniform(), "снова однородна");
        // Клон делит блоки; запись в копию не трогает оригинал.
        c.set_block(0, 20, 0, 1);
        let before = c.clone();
        c.set_block(1, 20, 0, 1);
        assert_eq!(before.block(1, 20, 0), AIR);
        assert_eq!(c.block(1, 20, 0), 1);
    }
}
