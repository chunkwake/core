//! `BlockBehaviour.canSurvive`: держится ли блок на своей опоре, и
//! `BlockItem.getPlacementState`: каким состоянием он встаёт в мир.
//!
//! Правило выбирается один раз по имени блока, дальше проверка — чтение
//! таблиц по номеру состояния: волна обновлений спрашивает об этом каждого
//! соседа изменившегося блока.

use crate::placement::{
    Ctx, DIRS, DOWN, Placement, UP, clockwise, counter_clockwise, opposite, step,
};
use chunkwake_data::world::{BlockPhysics, TagMap};

/// Низ и верх формы закрывают центр 2×2 (`SupportType.CENTER`).
const CENTER_DOWN: u8 = 1;
const CENTER_UP: u8 = 1 << 1;
/// Верх формы закрывает кайму в два пикселя (`SupportType.RIGID`).
const RIGID_UP: u8 = 1 << 2;
/// `MultifaceBlock.canAttachTo`: грань полна по опоре или по коллизии —
/// листва опорой не служит, но лоза на ней держится.
const LEAVES: u8 = 1 << 3;
const AIR: u8 = 1 << 4;
/// `BlockState.canBeReplaced` (тег `minecraft:replaceable`).
const REPLACEABLE: u8 = 1 << 5;
const LIQUID: u8 = 1 << 6;
/// Забор, стена, панель: форма зависит от соседей (`Placement::connect`).
const JOINT: u8 = 1 << 7;

/// Теги опор; номер в списке — бит в [`Support::tags`].
const TAGS: [&str; 31] = [
    "supports_vegetation",
    "supports_dry_vegetation",
    "supports_crops",
    "supports_nether_wart",
    "supports_nether_sprouts",
    "supports_wither_rose",
    "supports_azalea",
    "supports_mangrove_propagule",
    "supports_hanging_mangrove_propagule",
    "supports_melon_stem",
    "supports_pumpkin_stem",
    "supports_melon_stem_fruit",
    "supports_pumpkin_stem_fruit",
    "supports_crimson_fungus",
    "supports_warped_fungus",
    "supports_crimson_roots",
    "supports_warped_roots",
    "supports_bamboo",
    "supports_big_dripleaf",
    "supports_small_dripleaf",
    "supports_cactus",
    "supports_chorus_flower",
    "supports_chorus_plant",
    "supports_cocoa",
    "supports_lily_pad",
    "supports_sugar_cane",
    "supports_sugar_cane_adjacently",
    "cannot_support_snow_layer",
    "support_override_snow_layer",
    "cannot_support_seagrass",
    "cannot_support_kelp",
];
/// Все шесть сторон блока для [`Support::broken`].
pub const ALL_SIDES: u8 = 0b11_1111;

const OVERRIDE_CACTUS_FLOWER: u32 = 31;
const OVERRIDE_MUSHROOM: u32 = 32;
const SOUL_FIRE_BASE: u32 = 33;
const UNSTABLE_CENTER: u32 = 34;
const WALL_POST_OVERRIDE: u32 = 35;
const SUPPORTS_FROGSPAWN: u32 = 36;
const EXTRA_TAGS: [&str; 6] = [
    "support_override_cactus_flower",
    "overrides_mushroom_light_requirement",
    "soul_fire_base_blocks",
    "unstable_bottom_center",
    "wall_post_override",
    "supports_frogspawn",
];

fn tag(name: &str) -> u32 {
    TAGS.iter()
        .position(|t| *t == name)
        .unwrap_or_else(|| panic!("нет тега опоры {name}")) as u32
}

/// Чем блок держится — по классу блока ванили.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Rule {
    #[default]
    Always,
    /// Снизу блок из тега.
    Below(u32),
    /// `DoublePlantBlock`: нижняя половина на теге, верхняя — на нижней.
    Double(u32),
    SturdyBelow,
    SturdyAbove,
    CenterBelow,
    /// `canSupportCenter(..., DOWN)`; `true` — калитка снизу не держит.
    CenterAbove(bool),
    /// Плита: твёрдая кайма или центр.
    Plate,
    RigidBelow,
    SolidBelow,
    NotAirBelow,
    /// Полная грань за спиной (`facing`): факел, лестница, крюк, аметист.
    Behind,
    SolidBehind,
    /// Рычаг и кнопка: по `face` и `facing`.
    Attached,
    Lantern,
    Bell,
    Door,
    Cocoa,
    Cactus,
    CactusFlower,
    Cane,
    Bamboo,
    /// `GrowingPlantBlock`: растёт вверх (`true`) или вниз.
    Growing(bool),
    Kelp,
    HangingMoss,
    Propagule,
    Multiface,
    Vine,
    Mushroom,
    Snow,
    Seagrass,
    TallSeagrass,
    Pickle,
    /// Кувшинка и икра: вода или блок из тега снизу.
    Floating(u32),
    SmallDripleaf,
    BigDripleaf,
    DripleafStem,
    ChorusPlant,
    ChorusFlower,
    MossyCarpet,
    Speleothem,
    SoulFire,
    /// Половина кровати без второй половины исчезает.
    Bed,
    /// Редстоун: полная грань снизу или воронка.
    Wire,
}

/// Что блок делает сам, когда меняется сосед.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Habit {
    #[default]
    None,
    /// `FallingBlock`: падает через столько тиков, если под ним пусто.
    Falls(u8),
    /// `ConcretePowderBlock`: падает, а у воды твердеет.
    Powder,
    /// Коралл без воды умирает.
    Coral,
    /// `DirtPathBlock` под твёрдым блоком становится землёй.
    Path,
    /// `BigDripleafBlock`: наклон листа.
    Dripleaf,
    /// Сухая губка впитывает воду.
    Sponge,
    /// `SnowyBlock`: снег сверху.
    Snowy,
    /// Ступени: угол по соседям.
    Stairs,
    /// Калитка между стенами ниже.
    Gate,
    /// Половина двойного сундука.
    Chest,
    /// Огонь на песке душ становится огнём душ.
    Fire,
    /// Рельс: развилку переключает сигнал.
    Rail,
    /// Портал в Ад без цельной рамки гаснет.
    Portal,
}

fn habit_of(path: &str) -> Habit {
    match path {
        "sand" | "red_sand" | "gravel" | "anvil" | "chipped_anvil" | "damaged_anvil"
        | "suspicious_sand" | "suspicious_gravel" => Habit::Falls(2),
        "dragon_egg" => Habit::Falls(5),
        "dirt_path" => Habit::Path,
        "big_dripleaf" => Habit::Dripleaf,
        "sponge" => Habit::Sponge,
        "grass_block" | "podzol" | "mycelium" => Habit::Snowy,
        "fire" => Habit::Fire,
        "rail" => Habit::Rail,
        "nether_portal" => Habit::Portal,
        "chest" | "trapped_chest" => Habit::Chest,
        _ if path.ends_with("copper_chest") => Habit::Chest,
        _ if path.ends_with("_stairs") => Habit::Stairs,
        _ if path.ends_with("_fence_gate") => Habit::Gate,
        _ if path.ends_with("_concrete_powder") => Habit::Powder,
        _ if path.starts_with("dead_") => Habit::None,
        _ if ["_coral", "_coral_block", "_coral_fan", "_coral_wall_fan"]
            .iter()
            .any(|e| path.ends_with(e)) =>
        {
            Habit::Coral
        }
        _ => Habit::None,
    }
}

/// Что делает ваниль, когда опора пропала.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loss {
    /// Сразу ломается с дропом (`updateShape` вернул воздух).
    Break,
    /// Ждёт отложенного тика и ломается в нём.
    Later(u64),
    /// Исчезает без дропа и частиц (огонь душ).
    Vanish,
}

/// Таблицы опор по номеру состояния. Пустые — правил нет, держится всё.
#[derive(Clone, Default)]
pub struct Support {
    rules: Vec<Rule>,
    habits: Vec<Habit>,
    flags: Vec<u8>,
    tags: Vec<u64>,
    /// Состояние → первое состояние того же блока: сравнение блоков без строк.
    block: Vec<u32>,
    /// Что нижняя грань накрывает у стены под ней ([`under_bits`]).
    under: Vec<u8>,
}

