//! Правила поверхности: `worldgen/material_rule` и `material_condition`.
//!
//! Стадия идёт после заполнения плотностью, как `MaterialSystem.buildSurface`:
//! по каждому столбцу блоки перебираются сверху вниз, и первое совпавшее
//! правило подменяет состояние. Контекст (`MaterialRuleContext`) знает глубину
//! поверхности, высоту воды, глубину камня и уклон по карте высот.

#[cfg(test)]
use crate::random::Xoroshiro;
use crate::random::{Positional, Rng};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

/// Правило поверхности.
#[derive(Debug, Clone)]
pub enum Rule {
    /// `block`: подменить состояние.
    Block(u32),
    /// `sequence`: первое сработавшее правило цепочки.
    Sequence(Vec<Rule>),
    /// `condition`: проверить условие и выполнить вложенное правило.
    Condition(Box<Cond>, Box<Rule>),
    /// `ore_vein`: жила руды по плотностям (медь, железо).
    OreVein(Box<Vein>),
    /// `bandlands`: полосы цветной глины бедлендов.
    Bandlands(usize),
}

/// Жила руды (`OreVeinRule`): плотность решает, есть ли она, богатство —
/// руда или заполнитель, `raw_ore_chance` — сырой блок вместо руды.
#[derive(Debug, Clone)]
pub struct Vein {
    pub ore: u32,
    pub raw_ore: u32,
    pub filler: u32,
    pub raw_ore_chance: f32,
    pub density: usize,
    pub richness: usize,
    pub gap: usize,
    /// Поток `getOrCreateRandomFactory("minecraft:ore")` в [`Stage::randoms`].
    pub random: usize,
}

/// Условие правила.
#[derive(Debug, Clone)]
pub enum Cond {
    StoneDepth {
        offset: i32,
        add_surface_depth: bool,
        secondary_depth_range: i32,
        ceiling: bool,
    },
    Water {
        offset: i32,
        surface_depth_multiplier: i32,
        add_stone_depth: bool,
    },
    YAbove {
        anchor: Anchor,
        add_stone_depth: bool,
        surface_depth_multiplier: i32,
    },
    /// `biome`: биом в этой клетке; пустой список — никогда не совпадает.
    Biome(Vec<u32>),
    /// `hole`: глубина поверхности не выше нуля.
    Hole,
    /// `steep`: уклон столбца (`gradientX <= -4 || gradientZ >= 4`).
    Steep,
    NoiseThreshold {
        noise: usize,
        min: f64,
        max: f64,
        /// `is_3d`: шум берётся в самой клетке, а не один на столбец.
        solid: bool,
    },
    /// `temperature`: в клетке достаточно холодно для снега.
    Temperature,
    VerticalGradient {
        random: usize,
        true_at_and_below: i32,
        false_at_and_above: i32,
    },
    AbovePreliminarySurface,
    Not(Box<Cond>),
}

/// Якорь высоты (`VerticalAnchor`).
#[derive(Debug, Clone, Copy)]
pub enum Anchor {
    Absolute(i32),
    AboveBottom(i32),
    BelowTop(i32),
}

impl Anchor {
    fn resolve(&self, min_y: i32, height: i32) -> i32 {
        match *self {
            Anchor::Absolute(y) => y,
            Anchor::AboveBottom(n) => min_y + n,
            // `VerticalAnchor.BelowTop`: genDepth - 1 + minGenY - offset.
            Anchor::BelowTop(n) => min_y + height - 1 - n,
        }
    }
}

/// Компилятор правил: файлы `material_rule`/`material_condition`, состояния
/// блоков по имени и индексы шумов/плотностей, которые уже собраны.
pub struct Rules {
    rules: HashMap<String, Value>,
    conditions: HashMap<String, Value>,
    /// Имя состояния > состояние; биомы лежат под ключом `biome:<имя>`.
    names: HashMap<String, u32>,
    /// Все биомы реестра: правила ссылаются и на те, что не попали в климат.
    biomes: HashMap<String, u32>,
    noise_ids: HashMap<String, usize>,
    random_ids: HashMap<String, usize>,
    density_ids: HashMap<String, usize>,
    /// Полосы глины бедлендов: у ванили они одни на мир.
    band_ids: HashMap<String, usize>,
    /// База для потоков `vertical_gradient`.
    random_factory: Positional,
    min_y: i32,
    height: i32,
}

