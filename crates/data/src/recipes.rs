//! Рецепты верстака (`crafting_shaped`, `crafting_shapeless`) из
//! `data/<ns>/recipe/*.json` и подбор рецепта по сетке.

use crate::DataError;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

/// Подходящие предметы (ID в реестре `item`).
pub type Ingredient = Arc<HashSet<i32>>;

#[derive(Clone, Debug)]
pub enum Recipe {
    Shaped {
        /// `minecraft:<имя файла>` — для `recipe_crafted`.
        id: String,
        width: usize,
        height: usize,
        cells: Vec<Option<Ingredient>>,
        result: (i32, i32),
    },
    Shapeless {
        id: String,
        ingredients: Vec<Ingredient>,
        result: (i32, i32),
    },
    /// `crafting_decorated_pot`: `back`, `left`, `right`, `front` крестиком.
    DecoratedPot {
        id: String,
        patterns: [Ingredient; 4],
        result: (i32, i32),
    },
}

impl Recipe {
    /// `Recipe.id()` в виде `minecraft:<имя файла>`.
    pub fn id(&self) -> &str {
        match self {
            Recipe::Shaped { id, .. }
            | Recipe::Shapeless { id, .. }
            | Recipe::DecoratedPot { id, .. } => id,
        }
    }
}

/// Рецепт печи: `kind` — индекс в `world::FURNACES` (плавка, доменная, копчение).
#[derive(Clone, Debug)]
pub struct Cooking {
    /// `minecraft:<имя файла>` — ключ рецепта для `getRecipesUsed`.
    pub id: String,
    pub kind: u8,
    pub ingredient: Ingredient,
    pub result: (i32, i32),
    pub time: i32,
    pub experience: f32,
}

/// Рецепт костра (`campfire_cooking`). Не вид печи: у печи свои слоты и топливо.
#[derive(Clone, Debug)]
pub struct CampfireCook {
    /// `minecraft:<имя файла>` — ключ рецепта для `CampfireRecipe`.
    pub id: String,
    pub ingredient: Ingredient,
    pub result: (i32, i32),
    pub time: i32,
    pub experience: f32,
}

/// Рецепт камнереза в порядке передачи клиенту.
#[derive(Clone, Debug)]
pub struct Stonecutting {
    /// `minecraft:<имя файла>`.
    pub id: String,
    pub ingredient: Ingredient,
    pub result: (i32, i32),
}

/// Рецепт кузнечного стола 26.3.
#[derive(Clone, Debug)]
pub struct Smithing {
    /// `minecraft:<имя файла>` — для `recipe_crafted`.
    pub id: String,
    pub template: Option<Ingredient>,
    pub base: Ingredient,
    pub addition: Option<Ingredient>,
    pub kind: SmithingKind,
}

#[derive(Clone, Copy, Debug)]
pub enum SmithingKind {
    Transform(i32),
    Trim(i32),
}

#[derive(Clone, Debug, Default)]
pub struct SmithingData {
    pub recipes: Vec<Smithing>,
    /// Item ID → network ID `trim_material` from `provides_trim_material`.
    pub materials: HashMap<i32, i32>,
}

/// Рецепты варочной стойки 26.3: (предмет, зелье, реагент) → (предмет, зелье).
#[derive(Clone, Debug, Default)]
pub struct BrewingData {
    pub recipes: HashMap<(i32, i32, i32), (i32, i32)>,
}

