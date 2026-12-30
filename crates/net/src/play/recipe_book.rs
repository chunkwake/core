//! Книга рецептов (`ServerRecipeBook`): загрузка рецептов, отображения
//! (`RecipeDisplay`), пакеты `recipe_book_add`/`remove`/`settings` и
//! раскладка ингредиентов по сетке (`ServerPlaceRecipe`).
//!
//! Рецепты читаются из `data/minecraft/recipe/**/*.json`; каждому рецепту
//! (у которого есть отображение) выдаётся `RecipeDisplayId` в порядке
//! сортировки id — так же, как `RecipeManager.unpackRecipeInfo` нумерует
//! `allDisplays`. Знания игрока хранятся в [`BookState`] и в `playerdata`
//! (`recipeBook.recipes`/`toBeDisplayed`/настройки).

use super::*;
use chunkwake_protocol::components;
use std::collections::HashSet;
use std::path::Path;

/// `SlotDisplay`: то, как клиент рисует предмет/тег/преобразование.
#[derive(Clone, Debug)]
pub enum SlotDisp {
    Empty,
    AnyFuel,
    /// `TagSlotDisplay` с прямым набором предметов.
    Items(Vec<i32>),
    /// `ItemSlotDisplay`: станок.
    Item(i32),
    Stack {
        item: i32,
        count: i32,
    },
    /// Стопка с компонентами: рецепты плагинов.
    Full(Stack),
    AnyPotion(Box<SlotDisp>),
    OnlyWithComponent {
        source: Box<SlotDisp>,
        component: i32,
    },
    Dyed {
        dye: Box<SlotDisp>,
        target: Box<SlotDisp>,
    },
    SmithingTrim {
        base: Box<SlotDisp>,
        material: Box<SlotDisp>,
        pattern: i32,
    },
    Composite(Vec<SlotDisp>),
}

#[chunkwake_units::own_unit]
impl SlotDisp {
    pub(super) fn items(items: &[i32]) -> Self {
        if items.is_empty() {
            SlotDisp::Empty
        } else {
            SlotDisp::Items(items.to_vec())
        }
    }

    fn stack(item: i32, count: i32) -> Self {
        SlotDisp::Stack { item, count }
    }
}

/// Отображение рецепта (`RecipeDisplay`): тип и данные для пакета.
#[derive(Clone, Debug)]
pub enum Display {
    Shapeless {
        ingredients: Vec<SlotDisp>,
        result: SlotDisp,
        station: SlotDisp,
    },
    Shaped {
        width: usize,
        height: usize,
        ingredients: Vec<SlotDisp>,
        result: SlotDisp,
        station: SlotDisp,
    },
    Furnace {
        ingredient: SlotDisp,
        result: SlotDisp,
        station: SlotDisp,
        duration: i32,
        experience: f32,
    },
    Stonecutter {
        input: SlotDisp,
        result: SlotDisp,
        station: SlotDisp,
    },
    Smithing {
        template: SlotDisp,
        base: SlotDisp,
        addition: SlotDisp,
        result: SlotDisp,
        station: SlotDisp,
    },
}

/// Как раскладывать рецепт по сетке.
#[derive(Clone, Debug)]
pub enum Placement {
    Crafting {
        width: usize,
        height: usize,
        cells: Vec<Vec<i32>>,
        /// `true` — shapeless: клетки кладутся подряд.
        shapeless: bool,
    },
    Furnace {
        input: Vec<i32>,
    },
    Stonecutter {
        input: Vec<i32>,
        index: usize,
    },
    Smithing {
        template: Vec<i32>,
        base: Vec<i32>,
        addition: Vec<i32>,
    },
    None,
}

/// Особый крафт, который не выражается shaped/shapeless-сеткой.
#[derive(Clone, Debug)]
pub enum SpecialCraft {
    Transmute {
        input: Vec<i32>,
        material: Vec<i32>,
        result: Option<i32>,
        count: i32,
        add_material: bool,
        min: i32,
        max: i32,
    },
    Dye {
        target: Vec<i32>,
        dye: Vec<i32>,
        result: i32,
        count: i32,
    },
    Imbue {
        material: Vec<i32>,
        source: Vec<i32>,
        result: i32,
        count: i32,
    },
    /// `crafting_special_shielddecoration`: щит без узоров + знамя.
    ShieldDecoration {
        target: Vec<i32>,
        banner: Vec<i32>,
        result: Option<i32>,
    },
    /// `crafting_special_firework_star`: порох, краситель и необязательная форма.
    FireworkStar {
        fuel: Vec<i32>,
        dye: Vec<i32>,
        trail: Vec<i32>,
        twinkle: Vec<i32>,
        shapes: Vec<(u8, Vec<i32>)>,
        colors: Vec<(i32, i32)>,
        result: i32,
    },
    /// `crafting_special_firework_star_fade`: звезда и красители затухания.
    FireworkFade {
        target: Vec<i32>,
        dye: Vec<i32>,
        colors: Vec<(i32, i32)>,
        result: i32,
    },
    /// `crafting_special_firework_rocket`: бумага, 1…3 пороха и звёзды.
    FireworkRocket {
        shell: Vec<i32>,
        fuel: Vec<i32>,
        star: Vec<i32>,
        result: i32,
        count: i32,
    },
    /// `crafting_special_bannerduplicate`: пустое знамя копирует узор.
    BannerDuplicate { banner: Vec<i32>, result: i32 },
    /// `crafting_special_bookcloning`: книга и перо копирует письменную книгу.
    BookClone {
        source: Vec<i32>,
        material: Vec<i32>,
        result: i32,
    },
    /// `crafting_special_mapextending`: бумага вокруг заполненной карты.
    MapExtend { map: Vec<i32>, paper: Vec<i32> },
    /// `crafting_special_repairitem`: два повреждённых предмета одного вида.
    Repair,
}

/// Результат особого крафта: предмет, количество и слот-источник
/// компонентов (для dye/transmute с сохранением входного стека).
#[derive(Clone, Debug)]
pub struct SpecialResult {
    pub item: i32,
    pub count: i32,
    pub copy_from: Option<usize>,
    /// Слот красителя (для `dyed_color`).
    pub dye_slot: Option<usize>,
    /// Слот зелья-источника (для `potion_contents`).
    pub potion_slot: Option<usize>,
    /// Слот знамени (для `ShieldDecorationRecipe`).
    pub banner_slot: Option<usize>,
    /// Скрафченная звезда или ракета. `None` у остальных особых рецептов.
    pub firework: Option<FireworkProduct>,
    /// Слот, который не расходуется: узорное знамя или исходная книга.
    pub keep_slot: Option<usize>,
    /// Копия письменной книги: поколение +1, страницы уже разрешены.
    pub book_copy: bool,
    /// Карта из верстака: `map_post_processing` = увеличить.
    pub map_scale: bool,
    /// Починка двух повреждённых предметов. Чары результата — только проклятия.
    pub repair: Option<RepairOutcome>,
}

/// Что остаётся от двух чинимых предметов.
#[derive(Clone, Debug)]
pub struct RepairOutcome {
    pub damage: i32,
    pub curses: Vec<(i32, i32)>,
}

/// Свойства клетки, которых нет в id предмета.
///
/// `curses` — уже отфильтрованные проклятия (`#minecraft:curse`).
#[derive(Clone, Debug)]
pub struct CraftFacts {
    pub count: i32,
    pub damage: i32,
    pub max_damage: i32,
    pub patterns: usize,
    pub generation: Option<i32>,
    pub map_scale: Option<u8>,
    pub curses: Vec<(i32, i32)>,
}

/// Что кладётся на результат крафта фейерверка.
#[derive(Clone, Debug)]
pub enum FireworkProduct {
    /// `minecraft:firework_explosion` звезды.
    Star(components::Explosion),
    /// `minecraft:fireworks` ракеты. `flight` — число пороха, 1…3.
    Rocket(components::Fireworks),
}

#[derive(Clone, Debug)]
pub struct RecipeEntry {
    pub id: String,
    pub display_id: i32,
    pub category: i32,
    pub group: Option<i32>,
    pub display: Display,
    /// `craftingRequirements`: по одному ингредиенту на позицию.
    pub requirements: Vec<Vec<i32>>,
    pub result: (i32, i32),
    pub placement: Placement,
    /// Точные стопки по клеткам раскладки (`Ingredient.itemStacks`); пусто — любые.
    pub exact: Vec<Vec<Stack>>,
    /// `showNotification` (флаг 1 в `recipe_book_add`).
    pub notification: bool,
    pub special: Option<SpecialCraft>,
    /// `Recipe.isSpecial`: в книгу не попадает, номера отображения нет.
    pub hidden: bool,
}

#[derive(Clone, Debug)]
pub struct RecipeBookData {
    pub entries: Vec<RecipeEntry>,
    /// id рецепта → все его отображения (у transmute их несколько).
    pub by_id: FastMap<String, Vec<usize>>,
    /// Номера групп: рецепты плагинов могут войти в ванильную.
    pub groups: HashMap<String, i32>,
}

#[chunkwake_units::own_unit]
impl RecipeBookData {
    pub(super) fn key(id: &str) -> String {
        if id.contains(':') {
            id.to_owned()
        } else {
            format!("minecraft:{id}")
        }
    }

    pub fn entry(&self, id: &str) -> Option<&RecipeEntry> {
        self.entries_for(id).first().copied()
    }

    /// Все отображения рецепта (обычно одно).
    pub fn entries_for(&self, id: &str) -> Vec<&RecipeEntry> {
        self.by_id
            .get(&Self::key(id))
            .map(|list| list.iter().filter_map(|&i| self.entries.get(i)).collect())
            .unwrap_or_default()
    }

    pub fn entry_by_display(&self, display_id: i32) -> Option<&RecipeEntry> {
        self.entries
            .iter()
            .find(|e| e.display_id == display_id && !e.hidden)
    }