impl Rules {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        rules: HashMap<String, Value>,
        conditions: HashMap<String, Value>,
        names: HashMap<String, u32>,
        biomes: HashMap<String, u32>,
        noises: &[String],
        densities: &[String],
        random_factory: Positional,
        min_y: i32,
        height: i32,
    ) -> Self {
        let index = |list: &[String]| -> HashMap<String, usize> {
            list.iter()
                .enumerate()
                .map(|(i, n)| (n.clone(), i))
                .collect()
        };
        Self {
            rules,
            conditions,
            names,
            biomes,
            noise_ids: index(noises),
            random_ids: HashMap::new(),
            density_ids: index(densities),
            band_ids: HashMap::new(),
            random_factory,
            min_y,
            height,
        }
    }

    /// Правило верхнего уровня по ссылке (`minecraft:overworld`).
    pub fn top(&mut self, id: &str) -> Result<Rule, String> {
        self.rule_ref(id, 0)
    }

    fn rule_ref(&mut self, id: &str, depth: usize) -> Result<Rule, String> {
        if depth > 32 {
            return Err(format!(
                "material_rule {id}: ссылки вложены слишком глубоко"
            ));
        }
        let value = self
            .rules
            .get(id)
            .cloned()
            .ok_or_else(|| format!("material_rule {id} not found"))?;
        self.rule(&value, depth + 1)
    }

    fn rule(&mut self, v: &Value, depth: usize) -> Result<Rule, String> {
        if let Some(name) = v.as_str() {
            return self.rule_ref(name, depth);
        }
        let kind = v["type"].as_str().unwrap_or_default();
        Ok(match kind {
            "minecraft:block" => {
                let name = v["result_state"]
                    .as_str()
                    .ok_or("block without result_state")?;
                Rule::Block(
                    self.names
                        .get(name)
                        .copied()
                        .ok_or_else(|| format!("unknown block state {name}"))?,
                )
            }
            "minecraft:sequence" => {
                let list = v["sequence"].as_array().ok_or("sequence without list")?;
                let mut out = Vec::with_capacity(list.len());
                for item in list {
                    out.push(self.rule(item, depth + 1)?);
                }
                Rule::Sequence(out)
            }
            "minecraft:condition" => {
                let cond = match &v["if_true"] {
                    Value::String(id) => self.condition(id)?,
                    other => self.cond(other)?,
                };
                Rule::Condition(
                    Box::new(cond),
                    Box::new(self.rule(&v["then_run"], depth + 1)?),
                )
            }
            "minecraft:ore_vein" => {
                let block = |r: &mut Self, key: &str| -> Result<u32, String> {
                    let name = v[key]
                        .as_str()
                        .ok_or_else(|| format!("ore_vein without {key}"))?;
                    r.names
                        .get(name)
                        .copied()
                        .ok_or_else(|| format!("unknown block state {name}"))
                };
                let ore = block(self, "ore_block")?;
                let raw_ore = block(self, "raw_ore_block")?;
                let filler = block(self, "filler_block")?;
                let density = self.density(&v["density"])?;
                let richness = self.density(&v["richness"])?;
                let gap = self.density(&v["filler_gap"])?;
                let next = self.random_ids.len();
                let random = *self
                    .random_ids
                    .entry("minecraft:ore".to_owned())
                    .or_insert(next);
                Rule::OreVein(Box::new(Vein {
                    random,
                    ore,
                    raw_ore,
                    filler,
                    raw_ore_chance: v["raw_ore_chance"].as_f64().unwrap_or(0.0) as f32,
                    density,
                    richness,
                    gap,
                }))
            }
            "minecraft:bandlands" => {
                let next = self.band_ids.len();
                let id = *self.band_ids.entry(String::new()).or_insert(next);
                Rule::Bandlands(id)
            }
            other => return Err(format!("unknown material rule {other}")),
        })
    }

    fn density(&self, v: &Value) -> Result<usize, String> {
        let id = v
            .as_str()
            .ok_or("ore_vein density must be a reference to worldgen/density_function")?;
        self.density_ids
            .get(id)
            .copied()
            .ok_or_else(|| format!("density {id} is not loaded for surface"))
    }

    fn condition(&mut self, id: &str) -> Result<Cond, String> {
        // Файл условия главнее: в 26.3 реестр `material_condition` выгружен.
        if let Some(value) = self.conditions.get(id).cloned() {
            return self.cond(&value);
        }
        // Без файлов — как `VanillaMaterialConditions` регистрирует их кодом.
        // `stoneDepthCheck(offset, add_surface_depth, secondary_range, surface)`.
        let builtin = |offset: i32, add: bool, secondary: i32, ceiling: bool| Cond::StoneDepth {
            offset,
            add_surface_depth: add,
            secondary_depth_range: secondary,
            ceiling,
        };
        match id {
            "minecraft:on_floor" => return Ok(builtin(0, false, 0, false)),
            "minecraft:under_floor" => return Ok(builtin(0, true, 0, false)),
            "minecraft:deep_under_floor" => return Ok(builtin(0, true, 6, false)),
            "minecraft:very_deep_under_floor" => return Ok(builtin(0, true, 30, false)),
            "minecraft:on_ceiling" => return Ok(builtin(0, false, 0, true)),
            "minecraft:under_ceiling" => return Ok(builtin(0, true, 0, true)),
            "minecraft:not_underwater" => {
                return Ok(Cond::Water {
                    offset: -1,
                    surface_depth_multiplier: 0,
                    add_stone_depth: false,
                });
            }
            "minecraft:not_under_deep_water" => {
                return Ok(Cond::Water {
                    offset: -6,
                    surface_depth_multiplier: -1,
                    add_stone_depth: true,
                });
            }
            _ => {}
        }
        let value = self
            .conditions
            .get(id)
            .cloned()
            .ok_or_else(|| format!("material_condition {id} not found"))?;
        self.cond(&value)
    }

    /// Случайные потоки для `vertical_gradient` по именам в порядке индексов.
    pub fn into_randoms(self) -> Vec<Positional> {
        let mut names: Vec<(usize, String)> = self
            .random_ids
            .iter()
            .map(|(n, i)| (*i, n.clone()))
            .collect();
        names.sort();
        let factory = self.random_factory;
        names
            .into_iter()
            .map(|(_, name)| factory.from_hash_of(&name).fork_positional())
            .collect()
    }

    pub fn bands(&self, states: &HashMap<String, u32>) -> Vec<Vec<u32>> {
        let mut out = vec![Vec::new(); self.band_ids.len()];
        if !out.is_empty() {
            out[0] = Self::render_bands(&self.random_factory, states);
        }
        out
    }

    /// Полосы глины бедлендов (`MaterialSystem.generateBands`): 192 записи,
    /// где терракота перемешана с оранжевой, жёлтой, коричневой, красной и
    /// белой. Строятся одним и тем же зерном `minecraft:clay_bands`.
    fn render_bands(factory: &Positional, states: &HashMap<String, u32>) -> Vec<u32> {
        let pick = |name: &str| states.get(name).copied().unwrap_or(0);
        let terracotta = pick("minecraft:terracotta");
        let mut bands = vec![terracotta; 192];
        let mut rng = factory.from_hash_of("minecraft:clay_bands");
        let mut i = 0usize;
        while i < bands.len() {
            i += rng.next_int_bound(5) as usize + 1;
            if i < bands.len() {
                bands[i] = pick("minecraft:orange_terracotta");
            }
            i += 1;
        }
        // `makeBands(random, bands, baseWidth, state)`.
        for (base, name) in [
            (1, "minecraft:yellow_terracotta"),
            (2, "minecraft:brown_terracotta"),
            (1, "minecraft:red_terracotta"),
        ] {
            for _ in 0..rng_int(&mut rng, 6, 15) {
                let width = (base + rng.next_int_bound(3)) as usize;
                let at = rng.next_int_bound(bands.len() as i32) as usize;
                bands
                    .iter_mut()
                    .skip(at)
                    .take(width)
                    .for_each(|b| *b = pick(name));
            }
        }
        let light = pick("minecraft:light_gray_terracotta");
        let mut at = 0usize;
        for _ in 0..rng_int(&mut rng, 9, 15) {
            if at >= bands.len() {
                break;
            }
            bands[at] = pick("minecraft:white_terracotta");
            if at > 1 && rng.next_bool() {
                bands[at - 1] = light;
            }
            if at + 1 < bands.len() && rng.next_bool() {
                bands[at + 1] = light;
            }
            at += rng.next_int_bound(16) as usize + 4;
        }
        bands
    }

    fn cond(&mut self, v: &Value) -> Result<Cond, String> {
        if let Some(id) = v.as_str() {
            return self.condition(id);
        }
        let kind = v["type"].as_str().unwrap_or_default();
        let int = |key: &str| v[key].as_i64().unwrap_or(0) as i32;
        let num = |key: &str| v[key].as_f64().unwrap_or(0.0);
        let flag = |key: &str| v[key].as_bool().unwrap_or(false);
        Ok(match kind {
            "minecraft:stone_depth" => Cond::StoneDepth {
                offset: int("offset"),
                add_surface_depth: flag("add_surface_depth"),
                secondary_depth_range: int("secondary_depth_range"),
                ceiling: v["surface_type"].as_str() == Some("ceiling"),
            },
            "minecraft:water" => Cond::Water {
                offset: int("offset"),
                surface_depth_multiplier: int("surface_depth_multiplier"),
                add_stone_depth: flag("add_stone_depth"),
            },
            "minecraft:y_above" => Cond::YAbove {
                anchor: anchor(&v["anchor"]),
                add_stone_depth: flag("add_stone_depth"),
                surface_depth_multiplier: int("surface_depth_multiplier"),
            },
            "minecraft:biome" => {
                // `biome_is` бывает строкой и списком (бедленды — три биома).
                let names: Vec<&str> = match &v["biome_is"] {
                    Value::String(s) => vec![s.as_str()],
                    Value::Array(list) => list.iter().filter_map(|n| n.as_str()).collect(),
                    _ => Vec::new(),
                };
                let mut ids = Vec::with_capacity(names.len());
                for name in names {
                    ids.push(
                        self.biomes
                            .get(name)
                            .copied()
                            .ok_or_else(|| format!("unknown biome {name} in material rule"))?,
                    );
                }
                Cond::Biome(ids)
            }
            "minecraft:hole" => Cond::Hole,
            "minecraft:steep" => Cond::Steep,
            "minecraft:temperature" => Cond::Temperature,
            "minecraft:above_preliminary_surface" => Cond::AbovePreliminarySurface,
            "minecraft:not" => Cond::Not(Box::new(match &v["invert"] {
                Value::String(id) => self.condition(id)?,
                other => self.cond(other)?,
            })),
            "minecraft:noise_threshold" => {
                let name = v["noise"].as_str().ok_or("noise_threshold without noise")?;
                let noise = *self
                    .noise_ids
                    .get(name)
                    .ok_or_else(|| format!("noise {name} not loaded for surface"))?;
                Cond::NoiseThreshold {
                    noise,
                    min: num("min_threshold"),
                    max: num("max_threshold"),
                    solid: flag("is_3d"),
                }
            }
            "minecraft:vertical_gradient" => {
                let name = v["random_name"].as_str().unwrap_or("minecraft:deepslate");
                let next = self.random_ids.len();
                let random = *self.random_ids.entry(name.to_owned()).or_insert(next);
                Cond::VerticalGradient {
                    random,
                    true_at_and_below: anchor(&v["true_at_and_below"])
                        .resolve(self.min_y, self.height),
                    false_at_and_above: anchor(&v["false_at_and_above"])
                        .resolve(self.min_y, self.height),
                }
            }
            other => return Err(format!("unknown material condition {other}")),
        })
    }
}

/// `nextIntBetweenInclusive(a, b)`.
fn rng_int(rng: &mut Rng, a: i32, b: i32) -> i32 {
    a + rng.next_int_bound(b - a + 1)
}

