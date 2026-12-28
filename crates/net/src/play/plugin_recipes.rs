//! Рецепты плагинов (`Server.addRecipe`/`removeRecipe`) поверх загруженных.
//!
//! Порядок как у Paper (`RecipeMap.addRecipe` дописывает в конец): сперва
//! ванильные, затем добавленные. Набор общий для всех измерений, меняется
//! редко, поэтому читатели берут готовый снимок. Обмен с Java — JSON:
//! `{"id","type",…,"result":"<строка стопки>"}`, ингредиент —
//! `{"items":["minecraft:stone"]}` или `{"exact":["<строка стопки>"]}`.

use super::{PlayPlan, recipe_book};
use crate::furnace::Cook;
use chunkwake_data::recipes::{Ingredient, Recipe, Smithing, SmithingKind};
use chunkwake_protocol::inventory::{Slot, Stack};
use chunkwake_units::own_unit;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

/// С этого номера в счётчиках печи (`recipesUsed`) идут рецепты плагинов.
const COOK_BASE: u32 = 1 << 24;

const COOK_TYPES: [&str; 4] = ["smelting", "blasting", "smoking", "campfire_cooking"];

/// Ингредиент: любой из предметов или точная стопка (`RecipeChoice.ExactChoice`).
#[derive(Clone, Debug, PartialEq)]
struct Choice {
    items: HashSet<i32>,
    exact: Vec<Stack>,
}

#[chunkwake_units::own_unit]
impl Choice {
    fn test(&self, s: &Stack) -> bool {
        if self.exact.is_empty() {
            self.items.contains(&s.item)
        } else {
            self.exact.iter().any(|e| e.same_kind(s))
        }
    }
}

#[derive(Clone, Debug)]
enum Kind {
    Shaped {
        width: usize,
        height: usize,
        cells: Vec<Option<Choice>>,
    },
    Shapeless(Vec<Choice>),
    /// Вид печи 0–2 или костёр 3.
    Cook {
        kind: u8,
        input: Choice,
        time: i32,
        experience: f32,
    },
    Stonecutting(Choice),
    Smithing {
        template: Option<Choice>,
        base: Choice,
        addition: Option<Choice>,
        /// Узор отделки; `None` — замена предмета.
        pattern: Option<i32>,
        /// Переносить ли компоненты основы (`willCopyDataComponents`).
        copy: bool,
    },
}

#[derive(Debug)]
struct Custom {
    id: String,
    kind: Kind,
    /// У отделки результата нет: он зависит от основы.
    result: Slot,
    json: Value,
}

#[derive(Clone, Default, Debug)]
struct Set {
    /// Место удалённого остаётся пустым: печи помнят номер рецепта.
    list: Vec<Option<Arc<Custom>>>,
    /// Убранные ванильные.
    removed: HashSet<String>,
    all_removed: bool,
}

#[chunkwake_units::own_unit]
impl Set {
    fn customs(&self) -> impl Iterator<Item = &Arc<Custom>> {
        self.list.iter().flatten()
    }

    fn by_id(&self, id: &str) -> Option<&Arc<Custom>> {
        self.customs().find(|c| c.id == id)
    }

    /// Работает ли ещё ванильный рецепт.
    fn keeps(&self, id: &str) -> bool {
        !self.all_removed && !self.removed.contains(id)
    }
}

/// Общий для всех измерений набор.
#[derive(Default, Debug)]
pub struct Registry {
    set: RwLock<Arc<Set>>,
    /// Пока плагины рецептов не трогали, читатели идут мимо.
    touched: AtomicBool,
}

#[chunkwake_units::own_unit]
impl Registry {
    fn get(&self) -> Option<Arc<Set>> {
        self.touched
            .load(Ordering::Acquire)
            .then(|| self.set.read().unwrap().clone())
    }

    fn edit<R>(&self, f: impl FnOnce(&mut Set) -> R) -> R {
        let mut guard = self.set.write().unwrap();
        let mut set = (**guard).clone();
        let out = f(&mut set);
        *guard = Arc::new(set);
        self.touched.store(true, Ordering::Release);
        out
    }
}