pub fn load_brewing(
    root: &Path,
    items: &HashMap<String, i32>,
    potions: &HashMap<String, i32>,
) -> Result<BrewingData, DataError> {
    let dir = root.join("data/minecraft/recipe/brewing");
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .map_err(|e| DataError::Io(format!("read {}: {e}", dir.display())))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    paths.sort();
    let mut out = BrewingData::default();
    for path in paths {
        let text = std::fs::read_to_string(&path)
            .map_err(|e| DataError::Io(format!("read {}: {e}", path.display())))?;
        let json: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| DataError::Format {
                file: path.display().to_string(),
                msg: e.to_string(),
            })?;
        let name = |path: &str| json.pointer(path).and_then(|v| v.as_str());
        let parsed = (|| {
            Some((
                (
                    *items.get(name("/input/item")?)?,
                    *potions.get(name("/input/potion_contents/potions")?)?,
                    *items.get(name("/reagent/item")?)?,
                ),
                (
                    *items.get(name("/output/id")?)?,
                    *potions.get(name("/output/components/minecraft:potion_contents/potion")?)?,
                ),
            ))
        })();
        let Some((key, result)) = parsed else {
            return Err(DataError::Format {
                file: path.display().to_string(),
                msg: "unknown item or potion in brewing recipe".into(),
            });
        };
        out.recipes.insert(key, result);
    }
    Ok(out)
}

impl SmithingData {
    pub fn find(
        &self,
        template: i32,
        base: i32,
        addition: i32,
        keep: impl Fn(&Smithing) -> bool,
    ) -> Option<&Smithing> {
        self.recipes.iter().find(|r| {
            r.template.as_ref().is_none_or(|i| i.contains(&template))
                && r.base.contains(&base)
                && r.addition.as_ref().is_none_or(|i| i.contains(&addition))
                && keep(r)
        })
    }
}

/// Все smithing-рецепты и материалы отделки из данных версии.
pub fn load_smithing(
    root: &Path,
    items: &HashMap<String, i32>,
    registries: &crate::registries::RegistryData,
) -> Result<SmithingData, DataError> {
    let mut tags = ItemTags {
        root,
        items,
        memo: HashMap::new(),
    };
    let dir = root.join("data/minecraft/recipe");
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .map_err(|e| DataError::Io(format!("read {}: {e}", dir.display())))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    paths.sort();
    let mut out = SmithingData::default();
    for path in paths {
        let text = std::fs::read_to_string(&path)
            .map_err(|e| DataError::Io(format!("read {}: {e}", path.display())))?;
        if !text.contains("minecraft:smithing_") {
            continue;
        }
        let json: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| DataError::Format {
                file: path.display().to_string(),
                msg: e.to_string(),
            })?;
        let kind = match json["type"].as_str() {
            Some("minecraft:smithing_transform") => {
                result(&json, items).map(|r| SmithingKind::Transform(r.0))
            }
            Some("minecraft:smithing_trim") => json["pattern"]
                .as_str()
                .and_then(|n| registries.network_id("trim_pattern", n).ok())
                .map(SmithingKind::Trim),
            _ => None,
        };
        let Some(kind) = kind else { continue };
        let Some(base) = tags.ingredient(&json["base"]) else {
            continue;
        };
        let template = json.get("template").and_then(|v| tags.ingredient(v));
        let addition = json.get("addition").and_then(|v| tags.ingredient(v));
        out.recipes.push(Smithing {
            id: format!(
                "minecraft:{}",
                path.file_stem().and_then(|s| s.to_str()).unwrap_or("")
            ),
            template,
            base,
            addition,
            kind,
        });
    }
    let dir = root.join("reports/minecraft/components/item");
    for (name, &id) in items {
        let file = dir.join(format!("{}.json", name.trim_start_matches("minecraft:")));
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        if !text.contains("minecraft:provides_trim_material") {
            continue;
        }
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        if let Some(material) = json
            .pointer("/components/minecraft:provides_trim_material")
            .and_then(|v| v.as_str())
            && let Ok(network_id) = registries.network_id("trim_material", material)
        {
            out.materials.insert(id, network_id);
        }
    }
    Ok(out)
}

#[derive(Clone, Debug)]
pub struct Recipes {
    list: Vec<Recipe>,
    cooking: Vec<Cooking>,
    /// Первый рецепт `(вид печи, предмет)` — тот же, что линейный `find`.
    cooking_at: HashMap<(u8, i32), usize>,
    campfire: Vec<CampfireCook>,
    /// Первый рецепт костра для предмета.
    campfire_at: HashMap<i32, usize>,
    stonecutting: Vec<Stonecutting>,
    stonecutting_at: HashMap<i32, Vec<usize>>,
}