fn rule_of(path: &str) -> Rule {
    let below = |t: &str| Rule::Below(tag(t));
    match path {
        "dandelion" | "golden_dandelion" | "torchflower" | "poppy" | "blue_orchid" | "allium"
        | "azure_bluet" | "red_tulip" | "orange_tulip" | "white_tulip" | "pink_tulip"
        | "oxeye_daisy" | "cornflower" | "lily_of_the_valley" | "open_eyeblossom"
        | "closed_eyeblossom" | "short_grass" | "fern" | "bush" | "red_shrub" | "firefly_bush"
        | "sweet_berry_bush" | "pink_petals" | "wildflowers" => below("supports_vegetation"),
        "azalea" | "flowering_azalea" => below("supports_azalea"),
        "wither_rose" => below("supports_wither_rose"),
        "dead_bush" | "short_dry_grass" | "tall_dry_grass" => below("supports_dry_vegetation"),
        "wheat" | "carrots" | "potatoes" | "beetroots" | "torchflower_crop" => {
            below("supports_crops")
        }
        "nether_wart" => below("supports_nether_wart"),
        "nether_sprouts" => below("supports_nether_sprouts"),
        "crimson_fungus" => below("supports_crimson_fungus"),
        "warped_fungus" => below("supports_warped_fungus"),
        "crimson_roots" => below("supports_crimson_roots"),
        "warped_roots" => below("supports_warped_roots"),
        "melon_stem" => below("supports_melon_stem"),
        "pumpkin_stem" => below("supports_pumpkin_stem"),
        "attached_melon_stem" => below("supports_melon_stem"),
        "attached_pumpkin_stem" => below("supports_pumpkin_stem"),
        "tall_grass" | "large_fern" | "pitcher_plant" | "sunflower" | "lilac" | "rose_bush"
        | "peony" => Rule::Double(tag("supports_vegetation")),
        "pitcher_crop" => Rule::Double(tag("supports_crops")),
        "mangrove_propagule" => Rule::Propagule,
        "brown_mushroom" | "red_mushroom" => Rule::Mushroom,
        "seagrass" => Rule::Seagrass,
        "tall_seagrass" => Rule::TallSeagrass,
        "sea_pickle" => Rule::Pickle,
        "lily_pad" => Rule::Floating(tag("supports_lily_pad")),
        "frogspawn" => Rule::Floating(SUPPORTS_FROGSPAWN),
        "small_dripleaf" => Rule::SmallDripleaf,
        "big_dripleaf" => Rule::BigDripleaf,
        "big_dripleaf_stem" => Rule::DripleafStem,
        "sugar_cane" => Rule::Cane,
        "cactus" => Rule::Cactus,
        "cactus_flower" => Rule::CactusFlower,
        "bamboo" | "bamboo_sapling" => Rule::Bamboo,
        "kelp" | "kelp_plant" => Rule::Kelp,
        "twisting_vines" | "twisting_vines_plant" => Rule::Growing(true),
        "weeping_vines" | "weeping_vines_plant" | "cave_vines" | "cave_vines_plant" => {
            Rule::Growing(false)
        }
        "pale_hanging_moss" => Rule::HangingMoss,
        "hanging_roots" => Rule::SturdyAbove,
        "spore_blossom" => Rule::CenterAbove(true),
        "chorus_plant" => Rule::ChorusPlant,
        "chorus_flower" => Rule::ChorusFlower,
        "cocoa" => Rule::Cocoa,
        "vine" => Rule::Vine,
        "glow_lichen" | "sculk_vein" | "resin_clump" => Rule::Multiface,
        "pointed_dripstone" | "sulfur_spike" | "icicle" => Rule::Speleothem,
        "snow" => Rule::Snow,
        "moss_carpet" => Rule::NotAirBelow,
        "pale_moss_carpet" => Rule::MossyCarpet,
        "leaf_litter" => Rule::SturdyBelow,
        "soul_fire" => Rule::SoulFire,
        "ladder" | "tripwire_hook" | "shelf_mushroom" => Rule::Behind,
        "lever" => Rule::Attached,
        "bell" => Rule::Bell,
        "cake" => Rule::SolidBelow,
        "redstone_wire" => Rule::Wire,
        "repeater" | "comparator" => Rule::RigidBelow,
        "candle" => Rule::CenterBelow,
        _ if path.starts_with("potted_") => Rule::Always,
        _ if path.ends_with("_amethyst_bud")
            || path == "amethyst_cluster"
            || path == "ice_crystal" =>
        {
            Rule::Behind
        }
        _ if path.ends_with("_coral_wall_fan") || path.ends_with("wall_torch") => Rule::Behind,
        _ if path.ends_with("_coral") || path.ends_with("_coral_fan") => Rule::SturdyBelow,
        _ if path.ends_with("torch") => Rule::CenterBelow,
        _ if path.ends_with("_sapling") => below("supports_vegetation"),
        _ if path.ends_with("_candle_cake") || path == "candle_cake" => Rule::SolidBelow,
        _ if path.ends_with("_candle") => Rule::CenterBelow,
        _ if path.ends_with("_carpet") => Rule::NotAirBelow,
        _ if path.ends_with("_button") => Rule::Attached,
        _ if path.ends_with("_pressure_plate") => Rule::Plate,
        _ if path.ends_with("_door") => Rule::Door,
        _ if path.ends_with("_bed") => Rule::Bed,
        _ if path.ends_with("rail") => Rule::RigidBelow,
        _ if path.ends_with("lantern") && !path.starts_with("jack_o") && path != "sea_lantern" => {
            Rule::Lantern
        }
        _ if path.ends_with("_wall_hanging_sign") => Rule::Always,
        _ if path.ends_with("_hanging_sign") => Rule::CenterAbove(false),
        _ if path.ends_with("_wall_sign") || path.ends_with("_wall_banner") => Rule::SolidBehind,
        _ if path.ends_with("_sign") || path.ends_with("_banner") => Rule::SolidBelow,
        _ => Rule::Always,
    }
}

/// Клетки 16×16 грани, которых касаются коробки: `up` — верхней, иначе нижней.
fn face_mask(boxes: &[[f64; 6]], up: bool) -> [u16; 16] {
    let mut rows = [0u16; 16];
    for b in boxes {
        let touches = if up {
            b[1] < 1.0 && b[4] >= 1.0
        } else {
            b[1] <= 0.0 && b[4] > 0.0
        };
        if !touches {
            continue;
        }
        for (z, row) in rows.iter_mut().enumerate() {
            let covers = |lo: f64, hi: f64, i: usize| {
                lo * 16.0 <= i as f64 + 1e-6 && hi * 16.0 >= i as f64 + 1.0 - 1e-6
            };
            if !covers(b[2], b[5], z) {
                continue;
            }
            for x in 0..16 {
                if covers(b[0], b[3], x) {
                    *row |= 1 << x;
                }
            }
        }
    }
    rows
}

/// Биты [`CENTER_DOWN`], [`CENTER_UP`], [`RIGID_UP`] формы.
fn face_flags(boxes: &[[f64; 6]]) -> u8 {
    const CENTER: u16 = 0b11 << 7;
    const RING: u16 = 0b1100_0000_0000_0011;
    let (down, up) = (face_mask(boxes, false), face_mask(boxes, true));
    let center = |m: &[u16; 16]| m[7] & m[8] & CENTER == CENTER;
    let rigid = up.iter().enumerate().all(|(z, row)| {
        if (2..14).contains(&z) {
            row & RING == RING
        } else {
            *row == u16::MAX
        }
    });
    (u8::from(center(&down)) * CENTER_DOWN)
        | (u8::from(center(&up)) * CENTER_UP)
        | (u8::from(rigid) * RIGID_UP)
}

/// Какие части стены накрывает нижняя грань формы: север, юг, запад, восток
/// и столб (`WallBlock.TEST_SHAPES_WALL`, `TEST_SHAPE_POST`).
fn under_bits(boxes: &[[f64; 6]]) -> u8 {
    let m = face_mask(boxes, false);
    let full = |z: std::ops::RangeInclusive<usize>, x: std::ops::RangeInclusive<usize>| {
        z.clone().all(|z| x.clone().all(|x| m[z] >> x & 1 == 1))
    };
    [
        full(0..=8, 7..=8),
        full(7..=15, 7..=8),
        full(7..=8, 0..=8),
        full(7..=8, 7..=15),
        full(7..=8, 7..=8),
    ]
    .into_iter()
    .enumerate()
    .fold(0, |bits, (i, on)| bits | u8::from(on) << i)
}

fn dir_of(name: &str) -> Option<usize> {
    DIRS.iter().position(|d| *d == name)
}

fn add(p: [i32; 3], d: usize) -> [i32; 3] {
    let o = step(d);
    [p[0] + o[0], p[1] + o[1], p[2] + o[2]]
}