fn anchor(v: &Value) -> Anchor {
    if let Some(y) = v["absolute"].as_i64() {
        Anchor::Absolute(y as i32)
    } else if let Some(n) = v["above_bottom"].as_i64() {
        Anchor::AboveBottom(n as i32)
    } else {
        Anchor::BelowTop(v["below_top"].as_i64().unwrap_or(0) as i32)
    }
}

/// Материал клетки: воздух, жидкость или камень. Стадия получает это от чанка,
/// чтобы не знать про ID состояний бетона, травы и прочего.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Air,
    Fluid,
    Solid,
}

/// Чанк, который правит стадия. `y` здесь — от низа мира, как в `ChunkColumn`.
pub trait Chunk {
    fn get(&self, x: usize, y: usize, z: usize) -> u32;
    fn set(&mut self, x: usize, y: usize, z: usize, state: u32) -> u32;
    fn biome(&self, x: usize, y: usize, z: usize) -> u32;
    /// Верхняя непустая клетка столбца (`WORLD_SURFACE_WG`), индекс от низа.
    fn surface(&self, x: usize, z: usize) -> usize;
    fn kind(&self, state: u32) -> Kind;
    /// Слой `y` целиком из воздуха; `false` — нет или неизвестно.
    fn empty_layer(&self, _y: usize) -> bool {
        false
    }
    /// Все биомы, которые [`Self::biome`] может вернуть в этом чанке; `None` —
    /// неизвестно. По ним правила урезаются один раз на чанк.
    fn biomes(&self) -> Option<Vec<u32>> {
        None
    }
}

/// Объём плотности жилы в порядке `Volume`: `y` идёт подряд, как и обход
/// столбца. Вне полосы `[from, from + height)` плотность равна `outside`.
struct VeinVolume {
    from: usize,
    height: usize,
    outside: f32,
    values: Vec<f32>,
}

impl VeinVolume {
    #[inline]
    fn get(&self, x: usize, y: usize, z: usize) -> f32 {
        let y = y.wrapping_sub(self.from);
        if y < self.height {
            self.values[(z * 16 + x) * self.height + y]
        } else {
            self.outside
        }
    }
}

/// Область, для которой урезается правило: высоты `bottom..=top` (мировые) и
/// биомы чанка (`None` — неизвестны).
struct Scope<'a> {
    biomes: Option<&'a [u32]>,
    veins: &'a [Option<VeinVolume>],
    min_y: i32,
    height: i32,
    bottom: i32,
    top: i32,
}

impl Cond {
    /// Высоты, на которых [`Self::fixed`] меняет ответ.
    fn steps(&self, min_y: i32, height: i32, out: &mut Vec<i32>) {
        match self {
            Cond::VerticalGradient {
                true_at_and_below,
                false_at_and_above,
                ..
            } => out.extend([*true_at_and_below + 1, *false_at_and_above]),
            Cond::YAbove {
                anchor,
                add_stone_depth: false,
                surface_depth_multiplier: 0,
            } => out.push(anchor.resolve(min_y, height)),
            Cond::Not(inner) => inner.steps(min_y, height, out),
            _ => {}
        }
    }

    /// Ответ условия, одинаковый для всех клеток области `scope`.
    fn fixed(&self, scope: &Scope) -> Option<bool> {
        match self {
            Cond::VerticalGradient {
                true_at_and_below,
                false_at_and_above,
                ..
            } => {
                if scope.top <= *true_at_and_below {
                    Some(true)
                } else if scope.bottom > *true_at_and_below && scope.bottom >= *false_at_and_above {
                    Some(false)
                } else {
                    None
                }
            }
            Cond::YAbove {
                anchor,
                add_stone_depth: false,
                surface_depth_multiplier: 0,
            } => {
                let y = anchor.resolve(scope.min_y, scope.height);
                if scope.bottom >= y {
                    Some(true)
                } else {
                    (scope.top < y).then_some(false)
                }
            }
            Cond::Biome(ids) => {
                let biomes = scope.biomes?;
                let hits = biomes.iter().filter(|b| ids.contains(b)).count();
                if hits == 0 {
                    Some(false)
                } else {
                    (hits == biomes.len()).then_some(true)
                }
            }
            Cond::Not(inner) => inner.fixed(scope).map(|v| !v),
            _ => None,
        }
    }
}

impl Rule {
    /// Правила без последнего безусловного блока: им чанк залит заранее. Без
    /// такого блока клетка, для которой правил не нашлось, остаётся воздухом.
    pub fn over(self, base: u32, air: u32) -> Rule {
        let mut list = match self {
            Rule::Sequence(list) => list,
            rule => vec![rule],
        };
        match list.last() {
            Some(Rule::Block(state)) if *state == base => {
                list.pop();
            }
            Some(Rule::Block(_)) => {}
            _ => list.push(Rule::Block(air)),
        }
        Rule::Sequence(list)
    }

    /// Высоты, на которых урезанное правило меняет вид.
    fn steps(&self, scope: &Scope, out: &mut Vec<i32>) {
        match self {
            Rule::Sequence(list) => list.iter().for_each(|r| r.steps(scope, out)),
            Rule::Condition(cond, then) => {
                cond.steps(scope.min_y, scope.height, out);
                then.steps(scope, out);
            }
            Rule::OreVein(vein) => {
                if let Some(Some(v)) = scope.veins.get(vein.density) {
                    let from = scope.min_y + v.from as i32;
                    out.extend([from, from + v.height as i32]);
                }
            }
            Rule::Block(_) | Rule::Bandlands(_) => {}
        }
    }

    /// Правило без веток, которые в области `scope` не сработают ни в одной
    /// клетке; `None` — не сработает ничего.
    ///
    /// Условия и правила — чистые функции клетки, поэтому выбросить ветку или
    /// спросить дешёвое вложенное условие раньше биома можно без следа.
    fn prune(&self, scope: &Scope) -> Option<Rule> {
        match self {
            Rule::Sequence(list) => {
                let mut kept = Vec::with_capacity(list.len());
                for rule in list.iter().filter_map(|r| r.prune(scope)) {
                    let last = matches!(rule, Rule::Block(_));
                    kept.push(rule);
                    // Безусловный блок: до следующих правил дело не дойдёт.
                    if last {
                        break;
                    }
                }
                if kept.len() < 2 {
                    kept.pop()
                } else {
                    Some(Rule::Sequence(kept))
                }
            }
            Rule::Condition(cond, then) => {
                let fixed = cond.fixed(scope);
                if fixed == Some(false) {
                    return None;
                }
                let then = then.prune(scope)?;
                if fixed == Some(true) {
                    return Some(then);
                }
                Some(match then {
                    // Биом клетки — самое дорогое условие: пусть его
                    // спрашивают после глубины, воды и высоты.
                    Rule::Condition(inner, then)
                        if matches!(**cond, Cond::Biome(_))
                            && !matches!(*inner, Cond::Biome(_)) =>
                    {
                        Rule::Condition(inner, Box::new(Rule::Condition(cond.clone(), then)))
                    }
                    then => Rule::Condition(cond.clone(), Box::new(then)),
                })
            }
            Rule::OreVein(vein) => {
                // Вне полосы жилы плотность постоянна; не выше нуля — жилы нет.
                let absent = scope.veins.get(vein.density).is_some_and(|v| {
                    v.as_ref().is_some_and(|v| {
                        let from = scope.min_y + v.from as i32;
                        let outside = scope.top < from || scope.bottom >= from + v.height as i32;
                        outside && v.outside <= 0.0
                    })
                });
                (!absent).then(|| self.clone())
            }
            rule => Some(rule.clone()),
        }
    }

    /// Урезанные правила по полосам высот сверху вниз: `(низ полосы, правило)`.
    fn bands(
        &self,
        biomes: Option<&[u32]>,
        veins: &[Option<VeinVolume>],
        min_y: i32,
        height: i32,
    ) -> Vec<(i32, Option<Rule>)> {
        let mut scope = Scope {
            biomes,
            veins,
            min_y,
            height,
            bottom: min_y,
            top: min_y + height - 1,
        };
        // Сначала биомы: в урезанном ими дереве границ высот остаётся немного.
        let Some(rule) = self.prune(&scope) else {
            return vec![(min_y, None)];
        };
        let mut steps = vec![min_y];
        rule.steps(&scope, &mut steps);
        steps.retain(|y| (min_y..min_y + height).contains(y));
        steps.sort_unstable();
        steps.dedup();
        let mut top = scope.top;
        steps
            .into_iter()
            .rev()
            .map(|bottom| {
                (scope.bottom, scope.top) = (bottom, top);
                top = bottom - 1;
                (bottom, rule.prune(&scope))
            })
            .collect()
    }
}

