//! Мир глазами бота: блоки из пакетов чанков и их свойства для движения.

use chunkwake_data::world::{BlockPhysics, Blocks, load_physics, load_sturdy};
use chunkwake_mechanics::environment::suffocates;
use chunkwake_mechanics::fluids::{Fluid, Kind, state_fluid};
use chunkwake_mechanics::placement::Placement;
use chunkwake_mechanics::tags::load_registry_tags;
use chunkwake_protocol::Reader;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// Блоки, которые обходятся с игроком по-своему.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Special {
    #[default]
    None,
    Web,
    Berries,
    PowderSnow,
    Honey,
    Slime,
    Scaffolding,
    BubbleUp,
    BubbleDown,
}

/// Что движению нужно знать о состоянии блока.
#[derive(Clone, Copy, Debug, Default)]
pub struct Facts {
    pub special: Special,
    pub fluid: Option<Fluid>,
    pub climbable: bool,
    /// Забор, стена или калитка: выше своей клетки.
    pub tall: bool,
    /// `Block.getBounceRestitution`.
    pub bounce: f32,
    pub suppresses_bounce: bool,
    pub suffocating: bool,
    /// `#blocks_fluid_flow`.
    pub stops_flow: bool,
    /// `isFaceSturdy` по битам низ, верх, север, юг, запад, восток.
    pub sturdy: u8,
    ice: bool,
}

/// Свойства всех состояний: одни на всех ботов.
pub struct BlockBook {
    pub physics: BlockPhysics,
    pub placement: Placement,
    facts: Vec<Facts>,
}

impl BlockBook {
    /// `root` — каталог данных ванили (с `reports` и `data`).
    pub fn load(root: &Path) -> Result<Arc<Self>, String> {
        let text = |e: chunkwake_data::DataError| e.to_string();
        let physics = load_physics(root).map_err(text)?;
        let sturdy = load_sturdy(root).map_err(text)?;
        let states = Blocks::load(root).map_err(text)?.states();
        let tags = load_registry_tags(root, "block");
        let tagged = |tag: &str, name: &str| tags.get(tag).is_some_and(|set| set.contains(name));
        let placement = Placement::with_states(states, sturdy.clone(), Default::default());
        let facts = (0..physics.shape.len() as u32)
            .map(|state| {
                let name = placement.name(state).unwrap_or("minecraft:air");
                let short = name.trim_start_matches("minecraft:");
                let boxes = physics.boxes_of(state);
                let full = boxes == [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
                let blocks_motion = tagged("minecraft:blocks_motion", name);
                Facts {
                    special: match short {
                        "cobweb" => Special::Web,
                        "sweet_berry_bush" => Special::Berries,
                        "powder_snow" => Special::PowderSnow,
                        "honey_block" => Special::Honey,
                        "slime_block" => Special::Slime,
                        "scaffolding" => Special::Scaffolding,
                        "bubble_column" if placement.prop(state, "drag") == Some("true") => {
                            Special::BubbleDown
                        }
                        "bubble_column" => Special::BubbleUp,
                        _ => Special::None,
                    },
                    fluid: state_fluid(&placement, state),
                    climbable: tagged("minecraft:climbable", name),
                    tall: tagged("minecraft:fences", name)
                        || tagged("minecraft:walls", name)
                        || short.ends_with("_fence_gate"),
                    bounce: match short {
                        "slime_block" => 1.0,
                        "shelf_mushroom" => 0.75,
                        _ if short.ends_with("_bed") => 0.75,
                        _ => 0.0,
                    },
                    suppresses_bounce: tagged("minecraft:suppresses_bounce", name),
                    suffocating: suffocates(name).unwrap_or(blocks_motion && full),
                    stops_flow: tagged("minecraft:blocks_fluid_flow", name),
                    sturdy: sturdy.get(state as usize).copied().unwrap_or(0),
                    ice: matches!(short, "ice" | "frosted_ice"),
                }
            })
            .collect();
        Ok(Arc::new(Self {
            physics,
            placement,
            facts,
        }))
    }

    /// `minecraft:ladder[facing=north]` → номер состояния.
    pub fn find(&self, text: &str) -> Option<u32> {
        let (name, props) = text.split_once('[').unwrap_or((text, ""));
        let want: Vec<(&str, &str)> = props
            .trim_end_matches(']')
            .split(',')
            .filter_map(|p| p.split_once('='))
            .collect();
        (0..self.facts.len() as u32).find(|&id| {
            self.placement.name(id) == Some(name)
                && want
                    .iter()
                    .all(|&(k, v)| self.placement.prop(id, k) == Some(v))
        })
    }

    /// Имя и свойства состояния для сообщений.
    pub fn text(&self, state: u32) -> String {
        let name = self.placement.name(state).unwrap_or("?");
        format!("{name}{:?}", self.placement.props(state))
    }

    pub fn facts(&self, state: u32) -> Facts {
        self.facts.get(state as usize).copied().unwrap_or_default()
    }
}

/// Секция 16³: один блок на всю или по блоку на клетку (`y z x`).
enum Section {
    Single(u32),
    Cells(Box<[u32; 4096]>),
}

/// Чанки, которые прислал сервер.
pub struct Terrain {
    pub book: Arc<BlockBook>,
    columns: HashMap<(i32, i32), Vec<Section>>,
    /// Нижняя секция мира.
    bottom: i32,
}

/// Клетка внутри секции.
fn cell(p: [i32; 3]) -> usize {
    ((p[1] & 15) << 8 | (p[2] & 15) << 4 | (p[0] & 15)) as usize
}

/// `PalettedContainer` из пакета чанка: `size` значений, индексы палитры до
/// `widest` бит, дальше — номера напрямую.
fn container(r: &mut Reader<'_>, size: usize, widest: u8) -> Result<Section, String> {
    let e = |e: chunkwake_protocol::ProtocolError| e.to_string();
    let bits = r.u8().map_err(e)?;
    if bits == 0 {
        return Ok(Section::Single(r.var_int().map_err(e)? as u32));
    }
    let mut palette = Vec::new();
    if bits <= widest {
        for _ in 0..r.var_int().map_err(e)? {
            palette.push(r.var_int().map_err(e)? as u32);
        }
    }
    let per_long = 64 / usize::from(bits);
    let mut cells = Box::new([0u32; 4096]);
    let mut at = 0;
    for _ in 0..size.div_ceil(per_long) {
        let mut long = r.i64().map_err(e)? as u64;
        for _ in 0..per_long.min(size - at) {
            let raw = (long & ((1 << bits) - 1)) as u32;
            cells[at] = if bits <= widest {
                *palette
                    .get(raw as usize)
                    .ok_or("индекс за пределами палитры")?
            } else {
                raw
            };
            long >>= bits;
            at += 1;
        }
    }
    Ok(Section::Cells(cells))
}

impl Terrain {
    pub fn new(book: Arc<BlockBook>) -> Self {
        Self {
            book,
            columns: HashMap::new(),
            bottom: -4,
        }
    }