#[chunkwake_units::own_unit]
impl Support {
    /// Таблицы по именам блоков, тегам данных и формам коллизии.
    pub fn build(pl: &Placement, tags: &TagMap, physics: Option<&BlockPhysics>) -> Self {
        let n = pl.state_count();
        let mut out = Self {
            rules: vec![Rule::Always; n],
            habits: vec![Habit::None; n],
            flags: vec![0; n],
            tags: vec![0; n],
            block: vec![0; n],
            under: Vec::new(),
        };
        if let Some(p) = physics {
            let bits: Vec<u8> = p.boxes.iter().map(|b| under_bits(b)).collect();
            out.under = p.shape.iter().map(|&i| bits[i as usize]).collect();
        }
        // Форм на порядок меньше, чем состояний: каждая считается один раз.
        let shapes: Vec<u8> = physics
            .map(|p| p.boxes.iter().map(|b| face_flags(b)).collect())
            .unwrap_or_default();
        let all: Vec<_> = TAGS.iter().chain(&EXTRA_TAGS).collect();
        let mut block = (String::new(), 0u32, Rule::Always, 0u64, 0u8, Habit::None);
        for s in 0..n {
            let Some(name) = pl.name(s as u32) else {
                continue;
            };
            if block.0 != name {
                let mut bits = 0u64;
                for (i, t) in all.iter().enumerate() {
                    if tags
                        .get(&format!("minecraft:{t}"))
                        .is_some_and(|set| set.contains(name))
                    {
                        bits |= 1 << i;
                    }
                }
                let has = |t: &str| {
                    tags.get(&format!("minecraft:{t}"))
                        .is_some_and(|set| set.contains(name))
                };
                let air = name.ends_with(":air") || name.ends_with("_air");
                let mut flags = 0;
                if has("leaves") || name.ends_with("_leaves") {
                    flags |= LEAVES;
                }
                if air {
                    flags |= AIR;
                }
                if air || has("replaceable") {
                    flags |= REPLACEABLE;
                }
                if matches!(name, "minecraft:water" | "minecraft:lava") {
                    flags |= LIQUID;
                }
                if pl.connects(s as u32) {
                    flags |= JOINT;
                }
                let path = name.strip_prefix("minecraft:").unwrap_or("");
                block = (
                    name.to_owned(),
                    s as u32,
                    rule_of(path),
                    bits,
                    flags,
                    habit_of(path),
                );
            }
            out.block[s] = block.1;
            out.rules[s] = block.2;
            out.tags[s] = block.3;
            out.habits[s] = block.5;
            let mut flags = block.4;
            if flags & LEAVES == 0
                && let Some(p) = physics
                && let Some(&shape) = p.shape.get(s)
            {
                flags |= shapes[shape as usize];
            }
            // Полная грань закрывает и центр, и кайму.
            if pl.sturdy(s as u32, UP) {
                flags |= CENTER_UP | RIGID_UP;
            }
            if pl.sturdy(s as u32, DOWN) {
                flags |= CENTER_DOWN;
            }
            out.flags[s] = flags;
        }
        out
    }

    /// Накрытие стены блоком `s` сверху; `None` — форм коллизии нет.
    pub fn under(&self, s: u32) -> Option<u8> {
        self.under.get(s as usize).copied()
    }

    /// `#wall_post_override`: факел или знамя сверху поднимают столб.
    pub fn raises_post(&self, s: u32) -> bool {
        self.tagged(s, WALL_POST_OVERRIDE)
    }

    /// Опора проверяется и у самого поставленного блока: провод и диоды
    /// будят соседей своих соседей, то есть и себя.
    pub fn drops_when_placed(&self, pl: &Placement, s: u32) -> bool {
        match self.rule(s) {
            Rule::Wire => true,
            _ => matches!(self.loss(pl, s), Loss::Later(_)),
        }
    }

    /// Таблицы не собраны (тестовый мир): держится всё.
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    fn rule(&self, s: u32) -> Rule {
        self.rules.get(s as usize).copied().unwrap_or_default()
    }

    fn flag(&self, s: u32, bit: u8) -> bool {
        self.flags.get(s as usize).is_some_and(|f| f & bit != 0)
    }

    fn tagged(&self, s: u32, tag: u32) -> bool {
        self.tags.get(s as usize).is_some_and(|t| t >> tag & 1 == 1)
    }

    fn same(&self, a: u32, b: u32) -> bool {
        self.block.get(a as usize) == self.block.get(b as usize)
    }

    /// Есть ли у блока требования к опоре.
    pub fn picky(&self, s: u32) -> bool {
        self.rule(s) != Rule::Always
    }

    pub fn habit(&self, s: u32) -> Habit {
        self.habits.get(s as usize).copied().unwrap_or_default()
    }

    /// Зависит ли блок от соседей: остальные волна обновлений пропускает.
    pub fn reacts(&self, s: u32) -> bool {
        self.picky(s) || self.habit(s) != Habit::None || self.flag(s, JOINT)
    }

    /// `FallingBlock.isFree`: сквозь этот блок падают.
    pub fn free(&self, s: u32) -> bool {
        self.flag(s, REPLACEABLE | LIQUID | AIR)
    }

    pub fn is_air(&self, s: u32) -> bool {
        self.flag(s, AIR)
    }

    pub fn is_joint(&self, s: u32) -> bool {
        self.flag(s, JOINT)
    }

    /// Рельс любого вида.
    pub fn is_rail(&self, s: u32) -> bool {
        self.habit(s) == Habit::Rail
    }

    pub fn is_portal(&self, s: u32) -> bool {
        self.habit(s) == Habit::Portal
    }

    pub fn is_speleothem(&self, s: u32) -> bool {
        self.rule(s) == Rule::Speleothem
    }

    /// `updateShape` вернул бы воздух: нет опоры или второй половины.
    pub fn holds(&self, pl: &Placement, s: u32, p: [i32; 3], at: &dyn Fn([i32; 3]) -> u32) -> bool {
        !self.broken(pl, s, p, ALL_SIDES, at)
    }

    /// `updateShape` от соседей в сторонах `sides` (бит — номер стороны):
    /// `true` — блок ломается. Ваниль смотрит только туда, где опора или
    /// вторая половина: факел, повешенный в воздухе, держится, пока не
    /// сменится блок за его спиной.
    pub fn broken(
        &self,
        pl: &Placement,
        s: u32,
        p: [i32; 3],
        sides: u8,
        at: &dyn Fn([i32; 3]) -> u32,
    ) -> bool {
        if let Some(o) = self.other_half(pl, s)
            && (0..6).any(|d| sides >> d & 1 == 1 && step(d) == o)
        {
            let other = at([p[0] + o[0], p[1] + o[1], p[2] + o[2]]);
            // Половины указывают друг на друга.
            if !self.same(other, s) || pl.partner(other) != Some(o.map(|v| -v)) {
                return true;
            }
        }
        self.watched(pl, s) & sides != 0 && !self.survives(pl, s, p, at)
    }

    /// Где вторая половина, без которой блок ломается.
    fn other_half(&self, pl: &Placement, s: u32) -> Option<[i32; 3]> {
        match self.rule(s) {
            // `PitcherCropBlock.isDouble`: до третьей стадии верха нет.
            Rule::Double(_) if matches!(pl.prop(s, "age"), Some("0" | "1" | "2")) => None,
            Rule::Door | Rule::Double(_) | Rule::TallSeagrass | Rule::SmallDripleaf | Rule::Bed => {
                pl.partner(s)
            }
            _ => None,
        }
    }

    /// Стороны, перемена в которых заставляет проверить опору.
    fn watched(&self, pl: &Placement, s: u32) -> u8 {
        let one = |d: usize| 1u8 << d;
        let facing = || pl.prop(s, "facing").and_then(dir_of).unwrap_or(2);
        let name = || pl.name(s).unwrap_or("");
        match self.rule(s) {
            Rule::Always | Rule::Bed => 0,
            // `CandleBlock.updateShape` опору не проверяет вовсе.
            Rule::CenterBelow if name().ends_with("candle") => 0,
            Rule::CenterBelow
            | Rule::Plate
            | Rule::SolidBelow
            | Rule::Door
            | Rule::BigDripleaf
            | Rule::Kelp
            | Rule::Growing(true) => one(DOWN),
            Rule::SturdyBelow if name() != "minecraft:leaf_litter" => one(DOWN),
            Rule::SturdyAbove | Rule::CenterAbove(_) | Rule::Growing(false) => one(UP),
            Rule::Behind | Rule::SolidBehind => one(opposite(facing())),
            Rule::Attached => one(match pl.prop(s, "face") {
                Some("floor") => DOWN,
                Some("ceiling") => UP,
                _ => opposite(facing()),
            }),
            Rule::Lantern if pl.prop(s, "hanging") == Some("true") => one(UP),
            Rule::Lantern => one(DOWN),
            Rule::Bell => match pl.prop(s, "attachment") {
                Some("ceiling") => one(UP),
                Some("floor") => one(DOWN),
                // Между двух стен потеря одной меняет крепление: `reshape`.
                Some("double_wall") => 0,
                _ => one(facing()),
            },
            Rule::Cocoa => one(facing()),
            Rule::Speleothem if pl.prop(s, "vertical_direction") == Some("down") => one(UP),
            Rule::Speleothem => one(DOWN),
            Rule::DripleafStem => one(UP) | one(DOWN),
            Rule::ChorusFlower => ALL_SIDES & !one(UP),
            _ => ALL_SIDES,
        }
    }

    /// Рельс и диод смотрят на опору и по сигналу (`neighborChanged`).
    pub fn minds_signal(&self, s: u32) -> bool {
        matches!(self.rule(s), Rule::RigidBelow | Rule::Wire)
    }