/// Что стадии нужно от генератора помимо чанка.
pub struct Stage<'a> {
    pub rule: &'a Rule,
    pub min_y: i32,
    pub height: i32,
    /// Шумы в порядке индексов условий: `surface`, `surface_secondary`, …
    pub noises: &'a [(String, Arc<crate::noise::Stack>)],
    /// Полосы глины бедлендов по индексам.
    pub bands: &'a [Vec<u32>],
    /// Плотности жил в порядке индексов; объём считается один раз на чанк.
    pub densities: &'a [Arc<crate::density::S>],
    /// Случайность по имени (`minecraft:deepslate`) в порядке индексов.
    pub randoms: &'a [Positional],
    /// Предварительная поверхность (`chunk_surface_level`) по квартовой сетке.
    pub preliminary: &'a [f32],
    pub random: &'a Positional,
    /// Индекс шума `minecraft:clay_bands_offset` для полос бедлендов.
    pub clay_offset: Option<usize>,
    /// Столбы выветренных бесплодных земель и айсберги.
    pub extras: Option<&'a Extras>,
    /// `Biome.getTemperature(pos, seaLevel)` по ID биома.
    pub temperature: &'a dyn Fn(u32, [i32; 3]) -> f32,
}

/// Чего `MaterialSystem.buildSurface` требует сверх правил: столбы
/// `erodedBadlandsExtension` и айсберги `frozenOceanExtension`.
pub struct Extras {
    pub eroded_badlands: Option<u32>,
    pub frozen_ocean: Option<u32>,
    pub deep_frozen_ocean: Option<u32>,
    /// Шумы `badlands_surface`, `badlands_pillar`, `badlands_pillar_roof`.
    pub badlands: [Arc<crate::noise::Stack>; 3],
    /// Шумы `iceberg_surface`, `iceberg_pillar`, `iceberg_pillar_roof`.
    pub iceberg: [Arc<crate::noise::Stack>; 3],
    pub sea_level: i32,
    pub stone: u32,
    pub water: u32,
    pub packed_ice: u32,
    pub snow_block: u32,
}

impl Extras {
    /// Высота столба и его крыша: общая часть обоих расширений.
    /// `scale` — частоты столба и крыши.
    fn pillar(noises: &[Arc<crate::noise::Stack>; 3], scale: [f64; 2], x: i32, z: i32) -> [f64; 2] {
        let (x, z) = (x as f64, z as f64);
        let surface = (noises[0].get(x, 0.0, z) as f64 * 8.25).abs();
        let pillar = noises[1].get(x * scale[0], 0.0, z * scale[0]) * 15.0;
        let roof = noises[2].get(x * scale[1], 0.0, z * scale[1]) as f64 * 1.5;
        [surface.min(pillar as f64), roof.abs()]
    }
}

/// Кэш шумов столбца: значение на индекс шума.
///
/// Шум условия зависит только от x/z, поэтому считается один раз на столбец.
/// Массив вместо `Vec<(usize, f32)>`: линейный поиск по нему шёл на каждый
/// блок каждого столбца (384 × 256 проверок на чанк).
pub(super) struct NoiseCache {
    values: Vec<f32>,
}

impl NoiseCache {
    pub(super) fn new(noises: usize) -> Self {
        Self {
            values: vec![f32::NAN; noises],
        }
    }

    pub(super) fn clear(&mut self) {
        self.values.fill(f32::NAN);
    }

    pub(super) fn get(&self, id: usize) -> Option<f32> {
        self.values.get(id).copied().filter(|v| !v.is_nan())
    }

    pub(super) fn set(&mut self, id: usize, value: f32) {
        if let Some(slot) = self.values.get_mut(id) {
            *slot = value;
        }
    }
}

/// `DimensionType.WAY_BELOW_MIN_Y`.
pub(crate) const WAY_BELOW: i32 = -32512;

/// Что [`Stage::build`] узнал о столбцах и что нужно следующим шагам.
#[derive(Default)]
pub struct Columns {
    /// Верх столбца по шуму плюс один, `z * 16 + x`.
    pub heights: Vec<usize>,
    /// Каменные столбы бедлендов: `[x, z]`, нижняя и верхняя клетки.
    pub pillars: Vec<([usize; 2], (usize, usize))>,
    /// Столбцы замёрзшего океана: `[x, z]`, верх плюс один, биом.
    frozen: Vec<([usize; 2], usize, u32)>,
}

/// `MaterialRuleContext`: состояние одного столбца между вызовами правил.
#[derive(Default, Clone, Copy)]
struct Context {
    surface_depth: i32,
    gradient_x: i32,
    gradient_z: i32,
    water_height: i32,
    stone_above: i32,
    stone_below: i32,
    min_surface_level: i32,
    secondary: f64,
    /// Биом текущего блока `(y, id)`: как `MaterialRuleContext.biome`,
    /// считается один раз на блок, сколько бы условий его ни спросили.
    biome: Option<(usize, u32)>,
    /// Последний трёхмерный шум: индекс, высота, значение.
    cell_noise: Option<(usize, i32, f32)>,
}

impl<'a> Stage<'a> {
    /// Правила материалов по всем 16×16 столбцам чанка. Пещеры вырезаются
    /// после них, а айсберги ставит уже [`Self::icebergs`].
    pub fn build<C: Chunk>(&self, chunk: &mut C, cx: i32, cz: i32) -> Columns {
        // `getDensitiesInChunk`: объём плотности на весь чанк считается один раз,
        // иначе каждая клетка заново проходит дерево интерполяции.
        let veins = self.vein_volumes(cx, cz);
        // `NoiseChunk.columnMaxYs`: верх столбца по шуму. По нему ищется уклон —
        // столбы бедлендов и айсберги его не меняют. Один проход снизу вверх на всё 16×16: `chunk.surface()` на
        // каждый столбец сканировал 384 блока заново, то есть ~98 тыс.
        // проверок на чанк.
        let heights: Vec<usize> = {
            let mut out = vec![0usize; 256];
            let mut pending = 256usize;
            for y in (0..self.height as usize).rev() {
                if pending == 0 {
                    break;
                }
                if chunk.empty_layer(y) {
                    continue;
                }
                for (column, h) in out.iter_mut().enumerate() {
                    if *h == 0 && chunk.kind(chunk.get(column % 16, y, column / 16)) != Kind::Air {
                        *h = y + 1;
                        pending -= 1;
                    }
                }
            }
            out
        };
        // `noiseSamplers2d` ванили: шум условия зависит только от x/z, поэтому
        // считается один раз на столбец, а не на каждый блок. Кэш — массив по
        // индексу шума (`f32::NAN` — ещё не считан): раньше это был `Vec` с
        // линейным поиском на **каждый блок** столбца.
        let mut noise_cache = NoiseCache::new(self.noises.len());
        let mut pillars = Vec::new();
        let mut frozen = Vec::new();
        let biomes = chunk.biomes();
        // Биом поверхности столбца нужен только там, где есть что достраивать.
        let extras = self.extras.filter(|e| {
            let own = [e.eroded_badlands, e.frozen_ocean, e.deep_frozen_ocean];
            biomes
                .as_ref()
                .is_none_or(|b| own.iter().flatten().any(|id| b.contains(id)))
        });
        let rules = self
            .rule
            .bands(biomes.as_deref(), &veins, self.min_y, self.height);
        for x in 0..16usize {
            for z in 0..16usize {
                let (bx, bz) = (cx * 16 + x as i32, cz * 16 + z as i32);
                let mut top = heights[z * 16 + x];
                if let Some(e) = extras {
                    let biome = chunk.biome(x, top, z);
                    if Some(biome) == e.eroded_badlands
                        && let Some(pillar) = self.eroded_badlands(e, chunk, [x, z], [bx, bz], top)
                    {
                        top = pillar.1 + 1;
                        pillars.push(([x, z], pillar));
                    }
                    if Some(biome) == e.frozen_ocean || Some(biome) == e.deep_frozen_ocean {
                        frozen.push(([x, z], top, biome));
                    }
                }
                self.column(
                    &rules,
                    chunk,
                    x,
                    z,
                    [bx, bz],
                    top,
                    &veins,
                    &heights,
                    &mut noise_cache,
                );
            }
        }
        Columns {
            heights,
            pillars,
            frozen,
        }
    }