    /// Подобрать особый рецепт под сетку.
    ///
    /// `explosions[i]` — `firework_explosion` стопки в этой клетке. Крафт
    /// затухания и ракеты читает его, остальные рецепты — нет.
    /// `facts[i]` — количество, урон, узоры, поколение книги и проклятия.
    pub fn special_craft<'a>(
        &'a self,
        grid: &[Option<i32>],
        size: usize,
        explosions: &[Option<components::Explosion>],
        facts: &[Option<CraftFacts>],
    ) -> Option<(&'a str, SpecialResult)> {
        let filled: Vec<(usize, i32)> = grid
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.map(|item| (i, item)))
            .collect();
        for e in &self.entries {
            let Some(special) = &e.special else {
                continue;
            };
            match special {
                SpecialCraft::Transmute {
                    input,
                    material,
                    result,
                    count,
                    add_material,
                    min,
                    max,
                } => {
                    if filled.len() < 2 {
                        continue;
                    }
                    let n = filled.len() as i32 - 1;
                    if n < *min || n > *max {
                        continue;
                    }
                    let mut found = None;
                    for (slot, item) in &filled {
                        if !input.contains(item) {
                            continue;
                        }
                        if filled
                            .iter()
                            .filter(|(s, _)| s != slot)
                            .all(|(_, i)| material.contains(i))
                        {
                            found = Some(*slot);
                            break;
                        }
                    }
                    let Some(slot) = found else {
                        continue;
                    };
                    let base = *count;
                    let total = if *add_material { n + base } else { base };
                    let (item, copy_from) = match result {
                        Some(item) => (*item, None),
                        None => (filled.iter().find(|(s, _)| *s == slot)?.1, Some(slot)),
                    };
                    return Some((
                        e.id.as_str(),
                        SpecialResult {
                            item,
                            count: total,
                            copy_from,
                            dye_slot: None,
                            potion_slot: None,
                            banner_slot: None,
                            firework: None,
                            keep_slot: None,
                            book_copy: false,
                            map_scale: false,
                            repair: None,
                        },
                    ));
                }
                SpecialCraft::Dye {
                    target,
                    dye,
                    result,
                    count,
                } => {
                    if filled.len() != 2 {
                        continue;
                    }
                    let ((a_slot, a), (b_slot, b)) = (filled[0], filled[1]);
                    let (slot, dye_slot, ok) = if target.contains(&a) && dye.contains(&b) {
                        (a_slot, b_slot, true)
                    } else if target.contains(&b) && dye.contains(&a) {
                        (b_slot, a_slot, true)
                    } else {
                        (0, 0, false)
                    };
                    if !ok {
                        continue;
                    }
                    return Some((
                        e.id.as_str(),
                        SpecialResult {
                            item: *result,
                            count: *count,
                            copy_from: Some(slot),
                            dye_slot: Some(dye_slot),
                            potion_slot: None,
                            banner_slot: None,
                            firework: None,
                            keep_slot: None,
                            book_copy: false,
                            map_scale: false,
                            repair: None,
                        },
                    ));
                }
                SpecialCraft::Imbue {
                    material,
                    source,
                    result,
                    count,
                } => {
                    if size != 3 || filled.len() != 9 {
                        continue;
                    }
                    let center = grid.get(4).copied().flatten();
                    if !center.is_some_and(|i| source.contains(&i)) {
                        continue;
                    }
                    if grid
                        .iter()
                        .enumerate()
                        .all(|(i, s)| i == 4 || s.is_some_and(|item| material.contains(&item)))
                    {
                        return Some((
                            e.id.as_str(),
                            SpecialResult {
                                item: *result,
                                count: *count,
                                copy_from: None,
                                dye_slot: None,
                                potion_slot: Some(4),
                                banner_slot: None,
                                firework: None,
                                keep_slot: None,
                                book_copy: false,
                                map_scale: false,
                                repair: None,
                            },
                        ));
                    }
                }
                SpecialCraft::ShieldDecoration {
                    target,
                    banner,
                    result,
                } => {
                    if filled.len() != 2 {
                        continue;
                    }
                    let ((a_slot, a), (b_slot, b)) = (filled[0], filled[1]);
                    let (target_slot, banner_slot, ok) =
                        if target.contains(&a) && banner.contains(&b) {
                            (a_slot, b_slot, true)
                        } else if target.contains(&b) && banner.contains(&a) {
                            (b_slot, a_slot, true)
                        } else {
                            (0, 0, false)
                        };
                    if !ok {
                        continue;
                    }
                    let item = (*result).unwrap_or_else(|| {
                        filled
                            .iter()
                            .find(|(s, _)| *s == target_slot)
                            .map_or(0, |(_, i)| *i)
                    });
                    return Some((
                        e.id.as_str(),
                        SpecialResult {
                            item,
                            count: 1,
                            copy_from: Some(target_slot),
                            dye_slot: None,
                            potion_slot: None,
                            banner_slot: Some(banner_slot),
                            firework: None,
                            keep_slot: None,
                            book_copy: false,
                            map_scale: false,
                            repair: None,
                        },
                    ));
                }
                SpecialCraft::FireworkStar {
                    fuel,
                    dye,
                    trail,
                    twinkle,
                    shapes,
                    colors,
                    result,
                } => {
                    let Some(made) =
                        firework_star(&filled, fuel, dye, trail, twinkle, shapes, colors)
                    else {
                        continue;
                    };
                    return Some((
                        e.id.as_str(),
                        SpecialResult {
                            item: *result,
                            count: 1,
                            copy_from: None,
                            dye_slot: None,
                            potion_slot: None,
                            banner_slot: None,
                            firework: Some(FireworkProduct::Star(made)),
                            keep_slot: None,
                            book_copy: false,
                            map_scale: false,
                            repair: None,
                        },
                    ));
                }
                SpecialCraft::FireworkFade {
                    target,
                    dye,
                    colors,
                    result,
                } => {
                    let Some((slot, made)) =
                        firework_fade(&filled, explosions, target, dye, colors)
                    else {
                        continue;
                    };
                    return Some((
                        e.id.as_str(),
                        SpecialResult {
                            item: *result,
                            count: 1,
                            copy_from: Some(slot),
                            dye_slot: None,
                            potion_slot: None,
                            banner_slot: None,
                            firework: Some(FireworkProduct::Star(made)),
                            keep_slot: None,
                            book_copy: false,
                            map_scale: false,
                            repair: None,
                        },
                    ));
                }
                SpecialCraft::FireworkRocket {
                    shell,
                    fuel,
                    star,
                    result,
                    count,
                } => {
                    let Some(made) = firework_rocket(&filled, explosions, shell, fuel, star) else {
                        continue;
                    };
                    return Some((
                        e.id.as_str(),
                        SpecialResult {
                            item: *result,
                            count: *count,
                            copy_from: None,
                            dye_slot: None,
                            potion_slot: None,
                            banner_slot: None,
                            firework: Some(FireworkProduct::Rocket(made)),
                            keep_slot: None,
                            book_copy: false,
                            map_scale: false,
                            repair: None,
                        },
                    ));
                }
                SpecialCraft::BannerDuplicate { banner, result } => {
                    let Some(slot) = banner_duplicate(&filled, facts, banner) else {
                        continue;
                    };
                    return Some((
                        e.id.as_str(),
                        SpecialResult {
                            item: *result,
                            count: 1,
                            copy_from: Some(slot),
                            dye_slot: None,
                            potion_slot: None,
                            banner_slot: None,
                            firework: None,
                            keep_slot: Some(slot),
                            book_copy: false,
                            map_scale: false,
                            repair: None,
                        },
                    ));
                }
                SpecialCraft::BookClone {
                    source,
                    material,
                    result,
                } => {
                    let Some((slot, count)) = book_clone(&filled, facts, source, material) else {
                        continue;
                    };
                    return Some((
                        e.id.as_str(),
                        SpecialResult {
                            item: *result,
                            count,
                            copy_from: Some(slot),
                            dye_slot: None,
                            potion_slot: None,
                            banner_slot: None,
                            firework: None,
                            keep_slot: Some(slot),
                            book_copy: true,
                            map_scale: false,
                            repair: None,
                        },
                    ));
                }
                SpecialCraft::MapExtend { map, paper } => {
                    let Some(slot) = map_extend(grid, size, facts, map, paper) else {
                        continue;
                    };
                    let Some(item) = grid.get(slot).copied().flatten() else {
                        continue;
                    };
                    return Some((
                        e.id.as_str(),
                        SpecialResult {
                            item,
                            count: 1,
                            copy_from: Some(slot),
                            dye_slot: None,
                            potion_slot: None,
                            banner_slot: None,
                            firework: None,
                            keep_slot: None,
                            book_copy: false,
                            map_scale: true,
                            repair: None,
                        },
                    ));
                }
                SpecialCraft::Repair => {
                    let Some((item, outcome)) = repair_items(&filled, facts) else {
                        continue;
                    };
                    return Some((
                        e.id.as_str(),
                        SpecialResult {
                            item,
                            count: 1,
                            copy_from: None,
                            dye_slot: None,
                            potion_slot: None,
                            banner_slot: None,
                            firework: None,
                            keep_slot: None,
                            book_copy: false,
                            map_scale: false,
                            repair: Some(outcome),
                        },
                    ));
                }
            }
        }
        None
    }

    /// `*`: все «обучаемые» рецепты (у нас — все с отображением).
    pub fn learnable(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for e in &self.entries {
            if !e.hidden && out.last() != Some(&e.id) {
                out.push(e.id.clone());
            }
        }
        out
    }
}

/// Знания игрока (`ServerRecipeBook.known`/`highlight` + настройки).
#[derive(Clone, Debug, Default)]
pub struct BookState {
    pub known: HashSet<String>,
    pub highlight: HashSet<String>,
    /// `RecipeBookSettings`: crafting, furnace, blast furnace, smoker →
    /// `(open, filtering)`.
    pub settings: [[bool; 2]; 4],
}

/// `DyeColor.fireworkColor`, не цвет кожи.
const FIREWORK_DYES: &[(&str, i32)] = &[
    ("minecraft:white_dye", 15_790_320),
    ("minecraft:orange_dye", 15_435_844),
    ("minecraft:magenta_dye", 12_801_229),
    ("minecraft:light_blue_dye", 6_719_955),
    ("minecraft:yellow_dye", 14_602_026),
    ("minecraft:lime_dye", 4_312_372),
    ("minecraft:pink_dye", 14_188_952),
    ("minecraft:gray_dye", 4_408_131),
    ("minecraft:light_gray_dye", 11_250_603),
    ("minecraft:cyan_dye", 2_651_799),
    ("minecraft:purple_dye", 8_073_150),
    ("minecraft:blue_dye", 2_437_522),
    ("minecraft:brown_dye", 5_320_730),
    ("minecraft:green_dye", 3_887_386),
    ("minecraft:red_dye", 11_743_532),
    ("minecraft:black_dye", 1_973_019),
];

fn firework_dye_colors(items: &HashMap<String, i32>) -> Vec<(i32, i32)> {
    FIREWORK_DYES
        .iter()
        .filter_map(|(name, color)| items.get(*name).copied().map(|id| (id, *color)))
        .collect()
}

fn firework_color(colors: &[(i32, i32)], item: i32) -> Option<i32> {
    colors
        .iter()
        .find(|(id, _)| *id == item)
        .map(|(_, color)| *color)
}

fn firework_shape_id(name: &str) -> Option<u8> {
    Some(match name {
        "small_ball" => 0,
        "large_ball" => 1,
        "star" => 2,
        "creeper" => 3,
        "burst" => 4,
        _ => return None,
    })
}

