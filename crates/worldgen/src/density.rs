//! Функции плотности 26.3 (`densityfunction/`): дерево из `worldgen/density_function`,
//! перезапись как в `DensityFunctionCompiler` (инлайн ссылок, общие кэши, срезы по
//! неиспользуемым осям) и сэмплеры с точечным и объёмным путём. Пути считают
//! по-разному, а кэши (`SamplerContext`) отдают точкам значения из объёма, поэтому
//! порядок вызовов повторяет ванильный.

use crate::noise::{self, NormalNoise, Stack, lerp};
use crate::random::Positional;
use crate::volume::Volume;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

const AXIS_X: u8 = 1;
const AXIS_Y: u8 = 2;
const AXIS_Z: u8 = 4;
const ALL_AXES: u8 = 7;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unary {
    Abs,
    Square,
    Cube,
    Sqrt,
    HalfNegative,
    QuarterNegative,
    Reciprocal,
    Negate,
    Squeeze,
    Log,
    Sign,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bin {
    Add,
    Sub,
    Mul,
    Div,
    Min,
    Max,
}

/// `DistanceMetric`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Metric {
    Euclidean,
    EuclideanSquared,
    Manhattan,
    Chebyshev,
}

impl Metric {
    /// `DistanceMetric.compute(float, float, float)`.
    fn compute(self, dx: f32, dy: f32, dz: f32) -> f32 {
        match self {
            Metric::Euclidean => ((dx * dx + dy * dy + dz * dz) as f64).sqrt() as f32,
            Metric::EuclideanSquared => dx * dx + dy * dy + dz * dz,
            Metric::Manhattan => dx.abs() + dy.abs() + dz.abs(),
            Metric::Chebyshev => dx.abs().max(dy.abs()).max(dz.abs()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tiling {
    Clamp,
    Repeat,
    Mirrored,
}

/// Функция плотности до компиляции.
#[derive(Clone, Debug)]
pub enum Df {
    Const(f32),
    Ref(String),
    Noise {
        noise: String,
        xz: f64,
        y: f64,
        shift: Box<[Df; 3]>,
    },
    Shift(String),
    ShiftA(String),
    ShiftB(String),
    Blended {
        xz_scale: f64,
        y_scale: f64,
        xz_factor: f64,
        y_factor: f64,
        smear: f64,
    },
    Gradient {
        axis: usize,
        tiling: Tiling,
        from: i32,
        to: i32,
        from_value: f32,
        to_value: f32,
    },
    Unary(Unary, Box<Df>),
    Binary(Bin, Box<Df>, Box<Df>),
    Clamp(Box<Df>, f32, f32),
    RangeChoice(Box<[Df; 3]>, f32, f32),
    IntervalSelect(Box<Df>, Vec<f32>, Vec<Df>),
    Lerp(Box<[Df; 3]>),
    Cache(Box<Df>),
    /// Переход между узлами сетки: размер клетки по осям.
    Upscale(Box<Df>, [i32; 3]),
    Slice(usize, i32, Box<Df>),
    FindTop(Box<[Df; 2]>, i32, i32),
    Spline(Box<SplineDf>),
    BlendAlpha,
    BlendOffset,
    Beardifier,
    BlendDensity(Box<Df>),
    /// `distance_to_point`: расстояние от точки по метрике.
    DistanceToPoint([i32; 3], Metric),
    /// `end_outer_islands`: острова Края от симплекс-шума по секциям 8×8.
    EndIslands,
    /// Кэш после дедупликации (`PreparedCache`): номер ячейки и оси входа.
    Prepared(usize, u8),
}

#[derive(Clone, Debug)]
pub enum SplineDf {
    Const(f32),
    Multi {
        coord: Df,
        locs: Vec<f32>,
        values: Vec<SplineDf>,
        ders: Vec<f32>,
    },
}

fn id(name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

fn axis(v: &Value) -> Result<usize, String> {
    match v.as_str() {
        Some("x") => Ok(0),
        Some("y") => Ok(1),
        Some("z") => Ok(2),
        _ => Err(format!("bad axis {v}")),
    }
}

fn f(v: &Value, key: &str) -> Result<f64, String> {
    v[key]
        .as_f64()
        .ok_or_else(|| format!("density function: no number {key}"))
}

fn i(v: &Value, key: &str) -> Result<i32, String> {
    v[key]
        .as_i64()
        .map(|x| x as i32)
        .ok_or_else(|| format!("density function: no integer {key}"))
}

impl Df {
    pub fn parse(v: &Value) -> Result<Df, String> {
        let p = |key: &str| Df::parse(&v[key]).map(Box::new);
        let pp = |key: &str| Df::parse(&v[key]);
        Ok(match v {
            Value::Number(n) => Df::Const(n.as_f64().unwrap_or(0.0) as f32),
            Value::String(s) => Df::Ref(id(s)),
            Value::Object(o) => {
                let ty = o
                    .get("type")
                    .and_then(Value::as_str)
                    .ok_or("density function without type")?;
                let ty = ty.strip_prefix("minecraft:").unwrap_or(ty);
                let unary = |u| Ok::<_, String>(Df::Unary(u, p("input")?));
                let binary = |b| Ok::<_, String>(Df::Binary(b, p("left")?, p("right")?));
                match ty {
                    "constant" => Df::Const(f(v, "argument")? as f32),
                    "noise" => Df::Noise {
                        noise: id(v["noise"].as_str().ok_or("noise: no id")?),
                        xz: f(v, "xz_scale")?,
                        y: f(v, "y_scale")?,
                        shift: Box::new([
                            opt(&v["shift_x"])?,
                            opt(&v["shift_y"])?,
                            opt(&v["shift_z"])?,
                        ]),
                    },
                    "shift" => Df::Shift(id(noise_arg(v)?)),
                    "shift_a" => Df::ShiftA(id(noise_arg(v)?)),
                    "shift_b" => Df::ShiftB(id(noise_arg(v)?)),
                    "old_blended_noise" => Df::Blended {
                        xz_scale: f(v, "xz_scale")?,
                        y_scale: f(v, "y_scale")?,
                        xz_factor: f(v, "xz_factor")?,
                        y_factor: f(v, "y_factor")?,
                        smear: f(v, "smear_scale_multiplier")?,
                    },
                    "gradient" => Df::Gradient {
                        axis: axis(&v["axis"])?,
                        tiling: match v["tiling"].as_str() {
                            None | Some("clamp_to_edge") => Tiling::Clamp,
                            Some("repeat") => Tiling::Repeat,
                            Some("mirrored_repeat") => Tiling::Mirrored,
                            Some(t) => return Err(format!("gradient: tiling {t}")),
                        },
                        from: i(v, "from_coordinate")?,
                        to: i(v, "to_coordinate")?,
                        from_value: f(v, "from_value")? as f32,
                        to_value: f(v, "to_value")? as f32,
                    },
                    "abs" => unary(Unary::Abs)?,
                    "square" => unary(Unary::Square)?,
                    "cube" => unary(Unary::Cube)?,
                    "sqrt" => unary(Unary::Sqrt)?,
                    "half_negative" => unary(Unary::HalfNegative)?,
                    "quarter_negative" => unary(Unary::QuarterNegative)?,
                    "reciprocal" => unary(Unary::Reciprocal)?,
                    "negate" => unary(Unary::Negate)?,
                    "squeeze" => unary(Unary::Squeeze)?,
                    "log" => unary(Unary::Log)?,
                    "sign" => unary(Unary::Sign)?,
                    "add" => binary(Bin::Add)?,
                    "sub" => binary(Bin::Sub)?,
                    "mul" => binary(Bin::Mul)?,
                    "div" => binary(Bin::Div)?,
                    "min" => binary(Bin::Min)?,
                    "max" => binary(Bin::Max)?,
                    "clamp" => Df::Clamp(p("input")?, f(v, "min")? as f32, f(v, "max")? as f32),
                    "range_choice" => Df::RangeChoice(
                        Box::new([pp("input")?, pp("when_in_range")?, pp("when_out_of_range")?]),
                        f(v, "min_inclusive")? as f32,
                        f(v, "max_exclusive")? as f32,
                    ),
                    "interval_select" => Df::IntervalSelect(
                        p("input")?,
                        v["thresholds"]
                            .as_array()
                            .ok_or("interval_select: no thresholds")?
                            .iter()
                            .map(|t| t.as_f64().unwrap_or(0.0) as f32)
                            .collect(),
                        v["functions"]
                            .as_array()
                            .ok_or("interval_select: no functions")?
                            .iter()
                            .map(Df::parse)
                            .collect::<Result<_, _>>()?,
                    ),
                    "lerp" => Df::Lerp(Box::new([pp("alpha")?, pp("first")?, pp("second")?])),
                    "cache" => Df::Cache(p("input")?),
                    "upscale" => Df::Upscale(
                        p("input")?,
                        [cell(&v["x"])?, cell(&v["y"])?, cell(&v["z"])?],
                    ),
                    "slice" => Df::Slice(axis(&v["axis"])?, i(v, "coordinate")?, p("input")?),
                    "find_top_surface" => Df::FindTop(
                        Box::new([pp("density")?, pp("upper_bound")?]),
                        i(v, "lower_bound")?,
                        i(v, "cell_height")?,
                    ),
                    "spline" => Df::Spline(Box::new(SplineDf::parse(&v["spline"])?)),
                    "blend_alpha" => Df::BlendAlpha,
                    "blend_offset" => Df::BlendOffset,
                    "beardifier" => Df::Beardifier,
                    "blend_density" => Df::BlendDensity(p("input")?),
                    "distance_to_point" => {
                        let point = v["point"].as_array().ok_or("distance_to_point: no point")?;
                        let c = |i: usize| point.get(i).and_then(Value::as_i64).unwrap_or(0) as i32;
                        Df::DistanceToPoint(
                            [c(0), c(1), c(2)],
                            match v["metric"].as_str() {
                                Some("euclidean") => Metric::Euclidean,
                                Some("euclidean_squared") => Metric::EuclideanSquared,
                                Some("manhattan") => Metric::Manhattan,
                                Some("chebyshev") => Metric::Chebyshev,
                                m => return Err(format!("distance_to_point: metric {m:?}")),
                            },
                        )
                    }
                    "end_outer_islands" => Df::EndIslands,
                    t => return Err(format!("density function type {t} is not supported")),
                }
            }
            _ => return Err(format!("bad density function {v}")),
        })
    }

    fn is_zero(&self) -> bool {
        matches!(self, Df::Const(v) if v.to_bits() == 0)
    }

    fn constant(&self) -> Option<f32> {
        match self {
            Df::Const(v) => Some(*v),
            _ => None,
        }
    }

    /// `rewriteChildren`: те же дети в том же порядке.
    fn map_children(self, g: &mut dyn FnMut(Df) -> Df) -> Df {
        let b = |d: Box<Df>, g: &mut dyn FnMut(Df) -> Df| Box::new(g(*d));
        match self {
            Df::Noise {
                noise,
                xz,
                y,
                shift,
            } => {
                let [a, bb, c] = *shift;
                let (a, bb, c) = (g(a), g(bb), g(c));
                Df::Noise {
                    noise,
                    xz,
                    y,
                    shift: Box::new([a, bb, c]),
                }
            }
            Df::Unary(u, x) => Df::Unary(u, b(x, g)),
            Df::Binary(o, l, r) => {
                let l = b(l, g);
                Df::Binary(o, l, b(r, g))
            }
            Df::Clamp(x, lo, hi) => Df::Clamp(b(x, g), lo, hi),
            Df::RangeChoice(c, lo, hi) => {
                let [a, bb, cc] = *c;
                let (a, bb, cc) = (g(a), g(bb), g(cc));
                Df::RangeChoice(Box::new([a, bb, cc]), lo, hi)
            }
            Df::IntervalSelect(x, t, fs) => {
                let x = b(x, g);
                Df::IntervalSelect(x, t, fs.into_iter().map(&mut *g).collect())
            }
            Df::Lerp(c) => {
                let [a, bb, cc] = *c;
                let (a, bb, cc) = (g(a), g(bb), g(cc));
                Df::Lerp(Box::new([a, bb, cc]))
            }
            Df::Cache(x) => Df::Cache(b(x, g)),
            Df::Upscale(x, cells) => Df::Upscale(b(x, g), cells),
            Df::Slice(a, c, x) => Df::Slice(a, c, b(x, g)),
            Df::FindTop(c, lo, h) => {
                let [d, u] = *c;
                let (d, u) = (g(d), g(u));
                Df::FindTop(Box::new([d, u]), lo, h)
            }
            Df::Spline(s) => Df::Spline(Box::new(s.map_coords(g))),
            Df::BlendDensity(x) => Df::BlendDensity(b(x, g)),
            other => other,
        }
    }
}

/// Ось `upscale`: размер клетки. Ваниль пользуется только линейным переходом.
fn cell(v: &Value) -> Result<i32, String> {
    match v["mode"].as_str() {
        Some("interpolate_linear") => i(v, "cell_size"),
        mode => Err(format!("upscale: mode {mode:?} is not supported")),
    }
}

fn opt(v: &Value) -> Result<Df, String> {
    if v.is_null() {
        Ok(Df::Const(0.0))
    } else {
        Df::parse(v)
    }
}

fn noise_arg(v: &Value) -> Result<&str, String> {
    v["noise"]
        .as_str()
        .or_else(|| v["argument"].as_str())
        .ok_or_else(|| "shift: no noise".to_owned())
}

impl SplineDf {
    fn parse(v: &Value) -> Result<SplineDf, String> {
        if let Some(n) = v.as_f64() {
            return Ok(SplineDf::Const(n as f32));
        }
        let points = v["points"].as_array().ok_or("spline: no points")?;
        let mut locs = Vec::new();
        let mut values = Vec::new();
        let mut ders = Vec::new();
        for p in points {
            locs.push(f(p, "location")? as f32);
            ders.push(f(p, "derivative")? as f32);
            values.push(SplineDf::parse(&p["value"])?);
        }
        Ok(SplineDf::Multi {
            coord: Df::parse(&v["coordinate"])?,
            locs,
            values,
            ders,
        })
    }

    fn map_coords(self, g: &mut dyn FnMut(Df) -> Df) -> SplineDf {
        match self {
            SplineDf::Const(c) => SplineDf::Const(c),
            SplineDf::Multi {
                coord,
                locs,
                values,
                ders,
            } => {
                let coord = g(coord);
                SplineDf::Multi {
                    coord,
                    locs,
                    values: values.into_iter().map(|s| s.map_coords(g)).collect(),
                    ders,
                }
            }
        }
    }

    fn for_each_coord(&self, g: &mut dyn FnMut(&Df)) {
        if let SplineDf::Multi { coord, values, .. } = self {
            g(coord);
            for v in values {
                v.for_each_coord(g);
            }
        }
    }
}

/// `domainAxes`: от каких координат зависит функция.
fn domain_axes(d: &Df) -> u8 {
    match d {
        Df::Const(_) => 0,
        Df::Ref(_) | Df::Cache(_) => unreachable!("domain axes before rewrite"),
        Df::Noise { xz, y, shift, .. } => {
            let mut a = ALL_AXES;
            if *y == 0.0 {
                a &= !AXIS_Y;
            }
            if *xz == 0.0 {
                a &= !(AXIS_X | AXIS_Z);
            }
            a | domain_axes(&shift[0]) | domain_axes(&shift[1]) | domain_axes(&shift[2])
        }
        Df::Shift(_) | Df::Blended { .. } | Df::Beardifier | Df::DistanceToPoint(..) => ALL_AXES,
        Df::EndIslands => AXIS_X | AXIS_Z,
        Df::ShiftA(_) | Df::ShiftB(_) | Df::BlendAlpha | Df::BlendOffset => AXIS_X | AXIS_Z,
        Df::Gradient { axis, .. } => 1 << axis,
        Df::Unary(_, x) | Df::Clamp(x, ..) | Df::Upscale(x, _) | Df::BlendDensity(x) => {
            domain_axes(x)
        }
        Df::Binary(_, l, r) => domain_axes(l) | domain_axes(r),
        Df::RangeChoice(c, ..) => c.iter().map(domain_axes).fold(0, |a, b| a | b),
        Df::Lerp(c) => c.iter().map(domain_axes).fold(0, |a, b| a | b),
        Df::IntervalSelect(x, _, fs) => fs
            .iter()
            .map(domain_axes)
            .fold(domain_axes(x), |a, b| a | b),
        Df::Slice(a, _, x) => domain_axes(x) & !(1 << a),
        Df::FindTop(c, ..) => (domain_axes(&c[0]) | domain_axes(&c[1])) & !AXIS_Y,
        Df::Spline(s) => {
            let mut a = 0;
            s.for_each_coord(&mut |c| a |= domain_axes(c));
            a
        }
        Df::Prepared(_, a) => *a,
    }
}

/// `DfRewriteRule.SliceUniformAxes`.
fn slice_axes(d: Df, parent: u8) -> Df {
    if matches!(d, Df::Const(_) | Df::Gradient { .. }) {
        return d;
    }
    let axes = domain_axes(&d);
    if axes == parent {
        return d.map_children(&mut |c| slice_axes(c, parent));
    }
    let mut d = d.map_children(&mut |c| slice_axes(c, axes));
    let mut existing = 0;
    let mut cur = &d;
    while let Df::Slice(a, _, x) = cur {
        existing |= 1 << a;
        cur = x;
    }
    let removed = parent & !axes & !existing;
    for (bit, a) in [(AXIS_X, 0), (AXIS_Z, 2), (AXIS_Y, 1)] {
        if removed & bit != 0 {
            d = Df::Slice(a, 0, Box::new(d));
        }
    }
    d
}

// ---------------------------------------------------------------- компиляция

/// Сжатый сплайн: координаты — индексы в `S::Spline::coords`.
#[derive(Debug)]
pub enum Spl {
    Const(f32),
    Multi {
        coord: usize,
        locs: Vec<f32>,
        values: Vec<Spl>,
        ders: Vec<f32>,
    },
}

#[derive(Debug)]
pub enum Grad {
    Clamp { from: i32, min: i32, max: i32 },
    Repeat { from: i32, range: i32 },
    Mirrored { from: i32, range: i32 },
}

/// Скомпилированный сэмплер (`DensitySampler`).
#[derive(Debug)]
pub enum S {
    Const(f32),
    Noise(Arc<Stack>, f64, f64),
    ShiftedXz(Box<[S; 2]>, Arc<Stack>, f64, f64),
    ShiftedXyz(Box<[S; 3]>, Arc<Stack>, f64, f64),
    ShiftB(Arc<Stack>),
    ConstAdd(Box<S>, f32),
    ConstSub(f32, Box<S>),
    ConstMul(Box<S>, f32),
    ConstDiv(f32, Box<S>),
    ConstMin(Box<S>, f32),
    ConstMax(Box<S>, f32),
    Binary(Bin, Box<[S; 2]>),
    Unary(Unary, Box<S>),
    Clamp(Box<S>, f32, f32),
    RangeChoice(Box<[S; 3]>, f32, f32),
    IntervalSelect(Box<S>, Vec<f32>, Vec<S>),
    Lerp(Box<[S; 3]>),
    Gradient(usize, Grad, f32, f32),
    Upscale(Box<S>, [i32; 3]),
    SliceX(Box<S>, i32),
    SliceY(Box<S>, i32),
    SliceZ(Box<S>, i32),
    SliceXz(Box<S>, i32, i32),
    FindTop(Box<[S; 2]>, i32, i32),
    Spline(Spl, Vec<S>),
    Cached(usize, Arc<S>),
    Distance([i32; 3], Metric),
    EndIslands(Arc<noise::Simplex>),
}

/// Ячейка кэша (`SamplerContext.CacheCell`).
struct Cell {
    vol: Option<Volume>,
    buf: Vec<f32>,
    key: (i32, i32, i32),
    value: f32,
}

/// `SamplerContext` с включёнными кэшами: свой на каждый чанк.
#[derive(Default)]
pub struct Ctx {
    cells: Vec<Cell>,
    /// Свободные буферы промежуточных объёмов `volume`.
    ///
    /// Объём чанка — 384 КиБ, и свежий `vec![0f32; n]` на каждый узел дерева
    /// стоил похода к ОС за страницами и их зануления. Каждый `volume`
    /// перезаписывает весь срез, поэтому содержимое буфера не важно.
    scratch: Vec<Vec<f32>>,
}

impl Ctx {
    /// Буфер на `n` значений с произвольным содержимым: вызывающий заполняет
    /// его целиком и возвращает через [`Self::give_back`].
    fn take_scratch(&mut self, n: usize) -> Vec<f32> {
        // Подходит последний достаточно большой: малые объёмы (углы клеток)
        // не должны занимать и растить буферы чанка.
        let fit = self
            .scratch
            .iter()
            .rposition(|b| b.capacity() >= n && b.capacity() / 8 <= n);
        let mut buf = match fit {
            Some(i) => self.scratch.swap_remove(i),
            None => Vec::with_capacity(n),
        };
        buf.resize(n, 0.0);
        buf
    }

    /// Возвращает буфер, взятый [`Self::take_scratch`].
    fn give_back(&mut self, buf: Vec<f32>) {
        self.scratch.push(buf);
    }

    fn cell(&mut self, id: usize) -> &mut Cell {
        while self.cells.len() <= id {
            self.cells.push(Cell {
                vol: None,
                buf: Vec::new(),
                key: (0, 0, 0),
                value: f32::NAN,
            });
        }
        &mut self.cells[id]
    }
}

/// Сборщик сэмплеров мира (`DensityFunctionCompiler` + `RandomState`).
pub struct Compiler {
    registry: HashMap<String, Value>,
    noise_params: HashMap<String, NormalNoise>,
    world: Positional,
    /// `legacy_random_source` настроек: у Ада и Края свои сиды шумов.
    legacy: bool,
    /// Сид мира: `new LegacyRandomSource(seed)` для `old_blended_noise`.
    seed: i64,
    noises: HashMap<String, Arc<Stack>>,
    prepared: HashMap<String, (usize, u8)>,
    next_id: usize,
    compiled: HashMap<String, Arc<S>>,
}

impl Compiler {
    pub fn new(
        registry: HashMap<String, Value>,
        noise_params: HashMap<String, NormalNoise>,
        world: Positional,
    ) -> Self {
        Self::with_legacy(registry, noise_params, world, false, 0)
    }

    /// Вариант для настроек с `legacy_random_source` (Ад, Край).
    pub fn with_legacy(
        registry: HashMap<String, Value>,
        noise_params: HashMap<String, NormalNoise>,
        world: Positional,
        legacy: bool,
        seed: i64,
    ) -> Self {
        Self {
            registry,
            noise_params,
            world,
            legacy,
            seed,
            noises: HashMap::new(),
            prepared: HashMap::new(),
            next_id: 0,
            compiled: HashMap::new(),
        }
    }

    pub fn world(&self) -> Positional {
        self.world
    }

    /// `getSampler`: один сэмплер на равную функцию.
    pub fn sampler(&mut self, d: &Df) -> Result<Arc<S>, String> {
        let key = format!("{d:?}");
        if let Some(s) = self.compiled.get(&key) {
            return Ok(s.clone());
        }
        let opt = self.optimize(d.clone())?;
        let s = Arc::new(self.compile(&opt)?);
        self.compiled.insert(key, s.clone());
        Ok(s)
    }

    fn optimize(&mut self, d: Df) -> Result<Df, String> {
        let d = self.inline_caches(d)?;
        Ok(slice_axes(d, ALL_AXES))
    }

    fn inline_caches(&mut self, d: Df) -> Result<Df, String> {
        let mut d = d;
        while let Df::Ref(name) = &d {
            let v = self
                .registry
                .get(name)
                .ok_or_else(|| format!("density function {name} not found"))?;
            d = Df::parse(&v.clone())?;
        }
        if let Df::Cache(input) = d {
            return self.prepare(*input);
        }
        let mut err = None;
        let out = d.map_children(&mut |c| match self.inline_caches(c) {
            Ok(c) => c,
            Err(e) => {
                err = Some(e);
                Df::Const(0.0)
            }
        });
        match err {
            Some(e) => Err(e),
            None => Ok(out),
        }
    }

    fn prepare(&mut self, input: Df) -> Result<Df, String> {
        let key = format!("{input:?}");
        if let Some(&(id, axes)) = self.prepared.get(&key) {
            return Ok(Df::Prepared(id, axes));
        }
        let id = self.next_id;
        self.next_id += 1;
        let opt = self.optimize(input)?;
        let axes = domain_axes(&opt);
        let s = Arc::new(self.compile(&opt)?);
        self.compiled.insert(format!("#cache{id}"), s);
        self.prepared.insert(key, (id, axes));
        Ok(Df::Prepared(id, axes))
    }

    fn noise(&mut self, name: &str) -> Result<Arc<Stack>, String> {
        if let Some(n) = self.noises.get(name) {
            return Ok(n.clone());
        }
        let params = self
            .noise_params
            .get(name)
            .ok_or_else(|| format!("noise {name} not found"))?;
        // `RandomState.DensityFunction.CompileContext.createNoiseSampler`:
        // у Ада `temperature` и `vegetation` строятся иначе — двумя стопками
        // `LegacyFbmInitializer` от `new LegacyRandomSource(seed + 0|1)`.
        let n =
            if self.legacy && name == "minecraft:nether/temperature" {
                Arc::new(params.create_legacy_nether(&mut crate::random::Legacy::new(self.seed)))
            } else if self.legacy && name == "minecraft:nether/vegetation" {
                Arc::new(params.create_legacy_nether(&mut crate::random::Legacy::new(
                    self.seed.wrapping_add(1),
                )))
            } else {
                Arc::new(noise::instantiate(params, &self.world, name))
            };
        self.noises.insert(name.to_owned(), n.clone());
        Ok(n)
    }

    fn compile(&mut self, d: &Df) -> Result<S, String> {
        Ok(match d {
            Df::Const(v) => S::Const(*v),
            Df::Ref(_) | Df::Cache(_) => unreachable!("compile before rewrite"),
            Df::Noise {
                noise,
                xz,
                y,
                shift,
            } => {
                let n = self.noise(noise)?;
                if shift.iter().all(Df::is_zero) {
                    S::Noise(n, *xz, *y)
                } else {
                    let sx = self.compile(&shift[0])?;
                    let sz = self.compile(&shift[2])?;
                    if shift[1].is_zero() {
                        S::ShiftedXz(Box::new([sx, sz]), n, *xz, *y)
                    } else {
                        let sy = self.compile(&shift[1])?;
                        S::ShiftedXyz(Box::new([sx, sy, sz]), n, *xz, *y)
                    }
                }
            }
            Df::Shift(n) => S::ConstMul(Box::new(S::Noise(self.noise(n)?, 0.25, 0.25)), 4.0),
            Df::ShiftA(n) => S::ConstMul(Box::new(S::Noise(self.noise(n)?, 0.25, 0.0)), 4.0),
            Df::ShiftB(n) => S::ShiftB(self.noise(n)?),
            Df::Blended {
                xz_scale,
                y_scale,
                xz_factor,
                y_factor,
                smear,
            } => {
                // `RandomState.DensityFunction.CompileContext.createRandom`:
                // у `legacy_random_source` (Ад и Край) `BlendedNoise.NOISE_SEED`
                // — это `new LegacyRandomSource(seed)`, иначе позиционная
                // фабрика мира от `minecraft:terrain`.
                let mut r = if self.legacy {
                    crate::random::Rng::Legacy(crate::random::Legacy::new(self.seed))
                } else {
                    self.world.from_hash_of("minecraft:terrain")
                };
                let xz_m = 684.412 * xz_scale;
                let y_m = 684.412 * y_scale;
                let limit_smear = y_m * smear;
                let main_smear = limit_smear / y_factor;
                let limit = 0.99998474_f32 as f64;
                let min = noise::blended_fbm(&mut r, -15, limit_smear, limit);
                let max = noise::blended_fbm(&mut r, -15, limit_smear, limit);
                let main = noise::blended_fbm(&mut r, -7, main_smear, 12.75);
                let main = S::Noise(Arc::new(main), xz_m / xz_factor, y_m / y_factor);
                let choice = S::Clamp(Box::new(S::ConstAdd(Box::new(main), 0.5)), 0.0, 1.0);
                S::Lerp(Box::new([
                    choice,
                    S::Noise(Arc::new(min), xz_m, y_m),
                    S::Noise(Arc::new(max), xz_m, y_m),
                ]))
            }
            Df::DistanceToPoint(point, metric) => S::Distance(*point, *metric),
            Df::EndIslands => {
                // `createEndIslandRandom`: `new LegacyRandomSource(seed)`, затем
                // `consumeCount(17292)` и `new SimplexNoise(random, true)`.
                let mut r = crate::random::Legacy::new(self.seed);
                for _ in 0..17292 {
                    crate::random::Bits::next_int(&mut r);
                }
                S::EndIslands(Arc::new(noise::Simplex::new(&mut r, true)))
            }
            Df::Gradient {
                axis,
                tiling,
                from,
                to,
                from_value,
                to_value,
            } => {
                let range = to - from;
                let factor = (to_value - from_value) / range as f32;
                let g = match tiling {
                    Tiling::Clamp => Grad::Clamp {
                        from: *from,
                        min: (*from).min(*to),
                        max: (*from).max(*to),
                    },
                    Tiling::Repeat => Grad::Repeat { from: *from, range },
                    Tiling::Mirrored => Grad::Mirrored { from: *from, range },
                };
                S::Gradient(*axis, g, *from_value, factor)
            }
            Df::Unary(u, x) => S::Unary(*u, Box::new(self.compile(x)?)),
            Df::Binary(op, l, r) => {
                let (lc, rc) = (l.constant(), r.constant());
                let ls = self.compile(l)?;
                let rs = self.compile(r)?;
                match op {
                    Bin::Add => match (lc, rc) {
                        (Some(v), _) => S::ConstAdd(Box::new(rs), v),
                        (_, Some(v)) => S::ConstAdd(Box::new(ls), v),
                        _ => S::Binary(Bin::Add, Box::new([ls, rs])),
                    },
                    Bin::Sub => match (lc, rc) {
                        (Some(v), _) => S::ConstSub(v, Box::new(rs)),
                        (_, Some(v)) => S::ConstAdd(Box::new(ls), -v),
                        _ => S::Binary(Bin::Sub, Box::new([ls, rs])),
                    },
                    Bin::Mul => match (lc, rc) {
                        (Some(v), _) => S::ConstMul(Box::new(rs), v),
                        (_, Some(v)) => S::ConstMul(Box::new(ls), v),
                        _ => S::Binary(Bin::Mul, Box::new([ls, rs])),
                    },
                    Bin::Div => match (lc, rc) {
                        (Some(v), _) => S::ConstDiv(v, Box::new(rs)),
                        (_, Some(v)) => S::ConstMul(Box::new(ls), 1.0 / v),
                        _ => S::Binary(Bin::Div, Box::new([ls, rs])),
                    },
                    Bin::Min => match (lc, rc) {
                        (Some(v), _) => S::ConstMin(Box::new(rs), v),
                        (_, Some(v)) => S::ConstMin(Box::new(ls), v),
                        _ => S::Binary(Bin::Min, Box::new([ls, rs])),
                    },
                    Bin::Max => match (lc, rc) {
                        (Some(v), _) => S::ConstMax(Box::new(rs), v),
                        (_, Some(v)) => S::ConstMax(Box::new(ls), v),
                        _ => S::Binary(Bin::Max, Box::new([ls, rs])),
                    },
                }
            }
            Df::Clamp(x, lo, hi) => S::Clamp(Box::new(self.compile(x)?), *lo, *hi),
            Df::RangeChoice(ch, lo, hi) => S::RangeChoice(
                Box::new([
                    self.compile(&ch[0])?,
                    self.compile(&ch[1])?,
                    self.compile(&ch[2])?,
                ]),
                *lo,
                *hi,
            ),
            Df::IntervalSelect(x, t, fs) => {
                let x = Box::new(self.compile(x)?);
                let fs = fs
                    .iter()
                    .map(|f| self.compile(f))
                    .collect::<Result<_, _>>()?;
                S::IntervalSelect(x, t.clone(), fs)
            }
            Df::Lerp(ch) => S::Lerp(Box::new([
                self.compile(&ch[0])?,
                self.compile(&ch[1])?,
                self.compile(&ch[2])?,
            ])),
            Df::Upscale(x, cells) => S::Upscale(Box::new(self.compile(x)?), *cells),
            Df::Slice(a, coord, x) => {
                if let Df::Slice(b, inner, xx) = &**x
                    && matches!((a, b), (0, 2) | (2, 0))
                {
                    let (sx, sz) = if *a == 0 {
                        (*coord, *inner)
                    } else {
                        (*inner, *coord)
                    };
                    S::SliceXz(Box::new(self.compile(xx)?), sx, sz)
                } else {
                    let s = Box::new(self.compile(x)?);
                    match a {
                        0 => S::SliceX(s, *coord),
                        1 => S::SliceY(s, *coord),
                        _ => S::SliceZ(s, *coord),
                    }
                }
            }
            Df::FindTop(ch, lo, h) => S::SliceY(
                Box::new(S::FindTop(
                    Box::new([self.compile(&ch[0])?, self.compile(&ch[1])?]),
                    *lo,
                    *h,
                )),
                0,
            ),
            Df::Spline(s) => {
                let mut keys: Vec<String> = Vec::new();
                let mut coords = Vec::new();
                let spl = self.compile_spline(s, &mut keys, &mut coords)?;
                S::Spline(spl, coords)
            }
            Df::BlendAlpha => S::Const(1.0),
            Df::BlendOffset | Df::Beardifier => S::Const(0.0),
            Df::BlendDensity(x) => self.compile(x)?,
            Df::Prepared(id, _) => {
                let input = self.compiled[&format!("#cache{id}")].clone();
                S::Cached(*id, input)
            }
        })
    }

    fn compile_spline(
        &mut self,
        s: &SplineDf,
        keys: &mut Vec<String>,
        coords: &mut Vec<S>,
    ) -> Result<Spl, String> {
        Ok(match s {
            SplineDf::Const(v) => Spl::Const(*v),
            SplineDf::Multi {
                coord,
                locs,
                values,
                ders,
            } => {
                let key = format!("{coord:?}");
                let index = match keys.iter().position(|k| *k == key) {
                    Some(i) => i,
                    None => {
                        keys.push(key);
                        coords.push(self.compile(coord)?);
                        coords.len() - 1
                    }
                };
                Spl::Multi {
                    coord: index,
                    locs: locs.clone(),
                    values: values
                        .iter()
                        .map(|v| self.compile_spline(v, keys, coords))
                        .collect::<Result<_, _>>()?,
                    ders: ders.clone(),
                }
            }
        })
    }
}

// ------------------------------------------------------------------ сэмплинг

/// `Math.min(float, float)`: NaN заразен, −0 меньше +0.
fn jmin(a: f32, b: f32) -> f32 {
    if a.is_nan() {
        a
    } else if a == 0.0 && b == 0.0 && b.to_bits() != 0 {
        b
    } else if a <= b {
        a
    } else {
        b
    }
}

fn jmax(a: f32, b: f32) -> f32 {
    if a.is_nan() {
        a
    } else if a == 0.0 && b == 0.0 && a.to_bits() != 0 {
        b
    } else if a >= b {
        a
    } else {
        b
    }
}

/// `Mth.clamp(float)`.
fn clampf(v: f32, lo: f32, hi: f32) -> f32 {
    if v < lo { lo } else { jmin(v, hi) }
}

fn signum(x: f32) -> f32 {
    if x == 0.0 || x.is_nan() {
        x
    } else {
        1f32.copysign(x)
    }
}

fn unary(u: Unary, x: f32) -> f32 {
    match u {
        Unary::Abs => x.abs(),
        Unary::Square => x * x,
        Unary::Cube => x * x * x,
        Unary::Sqrt => (x as f64).sqrt() as f32,
        Unary::HalfNegative => {
            if x > 0.0 {
                x
            } else {
                x * 0.5
            }
        }
        Unary::QuarterNegative => {
            if x > 0.0 {
                x
            } else {
                x * 0.25
            }
        }
        Unary::Reciprocal => 1.0 / x,
        Unary::Negate => -x,
        Unary::Squeeze => {
            let c = clampf(x, -1.0, 1.0);
            c / 2.0 - c * c * c / 24.0
        }
        Unary::Log => (x as f64).ln() as f32,
        Unary::Sign => signum(x),
    }
}

/// Операция над объёмами: выбор `op` вынесен из цикла, чтобы тот векторизовался.
fn binary_volume(op: Bin, out: &mut [f32], right: &[f32]) {
    #[inline(always)]
    fn each(out: &mut [f32], right: &[f32], f: impl Fn(f32, f32) -> f32) {
        for (o, &r) in out.iter_mut().zip(right) {
            *o = f(*o, r);
        }
    }
    match op {
        Bin::Add => each(out, right, |l, r| l + r),
        Bin::Sub => each(out, right, |l, r| l + -r),
        Bin::Mul => each(out, right, |l, r| l * r),
        Bin::Div => each(out, right, |l, r| l / r),
        Bin::Min => each(out, right, |l, r| if r < l { r } else { l }),
        Bin::Max => each(out, right, |l, r| if r > l { r } else { l }),
    }
}

/// Унарная функция над объёмом: частые случаи — отдельными циклами.
fn unary_volume(u: Unary, out: &mut [f32]) {
    #[inline(always)]
    fn each(out: &mut [f32], f: impl Fn(f32) -> f32) {
        out.iter_mut().for_each(|o| *o = f(*o));
    }
    match u {
        Unary::Abs => each(out, f32::abs),
        Unary::Square => each(out, |x| x * x),
        Unary::Cube => each(out, |x| x * x * x),
        Unary::HalfNegative => each(out, |x| if x > 0.0 { x } else { x * 0.5 }),
        Unary::QuarterNegative => each(out, |x| if x > 0.0 { x } else { x * 0.25 }),
        Unary::Negate => each(out, |x| -x),
        // `clampf(x, -1, 1)`: верхняя граница не ноль, поэтому `jmin` здесь —
        // простое сравнение, а NaN проходит насквозь в обоих видах.
        Unary::Squeeze => each(out, |x| {
            let c = if x < -1.0 { -1.0 } else { x };
            let c = if c > 1.0 { 1.0 } else { c };
            c / 2.0 - c * c * c / 24.0
        }),
        _ => each(out, |x| unary(u, x)),
    }
}

impl Grad {
    fn compute(&self, coord: i32, from_value: f32, factor: f32) -> f32 {
        match *self {
            Grad::Clamp { from, min, max } => {
                from_value + (coord.clamp(min, max) - from) as f32 * factor
            }
            Grad::Repeat { from, range } => {
                from_value + (coord - from).rem_euclid(range) as f32 * factor
            }
            Grad::Mirrored { from, range } => {
                let rel = coord - from;
                let tile = rel.div_euclid(range);
                let local = rel - tile * range;
                if tile & 1 == 0 {
                    from_value + local as f32 * factor
                } else {
                    from_value + (range - local) as f32 * factor
                }
            }
        }
    }
}

fn spline_eval(s: &Spl, coord: &mut dyn FnMut(usize) -> f32) -> f32 {
    match s {
        Spl::Const(v) => *v,
        Spl::Multi {
            coord: c,
            locs,
            values,
            ders,
        } => {
            let input = coord(*c);
            // `Mth.binarySearch(0, n, i -> input < locs[i]) - 1`
            #[allow(clippy::neg_cmp_op_on_partial_ord)]
            let start = locs.partition_point(|&l| !(input < l)) as isize - 1;
            let last = locs.len() - 1;
            let extend = |value: f32, i: usize| {
                let d = ders[i];
                if d == 0.0 {
                    value
                } else {
                    value + d * (input - locs[i])
                }
            };
            if start < 0 {
                let v = spline_eval(&values[0], coord);
                extend(v, 0)
            } else if start as usize == last {
                let v = spline_eval(&values[last], coord);
                extend(v, last)
            } else {
                let s = start as usize;
                let (x1, x2) = (locs[s], locs[s + 1]);
                let t = (input - x1) / (x2 - x1);
                let (d1, d2) = (ders[s], ders[s + 1]);
                let y1 = spline_eval(&values[s], coord);
                let y2 = spline_eval(&values[s + 1], coord);
                let a = d1 * (x2 - x1) - (y2 - y1);
                let b = -d2 * (x2 - x1) + (y2 - y1);
                lerp(t, y1, y2) + t * (1.0 - t) * lerp(t, a, b)
            }
        }
    }
}

impl S {
    /// Значение по точке совпадает с объёмом бит в бит: в дереве нет
    /// интерполяции, кэшей, срезов и `shift_b`, которые считают объём иначе.
    pub fn pointwise(&self) -> bool {
        match self {
            S::Const(_) | S::Noise(..) | S::Gradient(..) | S::Distance(..) | S::EndIslands(_) => {
                true
            }
            S::ConstAdd(s, _)
            | S::ConstSub(_, s)
            | S::ConstMul(s, _)
            | S::ConstDiv(_, s)
            | S::ConstMin(s, _)
            | S::ConstMax(s, _)
            | S::Unary(_, s)
            | S::Clamp(s, ..) => s.pointwise(),
            S::Binary(_, ch) => ch.iter().all(S::pointwise),
            S::RangeChoice(ch, ..) | S::Lerp(ch) => ch.iter().all(S::pointwise),
            _ => false,
        }
    }

    /// Диапазон `y`, вне которого плотность равна константе, и эта константа.
    ///
    /// `None` — плотность зависит от `y` везде, сэмплировать нужно всё.
    ///
    /// Жилы руды (`ore_vein`) считаются объёмом на весь чанк, но их плотность
    /// из данных — `range_choice` по `minecraft:y`: выше 50 блоков она равна
    /// −1.0. Считать там дерево незачем: это 7 мс из 20 на чанк.
    pub fn y_constant_outside(&self) -> Option<(i32, i32, f32)> {
        match self {
            // `minecraft:y` — градиент по y с шагом 1: констант нет.
            S::Gradient(axis, ..) if *axis == 1 => None,
            S::Const(v) => Some((i32::MIN, i32::MAX, *v)),
            S::Noise(..)
            | S::ShiftedXz(..)
            | S::ShiftedXyz(..)
            | S::ShiftB(..)
            | S::Spline(..)
            | S::FindTop(..)
            | S::Upscale(..)
            | S::Cached(..) => None,
            // Ветки, которые не меняют `y`-зависимость.
            S::ConstAdd(s, _)
            | S::ConstSub(_, s)
            | S::ConstMul(s, _)
            | S::ConstDiv(_, s)
            | S::ConstMin(s, _)
            | S::ConstMax(s, _)
            | S::Unary(_, s)
            | S::Clamp(s, ..)
            | S::SliceX(s, _)
            | S::SliceZ(s, _) => s.y_constant_outside(),
            S::SliceXz(s, ..) => s.y_constant_outside(),
            // Срез по y фиксирует ось: значение постоянно вне одной точки,
            // но сэмплировать всё равно нужно только её — объёмом это
            // выражается «нигде», поэтому такой узел считаем переменным.
            S::SliceY(..) => None,
            // Вне диапазона выбирается ветка «когда вне». Она должна быть
            // постоянной **и** не зависеть от `y`: `Some` от
            // `y_constant_outside` у константы, у шума — `None`, поэтому
            // проверка ниже отсекает ветки, которые меняются по x/z.
            S::RangeChoice(ch, lo, hi) => match ch[2].y_constant_outside() {
                // `(MIN, MAX, v)` — настоящая константа; диапазон от ветки —
                // значит она сама зависит от y внутри своей полосы, и вне
                // общей полосы поведение уже не «константа везде».
                Some((i32::MIN, i32::MAX, v)) => {
                    // `hi` исключается: вне `[lo, hi)` значение равно `v`.
                    Some((lo.floor() as i32, hi.ceil() as i32, v))
                }
                _ => None,
            },
            _ => None,
        }
    }

    pub fn value(&self, ctx: &mut Ctx, x: i32, y: i32, z: i32) -> f32 {
        match self {
            S::Const(v) => *v,
            S::Noise(n, xz, ys) => n.get(x as f64 * xz, y as f64 * ys, z as f64 * xz),
            S::ShiftedXz(sh, n, xz, ys) => {
                let px = x as f64 * xz + sh[0].value(ctx, x, y, z) as f64;
                let py = y as f64 * ys;
                let pz = z as f64 * xz + sh[1].value(ctx, x, y, z) as f64;
                n.get(px, py, pz)
            }
            S::ShiftedXyz(sh, n, xz, ys) => {
                let px = x as f64 * xz + sh[0].value(ctx, x, y, z) as f64;
                let py = y as f64 * ys + sh[1].value(ctx, x, y, z) as f64;
                let pz = z as f64 * xz + sh[2].value(ctx, x, y, z) as f64;
                n.get(px, py, pz)
            }
            S::ShiftB(n) => n.get(z as f64 * 0.25, x as f64 * 0.25, 0.0) * 4.0,
            S::ConstAdd(s, v) => s.value(ctx, x, y, z) + v,
            S::ConstSub(v, s) => v - s.value(ctx, x, y, z),
            S::ConstMul(s, v) => s.value(ctx, x, y, z) * v,
            S::ConstDiv(v, s) => v / s.value(ctx, x, y, z),
            S::ConstMin(s, v) => jmin(s.value(ctx, x, y, z), *v),
            S::ConstMax(s, v) => jmax(s.value(ctx, x, y, z), *v),
            S::Binary(op, ch) => {
                let l = ch[0].value(ctx, x, y, z);
                match op {
                    Bin::Add => l + ch[1].value(ctx, x, y, z),
                    Bin::Sub => l - ch[1].value(ctx, x, y, z),
                    Bin::Mul if l == 0.0 => 0.0,
                    Bin::Mul => l * ch[1].value(ctx, x, y, z),
                    Bin::Div if l == 0.0 => 0.0,
                    Bin::Div => l / ch[1].value(ctx, x, y, z),
                    Bin::Min => jmin(l, ch[1].value(ctx, x, y, z)),
                    Bin::Max => jmax(l, ch[1].value(ctx, x, y, z)),
                }
            }
            S::Unary(u, s) => unary(*u, s.value(ctx, x, y, z)),
            S::Clamp(s, lo, hi) => clampf(s.value(ctx, x, y, z), *lo, *hi),
            S::RangeChoice(ch, lo, hi) => {
                let v = ch[0].value(ctx, x, y, z);
                if v >= *lo && v < *hi {
                    ch[1].value(ctx, x, y, z)
                } else {
                    ch[2].value(ctx, x, y, z)
                }
            }
            S::IntervalSelect(input, t, fs) => {
                let v = input.value(ctx, x, y, z);
                fs[select(t, fs.len(), v)].value(ctx, x, y, z)
            }
            S::Lerp(ch) => {
                let a = ch[0].value(ctx, x, y, z);
                if a == 0.0 {
                    ch[1].value(ctx, x, y, z)
                } else if a == 1.0 {
                    ch[2].value(ctx, x, y, z)
                } else {
                    let f = ch[1].value(ctx, x, y, z);
                    let s = ch[2].value(ctx, x, y, z);
                    lerp(a, f, s)
                }
            }
            S::Gradient(axis, g, from, factor) => g.compute([x, y, z][*axis], *from, *factor),
            S::Distance(p, m) => m.compute((p[0] - x) as f32, (p[1] - y) as f32, (p[2] - z) as f32),
            S::EndIslands(n) => (end_height(n, x / 8, z / 8) - 8.0) / 128.0,
            S::Upscale(input, cells) => {
                let at = [x, y, z];
                let i = [0, 1, 2].map(|a| at[a].rem_euclid(cells[a]));
                if i == [0; 3] {
                    return input.value(ctx, x, y, z);
                }
                let v = Volume::new([2; 3], [x - i[0], y - i[1], z - i[2]], *cells);
                // Стек вместо `vec![0f32; 8]`: вызов идёт на каждую клетку.
                let mut b = [0f32; 8];
                input.volume(ctx, &mut b, &v);
                let t = [0, 1, 2].map(|a| i[a] as f32 / cells[a] as f32);
                // `PolymorphicUpscaler.upscaleValue`: X, затем Z, затем Y.
                let along_x = |y, z| blend(t[0], b[v.index(0, y, z)], b[v.index(1, y, z)]);
                let along_z = |y| blend(t[2], along_x(y, 0), along_x(y, 1));
                blend(t[1], along_z(0), along_z(1))
            }
            S::SliceX(s, c) => s.value(ctx, *c, y, z),
            S::SliceY(s, c) => s.value(ctx, x, *c, z),
            S::SliceZ(s, c) => s.value(ctx, x, y, *c),
            S::SliceXz(s, cx, cz) => s.value(ctx, *cx, y, *cz),
            S::FindTop(ch, lo, h) => {
                let upper = ch[1].value(ctx, x, y, z);
                find_top(&ch[0], ctx, x, z, upper, *lo, *h)
            }
            S::Spline(spl, coords) => {
                // Координат у ванильных сплайнов единицы: хватает стека.
                let mut small = [f32::NAN; 8];
                let mut large = Vec::new();
                let memo = if coords.len() <= small.len() {
                    &mut small[..]
                } else {
                    large.resize(coords.len(), f32::NAN);
                    &mut large[..]
                };
                spline_eval(spl, &mut |i| {
                    if memo[i].is_nan() {
                        memo[i] = coords[i].value(ctx, x, y, z);
                    }
                    memo[i]
                })
            }
            S::Cached(id, input) => {
                let cell = ctx.cell(*id);
                if cell.key == (x, y, z) && !cell.value.is_nan() {
                    return cell.value;
                }
                if let Some(vol) = cell.vol
                    && let Some(i) = vol.index_of(x, y, z)
                {
                    return cell.buf[i];
                }
                let v = input.value(ctx, x, y, z);
                let cell = ctx.cell(*id);
                cell.key = (x, y, z);
                cell.value = v;
                v
            }
        }
    }

    /// `sampleVolume`: значения всей решётки в `out` (длина `v.len()`).
    pub fn volume(&self, ctx: &mut Ctx, out: &mut [f32], v: &Volume) {
        let n = v.len();
        match self {
            S::Const(c) => out.fill(*c),
            S::Noise(noise, xz, ys) => {
                out.fill(0.0);
                noise.add_to_volume(out, v, *xz, *ys, 1.0);
            }
            S::ShiftedXz(sh, noise, xz, ys) => {
                sh[0].volume(ctx, out, v);
                let mut bz = ctx.take_scratch(n);
                sh[1].volume(ctx, &mut bz, v);
                let mut i = 0;
                for z in 0..v.size[2] {
                    let base_z = v.block_z(z) as f64 * xz;
                    for x in 0..v.size[0] {
                        let base_x = v.block_x(x) as f64 * xz;
                        for y in 0..v.size[1] {
                            let px = base_x + out[i] as f64;
                            let py = v.block_y(y) as f64 * ys;
                            let pz = base_z + bz[i] as f64;
                            out[i] = noise.get(px, py, pz);
                            i += 1;
                        }
                    }
                }
                ctx.give_back(bz);
            }
            S::ShiftedXyz(sh, noise, xz, ys) => {
                sh[0].volume(ctx, out, v);
                let mut by = ctx.take_scratch(n);
                sh[1].volume(ctx, &mut by, v);
                let mut bz = ctx.take_scratch(n);
                sh[2].volume(ctx, &mut bz, v);
                let mut i = 0;
                for z in 0..v.size[2] {
                    let base_z = v.block_z(z) as f64 * xz;
                    for x in 0..v.size[0] {
                        let base_x = v.block_x(x) as f64 * xz;
                        for y in 0..v.size[1] {
                            let px = base_x + out[i] as f64;
                            let py = v.block_y(y) as f64 * ys + by[i] as f64;
                            let pz = base_z + bz[i] as f64;
                            out[i] = noise.get(px, py, pz);
                            i += 1;
                        }
                    }
                }
                ctx.give_back(by);
                ctx.give_back(bz);
            }
            S::ShiftB(noise) => {
                let t = Volume::new(
                    [v.size[2], v.size[0], 1],
                    [v.min[2], v.min[0], 0],
                    [v.step[2], v.step[0], 1],
                );
                let mut tb = vec![0f32; t.len()];
                noise.add_to_volume(&mut tb, &t, 0.25, 0.25, 4.0);
                let sy = v.size[1] as usize;
                for z in 0..v.size[2] {
                    for x in 0..v.size[0] {
                        let val = tb[t.index(z, x, 0)];
                        let at = v.index(x, 0, z);
                        out[at..at + sy].fill(val);
                    }
                }
            }
            S::ConstAdd(s, c) => {
                s.volume(ctx, out, v);
                out.iter_mut().for_each(|o| *o += c);
            }
            S::ConstSub(c, s) => {
                s.volume(ctx, out, v);
                out.iter_mut().for_each(|o| *o = c - *o);
            }
            S::ConstMul(s, c) => {
                s.volume(ctx, out, v);
                out.iter_mut().for_each(|o| *o *= c);
            }
            S::ConstDiv(c, s) => {
                s.volume(ctx, out, v);
                out.iter_mut().for_each(|o| *o = c / *o);
            }
            S::ConstMin(s, c) => {
                s.volume(ctx, out, v);
                out.iter_mut().for_each(|o| {
                    if *c < *o {
                        *o = *c
                    }
                });
            }
            S::ConstMax(s, c) => {
                s.volume(ctx, out, v);
                out.iter_mut().for_each(|o| {
                    if *c > *o {
                        *o = *c
                    }
                });
            }
            S::Binary(op, ch) => {
                ch[0].volume(ctx, out, v);
                let mut r = ctx.take_scratch(n);
                ch[1].volume(ctx, &mut r, v);
                binary_volume(*op, out, &r);
                ctx.give_back(r);
            }
            S::Unary(u, s) => {
                s.volume(ctx, out, v);
                unary_volume(*u, out);
            }
            S::Clamp(s, lo, hi) => {
                s.volume(ctx, out, v);
                out.iter_mut().for_each(|o| *o = clampf(*o, *lo, *hi));
            }
            S::RangeChoice(ch, lo, hi) => {
                ch[1].volume(ctx, out, v);
                let mut input = ctx.take_scratch(n);
                ch[0].volume(ctx, &mut input, v);
                let mut other = ctx.take_scratch(n);
                ch[2].volume(ctx, &mut other, v);
                for ((o, &x), &other) in out.iter_mut().zip(&input).zip(&other) {
                    let inside = (x >= *lo) & (x < *hi);
                    *o = if inside { *o } else { other };
                }
                ctx.give_back(other);
                ctx.give_back(input);
            }
            S::IntervalSelect(input, t, fs) => {
                input.volume(ctx, out, v);
                let bufs: Vec<Vec<f32>> = fs
                    .iter()
                    .map(|f| {
                        let mut b = ctx.take_scratch(n);
                        f.volume(ctx, &mut b, v);
                        b
                    })
                    .collect();
                for i in 0..n {
                    out[i] = bufs[select(t, fs.len(), out[i])][i];
                }
                bufs.into_iter().for_each(|b| ctx.give_back(b));
            }
            S::Lerp(ch) => {
                ch[0].volume(ctx, out, v);
                let mut first = ctx.take_scratch(n);
                ch[1].volume(ctx, &mut first, v);
                let mut second = ctx.take_scratch(n);
                ch[2].volume(ctx, &mut second, v);
                for i in 0..n {
                    let a = out[i];
                    out[i] = if a == 0.0 {
                        first[i]
                    } else if a == 1.0 {
                        second[i]
                    } else {
                        lerp(a, first[i], second[i])
                    };
                }
                ctx.give_back(second);
                ctx.give_back(first);
            }
            S::Distance(..) | S::EndIslands(_) => {
                let mut i = 0;
                for z in 0..v.size[2] {
                    for x in 0..v.size[0] {
                        for y in 0..v.size[1] {
                            out[i] = self.value(ctx, v.block_x(x), v.block_y(y), v.block_z(z));
                            i += 1;
                        }
                    }
                }
            }
            S::Gradient(axis, g, from, factor) => {
                let sy = v.size[1] as usize;
                let at = |i: i32| g.compute(v.min[*axis] + i * v.step[*axis], *from, *factor);
                match *axis {
                    // Столбцы одинаковы: считается первый, остальные — копии.
                    1 => {
                        let (first, rest) = out.split_at_mut(sy);
                        for (y, o) in first.iter_mut().enumerate() {
                            *o = at(y as i32);
                        }
                        for column in rest.chunks_exact_mut(sy) {
                            column.copy_from_slice(first);
                        }
                    }
                    axis => {
                        for (i, column) in out.chunks_exact_mut(sy).enumerate() {
                            let i = i as i32;
                            let c = if axis == 0 {
                                i % v.size[0]
                            } else {
                                i / v.size[0]
                            };
                            column.fill(at(c));
                        }
                    }
                }
            }
            S::Upscale(input, cells) => upscale(input, *cells, ctx, out, v),
            S::SliceX(s, c) => {
                if v.size[0] == 1 && v.min[0] == *c {
                    return s.volume(ctx, out, v);
                }
                let iv = Volume::new([1, v.size[1], v.size[2]], [*c, v.min[1], v.min[2]], v.step);
                let mut b = vec![0f32; iv.len()];
                s.volume(ctx, &mut b, &iv);
                let mut i = 0;
                for z in 0..v.size[2] {
                    for _ in 0..v.size[0] {
                        for y in 0..v.size[1] {
                            out[i] = b[iv.index(0, y, z)];
                            i += 1;
                        }
                    }
                }
            }
            S::SliceY(s, c) => {
                if v.size[1] == 1 && v.min[1] == *c {
                    return s.volume(ctx, out, v);
                }
                let iv = Volume::new([v.size[0], 1, v.size[2]], [v.min[0], *c, v.min[2]], v.step);
                let mut b = vec![0f32; iv.len()];
                s.volume(ctx, &mut b, &iv);
                let sy = v.size[1] as usize;
                for z in 0..v.size[2] {
                    for x in 0..v.size[0] {
                        let at = v.index(x, 0, z);
                        out[at..at + sy].fill(b[iv.index(x, 0, z)]);
                    }
                }
            }
            S::SliceZ(s, c) => {
                if v.size[2] == 1 && v.min[2] == *c {
                    return s.volume(ctx, out, v);
                }
                let iv = Volume::new([v.size[0], v.size[1], 1], [v.min[0], v.min[1], *c], v.step);
                let mut b = vec![0f32; iv.len()];
                s.volume(ctx, &mut b, &iv);
                let mut i = 0;
                for _ in 0..v.size[2] {
                    for x in 0..v.size[0] {
                        for y in 0..v.size[1] {
                            out[i] = b[iv.index(x, y, 0)];
                            i += 1;
                        }
                    }
                }
            }
            S::SliceXz(s, cx, cz) => {
                if v.size[0] == 1 && v.size[2] == 1 && v.min[0] == *cx && v.min[2] == *cz {
                    return s.volume(ctx, out, v);
                }
                let iv = Volume::new([1, v.size[1], 1], [*cx, v.min[1], *cz], v.step);
                let mut b = vec![0f32; iv.len()];
                s.volume(ctx, &mut b, &iv);
                for y in 0..v.size[1] {
                    let val = b[iv.index(0, y, 0)];
                    let mut at = v.index(0, y, 0);
                    for _ in 0..v.size[0] * v.size[2] {
                        out[at] = val;
                        at += v.size[1] as usize;
                    }
                }
            }
            S::FindTop(ch, lo, h) => {
                assert_eq!(v.size[1], 1, "find_top_surface: sizeY must be 1");
                ch[1].volume(ctx, out, v);
                let mut i = 0;
                for z in 0..v.size[2] {
                    let bz = v.block_z(z);
                    for x in 0..v.size[0] {
                        let bx = v.block_x(x);
                        out[i] = find_top(&ch[0], ctx, bx, bz, out[i], *lo, *h);
                        i += 1;
                    }
                }
            }
            S::Spline(spl, coords) => {
                let mut bufs: Vec<Option<Vec<f32>>> = (0..coords.len()).map(|_| None).collect();
                for (i, o) in out.iter_mut().enumerate() {
                    *o = spline_eval(spl, &mut |c| {
                        if bufs[c].is_none() {
                            let mut b = ctx.take_scratch(n);
                            coords[c].volume(ctx, &mut b, v);
                            bufs[c] = Some(b);
                        }
                        bufs[c].as_ref().unwrap()[i]
                    });
                }
                bufs.into_iter().flatten().for_each(|b| ctx.give_back(b));
            }
            S::Cached(id, input) => {
                let cell = ctx.cell(*id);
                if cell.vol != Some(*v) {
                    let mut buf = std::mem::take(&mut cell.buf);
                    cell.vol = None;
                    buf.clear();
                    buf.resize(n, 0.0);
                    input.volume(ctx, &mut buf, v);
                    let cell = ctx.cell(*id);
                    cell.buf = buf;
                    cell.vol = Some(*v);
                }
                out.copy_from_slice(&ctx.cell(*id).buf);
            }
        }
    }
}

fn select(t: &[f32], count: usize, v: f32) -> usize {
    t.iter().position(|&th| v < th).unwrap_or(count - 1)
}

fn find_top(density: &S, ctx: &mut Ctx, x: i32, z: i32, upper: f32, lo: i32, h: i32) -> f32 {
    let top = (upper / h as f32).floor() as i32 * h;
    if top <= lo {
        return lo as f32;
    }
    let mut y = top;
    while y >= lo {
        if density.value(ctx, x, y, z) > 0.0 {
            return y as f32;
        }
        y -= h;
    }
    lo as f32
}

/// `Upscaler.Coefficients.Linear`: веса `1 - t` и `t`, а не `a + t * (b - a)` —
/// последний знак у этих двух записей разный.
#[inline(always)]
fn blend(t: f32, a: f32, b: f32) -> f32 {
    (1.0 - t) * a + t * b
}

/// Как одна ось объёма ложится на сетку (`UpscaleFunction.Axis.planUpsample`).
struct AxisPlan {
    /// Все точки оси — узлы сетки: переходить не между чем.
    exact: bool,
    /// Узлы: сколько, откуда и с каким шагом.
    samples: i32,
    from: i32,
    step: i32,
    /// Клетки на выходе: сколько, где начинается первая и сколько в клетке точек.
    cells: i32,
    first: i32,
    cell: i32,
}

/// `None` — шаг объёма не укладывается в клетку.
fn plan_axis(cell: i32, min: i32, size: i32, step: i32) -> Option<AxisPlan> {
    let step = if size == 1 { cell } else { step };
    let max = min + (size - 1) * step;
    let on_grid = |v: i32| v.rem_euclid(cell) == 0;
    if on_grid(min) && on_grid(step) {
        return Some(AxisPlan {
            exact: true,
            samples: size,
            from: min,
            step,
            cells: size,
            first: 0,
            cell: 1,
        });
    }
    if cell % step != 0 {
        return None;
    }
    let (lo, hi) = (min.div_euclid(cell), max.div_euclid(cell));
    let last = hi + i32::from(!on_grid(max));
    let shift = lo * cell - min;
    let (first, points) = if size == 1 || step == 1 {
        (shift, cell)
    } else if shift % step == 0 {
        (shift / step, cell / step)
    } else {
        return None;
    };
    Some(AxisPlan {
        exact: false,
        samples: last - lo + 1,
        from: lo * cell,
        step: cell,
        cells: hi - lo + 1,
        first,
        cell: points,
    })
}

/// `UpscaleFunction.Sampler.sampleVolume`.
fn upscale(input: &S, cells: [i32; 3], ctx: &mut Ctx, out: &mut [f32], v: &Volume) {
    let plan = |v: &Volume, a: usize| plan_axis(cells[a], v.min[a], v.size[a], v.step[a]);
    if let (Some(x), Some(y), Some(z)) = (plan(v, 0), plan(v, 1), plan(v, 2)) {
        return upscale_planned(input, &[x, y, z], ctx, out, v);
    }
    // Шаг не кратен клетке: считаем каждый блок и берём нужные.
    let bv = Volume::blocks([0, 1, 2].map(|a| (v.size[a] - 1) * v.step[a] + 1), v.min);
    let whole = [0, 1, 2].map(|a| plan(&bv, a).expect("шаг 1 делит любую клетку"));
    let mut b = vec![0f32; bv.len()];
    upscale_planned(input, &whole, ctx, &mut b, &bv);
    for z in 0..v.size[2] {
        for x in 0..v.size[0] {
            for y in 0..v.size[1] {
                out[v.index(x, y, z)] = b[bv.index(x * v.step[0], y * v.step[1], z * v.step[2])];
            }
        }
    }
}

/// `PolymorphicUpscaler.doUpscale` для линейного перехода: сначала X, затем Z,
/// затем Y.
fn upscale_planned(input: &S, plan: &[AxisPlan; 3], ctx: &mut Ctx, out: &mut [f32], v: &Volume) {
    if plan.iter().all(|a| a.exact) {
        return input.volume(ctx, out, v);
    }
    let [px, py, pz] = plan;
    let cv = Volume::new(
        [px.samples, py.samples, pz.samples],
        [px.from, py.from, pz.from],
        [px.step, py.step, pz.step],
    );
    let mut cb = ctx.take_scratch(cv.len());
    let t = crate::prof().then(std::time::Instant::now);
    input.volume(ctx, &mut cb, &cv);
    if let Some(t) = t {
        CORNERS.with(|c| c.set(c.get() + t.elapsed().as_secs_f64() * 1000.0));
    }
    // Точки клетки, попавшие в объём: от и до (не включая).
    let clip = |a: usize, cell: i32| {
        let start = plan[a].first + cell * plan[a].cell;
        (start, (-start).max(0), plan[a].cell.min(v.size[a] - start))
    };
    let next = |a: usize, cell: i32| (cell + 1).min(plan[a].samples - 1);
    let (inv_y, inv_z) = (1.0 / py.cell as f32, 1.0 / pz.cell as f32);
    for cz in 0..pz.cells {
        let nz = next(2, cz);
        let (oz, z0, z1) = clip(2, cz);
        for cx in 0..px.cells {
            let nx = next(0, cx);
            let (ox, x0, x1) = clip(0, cx);
            for cy in 0..py.cells {
                let ny = next(1, cy);
                let (oy, y0, y1) = clip(1, cy);
                // Углы: пары по X для (y, z), (y + 1, z), (y, z + 1), (y + 1, z + 1).
                let pair = |y, z| (cb[cv.index(cx, y, z)], cb[cv.index(nx, y, z)]);
                let corners = [pair(cy, cz), pair(ny, cz), pair(cy, nz), pair(ny, nz)];
                for x in x0..x1 {
                    let tx = x as f32 / px.cell as f32;
                    let [near, near_up, far, far_up] = corners.map(|(a, b)| blend(tx, a, b));
                    for z in z0..z1 {
                        let at = v.index(ox + x, oy + y0, oz + z);
                        let column = &mut out[at..at + (y1 - y0) as usize];
                        if py.exact {
                            // `fillCellZy`: без перехода по Y ось Z идёт наклоном.
                            let slope = (far - near) * inv_z;
                            column.fill(near + slope * z as f32);
                            continue;
                        }
                        let tz = z as f32 / pz.cell as f32;
                        let low = blend(tz, near, far);
                        let slope = (blend(tz, near_up, far_up) - low) * inv_y;
                        for (o, y) in column.iter_mut().zip(y0..) {
                            *o = low + slope * y as f32;
                        }
                    }
                }
            }
        }
    }
    ctx.give_back(cb);
}

/// `EndIslandFunction.getHeightValue`: деление и остаток — как в Java, к нулю.
fn end_height(noise: &noise::Simplex, section_x: i32, section_z: i32) -> f32 {
    let chunk_x = section_x / 2;
    let chunk_z = section_z / 2;
    let sub_x = section_x % 2;
    let sub_z = section_z % 2;
    let mut doffs = -100.0f32;
    for xo in -12..=12i64 {
        for zo in -12..=12i64 {
            let total_x = chunk_x as i64 + xo;
            let total_z = chunk_z as i64 + zo;
            if total_x * total_x + total_z * total_z > 4096
                && noise.get(total_x as f64, total_z as f64) < -0.9
            {
                let size =
                    ((total_x as f32).abs() * 3439.0 + (total_z as f32).abs() * 147.0) % 13.0 + 9.0;
                let xd = sub_x as f32 - (xo * 2) as f32;
                let zd = sub_z as f32 - (zo * 2) as f32;
                let d = 100.0 - (((xd * xd + zd * zd) as f64).sqrt() as f32) * size;
                doffs = doffs.max(d.clamp(-100.0, 80.0));
            }
        }
    }
    doffs
}

thread_local! {
    /// PROF: время вычисления углов клеток в `upscale`, мс.
    pub static CORNERS: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}