/// `ShapedRecipePattern.matches`: рамка занятых клеток, как есть или зеркально.
fn shaped_matches(
    width: usize,
    height: usize,
    cells: &[Option<Choice>],
    grid: &[Slot],
    size: usize,
) -> bool {
    let filled = || (0..grid.len()).filter(|&i| grid[i].is_some());
    let (Some(x0), Some(y0)) = (
        filled().map(|i| i % size).min(),
        filled().map(|i| i / size).min(),
    ) else {
        return false;
    };
    let w = filled().map(|i| i % size).max().unwrap_or(0) - x0 + 1;
    let h = filled().map(|i| i / size).max().unwrap_or(0) - y0 + 1;
    if (w, h) != (width, height) {
        return false;
    }
    let fits = |mirror: bool| {
        (0..h).all(|y| {
            (0..w).all(|x| {
                let cell = &cells[y * w + if mirror { w - 1 - x } else { x }];
                match (cell, &grid[(y0 + y) * size + x0 + x]) {
                    (None, None) => true,
                    (Some(choice), Some(stack)) => choice.test(stack),
                    _ => false,
                }
            })
        })
    };
    fits(false) || fits(true)
}

/// Каждому ингредиенту — своя стопка.
fn shapeless_matches(choices: &[Choice], stacks: &[Stack], used: &mut [bool]) -> bool {
    let Some((first, rest)) = choices.split_first() else {
        return true;
    };
    for (i, stack) in stacks.iter().enumerate() {
        if !used[i] && first.test(stack) {
            used[i] = true;
            if shapeless_matches(rest, stacks, used) {
                return true;
            }
            used[i] = false;
        }
    }
    false
}

/// `ShapedRecipePattern.unpack`: пустые края узора ничего не значат.
fn shrink(
    width: usize,
    height: usize,
    cells: Vec<Option<Choice>>,
) -> Option<(usize, usize, Vec<Option<Choice>>)> {
    let filled = || (0..cells.len()).filter(|&i| cells[i].is_some());
    let x0 = filled().map(|i| i % width).min()?;
    let x1 = filled().map(|i| i % width).max()?;
    let y0 = filled().map(|i| i / width).min()?;
    let y1 = filled().map(|i| i / width).max()?;
    debug_assert!(y1 < height);
    let cells = (y0..=y1)
        .flat_map(|y| (x0..=x1).map(move |x| y * width + x))
        .map(|i| cells[i].clone())
        .collect();
    Some((x1 - x0 + 1, y1 - y0 + 1, cells))
}

/// Приготовление по рецепту плагина.
struct Cooked {
    result: Stack,
    time: i32,
    experience: f32,
    index: u32,
}

#[own_unit]
impl PlayPlan {
    fn read_choice(&self, v: &Value) -> Option<Choice> {
        let text = |v: &Value| v.as_str().map(str::to_owned);
        let list = |key: &str| {
            v.get(key)
                .and_then(Value::as_array)
                .map(|l| l.iter().filter_map(text).collect::<Vec<_>>())
                .unwrap_or_default()
        };
        let exact: Vec<Stack> = list("exact")
            .iter()
            .filter_map(|line| crate::stack_nbt::from_line(line, |n| self.item_id(n)))
            .collect();
        let items: HashSet<i32> = if exact.is_empty() {
            list("items")
                .iter()
                .filter_map(|n| self.item_id(n))
                .collect()
        } else {
            exact.iter().map(|s| s.item).collect()
        };
        (!items.is_empty()).then_some(Choice { items, exact })
    }