fn stonecutting_at(list: &[Stonecutting]) -> HashMap<i32, Vec<usize>> {
    let mut at: HashMap<i32, Vec<usize>> = HashMap::new();
    for (i, recipe) in list.iter().enumerate() {
        for &item in recipe.ingredient.iter() {
            at.entry(item).or_default().push(i);
        }
    }
    at
}

fn cooking_at(cooking: &[Cooking]) -> HashMap<(u8, i32), usize> {
    let mut at = HashMap::new();
    for (i, c) in cooking.iter().enumerate() {
        for &item in c.ingredient.iter() {
            at.entry((c.kind, item)).or_insert(i);
        }
    }
    at
}

fn campfire_at(list: &[CampfireCook]) -> HashMap<i32, usize> {
    let mut at = HashMap::new();
    for (i, c) in list.iter().enumerate() {
        for &item in c.ingredient.iter() {
            at.entry(item).or_insert(i);
        }
    }
    at
}

impl Recipes {
    /// Сборка из готовых частей: индексы поиска строятся здесь же.
    pub fn from_parts(
        list: Vec<Recipe>,
        cooking: Vec<Cooking>,
        campfire: Vec<CampfireCook>,
        stonecutting: Vec<Stonecutting>,
    ) -> Self {
        Self {
            cooking_at: cooking_at(&cooking),
            campfire_at: campfire_at(&campfire),
            stonecutting_at: stonecutting_at(&stonecutting),
            list,
            cooking,
            campfire,
            stonecutting,
        }
    }

    /// Части для образа запуска.
    pub fn parts(&self) -> (&[Recipe], &[Cooking], &[CampfireCook], &[Stonecutting]) {
        (
            &self.list,
            &self.cooking,
            &self.campfire,
            &self.stonecutting,
        )
    }

    pub fn stonecutting(&self) -> &[Stonecutting] {
        &self.stonecutting
    }