    /// `updateShape`: новая форма блока по соседям, если она другая.
    pub fn reshape(
        &self,
        pl: &Placement,
        s: u32,
        p: [i32; 3],
        at: &dyn Fn([i32; 3]) -> u32,
    ) -> Option<u32> {
        let side = |d: usize| at(add(p, d));
        let n = if self.flag(s, JOINT) {
            pl.connect(s, [side(2), side(3), side(4), side(5)], side(UP))
        } else if self.habit(s) == Habit::Snowy {
            let snow = self.rule(side(UP)) == Rule::Snow
                || matches!(
                    pl.name(side(UP)),
                    Some("minecraft:snow_block" | "minecraft:powder_snow")
                );
            pl.with_prop(s, "snowy", if snow { "true" } else { "false" })?
        } else if self.habit(s) == Habit::Stairs {
            pl.with_prop(s, "shape", self.stairs_shape(pl, s, p, at)?)?
        } else if self.habit(s) == Habit::Gate {
            let f = pl.prop(s, "facing").and_then(dir_of)?;
            let low = pl.is_wall(side(clockwise(f))) || pl.is_wall(side(counter_clockwise(f)));
            pl.with_prop(s, "in_wall", if low { "true" } else { "false" })?
        } else if self.habit(s) == Habit::Chest {
            pl.with_prop(s, "type", self.chest_type(pl, s, p, at)?)?
        } else if self.habit(s) == Habit::Fire {
            if !self.tagged(side(DOWN), SOUL_FIRE_BASE) {
                return None;
            }
            pl.default_state("minecraft:soul_fire")?
        } else {
            match self.rule(s) {
                Rule::ChorusPlant if self.survives(pl, s, p, at) => {
                    let mut n = s;
                    for (d, key) in DIRS.iter().enumerate() {
                        let q = side(d);
                        let on = self.same(q, s)
                            || self.rule(q) == Rule::ChorusFlower
                            || d == DOWN && self.tagged(q, tag("supports_chorus_plant"));
                        n = pl.with_prop(n, key, if on { "true" } else { "false" })?;
                    }
                    n
                }
                Rule::Speleothem => {
                    self.thickness(pl, s, p, pl.prop(s, "thickness") == Some("tip_merge"), at)?
                }
                Rule::MossyCarpet => self.carpet_sides(pl, s, p, at)?,
                Rule::HangingMoss => {
                    let tip = !self.same(side(DOWN), s);
                    pl.with_prop(s, "tip", if tip { "true" } else { "false" })?
                }
                Rule::BigDripleaf if self.same(side(UP), s) => self.turned(pl, s, "_stem", true)?,
                Rule::Bell => {
                    let f = pl.prop(s, "facing").and_then(dir_of)?;
                    match pl.prop(s, "attachment") {
                        // `BellBlock.updateShape`: без одной из стен остаётся вторая.
                        Some("double_wall") => {
                            let d = [f, opposite(f)]
                                .into_iter()
                                .find(|&d| !pl.sturdy(side(d), d))?;
                            let n = pl.with_prop(s, "attachment", "single_wall")?;
                            pl.with_prop(n, "facing", DIRS[opposite(d)])?
                        }
                        Some("single_wall") if pl.sturdy(side(opposite(f)), f) => {
                            pl.with_prop(s, "attachment", "double_wall")?
                        }
                        _ => return None,
                    }
                }
                Rule::Kelp | Rule::Growing(true) => self.vine_part(pl, s, side(UP))?,
                Rule::Growing(false) => self.vine_part(pl, s, side(DOWN))?,
                _ => return None,
            }
        };
        (n != s).then_some(n)
    }

    /// `MossyCarpetBlock.getUpdatedState`: мох лезет на полные грани вокруг;
    /// верхний ярус без единой стороны исчезает.
    fn carpet_sides(
        &self,
        pl: &Placement,
        s: u32,
        p: [i32; 3],
        at: &dyn Fn([i32; 3]) -> u32,
    ) -> Option<u32> {
        let bottom = |q: u32| pl.prop(q, "bottom") == Some("true");
        let base = bottom(s);
        let (over, under) = (at(add(p, UP)), at(add(p, DOWN)));
        let mut n = s;
        let mut any = base;
        for (d, side) in DIRS.iter().enumerate().skip(2) {
            let mut value = match pl.sturdy(at(add(p, d)), opposite(d)) {
                false => "none",
                true if base => "low",
                true => pl.prop(s, side)?,
            };
            if value == "low" {
                let climbs = |q: u32| self.same(q, s) && pl.prop(q, side) != Some("none");
                if climbs(over) && !bottom(over) {
                    value = "tall";
                }
                if !base && self.same(under, s) && !climbs(under) {
                    value = "none";
                }
            }
            any |= value != "none";
            n = pl.with_prop(n, side, value)?;
        }
        if any {
            Some(n)
        } else {
            pl.default_state("minecraft:air")
        }
    }