    fn read_recipe(&self, v: Value) -> Option<Custom> {
        let id = v.get("id")?.as_str()?.to_owned();
        let kind_name = v.get("type")?.as_str()?;
        let choice = |key: &str| v.get(key).and_then(|c| self.read_choice(c));
        let kind = if let Some(kind) = COOK_TYPES.iter().position(|t| *t == kind_name) {
            Kind::Cook {
                kind: kind as u8,
                input: choice("input")?,
                time: v.get("time").and_then(Value::as_i64).unwrap_or(200) as i32,
                experience: v.get("xp").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            }
        } else {
            match kind_name {
                "shaped" => {
                    let width = v.get("width")?.as_u64()? as usize;
                    let cells: Vec<_> = v
                        .get("cells")?
                        .as_array()?
                        .iter()
                        .map(|c| self.read_choice(c))
                        .collect();
                    if width == 0 || width > 3 || cells.len() % width != 0 || cells.len() > 9 {
                        return None;
                    }
                    let height = cells.len() / width;
                    let (width, height, cells) = shrink(width, height, cells)?;
                    Kind::Shaped {
                        width,
                        height,
                        cells,
                    }
                }
                "shapeless" => {
                    let list: Vec<_> = v
                        .get("ingredients")?
                        .as_array()?
                        .iter()
                        .filter_map(|c| self.read_choice(c))
                        .collect();
                    if list.is_empty() || list.len() > 9 {
                        return None;
                    }
                    Kind::Shapeless(list)
                }
                "stonecutting" => Kind::Stonecutting(choice("input")?),
                "smithing_transform" | "smithing_trim" => Kind::Smithing {
                    template: choice("template"),
                    base: choice("base")?,
                    addition: choice("addition"),
                    pattern: match kind_name {
                        "smithing_trim" => Some(self.trim_pattern(v.get("pattern")?.as_str()?)?),
                        _ => None,
                    },
                    copy: v.get("copy").and_then(Value::as_bool).unwrap_or(true),
                },
                _ => return None,
            }
        };
        let result = v
            .get("result")
            .and_then(Value::as_str)
            .and_then(|line| crate::stack_nbt::from_line(line, |n| self.item_id(n)));
        let trim = matches!(
            kind,
            Kind::Smithing {
                pattern: Some(_),
                ..
            }
        );
        if result.is_none() && !trim {
            return None;
        }
        Some(Custom {
            id,
            kind,
            result,
            json: v,
        })
    }

    fn trim_pattern(&self, name: &str) -> Option<i32> {
        chunkwake_protocol::components::trim_pattern_id(name)
    }

    /// Верстак: `(id рецепта, результат)`.
    pub(super) fn find_craft(&self, grid: &[Slot], size: usize) -> Option<(String, Stack)> {
        let ids: Vec<Option<i32>> = grid.iter().map(|s| s.map(|s| s.item)).collect();
        let set = self.survival.plugin_recipes.get();
        let vanilla = self
            .survival
            .recipes
            .find_recipe_where(&ids, size, |id| set.as_ref().is_none_or(|s| s.keeps(id)));
        if let Some((recipe, (item, count))) = vanilla {
            // `DecoratedPotRecipe.assemble`: `pot_decorations` с четырьмя сторонами.
            let extra = if matches!(recipe, Recipe::DecoratedPot { .. }) && size == 3 {
                let sides =
                    [1usize, 3, 5, 7].map(|i| grid.get(i).copied().flatten().map(|s| s.item));
                self.pot_decorations_extra(sides)
            } else {
                0
            };
            let stack = Stack {
                extra,
                ..Stack::new(item, count)
            };
            return Some((recipe.id().to_owned(), stack));
        }
        let set = set?;
        let stacks: Vec<Stack> = grid.iter().flatten().copied().collect();
        if stacks.is_empty() {
            return None;
        }
        set.customs()
            .find(|c| match &c.kind {
                Kind::Shaped {
                    width,
                    height,
                    cells,
                } => shaped_matches(*width, *height, cells, grid, size),
                Kind::Shapeless(list) => {
                    list.len() == stacks.len()
                        && shapeless_matches(list, &stacks, &mut vec![false; stacks.len()])
                }
                _ => false,
            })
            .and_then(|c| Some((c.id.clone(), c.result?)))
    }

    /// Работает ли ванильный особый рецепт (`crafting_special_*`).
    pub(super) fn recipe_kept(&self, id: &str) -> bool {
        self.survival
            .plugin_recipes
            .get()
            .is_none_or(|s| s.keeps(id))
    }

    fn custom_cook(&self, set: &Set, kind: u8, stack: &Stack) -> Option<Cooked> {
        set.list.iter().enumerate().find_map(|(i, c)| {
            let c = c.as_ref()?;
            let Kind::Cook {
                kind: k,
                input,
                time,
                experience,
            } = &c.kind
            else {
                return None;
            };
            (*k == kind && input.test(stack)).then_some(Cooked {
                result: c.result?,
                time: *time,
                experience: *experience,
                index: COOK_BASE + i as u32,
            })
        })
    }