    pub fn stonecutting_for(&self, item: i32) -> &[usize] {
        self.stonecutting_at.get(&item).map_or(&[], Vec::as_slice)
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Рецепт печи `kind` для предмета (первый подходящий, как `RecipeManager`).
    pub fn cooking(&self, kind: u8, item: i32) -> Option<&Cooking> {
        self.cooking_at
            .get(&(kind, item))
            .map(|&i| &self.cooking[i])
    }

    /// Индекс рецепта в списке — стабильный ключ для счётчиков печи.
    pub fn cooking_index(&self, kind: u8, item: i32) -> Option<usize> {
        self.cooking_at.get(&(kind, item)).copied()
    }

    /// Имя рецепта по индексу.
    pub fn cooking_id(&self, index: usize) -> Option<&str> {
        self.cooking.get(index).map(|c| c.id.as_str())
    }

    /// Рецепт по индексу (для `recipesUsed`).
    pub fn cooking_at(&self, index: usize) -> Option<&Cooking> {
        self.cooking.get(index)
    }

    /// Индекс по имени рецепта (загрузка `recipesUsed` из NBT).
    pub fn cooking_index_by_id(&self, id: &str) -> Option<usize> {
        self.cooking.iter().position(|c| c.id == id)
    }

    /// Рецепт костра для предмета (первый подходящий).
    pub fn campfire(&self, item: i32) -> Option<&CampfireCook> {
        self.campfire_at.get(&item).map(|&i| &self.campfire[i])
    }

    /// `(предмет, количество)` для квадратной сетки `size × size` (предметы по строкам).
    pub fn find(&self, grid: &[Option<i32>], size: usize) -> Option<(i32, i32)> {
        self.find_recipe(grid, size).map(|(_, result)| result)
    }

    /// Рецепт и `(результат, количество)` для сетки `size × size`.
    pub fn find_recipe(&self, grid: &[Option<i32>], size: usize) -> Option<(&Recipe, (i32, i32))> {
        self.find_recipe_where(grid, size, |_| true)
    }

    /// То же среди рецептов, чьё имя пропускает `keep` (плагин мог убрать часть).
    pub fn find_recipe_where(
        &self,
        grid: &[Option<i32>],
        size: usize,
        keep: impl Fn(&str) -> bool,
    ) -> Option<(&Recipe, (i32, i32))> {
        let filled: Vec<(usize, usize)> = (0..grid.len())
            .filter(|&i| grid[i].is_some())
            .map(|i| (i % size, i / size))
            .collect();
        if filled.is_empty() {
            return None;
        }
        let x0 = filled.iter().map(|p| p.0).min()?;
        let y0 = filled.iter().map(|p| p.1).min()?;
        let w = filled.iter().map(|p| p.0).max()? - x0 + 1;
        let h = filled.iter().map(|p| p.1).max()? - y0 + 1;
        let at = |x: usize, y: usize| grid[(y0 + y) * size + x0 + x];
        let matches = |r: &Recipe| match r {
            Recipe::Shaped {
                width,
                height,
                cells,
                ..
            } if *width == w && *height == h => {
                let fits = |mirror: bool| {
                    (0..h).all(|y| {
                        (0..w).all(|x| {
                            let cell = &cells[y * w + if mirror { w - 1 - x } else { x }];
                            match (cell, at(x, y)) {
                                (None, None) => true,
                                (Some(ing), Some(item)) => ing.contains(&item),
                                _ => false,
                            }
                        })
                    })
                };
                fits(false) || fits(true)
            }
            Recipe::Shapeless { ingredients, .. } if ingredients.len() == filled.len() => {
                let items: Vec<i32> = grid.iter().flatten().copied().collect();
                matches_all(ingredients, &items, &mut vec![false; items.len()])
            }
            // `DecoratedPotRecipe.matches`: сетка 3×3, ровно 4 ингредиента
            // крестиком. После обрезки до рамки это даёт w = h = 3.
            Recipe::DecoratedPot { patterns, .. } if w == 3 && h == 3 && filled.len() == 4 => {
                let sides = [(1, 0, 0), (0, 1, 1), (2, 1, 2), (1, 2, 3)];
                sides
                    .iter()
                    .all(|&(x, y, i)| at(x, y).is_some_and(|item| patterns[i].contains(&item)))
            }
            _ => false,
        };
        let found = self.list.iter().find(|r| matches(r) && keep(r.id()))?;
        let (Recipe::Shaped { result, .. }
        | Recipe::Shapeless { result, .. }
        | Recipe::DecoratedPot { result, .. }) = found;
        Some((found, *result))
    }
}

/// Каждому ингредиенту — свой предмет (перебор с возвратом, ингредиентов ≤ 9).
fn matches_all(ings: &[Ingredient], items: &[i32], used: &mut [bool]) -> bool {
    let Some((first, rest)) = ings.split_first() else {
        return true;
    };
    for (i, item) in items.iter().enumerate() {
        if !used[i] && first.contains(item) {
            used[i] = true;
            if matches_all(rest, items, used) {
                return true;
            }
            used[i] = false;
        }
    }
    false
}

/// Теги предметов `data/<ns>/tags/item/<path>.json` (с вложенными).
struct ItemTags<'a> {
    root: &'a Path,
    items: &'a HashMap<String, i32>,
    memo: HashMap<String, Ingredient>,
}