    /// `StairBlock.getStairsShape`.
    fn stairs_shape(
        &self,
        pl: &Placement,
        s: u32,
        p: [i32; 3],
        at: &dyn Fn([i32; 3]) -> u32,
    ) -> Option<&'static str> {
        let f = pl.prop(s, "facing").and_then(dir_of)?;
        let half = pl.prop(s, "half");
        // Куда смотрят ступени той же половины в стороне `d`.
        let stairs = |d: usize| {
            let q = at(add(p, d));
            (self.habit(q) == Habit::Stairs && pl.prop(q, "half") == half)
                .then(|| pl.prop(q, "facing").and_then(dir_of))
                .flatten()
        };
        let turned = |d: usize| (d < 4) != (f < 4);
        let free = |d: usize| stairs(d) != Some(f);
        if let Some(d) = stairs(f).filter(|&d| turned(d) && free(opposite(d))) {
            return Some(if d == counter_clockwise(f) {
                "outer_left"
            } else {
                "outer_right"
            });
        }
        if let Some(d) = stairs(opposite(f)).filter(|&d| turned(d) && free(d)) {
            return Some(if d == counter_clockwise(f) {
                "inner_left"
            } else {
                "inner_right"
            });
        }
        Some("straight")
    }

    /// `ChestBlock.updateShape`: половина без пары — одиночный сундук,
    /// одиночный рядом с половиной, что смотрит на него, — её пара.
    fn chest_type(
        &self,
        pl: &Placement,
        s: u32,
        p: [i32; 3],
        at: &dyn Fn([i32; 3]) -> u32,
    ) -> Option<&'static str> {
        let toward = |q: u32| {
            let f = pl.prop(q, "facing").and_then(dir_of)?;
            match pl.prop(q, "type")? {
                "left" => Some(clockwise(f)),
                "right" => Some(counter_clockwise(f)),
                _ => None,
            }
        };
        let copper = |q: u32| pl.name(q).is_some_and(|n| n.ends_with("copper_chest"));
        let pairs = |q: u32| self.same(q, s) || copper(q) && copper(s);
        let kind = pl.prop(s, "type")?;
        if let Some(d) = toward(s) {
            return Some(if pairs(at(add(p, d))) { kind } else { "single" });
        }
        for d in 2..6 {
            let q = at(add(p, d));
            if pairs(q)
                && toward(q) == Some(opposite(d))
                && pl.prop(q, "facing") == pl.prop(s, "facing")
            {
                return Some(match pl.prop(q, "type") {
                    Some("left") => "right",
                    _ => "left",
                });
            }
        }
        Some(kind)
    }

    /// `GrowingPlantHeadBlock`/`GrowingPlantBodyBlock.updateShape`: конец
    /// лианы — голова, остальное — тело.
    fn vine_part(&self, pl: &Placement, s: u32, next: u32) -> Option<u32> {
        let body = pl.name(s)?.ends_with("_plant");
        let inner = self.kin(pl, next, s);
        if body == inner {
            Some(s)
        } else {
            self.turned(pl, s, "_plant", inner)
        }
    }

    /// Соседний блок по имени (`kelp` ↔ `kelp_plant`) с общими свойствами.
    fn turned(&self, pl: &Placement, s: u32, suffix: &str, longer: bool) -> Option<u32> {
        let name = pl.name(s)?;
        let name = if longer {
            format!("{name}{suffix}")
        } else {
            name.strip_suffix(suffix)?.to_owned()
        };
        let mut n = pl.default_state(&name)?;
        for (k, v) in pl.props(s) {
            if let Some(m) = pl.with_prop(n, k, v) {
                n = m;
            }
        }
        Some(n)
    }

    /// `SpeleothemBlock.calculateSpeleothemThickness`.
    fn thickness(
        &self,
        pl: &Placement,
        s: u32,
        p: [i32; 3],
        merge: bool,
        at: &dyn Fn([i32; 3]) -> u32,
    ) -> Option<u32> {
        let tip = pl.prop(s, "vertical_direction").and_then(dir_of)?;
        let leads = |q: u32, d: usize| {
            self.rule(q) == Rule::Speleothem && pl.prop(q, "vertical_direction") == Some(DIRS[d])
        };
        let front = at(add(p, tip));
        let thick = pl.prop(front, "thickness");
        let v = if leads(front, opposite(tip)) && self.same(front, s) {
            if merge || thick == Some("tip_merge") {
                "tip_merge"
            } else {
                "tip"
            }
        } else if !leads(front, tip) {
            "tip"
        } else if matches!(thick, Some("tip" | "tip_merge")) {
            "frustum"
        } else if leads(at(add(p, opposite(tip))), tip) {
            "middle"
        } else {
            "base"
        };
        pl.with_prop(s, "thickness", v)
    }

    /// `IcicleBlock.getStateForPlacement`: звено у самой опоры помнит, что
    /// прикреплено. Растущие звенья этого не получают.
    fn attached(&self, pl: &Placement, s: u32, p: [i32; 3], at: &dyn Fn([i32; 3]) -> u32) -> u32 {
        let Some(tip) = pl.prop(s, "vertical_direction").and_then(dir_of) else {
            return s;
        };
        let first = !self.same(at(add(p, opposite(tip))), s);
        pl.with_prop(s, "attached", if first { "true" } else { "false" })
            .unwrap_or(s)
    }

    /// Класс `VegetationBlock`: перед поломкой Paper спрашивает
    /// `BlockPhysicsEvent`.
    pub fn vegetation(&self, s: u32) -> bool {
        // Икра — не растение, хотя держится как кувшинка.
        matches!(
            self.rule(s),
            Rule::Below(_)
                | Rule::Double(_)
                | Rule::Mushroom
                | Rule::Seagrass
                | Rule::TallSeagrass
                | Rule::Pickle
                | Rule::Floating(0..=30)
                | Rule::SmallDripleaf
                | Rule::Propagule
                | Rule::CactusFlower
        )
    }

    /// `BlockState.canBeReplaced`: трава, снег в один слой, воздух, жидкость.
    pub fn replaceable(&self, pl: &Placement, s: u32) -> bool {
        self.flag(s, REPLACEABLE)
            && (self.rule(s) != Rule::Snow || pl.prop(s, "layers") == Some("1"))
    }

    pub fn loss(&self, pl: &Placement, s: u32) -> Loss {
        match self.rule(s) {
            Rule::Cactus
            | Rule::Cane
            | Rule::Growing(_)
            | Rule::Kelp
            | Rule::HangingMoss
            | Rule::ChorusPlant
            | Rule::ChorusFlower
            | Rule::DripleafStem => Loss::Later(1),
            // Росток бамбука ломается сразу, стебель — тиком.
            Rule::Bamboo if pl.prop(s, "age").is_some() => Loss::Later(1),
            Rule::Speleothem if pl.prop(s, "vertical_direction") == Some("down") => Loss::Later(2),
            Rule::Speleothem => Loss::Later(1),
            Rule::SoulFire => Loss::Vanish,
            _ => Loss::Break,
        }
    }

    /// `MultifaceBlock.canAttachTo` к соседу в стороне `d`.
    fn attaches(&self, pl: &Placement, other: u32, d: usize) -> bool {
        pl.sturdy(other, opposite(d)) || self.flag(other, LEAVES)
    }

    /// `updateShape` лозы, лишайника и смолы: грани без стены пропадают.
    /// `None` — ничего не поменялось; воздух — граней не осталось.
    pub fn faces_left(
        &self,
        pl: &Placement,
        s: u32,
        p: [i32; 3],
        sides: u8,
        at: &dyn Fn([i32; 3]) -> u32,
    ) -> Option<Option<u32>> {
        let vine = match self.rule(s) {
            Rule::Vine => true,
            Rule::Multiface => false,
            _ => return None,
        };
        let mut n = s;
        let mut left = false;
        for (d, key) in DIRS.iter().enumerate() {
            if pl.prop(n, key) != Some("true") {
                continue;
            }
            let hold = if !vine && sides >> d & 1 == 0 {
                // `MultifaceBlock.updateShape` судит только о своей стороне.
                true
            } else if vine {
                self.vine_holds(pl, n, p, d, at)
            } else {
                self.attaches(pl, at(add(p, d)), d)
            };
            if hold {
                left = true;
            } else if let Some(m) = pl.with_prop(n, key, "false") {
                n = m;
            }
        }
        if !left {
            Some(None)
        } else if n != s {
            Some(Some(n))
        } else {
            None
        }
    }

    /// `VineBlock.canSupportAtFace`: стена, потолок или лоза выше.
    fn vine_holds(
        &self,
        pl: &Placement,
        s: u32,
        p: [i32; 3],
        d: usize,
        at: &dyn Fn([i32; 3]) -> u32,
    ) -> bool {
        if d == DOWN {
            return false;
        }
        if self.attaches(pl, at(add(p, d)), d) {
            return true;
        }
        let above = at(add(p, UP));
        d > UP && self.same(above, s) && pl.prop(above, DIRS[d]) == Some("true")
    }

    /// `BlockState.canSurvive`. Свет грибов и посевов не проверяется.
    pub fn survives(
        &self,
        pl: &Placement,
        s: u32,
        p: [i32; 3],
        at: &dyn Fn([i32; 3]) -> u32,
    ) -> bool {
        let rule = self.rule(s);
        if rule == Rule::Always {
            return true;
        }
        let side = |d: usize| at(add(p, d));
        let below = || side(DOWN);
        let facing = || pl.prop(s, "facing").and_then(dir_of).unwrap_or(2);
        let upper = || pl.prop(s, "half") == Some("upper");
        let on_lower = || {
            let b = below();
            self.same(b, s) && pl.prop(b, "half") == Some("lower")
        };
        let water = |q: [i32; 3]| {
            crate::fluids::state_fluid(pl, at(q)).filter(|f| f.kind == crate::fluids::Kind::Water)
        };
        let seagrass = || {
            let b = below();
            pl.sturdy(b, UP) && !self.tagged(b, tag("cannot_support_seagrass"))
        };
        let stalactite = || pl.prop(s, "vertical_direction") == Some("down");
        match rule {
            Rule::Always => true,
            Rule::Below(t) => self.tagged(below(), t),
            Rule::Double(t) => {
                if upper() {
                    on_lower()
                } else {
                    self.tagged(below(), t)
                }
            }
            Rule::SturdyBelow => pl.sturdy(below(), UP),
            Rule::SturdyAbove => pl.sturdy(side(UP), DOWN),
            Rule::CenterBelow => self.flag(below(), CENTER_UP),
            Rule::CenterAbove(strict) => {
                let a = side(UP);
                self.flag(a, CENTER_DOWN) && !(strict && self.tagged(a, UNSTABLE_CENTER))
            }
            Rule::Plate => self.flag(below(), RIGID_UP | CENTER_UP),
            Rule::RigidBelow => {
                // Подъём рельса держится ещё и за блок сбоку (`shouldBeRemoved`).
                let side = pl
                    .prop(s, "shape")
                    .and_then(|v| v.strip_prefix("ascending_"))
                    .and_then(dir_of);
                self.flag(below(), RIGID_UP)
                    && side.is_none_or(|d| self.flag(at(add(p, d)), RIGID_UP))
            }
            Rule::Bed => true,
            Rule::Wire => {
                let b = below();
                pl.sturdy(b, UP) || pl.name(b) == Some("minecraft:hopper")
            }
            Rule::SolidBelow => pl.solid(below()),
            Rule::NotAirBelow => !self.flag(below(), AIR),
            Rule::Behind => {
                let f = facing();
                pl.sturdy(side(opposite(f)), f)
            }
            Rule::SolidBehind => pl.solid(side(opposite(facing()))),
            Rule::Attached => {
                // `getConnectedDirection`: от опоры к блоку.
                let d = match pl.prop(s, "face") {
                    Some("floor") => UP,
                    Some("ceiling") => DOWN,
                    _ => facing(),
                };
                pl.sturdy(side(opposite(d)), d)
            }
            Rule::Lantern => {
                if pl.prop(s, "hanging") == Some("true") {
                    let a = side(UP);
                    self.flag(a, CENTER_DOWN) && !self.tagged(a, UNSTABLE_CENTER)
                } else {
                    self.flag(below(), CENTER_UP)
                }
            }
            Rule::Bell => match pl.prop(s, "attachment") {
                Some("ceiling") => {
                    let a = side(UP);
                    self.flag(a, CENTER_DOWN) && !self.tagged(a, UNSTABLE_CENTER)
                }
                Some("floor") => pl.sturdy(below(), UP),
                _ => {
                    let f = facing();
                    pl.sturdy(side(f), opposite(f))
                }
            },
            Rule::Door => {
                if upper() {
                    self.same(below(), s)
                } else {
                    pl.sturdy(below(), UP)
                }
            }
            Rule::Cocoa => self.tagged(side(facing()), tag("supports_cocoa")),
            Rule::Cactus => {
                let crowded = (2..6).any(|d| {
                    let n = side(d);
                    pl.solid(n)
                        || crate::fluids::state_fluid(pl, n)
                            .is_some_and(|f| f.kind == crate::fluids::Kind::Lava)
                });
                let b = below();
                !crowded
                    && (self.same(b, s) || self.tagged(b, tag("supports_cactus")))
                    && !self.flag(side(UP), LIQUID)
            }
            Rule::CactusFlower => {
                let b = below();
                self.tagged(b, OVERRIDE_CACTUS_FLOWER) || self.flag(b, CENTER_UP)
            }
            Rule::Cane => {
                let b = below();
                self.same(b, s)
                    || self.tagged(b, tag("supports_sugar_cane"))
                        && (2..6).any(|d| {
                            let q = add(add(p, DOWN), d);
                            water(q).is_some()
                                || self.tagged(at(q), tag("supports_sugar_cane_adjacently"))
                        })
            }
            Rule::Bamboo => self.tagged(below(), tag("supports_bamboo")),
            Rule::Growing(up) => {
                let (from, face) = if up { (DOWN, UP) } else { (UP, DOWN) };
                let b = side(from);
                pl.sturdy(b, face) || self.kin(pl, b, s)
            }
            Rule::Kelp => {
                let b = below();
                !self.tagged(b, tag("cannot_support_kelp"))
                    && (pl.sturdy(b, UP) || self.kin(pl, b, s))
            }
            Rule::HangingMoss => {
                let a = side(UP);
                self.attaches(pl, a, UP) || self.same(a, s)
            }
            Rule::Propagule => {
                if pl.prop(s, "hanging") == Some("true") {
                    self.tagged(side(UP), tag("supports_hanging_mangrove_propagule"))
                } else {
                    self.tagged(below(), tag("supports_mangrove_propagule"))
                }
            }
            Rule::Multiface => {
                let mut any = false;
                for (d, key) in DIRS.iter().enumerate() {
                    if pl.prop(s, key) == Some("true") {
                        if !self.attaches(pl, side(d), d) {
                            return false;
                        }
                        any = true;
                    }
                }
                any
            }
            Rule::Vine => (0..6)
                .any(|d| pl.prop(s, DIRS[d]) == Some("true") && self.vine_holds(pl, s, p, d, at)),
            Rule::Mushroom => {
                let b = below();
                self.tagged(b, OVERRIDE_MUSHROOM) || (0..6).all(|f| pl.sturdy(b, f))
            }
            Rule::Snow => {
                let b = below();
                !self.tagged(b, tag("cannot_support_snow_layer"))
                    && (self.tagged(b, tag("support_override_snow_layer"))
                        || self.attaches(pl, b, DOWN)
                        || self.same(b, s) && pl.prop(b, "layers") == Some("8"))
            }
            Rule::Seagrass => seagrass(),
            Rule::TallSeagrass => {
                if upper() {
                    on_lower()
                } else {
                    seagrass() && water(p).is_some_and(|f| f.source)
                }
            }
            Rule::Pickle => {
                let b = below();
                self.flag(b, LEAVES | CENTER_UP | RIGID_UP) || pl.sturdy(b, UP)
            }
            Rule::Floating(t) => {
                // Своя клетка без жидкости, снизу вода или лёд.
                (water(add(p, DOWN)).is_some_and(|f| f.source) || self.tagged(below(), t))
                    && crate::fluids::state_fluid(pl, at(p)).is_none()
            }
            Rule::SmallDripleaf => {
                if upper() {
                    on_lower()
                } else {
                    let b = below();
                    self.tagged(b, tag("supports_small_dripleaf"))
                        || water(p).is_some_and(|f| f.source)
                            && self.tagged(b, tag("supports_vegetation"))
                }
            }
            Rule::BigDripleaf => {
                let b = below();
                self.same(b, s)
                    || pl.name(b) == Some("minecraft:big_dripleaf_stem")
                    || self.tagged(b, tag("supports_big_dripleaf"))
            }
            Rule::DripleafStem => {
                let (b, a) = (below(), side(UP));
                (self.same(b, s) || self.tagged(b, tag("supports_big_dripleaf")))
                    && (self.same(a, s) || pl.name(a) == Some("minecraft:big_dripleaf"))
            }
            Rule::ChorusPlant => {
                let ground = tag("supports_chorus_plant");
                let b = below();
                let squeezed = !self.flag(side(UP), AIR) && !self.flag(b, AIR);
                for d in 2..6 {
                    let q = add(p, d);
                    if self.same(at(q), s) {
                        if squeezed {
                            return false;
                        }
                        let under = at(add(q, DOWN));
                        if self.same(under, s) || self.tagged(under, ground) {
                            return true;
                        }
                    }
                }
                self.same(b, s) || self.tagged(b, ground)
            }
            Rule::ChorusFlower => {
                let plant = |q: u32| pl.name(q) == Some("minecraft:chorus_plant");
                let b = below();
                if plant(b) || self.tagged(b, tag("supports_chorus_flower")) {
                    return true;
                }
                if !self.flag(b, AIR) {
                    return false;
                }
                let mut one = false;
                for d in 2..6 {
                    let n = side(d);
                    if plant(n) {
                        if one {
                            return false;
                        }
                        one = true;
                    } else if !self.flag(n, AIR) {
                        return false;
                    }
                }
                one
            }
            Rule::MossyCarpet => {
                let b = below();
                if pl.prop(s, "bottom") == Some("true") {
                    !self.flag(b, AIR)
                } else {
                    self.same(b, s) && pl.prop(b, "bottom") == Some("true")
                }
            }
            Rule::Speleothem => {
                let (root, face) = if stalactite() { (UP, DOWN) } else { (DOWN, UP) };
                let r = side(root);
                pl.sturdy(r, face)
                    || self.same(r, s)
                        && pl.prop(r, "vertical_direction") == pl.prop(s, "vertical_direction")
            }
            Rule::SoulFire => self.tagged(below(), SOUL_FIRE_BASE),
        }
    }

    /// Голова и тело одного вьющегося растения (`kelp` и `kelp_plant`).
    fn kin(&self, pl: &Placement, a: u32, b: u32) -> bool {
        let stem = |s: u32| {
            pl.name(s)
                .map(|n| n.strip_suffix("_plant").unwrap_or(n).to_owned())
        };
        self.same(a, b) || self.rule(a) == self.rule(b) && stem(a) == stem(b)
    }

    /// Свойство «сколько штук в блоке» и его предел.
    fn stack_prop(&self, pl: &Placement, s: u32) -> Option<(&'static str, u8)> {
        let n = pl.name(s)?;
        let key = match n.strip_prefix("minecraft:")? {
            "sea_pickle" => ("pickles", 4),
            "turtle_egg" => ("eggs", 4),
            "pink_petals" | "wildflowers" => ("flower_amount", 4),
            "leaf_litter" => ("segment_amount", 4),
            "snow" => ("layers", 8),
            c if c == "candle" || c.ends_with("_candle") => ("candles", 4),
            _ => return None,
        };
        pl.prop(s, key.0)?;
        Some(key)
    }

    /// `BlockBehaviour.canBeReplaced(state, context)` для блока в руке
    /// `item`; `clicked` — это сам блок под курсором, а не сосед.
    pub fn replaced_by(
        &self,
        pl: &Placement,
        s: u32,
        item: u32,
        sneaking: bool,
        clicked: Option<usize>,
    ) -> bool {
        let mine = self.same(s, item);
        match self.rule(s) {
            Rule::Snow => {
                let layers = pl.prop(s, "layers").and_then(|v| v.parse().ok());
                if mine && layers.unwrap_or(1u8) < 8 {
                    clicked.is_none_or(|f| f == UP)
                } else {
                    layers == Some(1)
                }
            }
            Rule::Vine | Rule::Multiface if mine => DIRS.iter().any(|d| {
                pl.prop(s, d) == Some("false") && !(*d == "down" && self.rule(s) == Rule::Vine)
            }),
            Rule::Multiface => true,
            _ => {
                mine && !sneaking
                    && self.stack_prop(pl, s).is_some_and(|(key, max)| {
                        pl.prop(s, key)
                            .and_then(|v| v.parse::<u8>().ok())
                            .is_some_and(|v| v < max)
                    })
                    || self.flag(s, REPLACEABLE)
            }
        }
    }

    /// Состояния для установки предмета-блока в `p` вместо `old`:
    /// `BlockItem.getPlacementState` вместе с `getStateForPlacement` блоков,
    /// которые сами ищут стену. `None` — встать негде.
    #[allow(clippy::too_many_arguments)]
    pub fn place(
        &self,
        pl: &Placement,
        item: u32,
        c: &Ctx,
        clicked_self: bool,
        sneaking: bool,
        p: [i32; 3],
        at: &dyn Fn([i32; 3]) -> u32,
    ) -> Option<Vec<([i32; 3], u32)>> {
        let old = at(p);
        let one = |s: u32| Some(vec![([0; 3], s)]);
        let ok = |s: u32| self.survives(pl, s, p, at);
        // Ещё одна свеча, огурец, яйцо, слой снега.
        if self.same(old, item)
            && let Some((key, max)) = self.stack_prop(pl, old)
        {
            let n: u8 = pl.prop(old, key)?.parse().ok()?;
            return one(pl.with_prop(old, key, &(n + 1).min(max).to_string())?);
        }
        match pl.name(item) {
            // `KelpBlock` и `SeagrassBlock`: только в полную воду.
            Some("minecraft:kelp" | "minecraft:seagrass") => {
                crate::fluids::state_fluid(pl, old)
                    .filter(|f| f.kind == crate::fluids::Kind::Water && f.amount == 8)?;
            }
            // `BambooStalkBlock.getStateForPlacement`.
            Some("minecraft:bamboo") => {
                if crate::fluids::state_fluid(pl, old).is_some() || !ok(item) {
                    return None;
                }
                let (below, above) = (at(add(p, DOWN)), at(add(p, UP)));
                let bamboo = |s: u32| pl.name(s) == Some("minecraft:bamboo");
                let age = if pl.name(below) == Some("minecraft:bamboo_sapling") {
                    "0"
                } else if bamboo(below) {
                    if pl.prop(below, "age") == Some("0") {
                        "0"
                    } else {
                        "1"
                    }
                } else if bamboo(above) {
                    pl.prop(above, "age").unwrap_or("0")
                } else {
                    return one(pl.default_state("minecraft:bamboo_sapling")?);
                };
                return one(pl.with_prop(item, "age", age)?);
            }
            _ => {}
        }
        let order = c.order(clicked_self);
        let walls = || order.into_iter().filter(|d| *d > UP);
        let faced = |s: u32, f: usize| pl.with_prop(s, "facing", DIRS[f]);
        match self.rule(item) {
            // `StandingAndWallBlockItem`: на пол или на стену, что ближе ко взгляду.
            _ if pl.wall_variant(item).is_some() => {
                let wall = pl.wall_variant(item)?;
                let on_wall = walls()
                    .filter_map(|d| faced(wall, opposite(d)))
                    .find(|s| ok(*s));
                let standing = pl.place(item, &Ctx { face: UP, ..*c })[0].1;
                order.into_iter().find_map(|d| match d {
                    UP => None,
                    DOWN => ok(standing).then_some(standing),
                    _ => on_wall,
                })
            }
            // Кристаллы растут на любой грани, остальные — только на стене.
            Rule::Behind
                if pl
                    .name(item)
                    .is_some_and(|n| !n.contains("amethyst") && n != "minecraft:ice_crystal") =>
            {
                walls()
                    .filter_map(|d| faced(item, opposite(d)))
                    .find(|s| ok(*s))
            }
            Rule::Cocoa => walls().filter_map(|d| faced(item, d)).find(|s| ok(*s)),
            Rule::Lantern => order
                .into_iter()
                .filter(|d| *d <= UP)
                .filter_map(|d| {
                    pl.with_prop(item, "hanging", if d == UP { "true" } else { "false" })
                })
                .find(|s| ok(*s)),
            // `FaceAttachedHorizontalDirectionalBlock.getStateForPlacement`.
            Rule::Attached => order
                .into_iter()
                .filter_map(|d| {
                    let (face, f) = match d {
                        UP => ("ceiling", c.horizontal()),
                        DOWN => ("floor", c.horizontal()),
                        d => ("wall", opposite(d)),
                    };
                    faced(pl.with_prop(item, "face", face)?, f)
                })
                .find(|s| ok(*s)),
            Rule::Bell => {
                let hung = |kind: &str, f: usize| {
                    pl.with_prop(item, "attachment", kind)
                        .and_then(|s| faced(s, f))
                        .filter(|s| ok(*s))
                };
                let f = c.horizontal();
                if c.face <= UP {
                    hung(if c.face == DOWN { "ceiling" } else { "floor" }, f)
                } else {
                    // `facing` колокола на стене смотрит в саму стену.
                    let into = opposite(c.face);
                    let both =
                        pl.sturdy(at(add(p, into)), c.face) && pl.sturdy(at(add(p, c.face)), into);
                    hung(if both { "double_wall" } else { "single_wall" }, into).or_else(|| {
                        let floor = pl.sturdy(at(add(p, DOWN)), UP);
                        hung(if floor { "floor" } else { "ceiling" }, into)
                    })
                }
            }
            rule @ (Rule::Vine | Rule::Multiface) => {
                let base = if self.same(old, item) { old } else { item };
                order.into_iter().find_map(|d| {
                    if pl.prop(base, DIRS[d]) != Some("false") {
                        return None;
                    }
                    let holds = if rule == Rule::Vine {
                        self.vine_holds(pl, item, p, d, at)
                    } else {
                        self.attaches(pl, at(add(p, d)), d)
                    };
                    holds.then(|| pl.with_prop(base, DIRS[d], "true")).flatten()
                })
            }
            Rule::Speleothem => {
                // `calculateTipDirection`: от ближайшей ко взгляду вертикали.
                let first = order.into_iter().find(|d| *d <= UP)?;
                [opposite(first), first]
                    .into_iter()
                    .filter_map(|d| pl.with_prop(item, "vertical_direction", DIRS[d]))
                    .find(|s| ok(*s))
                    .and_then(|s| self.thickness(pl, s, p, !sneaking, at))
                    .map(|s| self.attached(pl, s, p, at))
            }
            _ => {
                let parts = pl.place(item, c);
                return ok(parts[0].1).then_some(parts);
            }
        }
        .and_then(one)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    struct World {
        pl: Placement,
        sup: Support,
        ids: HashMap<String, u32>,
    }

    fn world() -> World {
        #[allow(clippy::type_complexity)]
        let mut states: Vec<Option<(String, Vec<(String, String)>)>> = Vec::new();
        let mut ids = HashMap::new();
        let mut sturdy = Vec::new();
        let mut add = |name: &str, props: &[(&str, &[&str])], mask: u8| {
            ids.insert(name.to_owned(), states.len() as u32);
            let mut rows: Vec<Vec<(String, String)>> = vec![Vec::new()];
            for (k, vals) in props {
                rows = rows
                    .iter()
                    .flat_map(|r| {
                        vals.iter().map(|v| {
                            let mut r = r.clone();
                            r.push(((*k).to_owned(), (*v).to_owned()));
                            r
                        })
                    })
                    .collect();
            }
            for r in rows {
                states.push(Some((format!("minecraft:{name}"), r)));
                sturdy.push(mask);
            }
        };
        const SIDES: &[&str] = &["north", "south", "west", "east"];
        const BOOL: &[&str] = &["false", "true"];
        add("air", &[], 0);
        add("stone", &[], 127);
        add("dirt", &[], 127);
        add("oak_fence", &[], 0);
        add("hopper", &[], 0);
        add("torch", &[], 0);
        add("wall_torch", &[("facing", SIDES)], 0);
        add("ladder", &[("facing", SIDES)], 0);
        add("poppy", &[], 0);
        add("rail", &[], 0);
        add("candle", &[("candles", &["1", "2", "3", "4"])], 0);
        add("short_grass", &[], 0);
        add("oak_door", &[("half", &["upper", "lower"])], 0);
        add("lantern", &[("hanging", BOOL)], 0);
        add(
            "vine",
            &[
                ("up", BOOL),
                ("north", BOOL),
                ("south", BOOL),
                ("west", BOOL),
                ("east", BOOL),
            ],
            0,
        );
        add("sugar_cane", &[], 0);
        add("water", &[("level", &["0"])], 0);
        add("snow", &[("layers", &["1", "2", "8"])], 0);
        const MOSS: &[&str] = &["none", "low", "tall"];
        add(
            "pale_moss_carpet",
            &[
                ("bottom", &["true", "false"]),
                ("north", MOSS),
                ("south", MOSS),
                ("west", MOSS),
                ("east", MOSS),
            ],
            0,
        );
        add(
            "pitcher_crop",
            &[
                ("age", &["0", "1", "2", "3", "4"]),
                ("half", &["lower", "upper"]),
            ],
            0,
        );
        add("farmland", &[], 0);
        let n = states.len();
        let boxes = vec![
            vec![],
            vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]],
            vec![[0.375, 0.0, 0.375, 0.625, 1.5, 0.625]],
            vec![
                [0.0, 0.625, 0.0, 1.0, 1.0, 0.125],
                [0.0, 0.625, 0.875, 1.0, 1.0, 1.0],
                [0.0, 0.625, 0.0, 0.125, 1.0, 1.0],
                [0.875, 0.625, 0.0, 1.0, 1.0, 1.0],
            ],
        ];
        let mut shape = vec![0u32; n];
        shape[ids["stone"] as usize] = 1;
        shape[ids["dirt"] as usize] = 1;
        shape[ids["oak_fence"] as usize] = 2;
        shape[ids["hopper"] as usize] = 3;
        let physics = BlockPhysics {
            shape,
            boxes,
            ..Default::default()
        };
        let set = |names: &[&str]| {
            names
                .iter()
                .map(|n| std::sync::Arc::from(format!("minecraft:{n}").as_str()))
                .collect::<HashSet<std::sync::Arc<str>>>()
        };
        let tags: TagMap = [
            ("minecraft:supports_vegetation".to_owned(), set(&["dirt"])),
            ("minecraft:supports_sugar_cane".to_owned(), set(&["dirt"])),
            ("minecraft:supports_crops".to_owned(), set(&["farmland"])),
            (
                "minecraft:replaceable".to_owned(),
                set(&["air", "short_grass", "snow", "water", "vine"]),
            ),
        ]
        .into_iter()
        .collect();
        let pl = Placement::new(states, sturdy, Default::default());
        let sup = Support::build(&pl, &tags, Some(&physics));
        World { pl, sup, ids }
    }

    impl World {
        fn id(&self, name: &str) -> u32 {
            self.ids[name]
        }
        fn with(&self, name: &str, key: &str, value: &str) -> u32 {
            self.pl.with_prop(self.id(name), key, value).unwrap()
        }
        fn holds(&self, s: u32, blocks: &[([i32; 3], u32)]) -> bool {
            self.sup.survives(&self.pl, s, [0; 3], &|p| {
                blocks.iter().find(|b| b.0 == p).map_or(0, |b| b.1)
            })
        }
    }

    const BELOW: [i32; 3] = [0, -1, 0];

    #[test]
    fn plants_and_torches_need_ground() {
        let w = world();
        let on = |s: &str, b: &str| w.holds(w.id(s), &[(BELOW, w.id(b))]);
        assert!(on("poppy", "dirt"));
        assert!(!on("poppy", "stone"));
        assert!(!on("poppy", "air"));
        assert!(on("torch", "stone"));
        assert!(on("torch", "oak_fence"), "столб закрывает центр");
        assert!(!on("torch", "hopper"), "у воронки центр пуст");
        assert!(!on("torch", "air"));
        assert!(on("rail", "hopper"), "кайма воронки держит рельс");
        assert!(!on("rail", "oak_fence"));
        assert!(w.holds(w.id("stone"), &[]), "камню опора не нужна");
    }

    #[test]
    fn wall_blocks_look_away_from_support() {
        let w = world();
        let north = w.with("ladder", "facing", "north");
        // `facing=north` висит на блоке с юга.
        assert!(w.holds(north, &[([0, 0, 1], w.id("stone"))]));
        assert!(!w.holds(north, &[([0, 0, -1], w.id("stone"))]));
    }

    #[test]
    fn double_blocks_hold_each_other() {
        let w = world();
        let (lower, upper) = (
            w.with("oak_door", "half", "lower"),
            w.with("oak_door", "half", "upper"),
        );
        assert!(w.holds(lower, &[(BELOW, w.id("stone"))]));
        assert!(!w.holds(lower, &[]));
        assert!(w.holds(upper, &[(BELOW, lower)]));
        assert!(!w.holds(upper, &[(BELOW, w.id("stone"))]));
    }

    #[test]
    fn cane_wants_water_beside_its_ground() {
        let w = world();
        let cane = w.id("sugar_cane");
        assert!(!w.holds(cane, &[(BELOW, w.id("dirt"))]));
        assert!(w.holds(cane, &[(BELOW, w.id("dirt")), ([1, -1, 0], w.id("water"))]));
        assert!(w.holds(cane, &[(BELOW, cane)]));
        assert_eq!(w.sup.loss(&w.pl, cane), Loss::Later(1));
        assert_eq!(w.sup.loss(&w.pl, w.id("torch")), Loss::Break);
    }

    fn ctx(face: usize, yaw: f32, pitch: f32) -> Ctx {
        Ctx {
            face,
            yaw,
            pitch,
            cursor_y: 0.5,
            cursor_x: 0.5,
            cursor_z: 0.5,
            near: [[0; 2]; 4],
        }
    }

    #[test]
    fn placement_searches_for_a_wall() {
        let w = world();
        let put = |item: &str, c: Ctx, blocks: &[([i32; 3], u32)]| {
            w.sup
                .place(&w.pl, w.id(item), &c, false, false, [0; 3], &|p| {
                    blocks.iter().find(|b| b.0 == p).map_or(0, |b| b.1)
                })
                .map(|v| v[0].1)
        };
        let stone = w.id("stone");
        // Клик по северной грани блока с юга: факел на стене смотрит на север.
        assert_eq!(
            put("torch", ctx(2, 0.0, 0.0), &[([0, 0, 1], stone)]),
            Some(w.with("wall_torch", "facing", "north"))
        );
        // На стене и на полу: пол — если кликнули сверху.
        assert_eq!(
            put(
                "torch",
                ctx(UP, 0.0, 10.0),
                &[([0, 0, 1], stone), (BELOW, stone)]
            ),
            Some(w.id("torch"))
        );
        assert_eq!(put("torch", ctx(UP, 0.0, 0.0), &[]), None);
        // Лестница на пол не встаёт, но находит стену рядом.
        assert_eq!(
            put(
                "ladder",
                ctx(UP, 0.0, 60.0),
                &[(BELOW, stone), ([1, 0, 0], stone)]
            ),
            Some(w.with("ladder", "facing", "west"))
        );
        assert_eq!(
            put("lantern", ctx(DOWN, 0.0, -60.0), &[([0, 1, 0], stone)]),
            Some(w.with("lantern", "hanging", "true"))
        );
        // Вторая свеча в тот же блок.
        assert_eq!(
            put("candle", ctx(UP, 0.0, 60.0), &[([0; 3], w.id("candle"))]),
            Some(w.with("candle", "candles", "2"))
        );
    }

    #[test]
    fn moss_carpet_climbs_walls() {
        let w = world();
        let carpet = w.id("pale_moss_carpet");
        let wall = ([0, 0, -1], w.id("stone"));
        let shape = |s: u32, blocks: &[([i32; 3], u32)]| {
            w.sup.reshape(&w.pl, s, [0; 3], &|p| {
                blocks.iter().find(|b| b.0 == p).map_or(0, |b| b.1)
            })
        };
        let low = w.with("pale_moss_carpet", "north", "low");
        assert_eq!(shape(carpet, &[]), None);
        assert_eq!(shape(carpet, &[wall]), Some(low));
        // Под верхним ярусом та же сторона становится высокой.
        let top = w.pl.with_prop(low, "bottom", "false").unwrap();
        assert_eq!(
            shape(low, &[wall, ([0, 1, 0], top)]),
            Some(w.with("pale_moss_carpet", "north", "tall"))
        );
        // Верхний ярус без стены исчезает.
        assert_eq!(shape(top, &[(BELOW, low)]), Some(w.id("air")));
    }

    #[test]
    fn young_pitcher_crop_has_no_upper_half() {
        let w = world();
        let holds = |age: &str| {
            let s = w.with("pitcher_crop", "age", age);
            w.sup.holds(&w.pl, s, [0; 3], &|p| {
                if p == BELOW { w.id("farmland") } else { 0 }
            })
        };
        assert!(holds("0") && holds("2"));
        assert!(!holds("3"), "с третьей стадии нужны обе половины");
    }

    #[test]
    fn support_is_checked_only_where_it_is() {
        let w = world();
        let breaks = |s: u32, side: usize, blocks: &[([i32; 3], u32)]| {
            w.sup.broken(&w.pl, s, [0; 3], 1 << side, &|p| {
                blocks.iter().find(|b| b.0 == p).map_or(0, |b| b.1)
            })
        };
        // Факел смотрит на север, стена — за спиной, на юге.
        let torch = w.with("wall_torch", "facing", "north");
        assert!(breaks(torch, 3, &[]), "сменился блок за спиной");
        for side in [0, 1, 2, 4, 5] {
            assert!(!breaks(torch, side, &[]), "сторона {side} ни при чём");
        }
        // Нижняя половина двери без верхней держится, пока не тронут верх.
        let door = w.with("oak_door", "half", "lower");
        let floor = (BELOW, w.id("stone"));
        assert!(!breaks(door, 4, &[floor]));
        assert!(breaks(door, UP, &[floor]));
        assert!(breaks(door, DOWN, &[]));
        // Свеча опору не проверяет, цветок — от любого соседа.
        assert!(!breaks(w.id("candle"), DOWN, &[]));
        assert!(breaks(w.id("short_grass"), 4, &[]));
    }

    #[test]
    fn vines_lose_unsupported_faces() {
        let w = world();
        let vine = w.with("vine", "north", "true");
        let both = w.pl.with_prop(vine, "east", "true").unwrap();
        let left = |s: u32, blocks: &[([i32; 3], u32)]| {
            w.sup.faces_left(&w.pl, s, [0; 3], ALL_SIDES, &|p| {
                blocks.iter().find(|b| b.0 == p).map_or(0, |b| b.1)
            })
        };
        let wall = ([0, 0, -1], w.id("stone"));
        assert_eq!(left(vine, &[wall]), None);
        assert_eq!(left(both, &[wall]), Some(Some(vine)));
        assert_eq!(left(vine, &[]), Some(None));
        // Висит на лозе выше.
        assert_eq!(left(vine, &[([0, 1, 0], vine)]), None);
    }

    #[test]
    fn replacing_follows_the_item() {
        let w = world();
        let r = |s: u32, item: &str, sneak: bool, face: Option<usize>| {
            w.sup.replaced_by(&w.pl, s, w.id(item), sneak, face)
        };
        assert!(r(w.id("short_grass"), "stone", false, Some(UP)));
        assert!(!r(w.id("stone"), "stone", false, Some(UP)));
        assert!(r(w.id("candle"), "candle", false, Some(UP)));
        assert!(!r(w.id("candle"), "candle", true, Some(UP)));
        assert!(!r(w.with("candle", "candles", "4"), "candle", false, None));
        let two = w.with("snow", "layers", "2");
        assert!(r(two, "snow", false, Some(UP)));
        assert!(!r(two, "snow", false, Some(2)));
        assert!(!r(two, "stone", false, None));
        assert!(r(w.id("snow"), "stone", false, None));
    }
}