    /// Рецепт печи `kind` для стопки.
    pub(super) fn cook_recipe(&self, kind: u8, stack: &Stack) -> Option<Cook> {
        let set = self.survival.plugin_recipes.get();
        let recipes = &self.survival.recipes;
        if let Some(index) = recipes.cooking_index(kind, stack.item)
            && let Some(c) = recipes.cooking_at(index)
            && set.as_ref().is_none_or(|s| s.keeps(&c.id))
        {
            return Some(Cook {
                result: Stack::new(c.result.0, c.result.1),
                time: c.time,
                recipe: index as u32,
                experience: c.experience,
            });
        }
        let c = self.custom_cook(set.as_deref()?, kind, stack)?;
        Some(Cook {
            result: c.result,
            time: c.time,
            recipe: c.index,
            experience: c.experience,
        })
    }

    /// Плавит ли печь `kind` предмет (точную стопку здесь не различить).
    pub(super) fn cooks_item(&self, kind: u8, item: i32) -> bool {
        if self.cook_recipe(kind, &Stack::new(item, 1)).is_some() {
            return true;
        }
        self.survival.plugin_recipes.get().is_some_and(|set| {
            set.customs().any(|c| {
                matches!(&c.kind, Kind::Cook { kind: k, input, .. }
                    if *k == kind && input.items.contains(&item))
            })
        })
    }

    /// Имя рецепта по номеру из счётчиков печи.
    pub(super) fn cook_id(&self, index: u32) -> Option<String> {
        if index < COOK_BASE {
            return self
                .survival
                .recipes
                .cooking_id(index as usize)
                .map(str::to_owned);
        }
        let set = self.survival.plugin_recipes.get()?;
        let c = set.list.get((index - COOK_BASE) as usize)?.as_ref()?;
        Some(c.id.clone())
    }

    /// Опыт за одну готовку рецепта.
    pub(super) fn cook_experience(&self, index: u32) -> f32 {
        if index < COOK_BASE {
            let recipe = self.survival.recipes.cooking_at(index as usize);
            return recipe.map_or(0.0, |recipe| recipe.experience);
        }
        let set = self.survival.plugin_recipes.get();
        let custom = set
            .as_ref()
            .and_then(|set| set.list.get((index - COOK_BASE) as usize)?.as_ref());
        match custom.map(|custom| &custom.kind) {
            Some(Kind::Cook { experience, .. }) => *experience,
            _ => 0.0,
        }
    }

    /// Номер рецепта печи по имени.
    pub(super) fn cook_index(&self, id: &str) -> Option<u32> {
        if let Some(i) = self.survival.recipes.cooking_index_by_id(id) {
            return Some(i as u32);
        }
        let set = self.survival.plugin_recipes.get()?;
        let i = set
            .list
            .iter()
            .position(|c| c.as_ref().is_some_and(|c| c.id == id))?;
        Some(COOK_BASE + i as u32)
    }

    /// `id вид сырьё результат количество время опыт` для состояния печи в API.
    pub(super) fn cook_line(&self, index: u32, count: u32) -> Option<String> {
        let line = |id: &str, kind: u8, input: i32, out: Stack, time: i32, xp: f32| {
            format!(
                "recipe {id} {count} {kind} {} {} {} {time} {xp}",
                self.item_name(input),
                self.item_name(out.item),
                out.count
            )
        };
        if index < COOK_BASE {
            let c = self.survival.recipes.cooking_at(index as usize)?;
            let input = c.ingredient.iter().copied().min().unwrap_or(0);
            let out = Stack::new(c.result.0, c.result.1);
            return Some(line(&c.id, c.kind, input, out, c.time, c.experience));
        }
        let set = self.survival.plugin_recipes.get()?;
        let c = set.list.get((index - COOK_BASE) as usize)?.as_ref()?;
        let Kind::Cook {
            kind,
            input,
            time,
            experience,
        } = &c.kind
        else {
            return None;
        };
        let item = input.items.iter().copied().min().unwrap_or(0);
        Some(line(&c.id, *kind, item, c.result?, *time, *experience))
    }