fn firework_shapes(
    json: &serde_json::Value,
    items: &HashMap<String, i32>,
    tags: &chunkwake_data::world::TagMap,
) -> Vec<(u8, Vec<i32>)> {
    json.get("shapes")
        .and_then(|v| v.as_object())
        .map(|map| {
            map.iter()
                .filter_map(|(name, ing)| {
                    let shape = firework_shape_id(name)?;
                    let ids = ingredient(ing, items, tags);
                    (!ids.is_empty()).then_some((shape, ids))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn firework_star(
    filled: &[(usize, i32)],
    fuel: &[i32],
    dye: &[i32],
    trail: &[i32],
    twinkle: &[i32],
    shapes: &[(u8, Vec<i32>)],
    colors: &[(i32, i32)],
) -> Option<components::Explosion> {
    if filled.len() < 2 {
        return None;
    }
    let mut saw_fuel = false;
    let mut saw_dye = false;
    let mut saw_shape = false;
    let mut shape = 0u8;
    let mut has_trail = false;
    let mut has_twinkle = false;
    let mut picked = Vec::new();
    for (_, item) in filled {
        if twinkle.contains(item) {
            if has_twinkle {
                return None;
            }
            has_twinkle = true;
        } else if trail.contains(item) {
            if has_trail {
                return None;
            }
            has_trail = true;
        } else if fuel.contains(item) {
            if saw_fuel {
                return None;
            }
            saw_fuel = true;
        } else if dye.contains(item) {
            picked.push(firework_color(colors, *item)?);
            saw_dye = true;
        } else {
            let found = shapes.iter().find(|(_, ids)| ids.contains(item))?;
            if saw_shape {
                return None;
            }
            saw_shape = true;
            shape = found.0;
        }
    }
    if !saw_fuel || !saw_dye {
        return None;
    }
    Some(components::Explosion {
        shape,
        colors: picked,
        fade: Vec::new(),
        trail: has_trail,
        twinkle: has_twinkle,
    })
}

fn firework_fade(
    filled: &[(usize, i32)],
    explosions: &[Option<components::Explosion>],
    target: &[i32],
    dye: &[i32],
    colors: &[(i32, i32)],
) -> Option<(usize, components::Explosion)> {
    if filled.len() < 2 {
        return None;
    }
    let mut star = None;
    let mut fade = Vec::new();
    for (slot, item) in filled {
        if dye.contains(item) {
            fade.push(firework_color(colors, *item)?);
        } else if target.contains(item) {
            if star.is_some() {
                return None;
            }
            star = Some(*slot);
        } else {
            return None;
        }
    }
    let slot = star?;
    if fade.is_empty() {
        return None;
    }
    let mut explosion =
        explosions
            .get(slot)
            .and_then(|ex| ex.clone())
            .unwrap_or(components::Explosion {
                shape: 0,
                colors: Vec::new(),
                fade: Vec::new(),
                trail: false,
                twinkle: false,
            });
    explosion.fade = fade;
    Some((slot, explosion))
}

fn firework_rocket(
    filled: &[(usize, i32)],
    explosions: &[Option<components::Explosion>],
    shell: &[i32],
    fuel: &[i32],
    star: &[i32],
) -> Option<components::Fireworks> {
    if filled.len() < 2 {
        return None;
    }
    let mut saw_shell = false;
    let mut powder = 0i32;
    let mut bursts = Vec::new();
    for (slot, item) in filled {
        if shell.contains(item) {
            if saw_shell {
                return None;
            }
            saw_shell = true;
        } else if fuel.contains(item) {
            powder += 1;
            if powder > 3 {
                return None;
            }
        } else if star.contains(item) {
            if let Some(explosion) = explosions.get(*slot).and_then(|ex| ex.clone()) {
                bursts.push(explosion);
            }
        } else {
            return None;
        }
    }
    if !saw_shell || powder < 1 {
        return None;
    }
    Some(components::Fireworks {
        flight: powder,
        explosions: bursts,
    })
}

fn fact_at(facts: &[Option<CraftFacts>], slot: usize) -> Option<&CraftFacts> {
    facts.get(slot)?.as_ref()
}

/// `BannerDuplicateRecipe`: ровно два знамени одного цвета, одно с 1…6 слоями.
fn banner_duplicate(
    filled: &[(usize, i32)],
    facts: &[Option<CraftFacts>],
    banner: &[i32],
) -> Option<usize> {
    if filled.len() != 2 {
        return None;
    }
    let mut blank = false;
    let mut patterned = None;
    for (slot, item) in filled {
        if !banner.contains(item) {
            return None;
        }
        let patterns = fact_at(facts, *slot)?.patterns;
        if patterns > 6 {
            return None;
        }
        if patterns == 0 {
            if blank {
                return None;
            }
            blank = true;
        } else if patterned.is_some() {
            return None;
        } else {
            patterned = Some(*slot);
        }
    }
    if !blank {
        return None;
    }
    patterned
}

/// `BookCloningRecipe`: одно поколение 0 или 1 и хотя бы одна пустая книга.
/// Число копий равно числу книг.
fn book_clone(
    filled: &[(usize, i32)],
    facts: &[Option<CraftFacts>],
    source: &[i32],
    material: &[i32],
) -> Option<(usize, i32)> {
    if filled.len() < 2 {
        return None;
    }
    let mut book = None;
    let mut materials = 0i32;
    for (slot, item) in filled {
        if source.contains(item) {
            if book.is_some() {
                return None;
            }
            let generation = fact_at(facts, *slot)?.generation?;
            if !(0..=1).contains(&generation) {
                return None;
            }
            book = Some(*slot);
        } else if material.contains(item) {
            materials += 1;
        } else {
            return None;
        }
    }
    let slot = book?;
    if materials < 1 {
        return None;
    }
    Some((slot, materials))
}

/// `MapExtendingRecipe`: `### / #x# / ###`, масштаб карты меньше 4.
fn map_extend(
    grid: &[Option<i32>],
    size: usize,
    facts: &[Option<CraftFacts>],
    map: &[i32],
    paper: &[i32],
) -> Option<usize> {
    if size != 3 || grid.len() < 9 {
        return None;
    }
    for i in 0..9 {
        let item = grid.get(i).copied().flatten()?;
        if i == 4 {
            if !map.contains(&item) {
                return None;
            }
            let scale = fact_at(facts, i)?.map_scale?;
            if scale >= 4 {
                return None;
            }
        } else if !paper.contains(&item) {
            return None;
        }
    }
    Some(4)
}

/// `RepairItemRecipe`: оба по одному, оба повреждены, один и тот же предмет.
/// Прочность складывается плюс 5% от максимума. Из чар остаются проклятия.
fn repair_items(
    filled: &[(usize, i32)],
    facts: &[Option<CraftFacts>],
) -> Option<(i32, RepairOutcome)> {
    if filled.len() != 2 {
        return None;
    }
    let (a_slot, a_item) = filled[0];
    let (b_slot, b_item) = filled[1];
    if a_item != b_item {
        return None;
    }
    let a = fact_at(facts, a_slot)?;
    let b = fact_at(facts, b_slot)?;
    if a.count != 1 || b.count != 1 || a.damage <= 0 || b.damage <= 0 {
        return None;
    }
    if a.max_damage <= 0 || b.max_damage <= 0 {
        return None;
    }
    let max_damage = a.max_damage.max(b.max_damage);
    let left = a.max_damage.saturating_sub(a.damage)
        + b.max_damage.saturating_sub(b.damage)
        + max_damage * 5 / 100;
    let damage = (max_damage - left).max(0);
    let mut curses = a.curses.clone();
    for (id, level) in &b.curses {
        if let Some(found) = curses.iter_mut().find(|(e, _)| e == id) {
            found.1 = found.1.max(*level);
        } else {
            curses.push((*id, *level));
        }
    }
    Some((a_item, RepairOutcome { damage, curses }))
}

fn item_of(name: &str, items: &HashMap<String, i32>) -> Option<i32> {
    items.get(name).copied()
}

fn expand(
    name: &str,
    items: &HashMap<String, i32>,
    tags: &chunkwake_data::world::TagMap,
) -> Vec<i32> {
    if let Some(tag) = name.strip_prefix('#') {
        let mut out: Vec<i32> = tags
            .get(tag)
            .into_iter()
            .flatten()
            .filter_map(|n| item_of(n, items))
            .collect();
        out.sort_unstable();
        out.dedup();
        return out;
    }
    item_of(name, items).into_iter().collect()
}

/// Один ингредиент: строка, `#тег`, список или объект `{item|tag}`.
fn ingredient(
    v: &serde_json::Value,
    items: &HashMap<String, i32>,
    tags: &chunkwake_data::world::TagMap,
) -> Vec<i32> {
    match v {
        serde_json::Value::String(s) => expand(s, items, tags),
        serde_json::Value::Array(a) => {
            let mut out = Vec::new();
            for e in a {
                out.extend(ingredient(e, items, tags));
            }
            out.sort_unstable();
            out.dedup();
            out
        }
        serde_json::Value::Object(o) => {
            if let Some(s) = o.get("item").and_then(|s| s.as_str()) {
                return expand(s, items, tags);
            }
            if let Some(s) = o.get("tag").and_then(|s| s.as_str()) {
                return expand(&format!("#{s}"), items, tags);
            }
            if let Some(a) = o.get("items").and_then(|a| a.as_array()) {
                let mut out = Vec::new();
                for e in a {
                    out.extend(ingredient(e, items, tags));
                }
                out.sort_unstable();
                out.dedup();
                out
            } else {
                Vec::new()
            }
        }
        _ => Vec::new(),
    }
}

fn result_of(v: &serde_json::Value, items: &HashMap<String, i32>) -> Option<(i32, i32)> {
    let id = v.get("id").and_then(|s| s.as_str())?;
    let item = item_of(id, items)?;
    let count = v.get("count").and_then(|c| c.as_i64()).unwrap_or(1) as i32;
    Some((item, count.max(1)))
}

fn crafting_category(name: &str, categories: &HashMap<String, i32>) -> i32 {
    let key = match name {
        "building" => "minecraft:crafting_building_blocks",
        "equipment" => "minecraft:crafting_equipment",
        "redstone" => "minecraft:crafting_redstone",
        _ => "minecraft:crafting_misc",
    };
    categories.get(key).copied().unwrap_or(0)
}

fn cooking_category(type_name: &str, category: &str, categories: &HashMap<String, i32>) -> i32 {
    let key = match (type_name, category) {
        ("smelting", "blocks") => "minecraft:furnace_blocks",
        ("smelting", "food") => "minecraft:furnace_food",
        ("smelting", _) => "minecraft:furnace_misc",
        ("blasting", "blocks") => "minecraft:blast_furnace_blocks",
        ("blasting", _) => "minecraft:blast_furnace_misc",
        ("smoking", _) => "minecraft:smoker_food",
        _ => "minecraft:campfire",
    };
    categories.get(key).copied().unwrap_or(0)
}

fn station_id(type_name: &str, items: &HashMap<String, i32>) -> i32 {
    let name = match type_name {
        "smelting" => "minecraft:furnace",
        "blasting" => "minecraft:blast_furnace",
        "smoking" => "minecraft:smoker",
        "campfire_cooking" => "minecraft:campfire",
        "stonecutting" => "minecraft:stonecutter",
        "smithing_transform" => "minecraft:smithing_table",
        _ => "minecraft:crafting_table",
    };
    item_of(name, items).unwrap_or(0)
}

fn collect(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().is_some_and(|e| e == "json") {
            out.push(path);
        }
    }
}

/// Прочитать все рецепты из `data/minecraft/recipe` (кроме brewing).
pub fn load(
    data_dir: &Path,
    items: &HashMap<String, i32>,
    tags: &chunkwake_data::world::TagMap,
    categories: &HashMap<String, i32>,
    trim_patterns: &HashMap<String, i32>,
    components: &HashMap<String, i32>,
) -> RecipeBookData {
    let root = data_dir.join("data/minecraft/recipe");
    let mut paths = Vec::new();
    collect(&root, &mut paths);
    paths.retain(|p| {
        !p.strip_prefix(&root).is_ok_and(|r| {
            r.components()
                .next()
                .is_some_and(|c| c.as_os_str() == "brewing")
        })
    });
    paths.sort();
    let mut entries: Vec<RecipeEntry> = Vec::new();
    // Номера отображений идут подряд только у рецептов книги.
    let mut next_display = 0;
    let mut groups: HashMap<String, i32> = HashMap::new();
    let mut stone_index = 0usize;
    let dye_component = components.get("minecraft:dye").copied().unwrap_or(0);
    for path in paths {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        let rel = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .with_extension("")
            .to_string_lossy()
            .replace('\\', "/");
        let id = format!("minecraft:{rel}");
        let type_name = json
            .get("type")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .trim_start_matches("minecraft:");
        let group = json
            .get("group")
            .and_then(|g| g.as_str())
            .filter(|g| !g.is_empty());
        let group_id = group.map(|g| {
            let next = groups.len() as i32;
            *groups.entry(g.to_owned()).or_insert(next)
        });
        let notification = json
            .get("show_notification")
            .and_then(|b| b.as_bool())
            .unwrap_or(true);
        let cat = |name: &str| crafting_category(name, categories);
        let item = |name: &str| item_of(name, items);
        let station = |name: &str| {
            let id = station_id(name, items);
            if id == 0 {
                SlotDisp::Empty
            } else {
                SlotDisp::Item(id)
            }
        };
        let (displays, placement, requirements, result) = match type_name {
            "crafting_shaped" => {
                let key = json.get("key").and_then(|k| k.as_object());
                let pattern: Vec<&str> = json
                    .get("pattern")
                    .and_then(|p| p.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|l| l.as_str())
                    .collect();
                let height = pattern.len();
                let width = pattern.iter().map(|l| l.chars().count()).max().unwrap_or(0);
                let Some(result) = json.get("result").and_then(|r| result_of(r, items)) else {
                    continue;
                };
                let mut cells = Vec::with_capacity(width * height);
                let mut reqs = Vec::new();
                for row in &pattern {
                    for x in 0..width {
                        let ch = row.chars().nth(x).unwrap_or(' ');
                        let ing = key
                            .and_then(|k| k.get(&ch.to_string()))
                            .map(|v| ingredient(v, items, tags))
                            .unwrap_or_default();
                        if !ing.is_empty() {
                            reqs.push(ing.clone());
                        }
                        cells.push(ing);
                    }
                }
                if width == 0 || height == 0 {
                    continue;
                }
                let display = Display::Shaped {
                    width,
                    height,
                    ingredients: cells.iter().map(|c| SlotDisp::items(c)).collect(),
                    result: SlotDisp::stack(result.0, result.1),
                    station: station("crafting"),
                };
                (
                    vec![display],
                    Placement::Crafting {
                        width,
                        height,
                        cells,
                        shapeless: false,
                    },
                    reqs,
                    result,
                )
            }
            "crafting_shapeless" => {
                let ings: Vec<Vec<i32>> = json
                    .get("ingredients")
                    .and_then(|i| i.as_array())
                    .into_iter()
                    .flatten()
                    .map(|v| ingredient(v, items, tags))
                    .filter(|v| !v.is_empty())
                    .collect();
                let Some(result) = json.get("result").and_then(|r| result_of(r, items)) else {
                    continue;
                };
                if ings.is_empty() {
                    continue;
                }
                let display = Display::Shapeless {
                    ingredients: ings.iter().map(|c| SlotDisp::items(c)).collect(),
                    result: SlotDisp::stack(result.0, result.1),
                    station: station("crafting"),
                };
                (
                    vec![display],
                    Placement::Crafting {
                        width: 1,
                        height: ings.len(),
                        cells: ings.clone(),
                        shapeless: true,
                    },
                    ings,
                    result,
                )
            }
            "crafting_transmute" => {
                let input = json
                    .get("input")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let material = json
                    .get("material")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                if input.is_empty() || material.is_empty() {
                    continue;
                }
                let res = json.get("result");
                let base_item = res
                    .and_then(|r| r.get("id"))
                    .and_then(|s| s.as_str())
                    .and_then(item);
                let base_count = res
                    .and_then(|r| r.get("count"))
                    .and_then(|c| c.as_i64())
                    .unwrap_or(1) as i32;
                let add_count = json
                    .get("add_material_count_to_result")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(false);
                let count = json.get("material_count");
                let (min, max) = match count {
                    Some(serde_json::Value::Number(n)) => {
                        let n = n.as_i64().unwrap_or(1) as i32;
                        (n, n)
                    }
                    Some(serde_json::Value::Object(o)) => (
                        o.get("min").and_then(|v| v.as_i64()).unwrap_or(1) as i32,
                        o.get("max").and_then(|v| v.as_i64()).unwrap_or(8) as i32,
                    ),
                    _ => (1, 1),
                };
                let mut displays = Vec::new();
                let mut reqs = Vec::new();
                let mut all_cells = Vec::new();
                for n in min..=max.max(min) {
                    let result_count = if add_count {
                        n + base_count
                    } else {
                        base_count
                    };
                    let result = match base_item {
                        Some(item) => SlotDisp::stack(item, result_count),
                        None => SlotDisp::Composite(
                            input
                                .iter()
                                .map(|&i| SlotDisp::stack(i, result_count))
                                .collect(),
                        ),
                    };
                    let mut ingredients = vec![SlotDisp::items(&input)];
                    ingredients.extend((0..n).map(|_| SlotDisp::items(&material)));
                    displays.push(Display::Shapeless {
                        ingredients,
                        result,
                        station: station("crafting"),
                    });
                    let mut cells = vec![input.clone()];
                    cells.extend((0..n).map(|_| material.clone()));
                    all_cells = cells;
                    let mut r = vec![input.clone()];
                    r.extend((0..n).map(|_| material.clone()));
                    reqs = r;
                }
                let result = base_item
                    .map(|i| (i, base_count))
                    .or_else(|| input.first().map(|&i| (i, base_count)))
                    .unwrap_or((0, 0));
                (
                    displays,
                    Placement::Crafting {
                        width: 1,
                        height: all_cells.len(),
                        cells: all_cells,
                        shapeless: true,
                    },
                    reqs,
                    result,
                )
            }
            "crafting_dye" => {
                let dye = json
                    .get("dye")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let target = json
                    .get("target")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let Some(result) = json.get("result").and_then(|r| result_of(r, items)) else {
                    continue;
                };
                if dye.is_empty() || target.is_empty() {
                    continue;
                }
                let dye_display = SlotDisp::OnlyWithComponent {
                    source: Box::new(SlotDisp::items(&dye)),
                    component: dye_component,
                };
                let target_display = SlotDisp::items(&target);
                let display = Display::Shapeless {
                    ingredients: vec![target_display.clone(), dye_display.clone()],
                    result: SlotDisp::Dyed {
                        dye: Box::new(dye_display),
                        target: Box::new(target_display),
                    },
                    station: station("crafting"),
                };
                (
                    vec![display],
                    Placement::Crafting {
                        width: 1,
                        height: 2,
                        cells: vec![target.clone(), dye.clone()],
                        shapeless: true,
                    },
                    vec![target, dye],
                    result,
                )
            }
            "crafting_special_shielddecoration" => {
                let banner = json
                    .get("banner")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let target = json
                    .get("target")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let Some(result) = json.get("result").and_then(|r| result_of(r, items)) else {
                    continue;
                };
                if banner.is_empty() || target.is_empty() {
                    continue;
                }
                let target_display = SlotDisp::items(&target);
                let display = Display::Shapeless {
                    ingredients: vec![target_display.clone(), SlotDisp::items(&banner)],
                    result: target_display,
                    station: station("crafting"),
                };
                (
                    vec![display],
                    Placement::Crafting {
                        width: 1,
                        height: 2,
                        cells: vec![target.clone(), banner.clone()],
                        shapeless: true,
                    },
                    vec![target, banner],
                    result,
                )
            }
            "crafting_imbue" => {
                let material = json
                    .get("material")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let source = json
                    .get("source")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let Some(result) = json.get("result").and_then(|r| result_of(r, items)) else {
                    continue;
                };
                if material.is_empty() || source.is_empty() {
                    continue;
                }
                let mat = SlotDisp::items(&material);
                let src = SlotDisp::AnyPotion(Box::new(SlotDisp::items(&source)));
                let mut ingredients = vec![mat.clone(); 9];
                ingredients[4] = src;
                let display = Display::Shaped {
                    width: 3,
                    height: 3,
                    ingredients,
                    result: SlotDisp::AnyPotion(Box::new(SlotDisp::stack(result.0, result.1))),
                    station: station("crafting"),
                };
                let mut cells = vec![material.clone(); 9];
                cells[4] = source.clone();
                (
                    vec![display],
                    Placement::Crafting {
                        width: 3,
                        height: 3,
                        cells,
                        shapeless: false,
                    },
                    {
                        let mut r = vec![material.clone(); 8];
                        r.push(source);
                        r
                    },
                    result,
                )
            }
            "smelting" | "blasting" | "smoking" | "campfire_cooking" => {
                let input = json
                    .get("ingredient")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let Some(result) = json.get("result").and_then(|r| result_of(r, items)) else {
                    continue;
                };
                if input.is_empty() {
                    continue;
                }
                let duration = json.get("cookingtime").and_then(|c| c.as_i64()).unwrap_or(
                    if type_name == "campfire_cooking" {
                        600
                    } else {
                        200
                    },
                ) as i32;
                let experience = json
                    .get("experience")
                    .and_then(|e| e.as_f64())
                    .unwrap_or(0.0) as f32;
                let display = Display::Furnace {
                    ingredient: SlotDisp::items(&input),
                    result: SlotDisp::stack(result.0, result.1),
                    station: station(type_name),
                    duration,
                    experience,
                };
                (
                    vec![display],
                    Placement::Furnace {
                        input: input.clone(),
                    },
                    vec![input],
                    result,
                )
            }
            "stonecutting" => {
                let input = json
                    .get("ingredient")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let Some(result) = json.get("result").and_then(|r| result_of(r, items)) else {
                    continue;
                };
                if input.is_empty() {
                    continue;
                }
                let index = stone_index;
                stone_index += 1;
                let display = Display::Stonecutter {
                    input: SlotDisp::items(&input),
                    result: SlotDisp::stack(result.0, result.1),
                    station: station("stonecutting"),
                };
                (
                    vec![display],
                    Placement::Stonecutter {
                        input: input.clone(),
                        index,
                    },
                    vec![input],
                    result,
                )
            }
            "smithing_transform" => {
                let template = json
                    .get("template")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let base = json
                    .get("base")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let addition = json
                    .get("addition")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let Some(result) = json.get("result").and_then(|r| result_of(r, items)) else {
                    continue;
                };
                let display = Display::Smithing {
                    template: SlotDisp::items(&template),
                    base: SlotDisp::items(&base),
                    addition: SlotDisp::items(&addition),
                    result: SlotDisp::stack(result.0, result.1),
                    station: station("smithing_transform"),
                };
                (
                    vec![display],
                    Placement::Smithing {
                        template: template.clone(),
                        base: base.clone(),
                        addition: addition.clone(),
                    },
                    vec![template, base, addition],
                    result,
                )
            }
            "smithing_trim" => {
                let template = json
                    .get("template")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let base = json
                    .get("base")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let addition = json
                    .get("addition")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let Some(pattern) = json
                    .get("pattern")
                    .and_then(|p| p.as_str())
                    .and_then(|p| trim_patterns.get(p).copied())
                else {
                    continue;
                };
                if template.is_empty() || base.is_empty() || addition.is_empty() {
                    continue;
                }
                let base_display = SlotDisp::items(&base);
                let addition_display = SlotDisp::items(&addition);
                let display = Display::Smithing {
                    template: SlotDisp::items(&template),
                    base: base_display.clone(),
                    addition: addition_display.clone(),
                    result: SlotDisp::SmithingTrim {
                        base: Box::new(base_display),
                        material: Box::new(addition_display),
                        pattern,
                    },
                    station: station("smithing_transform"),
                };
                (
                    vec![display],
                    Placement::Smithing {
                        template: template.clone(),
                        base: base.clone(),
                        addition: addition.clone(),
                    },
                    vec![template, base, addition],
                    (0, 0),
                )
            }
            "crafting_special_firework_rocket"
            | "crafting_special_firework_star"
            | "crafting_special_firework_star_fade" => {
                if special_of(type_name, &json, items, tags).is_none() {
                    continue;
                }
                let Some(result) = json.get("result").and_then(|r| result_of(r, items)) else {
                    continue;
                };
                let inputs = match type_name {
                    "crafting_special_firework_rocket" => vec![
                        json.get("shell").map(|v| ingredient(v, items, tags)),
                        json.get("fuel").map(|v| ingredient(v, items, tags)),
                        json.get("star").map(|v| ingredient(v, items, tags)),
                    ],
                    "crafting_special_firework_star_fade" => vec![
                        json.get("target").map(|v| ingredient(v, items, tags)),
                        json.get("dye").map(|v| ingredient(v, items, tags)),
                    ],
                    _ => vec![
                        json.get("fuel").map(|v| ingredient(v, items, tags)),
                        json.get("dye").map(|v| ingredient(v, items, tags)),
                    ],
                };
                let inputs: Vec<Vec<i32>> = inputs.into_iter().flatten().collect();
                if inputs.iter().any(Vec::is_empty) {
                    continue;
                }
                let result_display = SlotDisp::Stack {
                    item: result.0,
                    count: result.1,
                };
                let display = Display::Shapeless {
                    ingredients: inputs.iter().map(|ids| SlotDisp::items(ids)).collect(),
                    result: result_display,
                    station: station("crafting"),
                };
                (
                    vec![display],
                    Placement::Crafting {
                        width: 1,
                        height: inputs.len(),
                        cells: inputs.clone(),
                        shapeless: true,
                    },
                    inputs,
                    result,
                )
            }
            "crafting_special_bannerduplicate" => {
                if special_of(type_name, &json, items, tags).is_none() {
                    continue;
                }
                let banner = json
                    .get("banner")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let Some(result) = json.get("result").and_then(|r| result_of(r, items)) else {
                    continue;
                };
                if banner.is_empty() {
                    continue;
                }
                let shown = SlotDisp::items(&banner);
                let display = Display::Shapeless {
                    ingredients: vec![shown.clone(), shown],
                    result: SlotDisp::Stack {
                        item: result.0,
                        count: result.1,
                    },
                    station: station("crafting"),
                };
                (
                    vec![display],
                    Placement::Crafting {
                        width: 1,
                        height: 2,
                        cells: vec![banner.clone(), banner.clone()],
                        shapeless: true,
                    },
                    vec![banner],
                    result,
                )
            }
            "crafting_special_bookcloning" => {
                if special_of(type_name, &json, items, tags).is_none() {
                    continue;
                }
                let source = json
                    .get("source")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let material = json
                    .get("material")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let Some(result) = json.get("result").and_then(|r| result_of(r, items)) else {
                    continue;
                };
                if source.is_empty() || material.is_empty() {
                    continue;
                }
                let display = Display::Shapeless {
                    ingredients: vec![SlotDisp::items(&source), SlotDisp::items(&material)],
                    result: SlotDisp::Stack {
                        item: result.0,
                        count: result.1,
                    },
                    station: station("crafting"),
                };
                (
                    vec![display],
                    Placement::Crafting {
                        width: 1,
                        height: 2,
                        cells: vec![source.clone(), material.clone()],
                        shapeless: true,
                    },
                    vec![source, material],
                    result,
                )
            }
            "crafting_special_mapextending" => {
                if special_of(type_name, &json, items, tags).is_none() {
                    continue;
                }
                let map = json
                    .get("map")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                let paper = json
                    .get("material")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default();
                if map.is_empty() || paper.is_empty() {
                    continue;
                }
                let map_disp = SlotDisp::items(&map);
                let paper_disp = SlotDisp::items(&paper);
                let ingredients = vec![
                    paper_disp.clone(),
                    paper_disp.clone(),
                    paper_disp.clone(),
                    paper_disp.clone(),
                    map_disp.clone(),
                    paper_disp.clone(),
                    paper_disp.clone(),
                    paper_disp.clone(),
                    paper_disp,
                ];
                let cells = vec![
                    paper.clone(),
                    paper.clone(),
                    paper.clone(),
                    paper.clone(),
                    map.clone(),
                    paper.clone(),
                    paper.clone(),
                    paper.clone(),
                    paper.clone(),
                ];
                (
                    vec![Display::Shaped {
                        width: 3,
                        height: 3,
                        ingredients,
                        result: map_disp,
                        station: station("crafting"),
                    }],
                    Placement::Crafting {
                        width: 3,
                        height: 3,
                        cells,
                        shapeless: false,
                    },
                    vec![map.clone(), paper.clone()],
                    (map[0], 1),
                )
            }
            "crafting_special_repairitem" => {
                if special_of(type_name, &json, items, tags).is_none() {
                    continue;
                }
                let display = Display::Shapeless {
                    ingredients: vec![SlotDisp::Empty, SlotDisp::Empty],
                    result: SlotDisp::Empty,
                    station: station("crafting"),
                };
                (
                    vec![display],
                    Placement::Crafting {
                        width: 1,
                        height: 2,
                        cells: vec![Vec::new(), Vec::new()],
                        shapeless: true,
                    },
                    Vec::new(),
                    (0, 1),
                )
            }
            _ => continue,
        };
        let category = match type_name {
            "smelting" | "blasting" | "smoking" | "campfire_cooking" => cooking_category(
                type_name,
                json.get("category")
                    .and_then(|c| c.as_str())
                    .unwrap_or("misc"),
                categories,
            ),
            "stonecutting" => categories
                .get("minecraft:stonecutter")
                .copied()
                .unwrap_or(0),
            "smithing_transform" | "smithing_trim" => {
                categories.get("minecraft:smithing").copied().unwrap_or(0)
            }
            _ => cat(json
                .get("category")
                .and_then(|c| c.as_str())
                .unwrap_or("misc")),
        };
        let special = special_of(type_name, &json, items, tags);
        let hidden = type_name.starts_with("crafting_special_");
        for (di, display) in displays.into_iter().enumerate() {
            let display_id = if hidden { -1 } else { next_display };
            next_display += i32::from(!hidden);
            entries.push(RecipeEntry {
                id: id.clone(),
                display_id,
                category,
                group: group_id,
                display,
                requirements: requirements.clone(),
                result,
                placement: placement.clone(),
                exact: Vec::new(),
                notification,
                special: if di == 0 { special.clone() } else { None },
                hidden,
            });
        }
    }
    let mut by_id: FastMap<String, Vec<usize>> = FastMap::default();
    for (i, e) in entries.iter().enumerate() {
        by_id.entry(e.id.clone()).or_default().push(i);
    }
    RecipeBookData {
        entries,
        by_id,
        groups,
    }
}

/// Особый крафт из JSON (transmute/dye/imbue).
fn special_of(
    type_name: &str,
    json: &serde_json::Value,
    items: &HashMap<String, i32>,
    tags: &chunkwake_data::world::TagMap,
) -> Option<SpecialCraft> {
    match type_name {
        "crafting_transmute" => {
            let input = json.get("input").map(|v| ingredient(v, items, tags))?;
            let material = json.get("material").map(|v| ingredient(v, items, tags))?;
            if input.is_empty() || material.is_empty() {
                return None;
            }
            let res = json.get("result");
            let result = res
                .and_then(|r| r.get("id"))
                .and_then(|s| s.as_str())
                .and_then(|s| items.get(s).copied());
            let count = res
                .and_then(|r| r.get("count"))
                .and_then(|c| c.as_i64())
                .unwrap_or(1) as i32;
            let add_material = json
                .get("add_material_count_to_result")
                .and_then(|b| b.as_bool())
                .unwrap_or(false);
            let (min, max) = match json.get("material_count") {
                Some(serde_json::Value::Number(n)) => {
                    let n = n.as_i64().unwrap_or(1) as i32;
                    (n, n)
                }
                Some(serde_json::Value::Object(o)) => (
                    o.get("min").and_then(|v| v.as_i64()).unwrap_or(1) as i32,
                    o.get("max").and_then(|v| v.as_i64()).unwrap_or(8) as i32,
                ),
                _ => (1, 1),
            };
            Some(SpecialCraft::Transmute {
                input,
                material,
                result,
                count,
                add_material,
                min,
                max,
            })
        }
        "crafting_dye" => {
            let target = json.get("target").map(|v| ingredient(v, items, tags))?;
            let dye = json.get("dye").map(|v| ingredient(v, items, tags))?;
            let result = json.get("result").and_then(|r| result_of(r, items))?.0;
            Some(SpecialCraft::Dye {
                target,
                dye,
                result,
                count: 1,
            })
        }
        "crafting_imbue" => {
            let material = json.get("material").map(|v| ingredient(v, items, tags))?;
            let source = json.get("source").map(|v| ingredient(v, items, tags))?;
            let result = json.get("result").and_then(|r| result_of(r, items))?;
            Some(SpecialCraft::Imbue {
                material,
                source,
                result: result.0,
                count: result.1,
            })
        }
        "crafting_special_shielddecoration" => {
            let target = json.get("target").map(|v| ingredient(v, items, tags))?;
            let banner = json.get("banner").map(|v| ingredient(v, items, tags))?;
            let result = json
                .get("result")
                .and_then(|r| result_of(r, items))
                .map(|r| r.0);
            Some(SpecialCraft::ShieldDecoration {
                target,
                banner,
                result,
            })
        }
        "crafting_special_firework_star" => {
            let fuel = json.get("fuel").map(|v| ingredient(v, items, tags))?;
            let dye = json.get("dye").map(|v| ingredient(v, items, tags))?;
            let result = json.get("result").and_then(|r| result_of(r, items))?.0;
            if fuel.is_empty() || dye.is_empty() {
                return None;
            }
            Some(SpecialCraft::FireworkStar {
                fuel,
                dye,
                trail: json
                    .get("trail")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default(),
                twinkle: json
                    .get("twinkle")
                    .map(|v| ingredient(v, items, tags))
                    .unwrap_or_default(),
                shapes: firework_shapes(json, items, tags),
                colors: firework_dye_colors(items),
                result,
            })
        }
        "crafting_special_firework_star_fade" => {
            let target = json.get("target").map(|v| ingredient(v, items, tags))?;
            let dye = json.get("dye").map(|v| ingredient(v, items, tags))?;
            let result = json.get("result").and_then(|r| result_of(r, items))?.0;
            if target.is_empty() || dye.is_empty() {
                return None;
            }
            Some(SpecialCraft::FireworkFade {
                target,
                dye,
                colors: firework_dye_colors(items),
                result,
            })
        }
        "crafting_special_firework_rocket" => {
            let shell = json.get("shell").map(|v| ingredient(v, items, tags))?;
            let fuel = json.get("fuel").map(|v| ingredient(v, items, tags))?;
            let star = json.get("star").map(|v| ingredient(v, items, tags))?;
            let (result, count) = json.get("result").and_then(|r| result_of(r, items))?;
            if shell.is_empty() || fuel.is_empty() {
                return None;
            }
            Some(SpecialCraft::FireworkRocket {
                shell,
                fuel,
                star,
                result,
                count,
            })
        }
        "crafting_special_bannerduplicate" => {
            let banner = json.get("banner").map(|v| ingredient(v, items, tags))?;
            let result = json.get("result").and_then(|r| result_of(r, items))?.0;
            if banner.is_empty() {
                return None;
            }
            Some(SpecialCraft::BannerDuplicate { banner, result })
        }
        "crafting_special_bookcloning" => {
            let source = json.get("source").map(|v| ingredient(v, items, tags))?;
            let material = json.get("material").map(|v| ingredient(v, items, tags))?;
            let result = json.get("result").and_then(|r| result_of(r, items))?.0;
            if source.is_empty() || material.is_empty() {
                return None;
            }
            Some(SpecialCraft::BookClone {
                source,
                material,
                result,
            })
        }
        "crafting_special_mapextending" => {
            let map = json.get("map").map(|v| ingredient(v, items, tags))?;
            let paper = json.get("material").map(|v| ingredient(v, items, tags))?;
            if map.is_empty() || paper.is_empty() {
                return None;
            }
            Some(SpecialCraft::MapExtend { map, paper })
        }
        "crafting_special_repairitem" => Some(SpecialCraft::Repair),
        _ => None,
    }
}

/// `SlotDisplay.STREAM_CODEC`.
fn write_slot(w: &mut Writer, slot: &SlotDisp) {
    match slot {
        SlotDisp::Empty => {
            w.var_int(0);
        }
        SlotDisp::AnyFuel => {
            w.var_int(1);
        }
        SlotDisp::Items(items) => {
            if items.is_empty() {
                w.var_int(0);
            } else {
                w.var_int(6).var_int(items.len() as i32 + 1);
                for &item in items {
                    w.var_int(item);
                }
            }
        }
        SlotDisp::Item(item) => {
            w.var_int(4).var_int(*item);
        }
        SlotDisp::Stack { item, count } => {
            w.var_int(5)
                .var_int(*item)
                .var_int(*count)
                .var_int(0)
                .var_int(0);
        }
        SlotDisp::Full(stack) => {
            w.var_int(5);
            chunkwake_protocol::inventory::write_stack_template(w, stack);
        }
        SlotDisp::AnyPotion(inner) => {
            w.var_int(2);
            write_slot(w, inner);
        }
        SlotDisp::OnlyWithComponent { source, component } => {
            w.var_int(3);
            write_slot(w, source);
            w.var_int(*component);
        }
        SlotDisp::Dyed { dye, target } => {
            w.var_int(7);
            write_slot(w, dye);
            write_slot(w, target);
        }
        SlotDisp::SmithingTrim {
            base,
            material,
            pattern,
        } => {
            w.var_int(8);
            write_slot(w, base);
            write_slot(w, material);
            // `Holder<TrimPattern>`: 0 — описание целиком, иначе номер + 1.
            w.var_int(*pattern + 1);
        }
        SlotDisp::Composite(contents) => {
            w.var_int(10).var_int(contents.len() as i32);
            for c in contents {
                write_slot(w, c);
            }
        }
    }
}

fn write_display(w: &mut Writer, display: &Display) {
    match display {
        Display::Shapeless {
            ingredients,
            result,
            station,
        } => {
            w.var_int(0).var_int(ingredients.len() as i32);
            for ing in ingredients {
                write_slot(w, ing);
            }
            write_slot(w, result);
            write_slot(w, station);
        }
        Display::Shaped {
            width,
            height,
            ingredients,
            result,
            station,
        } => {
            w.var_int(1)
                .var_int(*width as i32)
                .var_int(*height as i32)
                .var_int(ingredients.len() as i32);
            for ing in ingredients {
                write_slot(w, ing);
            }
            write_slot(w, result);
            write_slot(w, station);
        }
        Display::Furnace {
            ingredient,
            result,
            station,
            duration,
            experience,
        } => {
            w.var_int(2);
            write_slot(w, ingredient);
            w.var_int(1); // `AnyFuel`
            write_slot(w, result);
            write_slot(w, station);
            w.var_int(*duration).f32(*experience);
        }
        Display::Stonecutter {
            input,
            result,
            station,
        } => {
            w.var_int(3);
            write_slot(w, input);
            write_slot(w, result);
            write_slot(w, station);
        }
        Display::Smithing {
            template,
            base,
            addition,
            result,
            station,
        } => {
            w.var_int(4);
            write_slot(w, template);
            write_slot(w, base);
            write_slot(w, addition);
            write_slot(w, result);
            write_slot(w, station);
        }
    }
}

fn write_requirements(w: &mut Writer, requirements: &[Vec<i32>]) {
    w.var_int(requirements.len() as i32);
    for ing in requirements {
        if ing.is_empty() {
            w.var_int(0);
        } else {
            w.var_int(ing.len() as i32 + 1);
            for &item in ing {
                w.var_int(item);
            }
        }
    }
}

/// `ClientboundRecipeBookAddPacket`: список записей и флаг замены.
pub fn recipe_book_add(
    id: i32,
    entries: &[(i32, bool, bool, &RecipeEntry)],
    replace: bool,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entries.len() as i32);
    for &(display_id, notification, highlight, entry) in entries {
        w.var_int(display_id);
        write_display(&mut w, &entry.display);
        // `OPTIONAL_VAR_INT`: 0 — группы нет, иначе номер + 1.
        w.var_int(entry.group.map_or(0, |group| group + 1));
        w.var_int(entry.category);
        w.bool(!entry.requirements.is_empty());
        if !entry.requirements.is_empty() {
            write_requirements(&mut w, &entry.requirements);
        }
        let mut flags = 0u8;
        if notification {
            flags |= 1;
        }
        if highlight {
            flags |= 2;
        }
        w.u8(flags);
    }
    w.bool(replace);
    w.buf
}

/// `ClientboundRecipeBookRemovePacket`.
pub fn recipe_book_remove(id: i32, displays: &[i32]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(displays.len() as i32);
    for &display in displays {
        w.var_int(display);
    }
    w.buf
}

/// `ClientboundRecipeBookSettingsPacket` (`RecipeBookSettings.STREAM_CODEC`).
pub fn recipe_book_settings(id: i32, settings: &[[bool; 2]; 4]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id);
    for s in settings {
        w.bool(s[0]).bool(s[1]);
    }
    w.buf
}

/// `ClientboundPlaceGhostRecipePacket`.
pub fn place_ghost(id: i32, container: i32, entry: &RecipeEntry) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(container);
    write_display(&mut w, &entry.display);
    w.buf
}

/// `KnowledgeBookItem.use`: пустой список и любой неизвестный id не выдают ничего.
/// Книга к этому моменту уже потрачена.
pub fn knowledge_book_grants(ids: &[String], exists: impl Fn(&str) -> bool) -> bool {
    !ids.is_empty() && ids.iter().all(|id| exists(id))
}

#[own_unit]
impl PlayPlan {
    /// `ServerRecipeBook.sendInitialRecipeBook`: настройки и все известные
    /// рецепты (с заменой книги).
    pub(crate) fn recipe_book_initial(&self, uuid: Uuid) -> Vec<Vec<u8>> {
        let state = self.recipe_books.lock().unwrap().get(&uuid).cloned();
        let state = state.unwrap_or_default();
        let book = self.recipe_view();
        let mut out = vec![recipe_book_settings(
            self.ids.recipe_book_settings,
            &state.settings,
        )];
        let rows: Vec<(i32, bool, bool, &RecipeEntry)> = state
            .known
            .iter()
            .flat_map(|id| {
                book.entries_for(id)
                    .into_iter()
                    // Особые рецепты могли остаться в старых сохранениях.
                    .filter(|e| !e.hidden)
                    .map(|e| (e.display_id, false, state.highlight.contains(&e.id), e))
            })
            .collect();
        out.push(recipe_book_add(self.ids.recipe_book_add, &rows, true));
        out
    }

    /// Загруженные знания книги после входа.
    pub(crate) fn load_recipe_book(
        &self,
        uuid: Uuid,
        known: Vec<String>,
        highlight: Vec<String>,
        settings: [[bool; 2]; 4],
    ) {
        // `ServerRecipeBook.loadRecipes`: рецепт, которого больше нет, забывается.
        let book = self.recipe_view();
        let known = known.into_iter().filter(|id| book.exists(id));
        let highlight = highlight.into_iter().filter(|id| book.exists(id));
        let mut all = self.recipe_books.lock().unwrap();
        all.insert(
            uuid,
            BookState {
                known: known.collect(),
                highlight: highlight.collect(),
                settings,
            },
        );
    }

    /// Данные для сохранения в `playerdata`.
    pub(crate) fn collect_recipe_book(
        &self,
        uuid: Uuid,
    ) -> (Vec<String>, Vec<String>, [[bool; 2]; 4]) {
        let all = self.recipe_books.lock().unwrap();
        let Some(state) = all.get(&uuid) else {
            return (Vec::new(), Vec::new(), [[false; 2]; 4]);
        };
        let mut known: Vec<String> = state.known.iter().cloned().collect();
        let mut highlight: Vec<String> = state.highlight.iter().cloned().collect();
        known.sort();
        highlight.sort();
        (known, highlight, state.settings)
    }

    pub(crate) fn forget_recipe_book(&self, uuid: Uuid) {
        self.recipe_books.lock().unwrap().remove(&uuid);
    }

    /// Книга знаний: выдать список, только если каждый id есть в книге рецептов.
    pub(crate) fn grant_knowledge_book(&self, uuid: Uuid, ids: &[String]) -> bool {
        let book = self.recipe_view();
        if !knowledge_book_grants(ids, |id| book.exists(id)) {
            return false;
        }
        self.recipe_give(uuid, ids);
        true
    }

    /// `RecipeCraftingHolder.awardUsedRecipes`: скрафченный рецепт
    /// открывается в книге.
    pub(super) fn award_used_recipe(&self, uuid: Uuid, id: String, used: &[String]) {
        self.advancement_recipe_crafted(uuid, &id, used);
        if !self.recipe_known(uuid, &id) {
            self.recipe_give(uuid, &[id]);
        }
    }

    /// `/recipe give`: выдать рецепты и отправить `recipe_book_add`.
    pub(crate) fn recipe_give(&self, uuid: Uuid, ids: &[String]) -> usize {
        let mut rows = Vec::new();
        let mut unlocked: Vec<String> = Vec::new();
        let book = self.recipe_view();
        // `PlayerRecipeDiscoverEvent` — до замка книги.
        let mut vetoed = HashSet::new();
        if self.event_listens(crate::live::Event::PlayerRecipeDiscover) {
            for id in ids {
                if let Some(entry) = book.entry(id)
                    && !self.recipe_known(uuid, &entry.id)
                    && self.discover_vetoed(uuid, &entry.id, entry.notification)
                {
                    vetoed.insert(entry.id.clone());
                }
            }
        }
        let mut all = self.recipe_books.lock().unwrap();
        let state = all.entry(uuid).or_default();
        for id in ids {
            let list = book.entries_for(id);
            // `ServerRecipeBook.addRecipes` пропускает особые рецепты.
            if list.is_empty() || list[0].hidden {
                continue;
            }
            let canonical = list[0].id.clone();
            if state.known.contains(&canonical) || vetoed.contains(&canonical) {
                continue;
            }
            for &entry in &list {
                rows.push((entry.display_id, entry.notification, true, entry));
            }
            unlocked.push(canonical.clone());
            state.known.insert(canonical.clone());
            state.highlight.insert(canonical);
        }
        drop(all);
        if !rows.is_empty() {
            let packet = recipe_book_add(self.ids.recipe_book_add, &rows, false);
            self.send_to(uuid, packet);
        }
        if !unlocked.is_empty() {
            self.advancement_recipes_unlocked(uuid, &unlocked);
        }
        // `addRecipes` считает отображения, а не рецепты.
        rows.len()
    }

    /// `/recipe take`: убрать рецепты и отправить `recipe_book_remove`.
    pub(crate) fn recipe_take(&self, uuid: Uuid, ids: &[String]) -> usize {
        let mut displays = Vec::new();
        let book = self.recipe_view();
        let mut all = self.recipe_books.lock().unwrap();
        let state = all.entry(uuid).or_default();
        for id in ids {
            let list = book.entries_for(id);
            if list.is_empty() {
                continue;
            }
            let canonical = list[0].id.clone();
            if !state.known.remove(&canonical) {
                continue;
            }
            state.highlight.remove(&canonical);
            for entry in &list {
                displays.push(entry.display_id);
            }
        }
        drop(all);
        if !displays.is_empty() {
            let packet = recipe_book_remove(self.ids.recipe_book_remove, &displays);
            self.send_to(uuid, packet);
        }
        displays.len()
    }

    pub(crate) fn recipe_book_change_settings(
        &self,
        uuid: Uuid,
        kind: i32,
        open: bool,
        filtering: bool,
    ) {
        if !(0..4).contains(&kind) {
            return;
        }
        let mut all = self.recipe_books.lock().unwrap();
        all.entry(uuid).or_default().settings[kind as usize] = [open, filtering];
    }

    pub(crate) fn recipe_book_seen(&self, uuid: Uuid, display_id: i32) {
        let book = self.recipe_view();
        let Some(entry) = book.entry_by_display(display_id) else {
            return;
        };
        let mut all = self.recipe_books.lock().unwrap();
        all.entry(uuid).or_default().highlight.remove(&entry.id);
    }

    /// `*` для `/recipe give|take`.
    pub(crate) fn recipe_book_ids(&self) -> Vec<String> {
        self.recipe_view().learnable()
    }

    /// Рецепт по id; без пространства имён — ванильный.
    pub(crate) fn recipe_book_entry(&self, id: &str) -> Option<RecipeEntry> {
        self.recipe_view().entry(id).cloned()
    }

    /// Открытые игроку рецепты по алфавиту.
    pub fn known_recipes(&self, uuid: Uuid) -> Vec<String> {
        self.collect_recipe_book(uuid).0
    }

    /// Проверка, выдан ли игроку рецепт.
    pub(crate) fn recipe_known(&self, uuid: Uuid, id: &str) -> bool {
        self.recipe_books
            .lock()
            .unwrap()
            .get(&uuid)
            .is_some_and(|s| s.known.contains(id))
    }

    /// `ServerPlaceRecipe`: разложить ингредиенты по сетке.
    ///
    /// `container` — id окна, к которому относится запрос:
    /// [`inv::PLAYER_WINDOW`] для 2×2 в инвентаре или id открытого окна.
    /// `Ok(true)` — разложено, `Ok(false)` — рецепт не помещается,
    /// `Err(())` — окно не подходит.
    pub(super) fn place_recipe(
        &self,
        inv: &mut Inventory,
        window: &mut Option<Window>,
        container: i32,
        entry: &RecipeEntry,
        use_max: bool,
    ) -> Result<bool, ()> {
        let exact = |cell: usize| entry.exact.get(cell).map_or(&[][..], Vec::as_slice);
        if container == inv::PLAYER_WINDOW {
            let mut grid: Vec<Slot> = inv.slots[1..5].to_vec();
            let ok = self.fill_grid(inv, &mut grid, 2, entry, use_max);
            inv.slots[1..5].copy_from_slice(&grid);
            inv.slots[0] = if ok {
                self.craft_result(&inv.slots[1..5], 2, None)
            } else {
                None
            };
            return Ok(ok);
        }
        let window = window.as_mut().filter(|w| w.id == container).ok_or(())?;
        match window.kind {
            Kind::Crafting => {
                let ok = self.fill_grid(inv, &mut window.slots[1..10], 3, entry, use_max);
                window.slots[0] = if ok {
                    self.craft_result(&window.slots[1..10], 3, None)
                } else {
                    None
                };
                Ok(ok)
            }
            Kind::Furnace => {
                if let Placement::Furnace { input } = &entry.placement {
                    let target = &mut window.slots[0];
                    return Ok(self.put_ingredient(inv, target, input, exact(0), 1));
                }
                Ok(false)
            }
            Kind::Stonecutter => {
                if let Placement::Stonecutter { input, index } = &entry.placement {
                    self.put_ingredient(inv, &mut window.slots[0], input, exact(0), 1);
                    window.stone_selection = Some(*index);
                    window.slots[1] = self.stone_result(window.slots[0], window.stone_selection);
                    return Ok(true);
                }
                Ok(false)
            }
            Kind::Smithing => {
                if let Placement::Smithing {
                    template,
                    base,
                    addition,
                } = &entry.placement
                {
                    for (i, input) in [template, base, addition].into_iter().enumerate() {
                        self.put_ingredient(inv, &mut window.slots[i], input, exact(i), 1);
                    }
                    window.slots[3] = self.smithing_result(&window.slots);
                    return Ok(window.slots[3].is_some());
                }
                Ok(false)
            }
            _ => Ok(false),
        }
    }

    /// Найти в инвентаре и переложить `count` предмета из `input`.
    ///
    /// `exact` — только такие стопки (`ItemOrExact.Exact`).
    fn put_ingredient(
        &self,
        inv: &mut Inventory,
        target: &mut Slot,
        input: &[i32],
        exact: &[Stack],
        count: i32,
    ) -> bool {
        let fits = |s: &Stack, item: i32| {
            s.item == item
                && s.count > 0
                && (exact.is_empty() || exact.iter().any(|e| e.same_kind(s)))
        };
        let Some((slot, item)) = input.iter().find_map(|&item| {
            Inventory::storage_order()
                .find(|&i| inv.slots[i].is_some_and(|s| fits(&s, item)))
                .map(|i| (i, item))
        }) else {
            return false;
        };
        let take = count.min(inv.slots[slot].map_or(0, |s| s.count));
        if take <= 0 {
            return false;
        }
        let stack = inv.slots[slot].take().unwrap();
        let left = Stack {
            count: stack.count - take,
            ..stack
        };
        if left.count > 0 {
            inv.slots[slot] = Some(left);
        }
        match target {
            Some(s) if s.item == item && s.damage == stack.damage && s.extra == stack.extra => {
                s.count += take;
            }
            _ => {
                *target = Some(Stack {
                    count: take,
                    ..stack
                });
            }
        }
        true
    }

    /// Очистить сетку и разложить `entry`; `true` — разложено.
    fn fill_grid(
        &self,
        inv: &mut Inventory,
        grid: &mut [Slot],
        size: usize,
        entry: &RecipeEntry,
        use_max: bool,
    ) -> bool {
        let Placement::Crafting {
            width,
            height,
            cells,
            shapeless,
        } = &entry.placement
        else {
            return false;
        };
        if !shapeless && (*width > size || *height > size) {
            self.clear_grid(inv, grid);
            return false;
        }
        if *shapeless && cells.len() > size * size {
            self.clear_grid(inv, grid);
            return false;
        }
        self.clear_grid(inv, grid);
        // Место в сетке, номер клетки рецепта, предметы.
        let mut targets: Vec<(usize, usize, &Vec<i32>)> = Vec::new();
        if *shapeless {
            for (i, cell) in cells.iter().enumerate() {
                if !cell.is_empty() {
                    targets.push((i, i, cell));
                }
            }
        } else {
            for (i, cell) in cells.iter().enumerate() {
                if cell.is_empty() {
                    continue;
                }
                let (x, y) = (i % width, i / width);
                targets.push((y * size + x, i, cell));
            }
        }
        let mut max_crafts = 1;
        if use_max {
            for (_, _, cell) in &targets {
                let have: i32 = cell
                    .iter()
                    .map(|&item| {
                        Inventory::storage_order()
                            .filter(|&i| inv.slots[i].is_some_and(|s| s.item == item))
                            .map(|i| inv.slots[i].map_or(0, |s| s.count))
                            .sum::<i32>()
                    })
                    .max()
                    .unwrap_or(0);
                max_crafts = max_crafts.min(have);
            }
            max_crafts = max_crafts.max(1);
        }
        let mut placed = false;
        for (index, i, cell) in targets {
            let Some(target) = grid.get_mut(index) else {
                continue;
            };
            let exact = entry.exact.get(i).map_or(&[][..], Vec::as_slice);
            if !self.put_ingredient(inv, target, cell, exact, max_crafts) {
                self.clear_grid(inv, grid);
                return false;
            }
            placed = true;
        }
        placed
    }

    /// `clearGrid`: вернуть содержимое сетки в инвентарь.
    fn clear_grid(&self, inv: &mut Inventory, grid: &mut [Slot]) {
        for slot in grid {
            if let Some(stack) = slot.take() {
                let max = self.max_stack(stack.item);
                if let Some(left) = inv.add_stack(stack, max)
                    && left.count > 0
                {
                    inv.carried = Some(left);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_display_item_encoding() {
        let mut w = Writer::new();
        write_slot(&mut w, &SlotDisp::Items(vec![7, 9]));
        assert_eq!(w.buf, vec![6, 3, 7, 9]);
        let mut w = Writer::new();
        write_slot(&mut w, &SlotDisp::Stack { item: 12, count: 3 });
        assert_eq!(w.buf, vec![5, 12, 3, 0, 0]);
        let mut w = Writer::new();
        write_slot(
            &mut w,
            &SlotDisp::SmithingTrim {
                base: Box::new(SlotDisp::Empty),
                material: Box::new(SlotDisp::AnyFuel),
                pattern: 0,
            },
        );
        assert_eq!(w.buf, vec![8, 0, 1, 1]);
    }

    fn book(entries: Vec<RecipeEntry>) -> RecipeBookData {
        let by_id = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id.clone(), vec![i]))
            .collect();
        RecipeBookData {
            entries,
            by_id,
            groups: HashMap::new(),
        }
    }

    fn bare(id: &str, special: SpecialCraft) -> RecipeEntry {
        RecipeEntry {
            id: id.into(),
            display_id: 0,
            category: 0,
            group: None,
            display: Display::Shapeless {
                ingredients: Vec::new(),
                result: SlotDisp::Empty,
                station: SlotDisp::Empty,
            },
            requirements: Vec::new(),
            result: (0, 1),
            placement: Placement::None,
            exact: Vec::new(),
            notification: false,
            special: Some(special),
            hidden: true,
        }
    }

    #[test]
    fn recipe_group_is_optional_var_int() {
        let mut entry = bare("minecraft:x", SpecialCraft::Repair);
        entry.category = 9;
        let tail = |group| {
            let mut e = entry.clone();
            e.group = group;
            let packet = recipe_book_add(0, &[(3, false, false, &e)], false);
            packet[packet.len() - 5..].to_vec()
        };
        // Группа, раздел, без требований, флаги, `replace`.
        assert_eq!(tail(None), [0, 9, 0, 0, 0]);
        assert_eq!(tail(Some(4)), [5, 9, 0, 0, 0]);
    }

    #[test]
    fn firework_star_fade_and_rocket_follow_vanilla() {
        let colors = vec![(2, 11_743_532)];
        let star = bare(
            "minecraft:firework_star",
            SpecialCraft::FireworkStar {
                fuel: vec![1],
                dye: vec![2],
                trail: vec![5],
                twinkle: vec![8],
                shapes: vec![(4, vec![6])],
                colors: colors.clone(),
                result: 4,
            },
        );
        let fade = bare(
            "minecraft:firework_star_fade",
            SpecialCraft::FireworkFade {
                target: vec![4],
                dye: vec![2],
                colors: colors.clone(),
                result: 4,
            },
        );
        let rocket = bare(
            "minecraft:firework_rocket",
            SpecialCraft::FireworkRocket {
                shell: vec![3],
                fuel: vec![1],
                star: vec![4],
                result: 7,
                count: 3,
            },
        );
        let book = book(vec![star, fade, rocket]);
        let (_, made) = book
            .special_craft(&[Some(1), Some(2), Some(5), Some(6)], 2, &[], &[])
            .expect("звезда");
        let FireworkProduct::Star(explosion) = made.firework.expect("взрыв") else {
            panic!("не звезда");
        };
        assert_eq!(made.item, 4);
        assert_eq!(explosion.shape, 4);
        assert_eq!(explosion.colors, vec![11_743_532]);
        assert!(explosion.trail);
        assert!(!explosion.twinkle);
        assert!(
            book.special_craft(&[Some(1), Some(5), Some(5)], 2, &[], &[])
                .is_none()
        );

        let prior = components::Explosion {
            shape: 2,
            colors: vec![1],
            fade: Vec::new(),
            trail: false,
            twinkle: true,
        };
        let grid = [Some(4), Some(2), None, None];
        let bursts = [Some(prior.clone()), None, None, None];
        let (_, faded) = book
            .special_craft(&grid, 2, &bursts, &[])
            .expect("затухание");
        assert_eq!(faded.copy_from, Some(0));
        let FireworkProduct::Star(explosion) = faded.firework.expect("взрыв") else {
            panic!("не звезда");
        };
        assert_eq!(explosion.shape, 2);
        assert_eq!(explosion.colors, vec![1]);
        assert_eq!(explosion.fade, vec![11_743_532]);
        assert!(explosion.twinkle);

        let plain = components::Explosion {
            shape: 0,
            colors: vec![11_743_532],
            fade: Vec::new(),
            trail: false,
            twinkle: false,
        };
        let rocket_grid = [Some(3), Some(1), Some(1), Some(4)];
        let rocket_bursts = [None, None, None, Some(plain.clone())];
        let (_, launched) = book
            .special_craft(&rocket_grid, 2, &rocket_bursts, &[])
            .expect("ракета");
        assert_eq!(launched.item, 7);
        assert_eq!(launched.count, 3);
        let FireworkProduct::Rocket(fireworks) = launched.firework.expect("полёт") else {
            panic!("не ракета");
        };
        assert_eq!(fireworks.flight, 2);
        assert_eq!(fireworks.explosions, vec![plain]);
        assert!(
            book.special_craft(&[Some(3), Some(1), Some(1), Some(1), Some(1)], 3, &[], &[])
                .is_none()
        );
    }

    fn cell(
        count: i32,
        damage: i32,
        max_damage: i32,
        patterns: usize,
        generation: Option<i32>,
        map_scale: Option<u8>,
        curses: Vec<(i32, i32)>,
    ) -> CraftFacts {
        CraftFacts {
            count,
            damage,
            max_damage,
            patterns,
            generation,
            map_scale,
            curses,
        }
    }

    #[test]
    fn banner_book_map_and_repair_follow_vanilla() {
        let banner = bare(
            "minecraft:white_banner_duplicate",
            SpecialCraft::BannerDuplicate {
                banner: vec![1],
                result: 1,
            },
        );
        let book_recipe = bare(
            "minecraft:book_cloning",
            SpecialCraft::BookClone {
                source: vec![10],
                material: vec![11],
                result: 10,
            },
        );
        let map = bare(
            "minecraft:map_extending",
            SpecialCraft::MapExtend {
                map: vec![31],
                paper: vec![30],
            },
        );
        let repair = bare("minecraft:repair_item", SpecialCraft::Repair);
        let book = book(vec![banner, book_recipe, map, repair]);

        let copied = cell(1, 0, 0, 2, None, None, Vec::new());
        let blank = cell(1, 0, 0, 0, None, None, Vec::new());
        let (_, made) = book
            .special_craft(
                &[Some(1), Some(1)],
                2,
                &[],
                &[Some(copied), Some(blank.clone())],
            )
            .expect("копия знамени");
        assert_eq!(made.item, 1);
        assert_eq!(made.copy_from, Some(0));
        assert_eq!(made.keep_slot, Some(0));
        assert!(
            book.special_craft(
                &[Some(1), Some(1)],
                2,
                &[],
                &[
                    Some(cell(1, 0, 0, 2, None, None, Vec::new())),
                    Some(cell(1, 0, 0, 1, None, None, Vec::new())),
                ],
            )
            .is_none(),
            "два узорных"
        );
        assert!(
            book.special_craft(
                &[Some(1), Some(1)],
                2,
                &[],
                &[
                    Some(cell(1, 0, 0, 7, None, None, Vec::new())),
                    Some(blank.clone()),
                ],
            )
            .is_none(),
            "больше шести слоёв"
        );

        let (_, clones) = book
            .special_craft(
                &[Some(10), Some(11), Some(11)],
                2,
                &[],
                &[
                    Some(cell(1, 0, 0, 0, Some(0), None, Vec::new())),
                    Some(blank.clone()),
                    Some(blank.clone()),
                ],
            )
            .expect("две копии книги");
        assert_eq!(clones.count, 2);
        assert!(clones.book_copy);
        assert_eq!(clones.keep_slot, Some(0));
        assert!(
            book.special_craft(
                &[Some(10), Some(11)],
                2,
                &[],
                &[
                    Some(cell(1, 0, 0, 0, Some(2), None, Vec::new())),
                    Some(blank.clone()),
                ],
            )
            .is_none(),
            "копия копии не копируется"
        );

        let mut grid = vec![Some(30); 9];
        grid[4] = Some(31);
        let mut facts = vec![Some(blank.clone()); 9];
        facts[4] = Some(cell(1, 0, 0, 0, None, Some(1), Vec::new()));
        let (_, extended) = book
            .special_craft(&grid, 3, &[], &facts)
            .expect("увеличение карты");
        assert_eq!(extended.item, 31);
        assert_eq!(extended.copy_from, Some(4));
        assert!(extended.map_scale);
        assert!(extended.keep_slot.is_none());
        facts[4] = Some(cell(1, 0, 0, 0, None, Some(4), Vec::new()));
        assert!(book.special_craft(&grid, 3, &[], &facts).is_none());

        let left = cell(1, 200, 250, 0, None, None, vec![(7, 1)]);
        let right = cell(1, 200, 250, 0, None, None, vec![(7, 2), (8, 1)]);
        let (_, fixed) = book
            .special_craft(&[Some(20), Some(20)], 2, &[], &[Some(left), Some(right)])
            .expect("починка");
        assert_eq!(fixed.item, 20);
        assert_eq!(fixed.count, 1);
        let outcome = fixed.repair.expect("урон");
        assert_eq!(outcome.damage, 138);
        assert_eq!(outcome.curses, vec![(7, 2), (8, 1)]);
        assert!(
            book.special_craft(
                &[Some(20), Some(21)],
                2,
                &[],
                &[
                    Some(cell(1, 200, 250, 0, None, None, Vec::new())),
                    Some(cell(1, 200, 250, 0, None, None, Vec::new())),
                ],
            )
            .is_none()
        );
        assert!(
            book.special_craft(
                &[Some(20), Some(20)],
                2,
                &[],
                &[
                    Some(cell(2, 200, 250, 0, None, None, Vec::new())),
                    Some(cell(1, 200, 250, 0, None, None, Vec::new())),
                ],
            )
            .is_none()
        );
    }

    #[test]
    fn knowledge_book_recipes_grant_only_when_every_id_exists() {
        let known = |id: &str| id == "minecraft:oak_planks" || id == "minecraft:stick";
        assert!(!super::knowledge_book_grants(&[], known));
        assert!(super::knowledge_book_grants(
            &["minecraft:oak_planks".into()],
            known
        ));
        assert!(super::knowledge_book_grants(
            &["minecraft:oak_planks".into(), "minecraft:stick".into()],
            known
        ));
        assert!(!super::knowledge_book_grants(
            &["minecraft:oak_planks".into(), "minecraft:missing".into()],
            known
        ));
    }
}