impl ItemTags<'_> {
    fn ingredient(&mut self, v: &serde_json::Value) -> Option<Ingredient> {
        let key = v.to_string();
        if let Some(i) = self.memo.get(&key) {
            return Some(i.clone());
        }
        let mut set = HashSet::new();
        match v {
            serde_json::Value::String(s) => self.add(s, &mut set, 0),
            serde_json::Value::Array(a) => {
                for e in a.iter().filter_map(|e| e.as_str()) {
                    self.add(e, &mut set, 0);
                }
            }
            _ => return None,
        }
        let ing = Arc::new(set);
        self.memo.insert(key, ing.clone());
        (!ing.is_empty()).then_some(ing)
    }

    fn add(&self, entry: &str, out: &mut HashSet<i32>, depth: u32) {
        let Some(tag) = entry.strip_prefix('#') else {
            if let Some(&id) = self.items.get(&with_namespace(entry)) {
                out.insert(id);
            }
            return;
        };
        if depth > 32 {
            return;
        }
        let tag = with_namespace(tag);
        let (ns, path) = tag.split_once(':').unwrap_or(("minecraft", &tag));
        let file = self.root.join(format!("data/{ns}/tags/item/{path}.json"));
        let Ok(json) = crate::world::read_json(&file) else {
            return;
        };
        for v in json["values"].as_array().into_iter().flatten() {
            let id = v.as_str().or_else(|| v["id"].as_str()).unwrap_or("");
            if !id.is_empty() {
                self.add(id, out, depth + 1);
            }
        }
    }
}

fn with_namespace(id: &str) -> String {
    if id.contains(':') {
        id.to_owned()
    } else {
        format!("minecraft:{id}")
    }
}

fn result(json: &serde_json::Value, items: &HashMap<String, i32>) -> Option<(i32, i32)> {
    let r = &json["result"];
    let id = *items.get(&with_namespace(r["id"].as_str()?))?;
    Some((id, r["count"].as_i64().unwrap_or(1) as i32))
}

fn parse(json: &serde_json::Value, tags: &mut ItemTags, id: &str) -> Option<Recipe> {
    match json["type"].as_str()? {
        "minecraft:crafting_shaped" => {
            let pattern: Vec<&str> = json["pattern"]
                .as_array()?
                .iter()
                .filter_map(|l| l.as_str())
                .collect();
            let height = pattern.len();
            let width = pattern.iter().map(|l| l.chars().count()).max()?;
            let mut cells = Vec::with_capacity(width * height);
            for line in &pattern {
                let chars: Vec<char> = line.chars().collect();
                for x in 0..width {
                    cells.push(match chars.get(x) {
                        None | Some(' ') => None,
                        Some(c) => Some(tags.ingredient(&json["key"][c.to_string()])?),
                    });
                }
            }
            Some(Recipe::Shaped {
                id: id.to_owned(),
                width,
                height,
                cells,
                result: result(json, tags.items)?,
            })
        }
        "minecraft:crafting_shapeless" => Some(Recipe::Shapeless {
            id: id.to_owned(),
            ingredients: json["ingredients"]
                .as_array()?
                .iter()
                .map(|v| tags.ingredient(v))
                .collect::<Option<_>>()?,
            result: result(json, tags.items)?,
        }),
        "minecraft:crafting_decorated_pot" => Some(Recipe::DecoratedPot {
            id: id.to_owned(),
            patterns: [
                tags.ingredient(&json["back"])?,
                tags.ingredient(&json["left"])?,
                tags.ingredient(&json["right"])?,
                tags.ingredient(&json["front"])?,
            ],
            result: result(json, tags.items)?,
        }),
        _ => None,
    }
}