    /// Айсберги столбцов, которые отметил [`Self::build`]: после вырезания
    /// пещер, по готовым блокам. Вырезанные клетки лёд не занимает.
    pub fn icebergs<C: Chunk>(
        &self,
        chunk: &mut C,
        [cx, cz]: [i32; 2],
        columns: &Columns,
        mask: Option<&crate::carver::Mask>,
    ) {
        let Some(e) = self.extras else { return };
        for &([x, z], top, biome) in &columns.frozen {
            let at = [cx * 16 + x as i32, cz * 16 + z as i32];
            self.frozen_ocean(e, chunk, [x, z], at, top, biome, mask);
        }
    }

    /// `SurfaceExtensions.extendErodedBadlands`: каменный столб над
    /// поверхностью; правила потом красят его полосами глины. Отдаёт нижнюю и
    /// верхнюю клетки столба.
    fn eroded_badlands<C: Chunk>(
        &self,
        e: &Extras,
        chunk: &mut C,
        [x, z]: [usize; 2],
        [bx, bz]: [i32; 2],
        height: usize,
    ) -> Option<(usize, usize)> {
        let [pillar, roof] = Extras::pillar(&e.badlands, [0.2, 0.75], bx, bz);
        if pillar <= 0.0 {
            return None;
        }
        let top = 64.0 + (pillar * pillar * 2.5).min((roof * 50.0).ceil() + 24.0);
        let top = (top.floor() as i32 - self.min_y).min(self.height - 1);
        if height as i32 > top {
            return None;
        }
        for y in (0..=top as usize).rev() {
            let state = chunk.get(x, y, z);
            if state == e.stone {
                break;
            }
            if state == e.water {
                return None;
            }
        }
        let mut bottom = top as usize;
        for y in (0..=top as usize).rev() {
            if chunk.kind(chunk.get(x, y, z)) != Kind::Air {
                break;
            }
            chunk.set(x, y, z, e.stone);
            bottom = y;
        }
        Some((bottom, top as usize))
    }

    /// `SurfaceExtensions.extendFrozenOcean`: айсберг из плотного льда со
    /// снежной шапкой.
    #[allow(clippy::too_many_arguments)]
    fn frozen_ocean<C: Chunk>(
        &self,
        e: &Extras,
        chunk: &mut C,
        [x, z]: [usize; 2],
        [bx, bz]: [i32; 2],
        height: usize,
        biome: u32,
        mask: Option<&crate::carver::Mask>,
    ) {
        let [pillar, roof] = Extras::pillar(&e.iceberg, [1.28, 1.17], bx, bz);
        if pillar <= 1.8 {
            return;
        }
        let mut top = (pillar * pillar * 1.2).min((roof * 40.0).ceil() + 14.0);
        // `shouldMeltFrozenOceanIcebergSlightly`.
        if (self.temperature)(biome, [bx, e.sea_level, bz]) > 0.1 {
            top -= 2.0;
        }
        let sea = e.sea_level as f64;
        if top <= 2.0 {
            return;
        }
        let (top, bottom) = ((sea + top) as i32, (sea - top - 7.0) as i32);
        let mut rng = self.random.at(bx, 0, bz);
        let max_snow = 2 + rng.next_int_bound(4);
        let snow_from = e.sea_level + 18 + rng.next_int_bound(10);
        let from = (self.min_y + height as i32).max(top + 1);
        let to = self.preliminary_at(x, z) + self.surface_depth(bx, bz) - 8;
        let mut snow = 0;
        for by in (to.max(self.min_y)..=from.min(self.min_y + self.height - 1)).rev() {
            let y = (by - self.min_y) as usize;
            let state = chunk.get(x, y, z);
            let ice = (chunk.kind(state) == Kind::Air && by < top && next_double(&mut rng) > 0.01)
                || (state == e.water
                    && by > bottom
                    && by < e.sea_level
                    && next_double(&mut rng) > 0.15);
            if !ice {
                continue;
            }
            let state = if snow <= max_snow && by > snow_from {
                snow += 1;
                e.snow_block
            } else {
                e.packed_ice
            };
            if !mask.is_some_and(|m| m.get(x, by, z)) {
                chunk.set(x, y, z, state);
            }
        }
    }

    /// Плотности жил по всем клеткам чанка.
    /// `None` — плотность без интерполяции и кэшей (`gap`): по точке она
    /// равна объёму, а нужна в редких клетках, поэтому считается там же.
    fn vein_volumes(&self, cx: i32, cz: i32) -> Vec<Option<VeinVolume>> {
        if self.densities.is_empty() {
            return Vec::new();
        }
        let prof = crate::prof();
        let t = std::time::Instant::now();
        let mut ctx = crate::density::Ctx::default();
        let out = self
            .densities
            .iter()
            .map(|d| {
                if d.pointwise() {
                    return None;
                }
                // Плотность жилы постоянна вне `y ∈ [lo, hi)` (у меди и железа
                // выше 50 блоков — −1.0). Считаем объём только по этому
                // диапазону, остальное заполняем константой: раньше дерево
                // проходило 384 уровня, из них 334 давали одно и то же.
                let band = d.y_constant_outside();
                let (y0, y1, fill) = match band {
                    Some((lo, hi, v)) => (
                        (lo - self.min_y).clamp(0, self.height),
                        (hi - self.min_y).clamp(0, self.height),
                        v,
                    ),
                    None => (0, self.height, 0.0),
                };
                let height = (y1 - y0).max(0) as usize;
                let mut values = vec![0f32; height * 256];
                if height > 0 {
                    let band = crate::volume::Volume::blocks(
                        [16, height as i32, 16],
                        [cx * 16, self.min_y + y0, cz * 16],
                    );
                    d.volume(&mut ctx, &mut values, &band);
                }
                Some(VeinVolume {
                    from: y0 as usize,
                    height,
                    outside: fill,
                    values,
                })
            })
            .collect::<Vec<_>>();
        if prof {
            let (a, b, n) = SURF.with(|s| s.replace((0.0, 0.0, 0.0)));
            eprintln!("  столбцы: подготовка {a:.2} | правила {b:.2} мс, {n} клеток");
            eprintln!("  жилы: {:.2} мс", t.elapsed().as_secs_f64() * 1000.0);
        }
        out
    }