    /// Рецепт костра: `(id, результат, время, опыт)`.
    pub(super) fn campfire_recipe(&self, stack: &Stack) -> Option<(String, Stack, i32, f32)> {
        let set = self.survival.plugin_recipes.get();
        if let Some(c) = self.survival.recipes.campfire(stack.item)
            && set.as_ref().is_none_or(|s| s.keeps(&c.id))
        {
            let out = Stack::new(c.result.0, c.result.1);
            return Some((c.id.clone(), out, c.time, c.experience));
        }
        let set = set?;
        let c = self.custom_cook(&set, 3, stack)?;
        let id = set.list[(c.index - COOK_BASE) as usize]
            .as_ref()?
            .id
            .clone();
        Some((id, c.result, c.time, c.experience))
    }

    /// Варианты камнереза для стопки в порядке кнопок клиента.
    pub(super) fn stone_choices(&self, input: &Stack) -> Vec<Stack> {
        let recipes = &self.survival.recipes;
        let set = self.survival.plugin_recipes.get();
        let mut out: Vec<Stack> = recipes
            .stonecutting_for(input.item)
            .iter()
            .map(|&i| &recipes.stonecutting()[i])
            .filter(|r| set.as_ref().is_none_or(|s| s.keeps(&r.id)))
            .map(|r| Stack::new(r.result.0, r.result.1))
            .collect();
        if let Some(set) = set {
            out.extend(set.customs().filter_map(|c| match &c.kind {
                Kind::Stonecutting(choice) if choice.test(input) => c.result,
                _ => None,
            }));
        }
        out
    }

    /// Имя выбранного рецепта камнереза: порядок как у [`Self::stone_choices`].
    pub(super) fn stone_recipe(&self, input: &Stack, selected: usize) -> Option<String> {
        let recipes = &self.survival.recipes;
        let set = self.survival.plugin_recipes.get();
        let own = recipes
            .stonecutting_for(input.item)
            .iter()
            .map(|&i| recipes.stonecutting()[i].id.clone())
            .filter(|id| set.as_ref().is_none_or(|s| s.keeps(id)));
        let customs = set.iter().flat_map(|set| set.customs());
        let customs = customs.filter_map(|c| match &c.kind {
            Kind::Stonecutting(choice) if choice.test(input) => c.result.map(|_| c.id.clone()),
            _ => None,
        });
        own.chain(customs).nth(selected)
    }

    /// Принимает ли камнерез предмет.
    pub(super) fn stone_accepts(&self, item: i32) -> bool {
        !self.stone_choices(&Stack::new(item, 1)).is_empty()
    }

    /// Все рецепты камнереза для `update_recipes`: `(сырьё, результат)`.
    pub(super) fn stone_list(&self) -> Vec<(Vec<i32>, Stack)> {
        let sorted = |items: &HashSet<i32>| {
            let mut items: Vec<i32> = items.iter().copied().collect();
            items.sort_unstable();
            items
        };
        let set = self.survival.plugin_recipes.get();
        let mut out: Vec<_> = self
            .survival
            .recipes
            .stonecutting()
            .iter()
            .filter(|r| set.as_ref().is_none_or(|s| s.keeps(&r.id)))
            .map(|r| (sorted(&r.ingredient), Stack::new(r.result.0, r.result.1)))
            .collect();
        if let Some(set) = set {
            out.extend(set.customs().filter_map(|c| match &c.kind {
                Kind::Stonecutting(choice) => Some((sorted(&choice.items), c.result?)),
                _ => None,
            }));
        }
        out
    }

    /// Результат кузнечного стола.
    pub(super) fn smithing_result(&self, slots: &[Slot]) -> Slot {
        self.smithing_match(slots).map(|(_, out)| out)
    }