    /// Новый мир: прежние чанки клиент выбрасывает.
    pub fn clear(&mut self) {
        self.columns.clear();
    }

    /// Тело `level_chunk_with_light` без номера пакета.
    ///
    /// Высоту мира пакет не называет: 24 секции — обычный мир (с −64), иначе
    /// низ на нуле, как в Незере и Крае.
    pub fn load(&mut self, body: &[u8]) -> Result<(i32, i32), String> {
        let e = |e: chunkwake_protocol::ProtocolError| e.to_string();
        let mut r = Reader::new(body);
        let at = (r.i32().map_err(e)?, r.i32().map_err(e)?);
        for _ in 0..r.var_int().map_err(e)? {
            r.var_int().map_err(e)?;
            for _ in 0..r.var_int().map_err(e)? {
                r.i64().map_err(e)?;
            }
        }
        let len = r.var_int().map_err(e)? as usize;
        let mut r = Reader::new(r.bytes(len).map_err(e)?);
        let mut sections = Vec::new();
        while !r.remaining().is_empty() {
            // Счётчики непустых блоков и жидкостей.
            r.i32().map_err(e)?;
            sections.push(container(&mut r, 4096, 8)?);
            container(&mut r, 64, 3)?;
        }
        self.bottom = if sections.len() == 24 { -4 } else { 0 };
        self.columns.insert(at, sections);
        Ok(at)
    }

    pub fn forget(&mut self, x: i32, z: i32) {
        self.columns.remove(&(x, z));
    }