/// Все рецепты верстака из `data/minecraft/recipe`; остальные типы пропускаются.
pub fn load_recipes(root: &Path, items: &HashMap<String, i32>) -> Result<Recipes, DataError> {
    let dir = root.join("data/minecraft/recipe");
    let entries = std::fs::read_dir(&dir)
        .map_err(|e| DataError::Io(format!("read {}: {e}", dir.display())))?;
    let mut paths: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    paths.sort();
    let mut tags = ItemTags {
        root,
        items,
        memo: HashMap::new(),
    };
    let mut list = Vec::new();
    let mut cooking_list = Vec::new();
    let mut campfire_list = Vec::new();
    let mut stonecutting_list = Vec::new();
    for path in paths {
        let text = std::fs::read_to_string(&path)
            .map_err(|e| DataError::Io(format!("read {}: {e}", path.display())))?;
        let crafting = text.contains("\"minecraft:crafting_sha")
            || text.contains("\"minecraft:crafting_decorated_pot\"");
        let cooking = ["smelting", "blasting", "smoking"]
            .iter()
            .position(|t| text.contains(&format!("\"minecraft:{t}\"")));
        let campfire = text.contains("\"minecraft:campfire_cooking\"");
        let stonecutting = text.contains("\"minecraft:stonecutting\"");
        if !crafting && cooking.is_none() && !campfire && !stonecutting {
            continue;
        }
        let json: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| DataError::Format {
                file: path.display().to_string(),
                msg: e.to_string(),
            })?;
        let recipe_id = format!(
            "minecraft:{}",
            path.file_stem().and_then(|s| s.to_str()).unwrap_or("")
        );
        if crafting {
            list.extend(parse(&json, &mut tags, &recipe_id));
        } else if let Some(kind) = cooking
            && json["type"]
                .as_str()
                .is_some_and(|t| t.ends_with(["smelting", "blasting", "smoking"][kind]))
            && let (Some(ingredient), Some(result)) =
                (tags.ingredient(&json["ingredient"]), result(&json, items))
        {
            cooking_list.push(Cooking {
                id: recipe_id,
                kind: kind as u8,
                ingredient,
                result,
                time: json["cookingtime"].as_i64().unwrap_or(200) as i32,
                experience: json["experience"].as_f64().unwrap_or(0.0) as f32,
            });
        } else if campfire
            && json["type"]
                .as_str()
                .is_some_and(|t| t.ends_with("campfire_cooking"))
            && let (Some(ingredient), Some(result)) =
                (tags.ingredient(&json["ingredient"]), result(&json, items))
        {
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("campfire");
            campfire_list.push(CampfireCook {
                id: format!("minecraft:{stem}"),
                ingredient,
                result,
                time: json["cookingtime"].as_i64().unwrap_or(600) as i32,
                experience: json["experience"].as_f64().unwrap_or(0.0) as f32,
            });
        } else if stonecutting
            && json["type"] == "minecraft:stonecutting"
            && let (Some(ingredient), Some(result)) =
                (tags.ingredient(&json["ingredient"]), result(&json, items))
        {
            stonecutting_list.push(Stonecutting {
                id: recipe_id,
                ingredient,
                result,
            });
        }
    }
    Ok(Recipes {
        cooking_at: cooking_at(&cooking_list),
        campfire_at: campfire_at(&campfire_list),
        stonecutting_at: stonecutting_at(&stonecutting_list),
        list,
        cooking: cooking_list,
        campfire: campfire_list,
        stonecutting: stonecutting_list,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smithing_loads_transform_trim_and_material_component() {
        let root = std::env::temp_dir().join(format!("chunkwake-smithing-{}", std::process::id()));
        let recipes = root.join("data/minecraft/recipe");
        let reports = root.join("reports/minecraft/components/item");
        std::fs::create_dir_all(&recipes).unwrap();
        std::fs::create_dir_all(&reports).unwrap();
        std::fs::write(recipes.join("upgrade.json"), r##"{"type":"minecraft:smithing_transform","template":"minecraft:template","base":"minecraft:base","addition":"minecraft:gold","result":{"id":"minecraft:upgraded"}}"##).unwrap();
        std::fs::write(recipes.join("trim.json"), r##"{"type":"minecraft:smithing_trim","template":"minecraft:trim_template","base":"minecraft:upgraded","addition":"minecraft:gold","pattern":"minecraft:coast"}"##).unwrap();
        std::fs::write(
            reports.join("gold.json"),
            r#"{"components":{"minecraft:provides_trim_material":"minecraft:gold"}}"#,
        )
        .unwrap();
        let items = HashMap::from([
            ("minecraft:template".into(), 1),
            ("minecraft:base".into(), 2),
            ("minecraft:gold".into(), 3),
            ("minecraft:upgraded".into(), 4),
            ("minecraft:trim_template".into(), 5),
        ]);
        let registries = crate::registries::RegistryData {
            synchronized: vec![
                crate::registries::Registry {
                    name: "trim_pattern".into(),
                    entries: vec!["minecraft:coast".into()],
                },
                crate::registries::Registry {
                    name: "trim_material".into(),
                    entries: vec!["minecraft:gold".into()],
                },
            ],
            tags: Vec::new(),
        };
        let data = load_smithing(&root, &items, &registries).unwrap();
        assert_eq!(data.recipes.len(), 2);
        assert_eq!(data.materials.get(&3), Some(&0));
        let transform = data.find(1, 2, 3, |_| true).unwrap();
        assert!(matches!(transform.kind, SmithingKind::Transform(4)));
        assert_eq!(transform.id, "minecraft:upgrade");
        let trim = data.find(5, 4, 3, |_| true).unwrap();
        assert!(matches!(trim.kind, SmithingKind::Trim(0)));
        assert_eq!(trim.id, "minecraft:trim");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn stonecutting_loads_tag_ingredients_and_counts() {
        let root =
            std::env::temp_dir().join(format!("chunkwake-stonecutting-{}", std::process::id()));
        let recipes = root.join("data/minecraft/recipe");
        let tags = root.join("data/minecraft/tags/item");
        std::fs::create_dir_all(&recipes).unwrap();
        std::fs::create_dir_all(&tags).unwrap();
        std::fs::write(
            tags.join("stones.json"),
            r#"{"values":["minecraft:stone","minecraft:granite"]}"#,
        )
        .unwrap();
        std::fs::write(recipes.join("a.json"), r##"{"type":"minecraft:stonecutting","ingredient":"#minecraft:stones","result":{"id":"minecraft:slab","count":2}}"##).unwrap();
        std::fs::write(recipes.join("b.json"), r#"{"type":"minecraft:stonecutting","ingredient":"minecraft:stone","result":{"id":"minecraft:stairs","count":1}}"#).unwrap();
        let items = HashMap::from([
            ("minecraft:stone".to_owned(), 1),
            ("minecraft:granite".to_owned(), 2),
            ("minecraft:slab".to_owned(), 3),
            ("minecraft:stairs".to_owned(), 4),
        ]);
        let loaded = load_recipes(&root, &items).unwrap();
        assert_eq!(loaded.stonecutting().len(), 2);
        assert_eq!(loaded.stonecutting_for(1), &[0, 1]);
        assert_eq!(loaded.stonecutting_for(2), &[0]);
        assert_eq!(loaded.stonecutting()[0].result, (3, 2));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn shaped_shapeless_and_mirror() {
        let items: HashMap<String, i32> = [
            ("minecraft:planks", 1),
            ("minecraft:stick", 2),
            ("minecraft:log", 3),
            ("minecraft:axe", 4),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        let mut tags = ItemTags {
            root: Path::new("."),
            items: &items,
            memo: HashMap::new(),
        };
        let stick = serde_json::json!({"type": "minecraft:crafting_shaped", "key": {"#": "minecraft:planks"},
            "pattern": ["#", "#"], "result": {"id": "minecraft:stick", "count": 4}});
        let axe = serde_json::json!({"type": "minecraft:crafting_shaped",
            "key": {"#": "minecraft:planks", "|": "minecraft:stick"},
            "pattern": ["##", "#|", " |"], "result": {"id": "minecraft:axe"}});
        let planks = serde_json::json!({"type": "minecraft:crafting_shapeless", "ingredients": ["minecraft:log"],
            "result": {"id": "minecraft:planks", "count": 4}});
        let list: Vec<Recipe> = [stick, axe, planks]
            .iter()
            .filter_map(|j| parse(j, &mut tags, "minecraft:test"))
            .collect();
        assert_eq!(list[0].id(), "minecraft:test");
        assert_eq!(list[2].id(), "minecraft:test");
        let cooking = Vec::new();
        let campfire = Vec::new();
        let r = Recipes::from_parts(list, cooking, campfire, Vec::new());
        assert_eq!(r.len(), 3);
        // Палки в любом месте сетки 2×2.
        assert_eq!(r.find(&[None, Some(1), None, Some(1)], 2), Some((2, 4)));
        assert_eq!(r.find(&[None, None, None, Some(3)], 2), Some((1, 4)));
        // Топор и его зеркало на верстаке.
        let p = Some(1);
        let s = Some(2);
        assert_eq!(
            r.find(&[p, p, None, p, s, None, None, s, None], 3),
            Some((4, 1))
        );
        assert_eq!(
            r.find(&[p, p, None, s, p, None, s, None, None], 3),
            Some((4, 1))
        );
        assert_eq!(
            r.find(&[p, s, None, None, None, None, None, None, None], 3),
            None
        );
        let (recipe, result) = r.find_recipe(&[None, Some(1), None, Some(1)], 2).unwrap();
        assert_eq!(result, (2, 4));
        assert_eq!(recipe.id(), "minecraft:test");
    }

    #[test]
    fn decorated_pot_needs_four_ingredients_in_a_cross() {
        let items: HashMap<String, i32> = [
            ("minecraft:sherd", 1),
            ("minecraft:pot", 2),
            ("minecraft:stone", 3),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        let mut tags = ItemTags {
            root: Path::new("."),
            items: &items,
            memo: HashMap::new(),
        };
        let json = serde_json::json!({
            "type": "minecraft:crafting_decorated_pot",
            "back": "minecraft:sherd",
            "left": "minecraft:sherd",
            "right": "minecraft:sherd",
            "front": "minecraft:sherd",
            "result": {"id": "minecraft:pot"}
        });
        let recipe = parse(&json, &mut tags, "minecraft:decorated_pot").unwrap();
        assert!(matches!(recipe, Recipe::DecoratedPot { .. }));
        let r = Recipes::from_parts(vec![recipe], Vec::new(), Vec::new(), Vec::new());
        let cross = [
            None,
            Some(1),
            None,
            Some(1),
            None,
            Some(1),
            None,
            Some(1),
            None,
        ];
        let (recipe, result) = r.find_recipe(&cross, 3).unwrap();
        assert_eq!(recipe.id(), "minecraft:decorated_pot");
        assert_eq!(result, (2, 1));
        // Четыре ингредиента подряд, а не крестиком, не подходят.
        let row = [
            Some(1),
            Some(1),
            Some(1),
            Some(1),
            None,
            None,
            None,
            None,
            None,
        ];
        assert!(r.find_recipe(&row, 3).is_none());
    }

    #[test]
    fn cooking_index_keeps_the_first_recipe() {
        let set = |id| Arc::new(HashSet::from([id]));
        let cook = |kind, item, result| Cooking {
            id: format!("minecraft:test_{kind}_{item}_{result}"),
            kind,
            ingredient: set(item),
            result: (result, 1),
            time: 200,
            experience: 0.0,
        };
        let cooking = vec![cook(0, 5, 10), cook(0, 5, 11), cook(1, 5, 12)];
        let campfire = vec![
            CampfireCook {
                id: "minecraft:cooked_beef_from_campfire_cooking".into(),
                ingredient: set(7),
                result: (8, 1),
                time: 600,
                experience: 0.35,
            },
            CampfireCook {
                id: "minecraft:second".into(),
                ingredient: set(7),
                result: (9, 1),
                time: 100,
                experience: 0.0,
            },
        ];
        let r = Recipes::from_parts(Vec::new(), cooking, campfire, Vec::new());
        assert_eq!(r.cooking(0, 5).unwrap().result.0, 10);
        assert_eq!(r.cooking(0, 5).unwrap().id, "minecraft:test_0_5_10");
        assert_eq!(r.cooking_index(0, 5), Some(0));
        assert_eq!(r.cooking_index_by_id("minecraft:test_1_5_12"), Some(2));
        assert_eq!(r.cooking_id(0), Some("minecraft:test_0_5_10"));
        assert_eq!(r.cooking(1, 5).unwrap().result.0, 12);
        assert!(r.cooking(0, 6).is_none());
        assert_eq!(r.campfire(7).unwrap().result.0, 8);
        assert_eq!(r.campfire(7).unwrap().time, 600);
        assert!(r.campfire(5).is_none());
    }
}