    /// Имя рецепта кузнечного стола и результат.
    pub(super) fn smithing_match(&self, slots: &[Slot]) -> Option<(String, Stack)> {
        let set = self.survival.plugin_recipes.get();
        let keeps = |r: &Smithing| set.as_ref().is_none_or(|s| s.keeps(&r.id));
        if let Some(found) = crate::smithing::result_where(slots, &self.survival.smithing, keeps) {
            return Some(found);
        }
        let base = slots.get(1).copied().flatten()?;
        let fits = |c: &Option<Choice>, slot: usize| match (c, slots.get(slot).copied().flatten()) {
            (Some(c), Some(s)) => c.test(&s),
            (None, None) => true,
            _ => false,
        };
        set?.customs().find_map(|c| {
            let Kind::Smithing {
                template,
                base: want,
                addition,
                pattern,
                copy,
            } = &c.kind
            else {
                return None;
            };
            if !fits(template, 0) || !want.test(&base) || !fits(addition, 2) {
                return None;
            }
            let out = match pattern {
                Some(pattern) => {
                    crate::smithing::trimmed(base, slots[2]?, *pattern, &self.survival.smithing)
                }
                None if *copy => self.transmute(base, c.result?),
                None => c.result,
            }?;
            Some((c.id.clone(), out))
        })
    }