    /// Пустой чанк для проверок без сервера.
    pub fn open(&mut self, x: i32, z: i32) {
        let air = || (0..24).map(|_| Section::Single(0)).collect();
        self.columns.entry((x, z)).or_insert_with(air);
    }

    pub fn has_chunk(&self, x: i32, z: i32) -> bool {
        self.columns.contains_key(&(x, z))
    }

    /// Состояние блока; вне присланных чанков и высоты мира — воздух.
    pub fn block(&self, p: [i32; 3]) -> u32 {
        let section = self
            .columns
            .get(&(p[0] >> 4, p[2] >> 4))
            .and_then(|c| c.get(usize::try_from((p[1] >> 4) - self.bottom).ok()?));
        match section {
            Some(Section::Single(state)) => *state,
            Some(Section::Cells(cells)) => cells[cell(p)],
            None => 0,
        }
    }

    pub fn set(&mut self, p: [i32; 3], state: u32) {
        let section = self
            .columns
            .get_mut(&(p[0] >> 4, p[2] >> 4))
            .and_then(|c| c.get_mut(usize::try_from((p[1] >> 4) - self.bottom).ok()?));
        let Some(section) = section else {
            return;
        };
        if let Section::Single(old) = *section {
            if old == state {
                return;
            }
            *section = Section::Cells(Box::new([old; 4096]));
        }
        if let Section::Cells(cells) = section {
            cells[cell(p)] = state;
        }
    }

    pub fn facts(&self, p: [i32; 3]) -> Facts {
        self.book.facts(self.block(p))
    }

    pub fn fluid(&self, p: [i32; 3]) -> Option<Fluid> {
        self.facts(p).fluid
    }

    /// `FluidState.getHeight`: под такой же жидкостью — полная клетка.
    pub fn fluid_height(&self, p: [i32; 3], fluid: Fluid) -> f32 {
        if self.same_fluid([p[0], p[1] + 1, p[2]], fluid.kind) {
            1.0
        } else {
            own_height(fluid)
        }
    }

    fn same_fluid(&self, p: [i32; 3], kind: Kind) -> bool {
        self.fluid(p).is_some_and(|f| f.kind == kind)
    }

    /// `FlowingFluid.getFlow`: куда течёт.
    pub fn flow(&self, p: [i32; 3], fluid: Fluid) -> [f64; 3] {
        /// Север, восток, юг, запад и их биты в `sturdy`.
        const SIDES: [([i32; 2], u8); 4] = [([0, -1], 2), ([1, 0], 5), ([0, 1], 3), ([-1, 0], 4)];
        let mut flow = [0.0f64; 3];
        for ([dx, dz], _) in SIDES {
            let q = [p[0] + dx, p[1], p[2] + dz];
            let near = self.fluid(q);
            if near.is_some_and(|f| f.kind != fluid.kind) {
                continue;
            }
            let mut distance = 0.0f32;
            if let Some(near) = near {
                distance = own_height(fluid) - own_height(near);
            } else if !self.facts(q).stops_flow
                && let Some(below) = self
                    .fluid([q[0], q[1] - 1, q[2]])
                    .filter(|f| f.kind == fluid.kind)
            {
                distance = own_height(fluid) - (own_height(below) - 0.888_888_9);
            }
            if distance != 0.0 {
                flow[0] += f64::from(dx as f32 * distance);
                flow[2] += f64::from(dz as f32 * distance);
            }
        }
        if fluid.falling {
            let solid = |q: [i32; 3], bit: u8| {
                let facts = self.facts(q);
                facts.fluid.is_none_or(|f| f.kind != fluid.kind)
                    && !facts.ice
                    && facts.sturdy >> bit & 1 == 1
            };
            for ([dx, dz], bit) in SIDES {
                let q = [p[0] + dx, p[1], p[2] + dz];
                if solid(q, bit) || solid([q[0], q[1] + 1, q[2]], bit) {
                    flow = normalize(flow);
                    flow[1] -= 6.0;
                    break;
                }
            }
        }
        normalize(flow)
    }
}

/// `FluidState.getOwnHeight`.
fn own_height(fluid: Fluid) -> f32 {
    f32::from(fluid.amount) / 9.0
}

/// `Vec3.normalize`.
pub fn normalize(v: [f64; 3]) -> [f64; 3] {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if length < f64::from(1.0e-5f32) {
        [0.0; 3]
    } else {
        v.map(|c| c / length)
    }
}