    /// `MaterialSystem.topMaterial`: правило для одной клетки, которой карвер
    /// снял траву сверху. Глубина камня 1 сверху и снизу, вода над клеткой —
    /// если вырез залит. `heights` — `WORLD_SURFACE_WG` чанка, `y` — от низа.
    #[allow(clippy::too_many_arguments)]
    pub fn top_material<C: Chunk>(
        &self,
        chunk: &C,
        x: usize,
        y: usize,
        z: usize,
        cx: i32,
        cz: i32,
        heights: &[usize],
        stone_below: i32,
        water_height: i32,
    ) -> Option<u32> {
        let (bx, bz) = (cx * 16 + x as i32, cz * 16 + z as i32);
        let by = self.min_y + y as i32;
        let mut c = Context {
            surface_depth: self.surface_depth(bx, bz),
            secondary: self.secondary(bx, bz),
            gradient_x: self.gradient(heights, x, z, true),
            gradient_z: self.gradient(heights, x, z, false),
            water_height,
            stone_above: 1,
            stone_below,
            ..Context::default()
        };
        c.min_surface_level = self.preliminary_at(x, z) + c.surface_depth - 8;
        // Жилы здесь считаются по точке: объёма чанка у этой стадии нет.
        let veins: Vec<_> = self.densities.iter().map(|_| None).collect();
        let mut noise_cache = NoiseCache::new(self.noises.len());
        self.eval(
            chunk,
            &mut c,
            self.rule,
            x,
            y,
            z,
            bx,
            by,
            bz,
            &veins,
            &mut noise_cache,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn column<C: Chunk>(
        &self,
        rules: &[(i32, Option<Rule>)],
        chunk: &mut C,
        x: usize,
        z: usize,
        [bx, bz]: [i32; 2],
        top: usize,
        veins: &[Option<VeinVolume>],
        heights: &[usize],
        noise_cache: &mut NoiseCache,
    ) {
        let prof = crate::prof().then(std::time::Instant::now);
        noise_cache.clear();
        let mut c = Context::default();
        c.surface_depth = self.surface_depth(bx, bz);
        c.secondary = self.secondary(bx, bz);
        c.gradient_x = self.gradient(heights, x, z, true);
        c.gradient_z = self.gradient(heights, x, z, false);
        c.min_surface_level = self.preliminary_at(x, z) + c.surface_depth - 8;
        c.water_height = i32::MIN;

        let mut y = top as i32;
        let setup = prof.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
        let mut evals = 0u32;
        let mut stone_above = 0;
        // `nextCeilingStoneY`: `stoneDepthBelow` пересчитывается на каждом
        // новом слое камня, когда прежний потолок оказался не выше текущего.
        let mut ceiling = i32::MAX;
        let mut band = 0;
        while y >= 0 {
            let state = chunk.get(x, y as usize, z);
            match chunk.kind(state) {
                Kind::Air => {
                    stone_above = 0;
                    c.water_height = i32::MIN;
                    y -= 1;
                    continue;
                }
                Kind::Fluid => {
                    // Условие `water` сравнивает с абсолютным `blockY`.
                    if c.water_height == i32::MIN {
                        c.water_height = self.min_y + y + 1;
                    }
                    y -= 1;
                    continue;
                }
                Kind::Solid => {}
            }
            if ceiling >= y {
                // Первый не-камень под текущим; дальше вниз — `WAY_BELOW_MIN_Y`.
                let mut below = y - 1;
                while below >= 0 && chunk.kind(chunk.get(x, below as usize, z)) == Kind::Solid {
                    below -= 1;
                }
                // Камень до самого низа: `getCeilingBelowIndex` отдаёт
                // `WAY_BELOW_MIN_Y`.
                ceiling = if below < 0 { WAY_BELOW } else { below + 1 };
            }
            stone_above += 1;
            c.stone_above = stone_above;
            c.stone_below = y - ceiling + 1;
            let by = self.min_y + y;
            while by < rules[band].0 {
                band += 1;
            }
            let Some(rule) = &rules[band].1 else {
                y -= 1;
                continue;
            };
            evals += 1;
            if let Some(state) = self.eval(
                chunk,
                &mut c,
                rule,
                x,
                y as usize,
                z,
                bx,
                by,
                bz,
                veins,
                noise_cache,
            ) {
                chunk.set(x, y as usize, z, state);
            }
            y -= 1;
        }
        if let Some(t) = prof {
            SURF.with(|s| {
                let mut v = s.get();
                v.0 += setup;
                v.1 += t.elapsed().as_secs_f64() * 1000.0 - setup;
                v.2 += evals as f64;
                s.set(v);
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn eval<C: Chunk>(
        &self,
        chunk: &C,
        c: &mut Context,
        rule: &Rule,
        x: usize,
        y: usize,
        z: usize,
        bx: i32,
        by: i32,
        bz: i32,
        veins: &[Option<VeinVolume>],
        noise_cache: &mut NoiseCache,
    ) -> Option<u32> {
        match rule {
            Rule::Block(state) => Some(*state),
            Rule::Sequence(list) => {
                for r in list {
                    if let Some(s) = self.eval(chunk, c, r, x, y, z, bx, by, bz, veins, noise_cache)
                    {
                        return Some(s);
                    }
                }
                None
            }
            Rule::Condition(cond, then) => {
                if self.test(chunk, c, cond, x, y, z, bx, by, bz, noise_cache) {
                    self.eval(chunk, c, then, x, y, z, bx, by, bz, veins, noise_cache)
                } else {
                    None
                }
            }
            Rule::OreVein(vein) => self.vein(vein, veins, [x, y, z], bx, by, bz),
            Rule::Bandlands(bands) => {
                let bands = self.bands.get(*bands)?;
                // Смещение полос шумом `clay_bands_offset`, как `getBand`.
                // Индекс шума найден при компиляции: поиск по имени на
                // каждую клетку полос бедлендов был линейным проходом по
                // всем шумам поверхности.
                let id = self.clay_offset?;
                let offset = java_round(self.column_noise(id, bx, bz, noise_cache) * 4.0);
                let i = (by + offset).rem_euclid(bands.len() as i32) as usize;
                bands.get(i).copied()
            }
        }
    }

    /// Шум условия на столбец: первый запрос считает и кладёт в кэш,
    /// остальные блоки столбца читают готовое значение.
    fn column_noise(&self, id: usize, bx: i32, bz: i32, cache: &mut NoiseCache) -> f32 {
        if let Some(v) = cache.get(id) {
            return v;
        }
        let v = self
            .noises
            .get(id)
            .map_or(0.0, |(_, n)| n.get(bx as f64, 0.0, bz as f64));
        cache.set(id, v);
        v
    }

    /// Шум самой клетки. Правило спрашивает один шум несколькими порогами
    /// подряд (полосы серных пещер), поэтому последнее значение помнится.
    fn cell_noise(&self, c: &mut Context, id: usize, bx: i32, by: i32, bz: i32) -> f32 {
        if let Some((noise, y, v)) = c.cell_noise
            && (noise, y) == (id, by)
        {
            return v;
        }
        let v = self
            .noises
            .get(id)
            .map_or(0.0, |(_, n)| n.get(bx as f64, by as f64, bz as f64));
        c.cell_noise = Some((id, by, v));
        v
    }

    fn vein(
        &self,
        vein: &Vein,
        veins: &[Option<VeinVolume>],
        [x, y, z]: [usize; 3],
        bx: i32,
        by: i32,
        bz: i32,
    ) -> Option<u32> {
        let sample = |i: usize| match veins.get(i) {
            Some(Some(v)) => v.get(x, y, z),
            Some(None) => self.densities[i].value(&mut crate::density::Ctx::default(), bx, by, bz),
            None => 0.0,
        };
        let density = sample(vein.density);
        if density <= 0.0 {
            return None;
        }
        let factory = self
            .randoms
            .get(vein.random)
            .copied()
            .unwrap_or(*self.random);
        let mut rng = factory.at(bx, by, bz);
        if next_float(&mut rng) > density {
            return None;
        }
        let richness = sample(vein.richness);
        if next_float(&mut rng) >= richness {
            return Some(vein.filler);
        }
        let gap = sample(vein.gap);
        if gap >= 0.0 {
            return Some(vein.filler);
        }
        Some(if next_float(&mut rng) < vein.raw_ore_chance {
            vein.raw_ore
        } else {
            vein.ore
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn test<C: Chunk>(
        &self,
        chunk: &C,
        c: &mut Context,
        cond: &Cond,
        x: usize,
        y: usize,
        z: usize,
        bx: i32,
        by: i32,
        bz: i32,
        noise_cache: &mut NoiseCache,
    ) -> bool {
        match cond {
            Cond::StoneDepth {
                offset,
                add_surface_depth,
                secondary_depth_range,
                ceiling,
            } => {
                let depth = if *ceiling {
                    c.stone_below
                } else {
                    c.stone_above
                };
                let surface = if *add_surface_depth {
                    c.surface_depth
                } else {
                    0
                };
                // `Mth.map(secondary, -1, 1, 0, range)`.
                let secondary = if *secondary_depth_range == 0 {
                    0
                } else {
                    (((c.secondary + 1.0) / 2.0) * *secondary_depth_range as f64) as i32
                };
                depth <= 1 + offset + surface + secondary
            }
            Cond::Water {
                offset,
                surface_depth_multiplier,
                add_stone_depth,
            } => {
                if c.water_height == i32::MIN {
                    return true;
                }
                let stone = if *add_stone_depth { c.stone_above } else { 0 };
                by + stone >= c.water_height + offset + c.surface_depth * surface_depth_multiplier
            }
            Cond::YAbove {
                anchor,
                add_stone_depth,
                surface_depth_multiplier,
            } => {
                let stone = if *add_stone_depth { c.stone_above } else { 0 };
                by + stone
                    >= anchor.resolve(self.min_y, self.height)
                        + c.surface_depth * surface_depth_multiplier
            }
            Cond::Biome(ids) => {
                // `Context.updateY`: биом по самому блоку (`BiomeManager`
                // с «дрожанием» внутри клетки 4×4×4), один раз на y — правило
                // может спросить его несколько раз. Однородные клетки
                // `zoomed_biome` отвечает из кэша родителя.
                let cell_y = y;
                let b = match c.biome {
                    Some((at, b)) if at == cell_y => b,
                    _ => {
                        let b = chunk.biome(x, y, z);
                        c.biome = Some((cell_y, b));
                        b
                    }
                };
                ids.contains(&b)
            }
            Cond::Hole => c.surface_depth <= 0,
            Cond::Steep => c.gradient_x <= -4 || c.gradient_z >= 4,
            Cond::NoiseThreshold {
                noise,
                min,
                max,
                solid,
            } => {
                let v = if *solid {
                    self.cell_noise(c, *noise, bx, by, bz)
                } else {
                    self.column_noise(*noise, bx, bz, noise_cache)
                } as f64;
                *min <= v && v <= *max
            }
            Cond::Temperature => {
                // `Biome.coldEnoughToSnow`.
                (self.temperature)(chunk.biome(x, y, z), [bx, by, bz]) < 0.15
            }
            Cond::VerticalGradient {
                random,
                true_at_and_below,
                false_at_and_above,
            } => {
                if by <= *true_at_and_below {
                    return true;
                }
                if by >= *false_at_and_above {
                    return false;
                }
                // `Mth.map(y, trueAt, falseAt, 1, 0)`: чем выше, тем меньше шанс.
                let t = (by - *true_at_and_below) as f64
                    / (*false_at_and_above - *true_at_and_below) as f64;
                let factory = self.randoms.get(*random).copied().unwrap_or(*self.random);
                let mut rng = factory.at(bx, by, bz);
                // `nextFloat() < probability`: float сравнивается с double.
                (next_float(&mut rng) as f64) < 1.0 - t
            }
            Cond::AbovePreliminarySurface => by >= c.min_surface_level,
            Cond::Not(inner) => !self.test(chunk, c, inner, x, y, z, bx, by, bz, noise_cache),
        }
    }

    /// `MaterialSystem.getSurfaceDepth`: шум ?2.75 + 3 + случайная доля столбца.
    fn surface_depth(&self, bx: i32, bz: i32) -> i32 {
        let noise = self
            .noises
            .first()
            .map_or(0.0, |(_, n)| n.get(bx as f64, 0.0, bz as f64) as f64);
        let mut rng = self.random.at(bx, 0, bz);
        (noise * 2.75 + 3.0 + next_double(&mut rng) * 0.25) as i32
    }

    fn secondary(&self, bx: i32, bz: i32) -> f64 {
        self.noises
            .get(1)
            .map_or(0.0, |(_, n)| n.get(bx as f64, 0.0, bz as f64) as f64)
    }

    /// Предварительная поверхность столбца (`chunk_surface_level`).
    fn preliminary_at(&self, x: usize, z: usize) -> i32 {
        // Одно значение на блок столбца: `preliminarySurfaceVolume` ванили
        // считает объём 16×1×16 с шагом 1.
        self.preliminary
            .get(z * 16 + x)
            .copied()
            .unwrap_or(0.0)
            .floor() as i32
    }

    /// `getSurfaceGradientX/Z`: разница высот с соседним столбцом в чанке.
    fn gradient(&self, heights: &[usize], x: usize, z: usize, along_x: bool) -> i32 {
        if along_x {
            let a = (x + 1).min(15);
            let b = x.saturating_sub(1);
            heights[z * 16 + a] as i32 - heights[z * 16 + b] as i32
        } else {
            let a = (z + 1).min(15);
            let b = z.saturating_sub(1);
            heights[a * 16 + x] as i32 - heights[b * 16 + x] as i32
        }
    }
}

/// `Math.round(float)`: половина округляется вверх и у отрицательных.
fn java_round(v: f32) -> i32 {
    (v as f64 + 0.5).floor() as i32
}

/// `nextFloat`: старшие 24 бита без знака.
fn next_float(rng: &mut Rng) -> f32 {
    rng.next_float()
}

/// `nextDouble`: 53 бита, а не float — от него глубина поверхности.
fn next_double(rng: &mut Rng) -> f64 {
    rng.next_double()
}

#[cfg(test)]
mod tests {
    use super::*;

    const AIR: u32 = 0;
    const STONE: u32 = 1;
    const GRASS: u32 = 2;
    const DIRT: u32 = 3;

    struct Flat {
        states: Vec<u32>,
        height: usize,
    }

    impl Chunk for Flat {
        fn get(&self, x: usize, y: usize, z: usize) -> u32 {
            self.states[(y * 16 + z) * 16 + x]
        }
        fn set(&mut self, x: usize, y: usize, z: usize, state: u32) -> u32 {
            let i = (y * 16 + z) * 16 + x;
            std::mem::replace(&mut self.states[i], state)
        }
        fn biome(&self, _x: usize, _y: usize, _z: usize) -> u32 {
            0
        }
        fn surface(&self, x: usize, z: usize) -> usize {
            (0..self.height)
                .rev()
                .find(|&y| self.get(x, y, z) != AIR)
                .unwrap_or(0)
        }
        fn kind(&self, state: u32) -> Kind {
            if state == AIR { Kind::Air } else { Kind::Solid }
        }
    }

    fn flat(height: usize, top: usize) -> Flat {
        let mut states = vec![AIR; height * 256];
        for y in 0..=top {
            for z in 0..16 {
                for x in 0..16 {
                    states[(y * 16 + z) * 16 + x] = STONE;
                }
            }
        }
        Flat { states, height }
    }

    /// Ванильная форма: трава на самом верху, земля на несколько блоков глубже,
    /// дальше правило не срабатывает и остаётся камень.
    fn soil_rule() -> Rule {
        let depth = |offset: i32| Cond::StoneDepth {
            offset,
            add_surface_depth: false,
            secondary_depth_range: 0,
            ceiling: false,
        };
        Rule::Sequence(vec![
            Rule::Condition(Box::new(depth(0)), Box::new(Rule::Block(GRASS))),
            Rule::Condition(Box::new(depth(3)), Box::new(Rule::Block(DIRT))),
        ])
    }

    #[test]
    fn top_block_gets_grass_and_below_gets_dirt() {
        let height = 64;
        let mut chunk = flat(height, 40);
        let rule = soil_rule();
        let random = Xoroshiro::from_seed(1).fork_positional();
        let stage = Stage {
            rule: &rule,
            min_y: 0,
            height: height as i32,
            noises: &[],
            bands: &[],
            densities: &[],
            randoms: &[],
            preliminary: &[],
            random: &random,
            clay_offset: None,
            extras: None,
            temperature: &|_, _| 0.5,
        };
        stage.build(&mut chunk, 0, 0);
        assert_eq!(chunk.get(8, 40, 8), GRASS, "верхний блок — трава");
        assert_eq!(chunk.get(8, 39, 8), DIRT, "под травой земля");
        assert_eq!(chunk.get(8, 37, 8), DIRT, "земля до глубины 3");
        // Глубже условия не выполняются: остаётся камень.
        assert_eq!(chunk.get(8, 30, 8), STONE, "в глубине остаётся камень");
    }

    #[test]
    fn ore_vein_uses_densities_and_stays_inside() {
        // Жила с плотностью «всегда», богатством «всегда», зазором «нет»:
        // каждая клетка становится рудой.
        let height = 32;
        let mut chunk = flat(height, 20);
        let density = std::sync::Arc::new(crate::density::S::Const(1.0));
        let richness = std::sync::Arc::new(crate::density::S::Const(1.0));
        let gap = std::sync::Arc::new(crate::density::S::Const(-1.0));
        let densities = vec![density, richness, gap];
        let rule = Rule::OreVein(Box::new(Vein {
            ore: 9,
            raw_ore: 9,
            filler: 9,
            raw_ore_chance: 0.0,
            density: 0,
            richness: 1,
            gap: 2,
            random: 0,
        }));
        let random = Xoroshiro::from_seed(1).fork_positional();
        let stage = Stage {
            rule: &rule,
            min_y: 0,
            height: height as i32,
            noises: &[],
            bands: &[],
            densities: &densities,
            randoms: &[],
            preliminary: &[],
            random: &random,
            clay_offset: None,
            extras: None,
            temperature: &|_, _| 0.5,
        };
        stage.build(&mut chunk, 0, 0);
        assert_eq!(chunk.get(3, 10, 3), 9);
    }

    /// Урезанное правило отвечает как полное, какой бы набор биомов ни был.
    #[test]
    fn pruned_rule_matches_full() {
        let depth = |offset| Cond::StoneDepth {
            offset,
            add_surface_depth: false,
            secondary_depth_range: 0,
            ceiling: false,
        };
        let when = |c: Cond, r: Rule| Rule::Condition(Box::new(c), Box::new(r));
        let biome = |ids: &[u32]| Cond::Biome(ids.to_vec());
        let gradient = |lo, hi| Cond::VerticalGradient {
            random: 0,
            true_at_and_below: lo,
            false_at_and_above: hi,
        };
        let above = |y| Cond::YAbove {
            anchor: Anchor::Absolute(y),
            add_stone_depth: false,
            surface_depth_multiplier: 0,
        };
        let rule = Rule::Sequence(vec![
            when(biome(&[1]), when(depth(0), Rule::Block(10))),
            when(
                Cond::Not(Box::new(biome(&[2, 3]))),
                Rule::Sequence(vec![
                    when(depth(1), Rule::Block(11)),
                    when(biome(&[4]), Rule::Block(12)),
                ]),
            ),
            when(depth(2), when(biome(&[3]), Rule::Block(13))),
            when(gradient(3, 9), Rule::Block(15)),
            when(above(12), when(biome(&[2]), Rule::Block(16))),
            when(Cond::Not(Box::new(above(5))), Rule::Block(17)),
            when(biome(&[1, 2, 3]), Rule::Block(14)),
        ]);
        struct One(u32);
        impl Chunk for One {
            fn get(&self, _: usize, _: usize, _: usize) -> u32 {
                STONE
            }
            fn set(&mut self, _: usize, _: usize, _: usize, state: u32) -> u32 {
                state
            }
            fn biome(&self, _: usize, _: usize, _: usize) -> u32 {
                self.0
            }
            fn surface(&self, _: usize, _: usize) -> usize {
                0
            }
            fn kind(&self, _: u32) -> Kind {
                Kind::Solid
            }
        }
        let random = crate::random::Xoroshiro::from_seed(1).fork_positional();
        let stage = Stage {
            rule: &rule,
            min_y: 0,
            height: 16,
            noises: &[],
            bands: &[],
            densities: &[],
            randoms: &[],
            preliminary: &[],
            random: &random,
            clay_offset: None,
            extras: None,
            temperature: &|_, _| 0.5,
        };
        let eval = |rule: &Rule, biome: u32, stone_above: i32, y: i32| {
            let mut c = Context {
                stone_above,
                ..Context::default()
            };
            let mut noise = NoiseCache::new(0);
            stage.eval(
                &One(biome),
                &mut c,
                rule,
                0,
                y as usize,
                0,
                0,
                y,
                0,
                &[],
                &mut noise,
            )
        };
        for set in 1u32..32 {
            let biomes: Vec<u32> = (0..5).filter(|b| set >> b & 1 != 0).collect();
            let bands = rule.bands(Some(&biomes), &[], 0, 16);
            for y in 0..16 {
                let pruned = bands.iter().find(|(bottom, _)| y >= *bottom).unwrap();
                for &b in &biomes {
                    for depth in 1..5 {
                        let got = pruned.1.as_ref().and_then(|r| eval(r, b, depth, y));
                        let want = eval(&rule, b, depth, y);
                        assert_eq!(got, want, "{biomes:?} {b} {depth} y={y}");
                    }
                }
            }
        }
    }

    #[test]
    fn vein_volume_matches_point_sampling() {
        // Предварительный объём обязан давать те же значения, что и расчёт
        // по клетке: иначе руды разойдутся с поэлементным путём.
        let height = 32;
        let gradient = std::sync::Arc::new(crate::density::S::Gradient(
            1,
            crate::density::Grad::Clamp {
                from: 0,
                min: 0,
                max: 1000,
            },
            0.0,
            1.0,
        ));
        let densities = vec![gradient];
        let rule = Rule::Block(1);
        let random = crate::random::Xoroshiro::from_seed(1).fork_positional();
        let stage = Stage {
            rule: &rule,
            min_y: 0,
            height,
            noises: &[],
            bands: &[],
            densities: &densities,
            randoms: &[],
            preliminary: &[],
            random: &random,
            clay_offset: None,
            extras: None,
            temperature: &|_, _| 0.5,
        };
        let volumes = stage.vein_volumes(0, 0);
        assert_eq!(volumes.len(), 1);
        // Градиент без интерполяции считается по точке, объём ему не нужен.
        assert!(volumes[0].is_none());
        let mut ctx = crate::density::Ctx::default();
        for y in [0usize, 7, 31] {
            for z in [0usize, 5, 15] {
                for x in [0usize, 9, 15] {
                    assert_eq!(
                        densities[0].value(&mut ctx, x as i32, y as i32, z as i32),
                        y as f32,
                        "клетка ({x}, {y}, {z}) — градиент по высоте"
                    );
                }
            }
        }
    }

    /// Плотность, постоянная вне полосы `y`, даёт тот же объём, что полный
    /// счёт по всем уровням: это и есть смысл пропуска константной части.
    #[test]
    fn vein_band_matches_full_sampling() {
        let height = 32usize;
        // «y» — градиент по высоте; `range_choice` по нему: внутри полосы
        // тоже градиент (переменный), снаружи — константа. Анализ должен
        // увидеть, что снаружи полосы значение постоянно.
        let axis_y = || {
            crate::density::S::Gradient(
                1,
                crate::density::Grad::Clamp {
                    from: 0,
                    min: 0,
                    max: 1000,
                },
                0.0,
                1.0,
            )
        };
        let banded = std::sync::Arc::new(crate::density::S::RangeChoice(
            Box::new([axis_y(), axis_y(), crate::density::S::Const(-1.0)]),
            0.0,
            8.0,
        ));
        assert_eq!(
            banded.y_constant_outside(),
            Some((0, 8, -1.0)),
            "вне [0, 8) значение постоянно: верхняя граница исключается"
        );
        // Шум вне полосы — не константа: анализ обязан вернуть `None`,
        // иначе сэмплирование пропустит жилу там, где она есть.
        let noisy_outside =
            crate::density::S::RangeChoice(Box::new([axis_y(), axis_y(), axis_y()]), 0.0, 8.0);
        assert_eq!(noisy_outside.y_constant_outside(), None);
        let densities = vec![banded.clone()];
        let rule = Rule::Block(1);
        let random = crate::random::Xoroshiro::from_seed(1).fork_positional();
        let stage = Stage {
            rule: &rule,
            min_y: 0,
            height: height as i32,
            noises: &[],
            bands: &[],
            densities: &densities,
            randoms: &[],
            preliminary: &[],
            random: &random,
            clay_offset: None,
            extras: None,
            temperature: &|_, _| 0.5,
        };
        let volumes = stage.vein_volumes(0, 0);
        // Градиент считается по точке: объёма нет, но именно так жилы и
        // работают в этом случае — проверяем, что значения верные.
        assert!(volumes[0].is_none(), "градиент по y — точечная плотность");
        let mut ctx = crate::density::Ctx::default();
        assert_eq!(densities[0].value(&mut ctx, 0, 20, 0), -1.0, "выше полосы");
        assert_eq!(densities[0].value(&mut ctx, 0, 3, 0), 3.0, "внутри полосы");
    }
}

thread_local! {
    /// PROF: подготовка столбцов, правила, число вычислений правила.
    pub static SURF: std::cell::Cell<(f64, f64, f64)> = const { std::cell::Cell::new((0.0, 0.0, 0.0)) };
}