    /// `ItemStack.transmuteCopy`: компоненты основы, поверх — результата.
    fn transmute(&self, base: Stack, result: Stack) -> Slot {
        use chunkwake_world::nbt::Tag;
        let mut own = crate::stack_nbt::to_nbt(result, self.item_name(result.item))?;
        let old = crate::stack_nbt::to_nbt(base, self.item_name(base.item))?;
        if let Some(Tag::Compound(mut components)) = old.get("components").cloned() {
            if let Some(Tag::Compound(over)) = own.get("components") {
                components.extend(over.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
            own.insert("components".into(), Tag::Compound(components));
        }
        crate::stack_nbt::from_nbt(&own, |n| self.item_id(n))
    }

    /// Кладёт ли клик предмет в слот кузнечного стола.
    pub(super) fn smithing_accepts(&self, slot: usize, item: i32) -> bool {
        crate::smithing::accepts(&self.survival.smithing, slot, item)
            || self.survival.plugin_recipes.get().is_some_and(|set| {
                set.customs().any(|c| match &c.kind {
                    Kind::Smithing {
                        template,
                        base,
                        addition,
                        ..
                    } => match slot {
                        0 => template.as_ref().is_some_and(|c| c.items.contains(&item)),
                        1 => base.items.contains(&item),
                        2 => addition.as_ref().is_some_and(|c| c.items.contains(&item)),
                        _ => false,
                    },
                    _ => false,
                })
            })
    }

    // --- запросы плагинов ---

    fn choice_json(&self, items: &Ingredient) -> Value {
        let mut ids: Vec<i32> = items.iter().copied().collect();
        ids.sort_unstable();
        json!({"items": ids.iter().map(|&i| self.item_name(i)).collect::<Vec<_>>()})
    }

    fn result_line(&self, (item, count): (i32, i32)) -> String {
        self.slot_line(Some(Stack::new(item, count)))
    }

    /// Все действующие рецепты в порядке `RecipeManager.getRecipes`.
    fn recipe_jsons(&self) -> Vec<Value> {
        let set = self.survival.plugin_recipes.get();
        let keeps = |id: &str| set.as_ref().is_none_or(|s| s.keeps(id));
        let (list, cooking, campfire, stone) = self.survival.recipes.parts();
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for r in list.iter().filter(|r| keeps(r.id())) {
            seen.insert(r.id());
            out.push(match r {
                Recipe::Shaped {
                    id,
                    width,
                    cells,
                    result,
                    ..
                } => json!({
                    "id": id, "type": "shaped", "width": width,
                    "cells": cells.iter()
                        .map(|c| c.as_ref().map_or(Value::Null, |c| self.choice_json(c)))
                        .collect::<Vec<_>>(),
                    "result": self.result_line(*result),
                }),
                Recipe::Shapeless {
                    id,
                    ingredients,
                    result,
                } => json!({
                    "id": id, "type": "shapeless",
                    "ingredients": ingredients.iter().map(|c| self.choice_json(c))
                        .collect::<Vec<_>>(),
                    "result": self.result_line(*result),
                }),
                Recipe::DecoratedPot { id, result, .. } => json!({
                    "id": id, "type": "complex", "result": self.result_line(*result),
                }),
            });
        }
        for c in cooking.iter().filter(|c| keeps(&c.id)) {
            out.push(json!({
                "id": c.id, "type": COOK_TYPES[c.kind as usize],
                "input": self.choice_json(&c.ingredient),
                "result": self.result_line(c.result), "time": c.time, "xp": c.experience,
            }));
        }
        for c in campfire.iter().filter(|c| keeps(&c.id)) {
            out.push(json!({
                "id": c.id, "type": COOK_TYPES[3],
                "input": self.choice_json(&c.ingredient),
                "result": self.result_line(c.result), "time": c.time, "xp": c.experience,
            }));
        }
        for c in stone {
            if keeps(&c.id) {
                out.push(json!({
                    "id": c.id, "type": "stonecutting",
                    "input": self.choice_json(&c.ingredient),
                    "result": self.result_line(c.result),
                }));
            }
        }
        for r in self
            .survival
            .smithing
            .recipes
            .iter()
            .filter(|r| keeps(&r.id))
        {
            let mut v = json!({"id": r.id, "base": self.choice_json(&r.base), "copy": true});
            for (key, c) in [("template", &r.template), ("addition", &r.addition)] {
                if let Some(c) = c {
                    v[key] = self.choice_json(c);
                }
            }
            match r.kind {
                SmithingKind::Transform(item) => {
                    v["type"] = "smithing_transform".into();
                    v["result"] = self.result_line((item, 1)).into();
                }
                SmithingKind::Trim(pattern) => {
                    v["type"] = "smithing_trim".into();
                    v["pattern"] = chunkwake_protocol::components::trim_names(0, pattern)
                        .map_or(Value::Null, |(_, name)| name.into());
                }
            }
            out.push(v);
        }
        for e in &self.survival.recipe_book.entries {
            if e.special.is_some() && !seen.contains(e.id.as_str()) && keeps(&e.id) {
                seen.insert(&e.id);
                out.push(json!({
                    "id": e.id, "type": "complex", "result": self.result_line(e.result),
                }));
            }
        }
        // Раздел и группа — из книги рецептов.
        for v in &mut out {
            let entry: Option<&recipe_book::RecipeEntry> = v["id"]
                .as_str()
                .and_then(|id| self.survival.recipe_book.entry(id));
            if let Some(entry) = entry {
                v["category"] = entry.category.into();
            }
        }
        if let Some(set) = &set {
            out.extend(set.customs().map(|c| c.json.clone()));
        }
        out
    }

    /// `recipe <запрос>`: см. `Recipes.java`.
    pub(super) fn recipe_request(&self, line: &str) -> String {
        let (op, arg) = line.split_once(' ').unwrap_or((line, ""));
        let registry = &self.survival.plugin_recipes;
        let exists = |id: &str| {
            registry.get().is_some_and(|s| s.by_id(id).is_some())
                || self.recipe_jsons().iter().any(|v| v["id"] == id)
        };
        let yes = |b: bool| u8::from(b).to_string();
        match op {
            "all" => self
                .recipe_jsons()
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
            "get" => {
                if let Some(c) = registry.get().and_then(|s| s.by_id(arg).cloned()) {
                    return c.json.to_string();
                }
                self.recipe_jsons()
                    .iter()
                    .find(|v| v["id"] == arg)
                    .map_or_else(String::new, Value::to_string)
            }
            // `1` — добавлен, `d` — такой ключ уже есть, `0` — не разобран.
            "add" => {
                let Some(custom) = serde_json::from_str(arg)
                    .ok()
                    .and_then(|v| self.read_recipe(v))
                else {
                    return "0".into();
                };
                if exists(&custom.id) {
                    return "d".into();
                }
                registry.edit(|s| s.list.push(Some(Arc::new(custom))));
                "1".into()
            }
            "del" => {
                if !exists(arg) {
                    return "0".into();
                }
                registry.edit(|s| {
                    let slot = s
                        .list
                        .iter_mut()
                        .find(|c| c.as_ref().is_some_and(|c| c.id == arg));
                    match slot {
                        Some(slot) => *slot = None,
                        None => {
                            s.removed.insert(arg.to_owned());
                        }
                    }
                });
                "1".into()
            }
            "clear" | "reset" => {
                registry.edit(|s| {
                    s.list.iter_mut().for_each(|c| *c = None);
                    s.removed.clear();
                    s.all_removed = op == "clear";
                });
                "1".into()
            }
            // `PlayerList.reloadResources`: клиентам — новый набор камнереза.
            "sync" => {
                self.hub.send_global(self.stonecutter_recipes_packet());
                "1".into()
            }
            // Девять строк стопок → `id\nрезультат`.
            "craft" => {
                let grid: Vec<Slot> = arg
                    .split('\n')
                    .map(|l| crate::stack_nbt::from_line(l, |n| self.item_id(n)))
                    .collect();
                if grid.len() != 9 {
                    return String::new();
                }
                self.craft_with_id(&grid, 3, None)
                    .map_or_else(String::new, |(id, out)| {
                        format!("{id}\n{}", self.slot_line(Some(out)))
                    })
            }
            "has" => yes(exists(arg)),
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn any(items: &[i32]) -> Choice {
        Choice {
            items: items.iter().copied().collect(),
            exact: Vec::new(),
        }
    }

    fn st(item: i32) -> Slot {
        Some(Stack::new(item, 1))
    }

    #[test]
    fn shaped_recipe_fits_anywhere_and_mirrored() {
        // Узор 2×2 с пустым правым столбцом в 3 клетки шириной.
        let cells = vec![
            Some(any(&[1])),
            None,
            None,
            Some(any(&[1])),
            Some(any(&[2])),
            None,
        ];
        let (w, h, cells) = shrink(3, 2, cells).unwrap();
        assert_eq!((w, h), (2, 2));
        let mut grid = vec![None; 9];
        (grid[4], grid[7], grid[8]) = (st(1), st(1), st(2));
        assert!(shaped_matches(w, h, &cells, &grid, 3));
        let mut mirrored = vec![None; 9];
        (mirrored[1], mirrored[4], mirrored[3]) = (st(1), st(1), st(2));
        assert!(shaped_matches(w, h, &cells, &mirrored, 3));
        grid[0] = st(1);
        assert!(!shaped_matches(w, h, &cells, &grid, 3), "лишняя клетка");
        assert!(!shaped_matches(w, h, &cells, &[None; 9], 3));
    }

    #[test]
    fn shapeless_recipe_backtracks() {
        // Первый ингредиент подходит обеим стопкам, второй — только первой.
        let choices = [any(&[1, 2]), any(&[1])];
        let stacks = [Stack::new(1, 1), Stack::new(2, 1)];
        assert!(shapeless_matches(&choices, &stacks, &mut [false; 2]));
        let stacks = [Stack::new(2, 1), Stack::new(2, 1)];
        assert!(!shapeless_matches(&choices, &stacks, &mut [false; 2]));
    }

    #[test]
    fn exact_choice_ignores_count_but_not_data() {
        let want = Stack {
            damage: 3,
            ..Stack::new(5, 1)
        };
        let choice = Choice {
            items: HashSet::from([5]),
            exact: vec![want],
        };
        assert!(choice.test(&Stack { count: 40, ..want }));
        assert!(!choice.test(&Stack::new(5, 1)));
    }

    #[test]
    fn removed_recipe_keeps_the_numbers_of_others() {
        let custom = |id: &str| {
            Some(Arc::new(Custom {
                id: id.into(),
                kind: Kind::Shapeless(vec![any(&[1])]),
                result: st(2),
                json: Value::Null,
            }))
        };
        let registry = Registry::default();
        assert!(registry.get().is_none(), "нетронутый набор ничего не стоит");
        registry.edit(|s| s.list.extend([custom("a:x"), custom("a:y")]));
        registry.edit(|s| s.list[0] = None);
        let set = registry.get().unwrap();
        assert!(set.by_id("a:x").is_none());
        assert_eq!(set.list[1].as_ref().unwrap().id, "a:y");
        assert!(set.keeps("minecraft:stick"));
        registry.edit(|s| s.removed.insert("minecraft:stick".into()));
        assert!(!registry.get().unwrap().keeps("minecraft:stick"));
    }
}
