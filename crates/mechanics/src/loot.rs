//! Дроп блоков по ванильным таблицам лута (`LootTable.getRandomItems`):
//! пулы, записи (`item`, `alternatives`, `group`, `sequence`), условия
//! (Шёлковое касание и ножницы, `table_bonus`, `match_block`, случайный шанс)
//! и функции (`set_count`, `apply_bonus` с Удачей, `limit_count`).
//! Для сущностей: вложенные таблицы (`loot_table`), `killed_by_player`,
//! свойства моба (`entity_properties`), Добыча (`enchanted_count_increase`)
//! и переплавка огнём (`furnace_smelt`).
//! Чего не понимаем (`dynamic`, теги, копирование компонентов) — пропускаем.

use chunkwake_data::world::BlockLoot;
use rand::Rng;
use serde_json::Value;

/// Что ломали и чем.
pub struct Ctx<'a> {
    /// Свойство сломанного блока (`age`, `type` и т. п.).
    pub prop: &'a dyn Fn(&str) -> Option<String>,
    /// Имя лут-таблицы (`minecraft:blocks/wheat` и т. п.).
    pub table: &'a str,
    /// ID блока (`match_block`), не имя таблицы.
    pub block: &'a str,
    /// Имя предмета в руке.
    pub tool: Option<&'a str>,
    /// Уровень чар инструмента.
    pub level: &'a dyn Fn(&str) -> i32,
    /// Свойства убитой сущности (`color`, `sheared`, `on_fire`); `None` — ломают блок.
    pub entity: Option<&'a Props<'a>>,
    pub killed_by_player: bool,
    /// Результат переплавки предмета (`furnace_smelt`).
    pub smelt: &'a dyn Fn(&str) -> Option<String>,
    /// Предмет в руке входит в тег (`minecraft:cluster_max_harvestables`).
    pub tagged: &'a dyn Fn(&str) -> bool,
    /// `location_check`: место добычи против условия; без места — `false`.
    pub location: &'a dyn Fn(&Value) -> bool,
}

/// Свойство сущности по ключу.
pub type Props<'a> = dyn Fn(&str) -> Option<String> + 'a;

/// `ExplorationMapFunction`: куда искать структуру и какой значок ставить.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExplorationMapSpec {
    pub destination: String,
    pub decoration: String,
    pub zoom: u8,
    pub search_radius: i32,
    pub skip_existing: bool,
}

/// Выпавший предмет: имя, количество, износ, компоненты и
/// (для `exploration_map`) параметры карты.
///
/// `damage` и `extra` заполняет только необязательный вызов неизвестной
/// функции. Без него оба нули, как у дропа блока и моба.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LootDrop {
    pub name: String,
    pub count: i32,
    pub damage: i32,
    pub extra: u32,
    pub exploration: Option<ExplorationMapSpec>,
}

/// Предметы из таблицы блока `block`.
///
/// Неизвестная функция (`set_damage`, чары, имя) оставляет стопку как есть.
pub fn roll(loot: &BlockLoot, c: &Ctx, rng: &mut impl Rng) -> Vec<LootDrop> {
    roll_with(loot, c, rng, &mut |_, name, count, damage, extra| {
        (name.to_owned(), count, damage, extra)
    })
}

/// Как [`roll`], но неизвестную функцию считает `item`.
///
/// Возвращает имя, количество, износ и компоненты. Количество 0 убирает стопку.
/// Смерть моба этот вызов не задаёт. Поломка блока задаёт его из `block_loot`.
#[allow(clippy::type_complexity)]
pub fn roll_with(
    loot: &BlockLoot,
    c: &Ctx,
    rng: &mut impl Rng,
    item: &mut dyn FnMut(&Value, &str, i32, i32, u32) -> (String, i32, i32, u32),
) -> Vec<LootDrop> {
    let mut out = Vec::new();
    roll_table(loot, c, c.table, rng, &mut out, 0, item);
    out
}

#[allow(clippy::type_complexity)]
fn roll_table(
    loot: &BlockLoot,
    c: &Ctx,
    name: &str,
    rng: &mut impl Rng,
    out: &mut Vec<LootDrop>,
    depth: u8,
    item: &mut dyn FnMut(&Value, &str, i32, i32, u32) -> (String, i32, i32, u32),
) {
    if let Some(table) = loot.table(name) {
        roll_pools(loot, c, table, rng, out, depth, item);
    }
}

#[allow(clippy::type_complexity)]
fn roll_pools(
    loot: &BlockLoot,
    c: &Ctx,
    table: &Value,
    rng: &mut impl Rng,
    out: &mut Vec<LootDrop>,
    depth: u8,
    item: &mut dyn FnMut(&Value, &str, i32, i32, u32) -> (String, i32, i32, u32),
) {
    let e = Eval { loot, c };
    for pool in list(table.get("pools")) {
        if !e.conditions(pool, rng) {
            continue;
        }
        let rolls = pool.get("rolls").map_or(1, |r| e.int(r, rng));
        for _ in 0..rolls {
            // Все подходящие записи, затем одна по весу.
            let mut chosen = Vec::new();
            for entry in list(pool.get("entries")) {
                e.expand(entry, rng, &mut chosen);
            }
            let total: i64 = chosen.iter().map(|x| weight(x)).sum();
            if total <= 0 {
                continue;
            }
            let mut pick = rng.gen_range(0..total);
            let Some(leaf) = chosen.into_iter().find(|x| {
                pick -= weight(x);
                pick < 0
            }) else {
                continue;
            };
            // Вложенная таблица — именем (шерсть овцы по цвету) или прямо в
            // записи. Функции записи, пула и таблицы касаются и её стопок.
            let mut drops = Vec::new();
            if kind(leaf) == "minecraft:loot_table" {
                match leaf.get("value") {
                    _ if depth >= 4 => {}
                    Some(Value::String(sub)) => {
                        roll_table(loot, c, sub, rng, &mut drops, depth + 1, item);
                    }
                    Some(sub) => roll_pools(loot, c, sub, rng, &mut drops, depth + 1, item),
                    None => {}
                }
            } else if let Some(name) = leaf.get("name").and_then(Value::as_str) {
                drops.push(LootDrop {
                    name: name.to_owned(),
                    count: 1,
                    damage: 0,
                    extra: 0,
                    exploration: None,
                });
            }
            for mut drop in drops {
                for f in list(leaf.get("modifier"))
                    .chain(list(pool.get("modifier")))
                    .chain(list(table.get("modifier")))
                {
                    (drop.count, drop.damage, drop.extra) = e.function(
                        f,
                        drop.count,
                        &mut drop.name,
                        &mut drop.exploration,
                        drop.damage,
                        drop.extra,
                        rng,
                        item,
                    );
                }
                if drop.count > 0 {
                    out.push(drop);
                }
            }
        }
    }
}

/// Значение или список значений как итератор.
fn list(v: Option<&Value>) -> impl Iterator<Item = &Value> {
    let (one, many) = match v {
        Some(Value::Array(a)) => (None, a.as_slice()),
        Some(v) => (Some(v), &[][..]),
        None => (None, &[][..]),
    };
    one.into_iter().chain(many)
}

fn weight(entry: &Value) -> i64 {
    entry.get("weight").and_then(Value::as_i64).unwrap_or(1)
}

fn kind(v: &Value) -> &str {
    v.get("type").and_then(Value::as_str).unwrap_or("")
}

struct Eval<'a> {
    loot: &'a BlockLoot,
    c: &'a Ctx<'a>,
}

impl Eval<'_> {
    /// Раскрывает запись в листья-предметы; `false` — условия записи не выполнены
    /// (для `alternatives` и `sequence`).
    fn expand<'v>(&self, e: &'v Value, rng: &mut impl Rng, out: &mut Vec<&'v Value>) -> bool {
        if !self.conditions(e, rng) {
            return false;
        }
        let children = || list(e.get("children"));
        match kind(e) {
            // Пустая запись занимает свой вес: выпала — в броске ничего нет.
            "minecraft:item" | "minecraft:loot_table" | "minecraft:empty" => out.push(e),
            "minecraft:alternatives" => {
                for ch in children() {
                    if self.expand(ch, rng, out) {
                        break;
                    }
                }
            }
            "minecraft:group" => {
                for ch in children() {
                    self.expand(ch, rng, out);
                }
            }
            "minecraft:sequence" => {
                for ch in children() {
                    if !self.expand(ch, rng, out) {
                        break;
                    }
                }
            }
            _ => return false,
        }
        true
    }

    /// Все условия `condition` объекта.
    fn conditions(&self, v: &Value, rng: &mut impl Rng) -> bool {
        list(v.get("condition")).all(|c| self.condition(c, rng))
    }

    fn condition(&self, c: &Value, rng: &mut impl Rng) -> bool {
        if let Value::String(id) = c {
            return self
                .loot
                .predicates
                .get(id)
                .is_some_and(|p| self.condition(p, rng));
        }
        if let Value::Array(a) = c {
            return a.iter().all(|c| self.condition(c, rng));
        }
        let terms = || list(c.get("terms"));
        match kind(c) {
            "minecraft:survives_explosion" => true,
            "minecraft:inverted" => c.get("term").is_some_and(|t| !self.condition(t, rng)),
            "minecraft:any_of" => terms().any(|t| self.condition(t, rng)),
            "minecraft:all_of" => terms().all(|t| self.condition(t, rng)),
            "minecraft:random_chance" => {
                let p = c.get("chance").map_or(0.0, |v| self.number(v, rng));
                rng.r#gen::<f64>() < p
            }
            // Редкий дроп мобов: без чар — `unenchanted_chance`, с чарами —
            // `enchanted_chance` от уровня (`LevelBasedValue`: число или `linear`).
            "minecraft:random_chance_with_enchanted_bonus" => {
                let lvl = self.enchant(c.get("enchantment"));
                let p = if lvl > 0 {
                    match c.get("enchanted_chance") {
                        Some(Value::Object(o)) => {
                            let at = |k: &str| o.get(k).and_then(Value::as_f64).unwrap_or(0.0);
                            at("base") + at("per_level_above_first") * f64::from(lvl - 1)
                        }
                        Some(v) => v.as_f64().unwrap_or(0.0),
                        None => 0.0,
                    }
                } else {
                    c.get("unenchanted_chance")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0)
                };
                rng.r#gen::<f64>() < p
            }
            "minecraft:table_bonus" => {
                let chances: Vec<f64> = list(c.get("chances")).filter_map(Value::as_f64).collect();
                let lvl = self.enchant(c.get("enchantment")) as usize;
                chances
                    .get(lvl.min(chances.len().saturating_sub(1)))
                    .is_some_and(|&p| rng.r#gen::<f64>() < p)
            }
            "minecraft:match_block" => {
                let names: Vec<&str> = list(c.get("blocks")).filter_map(Value::as_str).collect();
                (names.is_empty() || names.contains(&self.c.block))
                    && c.get("state")
                        .and_then(Value::as_object)
                        .is_none_or(|state| {
                            state.iter().all(|(k, want)| {
                                let have = (self.c.prop)(k);
                                match (want, have) {
                                    (Value::String(w), Some(h)) => *w == h,
                                    (Value::Object(r), Some(h)) => {
                                        let n: i64 = h.parse().unwrap_or(i64::MIN);
                                        let ok = |key, f: fn(i64, i64) -> bool| {
                                            r.get(key)
                                                .and_then(Value::as_i64)
                                                .is_none_or(|b| f(n, b))
                                        };
                                        ok("min", |n, b| n >= b) && ok("max", |n, b| n <= b)
                                    }
                                    _ => false,
                                }
                            })
                        })
            }
            "minecraft:match_tool" => self.tool_matches(c.get("predicate")),
            "minecraft:killed_by_player" => self.c.killed_by_player,
            "minecraft:location_check" => (self.c.location)(c),
            "minecraft:entity_properties" => {
                let Some(p) = c.get("predicate").and_then(Value::as_object) else {
                    return false;
                };
                // Ломает игрок: пустой предикат.
                let Some(this) = self.c.entity else {
                    return p.is_empty();
                };
                let target = c.get("entity").and_then(Value::as_str).unwrap_or("this");
                p.iter().all(|(k, v)| match (target, k.as_str()) {
                    ("this", "minecraft:flags") => v.as_object().is_some_and(|f| {
                        f.iter().all(|(flag, want)| {
                            let have = match flag.as_str() {
                                "is_on_fire" => this("on_fire"),
                                _ => None,
                            };
                            want.as_bool() == Some(have.as_deref() == Some("true"))
                        })
                    }),
                    ("this", "minecraft:components") => v.as_object().is_some_and(|m| {
                        m.iter().all(|(comp, want)| {
                            let have = match comp.as_str() {
                                "minecraft:sheep/color" => this("color"),
                                _ => None,
                            };
                            want.as_str().is_some_and(|w| have.as_deref() == Some(w))
                        })
                    }),
                    ("this", "minecraft:type_specific/sheep") => {
                        v.get("sheared").and_then(Value::as_bool).is_none_or(|w| {
                            this("sheared").as_deref() == Some(if w { "true" } else { "false" })
                        })
                    }
                    // `RaiderPredicate`: оба поля без значения — `false`.
                    ("this", "minecraft:type_specific/raider") => {
                        let is = |key: &str, prop: &str| {
                            let want = v.get(key).and_then(Value::as_bool).unwrap_or(false);
                            this(prop).as_deref() == Some(if want { "true" } else { "false" })
                        };
                        is("is_captain", "captain") && is("has_raid", "raid")
                    }
                    // Слизень: размер (`size` — число или `{min, max}`).
                    ("this", "minecraft:type_specific/cube_mob") => {
                        let have: Option<i64> = this("size").and_then(|s| s.parse().ok());
                        match v.get("size") {
                            None => true,
                            Some(Value::Object(r)) => have.is_some_and(|n| {
                                r.get("min").and_then(Value::as_i64).is_none_or(|b| n >= b)
                                    && r.get("max").and_then(Value::as_i64).is_none_or(|b| n <= b)
                            }),
                            Some(w) => w.as_i64().is_some_and(|w| have == Some(w)),
                        }
                    }
                    (_, "minecraft:equipment") => v
                        .get("mainhand")
                        .is_some_and(|h| self.tool_matches(Some(h))),
                    _ => false,
                })
            }
            "minecraft:damage_source_properties" => self.damage_matches(c.get("predicate")),
            _ => false,
        }
    }

    /// `DamageSourcePredicate`: кто ударил, чем и какой это урон.
    fn damage_matches(&self, p: Option<&Value>) -> bool {
        let (Some(p), Some(this)) = (p.and_then(Value::as_object), self.c.entity) else {
            return false;
        };
        let is = |key: String, want: &Value| {
            let have = this(&key);
            have.is_some() && have.as_deref() == want.as_str()
        };
        let entity = |who: &str, want: &Value| {
            want.as_object().is_some_and(|fields| {
                fields.iter().all(|(field, want)| match field.as_str() {
                    "minecraft:entity_type" => list(Some(want)).any(|w| is(who.into(), w)),
                    "minecraft:components" => want
                        .as_object()
                        .is_some_and(|m| m.iter().all(|(k, w)| is(format!("{who}:{k}"), w))),
                    _ => false,
                })
            })
        };
        p.iter().all(|(field, want)| match field.as_str() {
            "source_entity" => entity("source", want),
            "direct_entity" => entity("direct", want),
            "tags" => list(Some(want)).all(|t| {
                let id = t.get("id").and_then(Value::as_str).unwrap_or("");
                let have = this(&format!("damage:{}", id.trim_start_matches('#')));
                let expected = t.get("expected").and_then(Value::as_bool).unwrap_or(true);
                have.is_some_and(|h| (h == "true") == expected)
            }),
            _ => false,
        })
    }

    /// Предикат предмета: `items` (имена и `#теги`) и чары с минимальным уровнем.
    fn tool_matches(&self, p: Option<&Value>) -> bool {
        let Some(p) = p else {
            return true;
        };
        if let Some(items) = p.get("items") {
            let mut names = list(Some(items)).filter_map(Value::as_str);
            if !names.any(|n| match n.strip_prefix('#') {
                Some(tag) => (self.c.tagged)(tag),
                None => self.c.tool == Some(n),
            }) {
                return false;
            }
        }
        let enchantments = p
            .get("predicates")
            .and_then(|x| x.get("minecraft:enchantments"));
        list(enchantments).all(|e| {
            let lvl = self.enchant(e.get("enchantments"));
            let min = e
                .get("levels")
                .and_then(|l| l.get("min"))
                .and_then(Value::as_i64)
                .unwrap_or(1);
            lvl as i64 >= min
        })
    }

    fn enchant(&self, name: Option<&Value>) -> i32 {
        name.and_then(Value::as_str).map_or(0, |n| match n {
            // Тег `smelts_loot` — Заговор огня.
            "#minecraft:smelts_loot" => (self.c.level)("minecraft:fire_aspect"),
            n => (self.c.level)(n),
        })
    }

    /// `ContextIntProvider.getInt`: `uniform` равномерен по целым с обоими
    /// краями, остальное округляется.
    fn int(&self, v: &Value, rng: &mut impl Rng) -> i32 {
        if kind(v) == "minecraft:uniform" {
            let lo = v.get("min").map_or(0, |x| self.int(x, rng));
            let hi = v.get("max").map_or(0, |x| self.int(x, rng));
            return rng.gen_range(lo..=hi.max(lo));
        }
        self.number(v, rng).round() as i32
    }

    /// Число: константа, `uniform`, `binomial`, `constant`.
    fn number(&self, v: &Value, rng: &mut impl Rng) -> f64 {
        if let Some(n) = v.as_f64() {
            return n;
        }
        let mut f = |k| v.get(k).map_or(0.0, |x| self.number(x, rng));
        match kind(v) {
            "minecraft:uniform" => {
                let (lo, hi) = (f("min"), f("max"));
                if hi > lo { rng.gen_range(lo..=hi) } else { lo }
            }
            "minecraft:binomial" => {
                let (n, p) = (f("n") as i32, f("p"));
                (0..n).filter(|_| rng.r#gen::<f64>() < p).count() as f64
            }
            "minecraft:constant" => f("value"),
            _ => 0.0,
        }
    }

    /// Функция предмета над количеством.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn function(
        &self,
        f: &Value,
        count: i32,
        name: &mut String,
        exploration: &mut Option<ExplorationMapSpec>,
        damage: i32,
        extra: u32,
        rng: &mut impl Rng,
        item: &mut dyn FnMut(&Value, &str, i32, i32, u32) -> (String, i32, i32, u32),
    ) -> (i32, i32, u32) {
        if !self.conditions(f, rng) {
            return (count, damage, extra);
        }
        let count = match kind(f) {
            "minecraft:furnace_smelt" => {
                if let Some(cooked) = (self.c.smelt)(name) {
                    *name = cooked;
                }
                count
            }
            // `EnchantedCountIncreaseFunction`: + уровень × число, округлённо.
            "minecraft:enchanted_count_increase" => {
                let lvl = self.enchant(f.get("enchantment"));
                if lvl == 0 {
                    return (count, damage, extra);
                }
                let add = f.get("count").map_or(0.0, |v| self.number(v, rng)) * lvl as f64;
                let n = count + add.round() as i32;
                match f.get("limit").and_then(Value::as_i64) {
                    Some(l) if l > 0 => n.min(l as i32),
                    _ => n,
                }
            }
            "minecraft:set_count" => {
                let n = f.get("count").map_or(1, |v| self.int(v, rng));
                if f.get("add").and_then(Value::as_bool) == Some(true) {
                    count + n
                } else {
                    n
                }
            }
            "minecraft:apply_bonus" => {
                let lvl = self.enchant(f.get("enchantment"));
                let param = |k| {
                    f.get("parameters")
                        .and_then(|p| p.get(k))
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0)
                };
                match f.get("formula").and_then(Value::as_str).unwrap_or("") {
                    "minecraft:ore_drops" if lvl > 0 => {
                        let bonus = (rng.gen_range(0..lvl + 2) - 1).max(0);
                        count * (bonus + 1)
                    }
                    "minecraft:uniform_bonus_count" => {
                        count + rng.gen_range(0..=(param("bonusMultiplier") as i32 * lvl).max(0))
                    }
                    "minecraft:binomial_with_bonus_count" => {
                        let n = param("extra") as i32 + lvl;
                        count
                            + (0..n)
                                .filter(|_| rng.r#gen::<f64>() < param("probability"))
                                .count() as i32
                    }
                    _ => count,
                }
            }
            "minecraft:limit_count" => {
                let l = f.get("limit");
                let mut b = |k| l.and_then(|l| l.get(k)).map(|v| self.number(v, rng) as i32);
                let mut n = count;
                if let Some(lo) = b("min") {
                    n = n.max(lo);
                }
                if let Some(hi) = b("max") {
                    n = n.min(hi);
                }
                n
            }
            // Взрыв считает шанс дропа у вызывающего.
            "minecraft:explosion_decay" => count,
            // `ExplorationMapFunction`: карту и значок делает вызывающий
            // (`loot_extra`), здесь только параметры поиска.
            "minecraft:exploration_map" => {
                let text = |key, default| {
                    f.get(key)
                        .and_then(Value::as_str)
                        .unwrap_or(default)
                        .to_owned()
                };
                *exploration = Some(ExplorationMapSpec {
                    destination: text("destination", "#minecraft:on_treasure_maps"),
                    decoration: text("decoration", "minecraft:woodland_mansion"),
                    zoom: f
                        .get("zoom")
                        .and_then(Value::as_i64)
                        .unwrap_or(2)
                        .clamp(0, 255) as u8,
                    search_radius: f.get("search_radius").and_then(Value::as_i64).unwrap_or(50)
                        as i32,
                    skip_existing: f
                        .get("skip_existing_chunks")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                });
                count
            }
            "minecraft:set_ominous_bottle_amplifier" => {
                let level = f.get("amplifier").map_or(0, |v| self.int(v, rng));
                let mut own = (*chunkwake_protocol::components::get(extra)).clone();
                // Ноль — значение предмета по умолчанию, его не пишут.
                own.ominous_amplifier = Some(level.clamp(0, 4)).filter(|&l| l > 0);
                return (count, damage, chunkwake_protocol::components::intern(own));
            }
            _ => {
                let (next_name, count, damage, extra) = item(f, name, count, damage, extra);
                *name = next_name;
                return (count, damage, extra);
            }
        };
        (count, damage, extra)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use serde_json::json;

    fn loot() -> BlockLoot {
        let mut l = BlockLoot::default();
        l.predicates.insert(
            "minecraft:tool/can_silk_touch".into(),
            json!({"type": "minecraft:match_tool", "predicate": {"predicates": {"minecraft:enchantments": [
                {"enchantments": "minecraft:silk_touch", "levels": {"min": 1}}]}}})
            .into(),
        );
        l.tables.insert(
            "minecraft:diamond_ore".into(),
            json!({"pools": [{"rolls": 1, "entries": [{"type": "minecraft:alternatives", "children": [
                {"type": "minecraft:item", "condition": "minecraft:tool/can_silk_touch", "name": "minecraft:diamond_ore"},
                {"type": "minecraft:item", "name": "minecraft:diamond", "modifier": [
                    {"type": "minecraft:apply_bonus", "enchantment": "minecraft:fortune", "formula": "minecraft:ore_drops"},
                    {"type": "minecraft:explosion_decay"}]}]}]}]}).into(),
);
        l.tables.insert(
            "minecraft:wheat".into(),
            json!({"pools": [{"rolls": 1, "entries": [{"type": "minecraft:alternatives", "children": [
                {"type": "minecraft:item", "name": "minecraft:wheat",
                 "condition": {"type": "minecraft:match_block", "blocks": "minecraft:wheat", "state": {"age": "7"}}},
                {"type": "minecraft:item", "name": "minecraft:wheat_seeds"}]}]}]}).into(),
);
        l
    }

    fn drops(
        block: &str,
        silk: i32,
        fortune: i32,
        age: &str,
        rng: &mut impl Rng,
    ) -> Vec<(String, i32)> {
        let level = |n: &str| match n {
            "minecraft:silk_touch" => silk,
            "minecraft:fortune" => fortune,
            _ => 0,
        };
        let prop = |k: &str| (k == "age").then(|| age.to_owned());
        roll(
            &loot(),
            &Ctx {
                prop: &prop,
                table: block,
                block,
                tool: Some("minecraft:diamond_pickaxe"),
                level: &level,
                entity: None,
                killed_by_player: true,
                smelt: &|_| None,
                tagged: &|_| false,
                location: &|_| false,
            },
            rng,
        )
        .into_iter()
        .map(|d| (d.name, d.count))
        .collect()
    }

    #[test]
    fn entity_tables() {
        let mut l = BlockLoot::default();
        l.tables.insert(
            "minecraft:entities/sheep".into(),
            json!({"pools": [
                {"rolls": 1, "entries": [{"type": "minecraft:item", "name": "minecraft:mutton", "modifier": [
                    {"type": "minecraft:set_count", "count": 1},
                    {"type": "minecraft:furnace_smelt", "condition": {"type": "minecraft:entity_properties",
                        "entity": "direct_attacker", "predicate": {"minecraft:equipment": {"mainhand": {"predicates":
                        {"minecraft:enchantments": [{"enchantments": "#minecraft:smelts_loot"}]}}}}}},
                    {"type": "minecraft:enchanted_count_increase", "count": 1.0, "enchantment": "minecraft:looting"}]}]},
                {"rolls": 1, "entries": [{"type": "minecraft:alternatives", "children": [
                    {"type": "minecraft:loot_table", "value": "minecraft:entities/sheep/red", "condition": {
                        "type": "minecraft:entity_properties", "entity": "this", "predicate": {
                            "minecraft:components": {"minecraft:sheep/color": "red"},
                            "minecraft:type_specific/sheep": {"sheared": false}}}}]}]}
            ]}).into(),
);
        l.tables.insert(
            "minecraft:entities/sheep/red".into(),
            json!({"pools": [{"rolls": 1, "entries": [{"type": "minecraft:item", "name": "minecraft:red_wool"}]}]}).into(),
);
        let run = |sheared: &str, fire: i32, looting: i32| {
            let level = |n: &str| match n {
                "minecraft:fire_aspect" => fire,
                "minecraft:looting" => looting,
                _ => 0,
            };
            let props = |k: &str| match k {
                "color" => Some("red".to_owned()),
                "sheared" => Some(sheared.to_owned()),
                _ => None,
            };
            let smelt =
                |n: &str| (n == "minecraft:mutton").then(|| "minecraft:cooked_mutton".to_owned());
            roll(
                &l,
                &Ctx {
                    prop: &|_| None,
                    table: "minecraft:entities/sheep",
                    block: "minecraft:entities/sheep",
                    tool: None,
                    level: &level,
                    entity: Some(&props),
                    killed_by_player: true,
                    smelt: &smelt,
                    tagged: &|_| false,
                    location: &|_| false,
                },
                &mut rand::rngs::StdRng::seed_from_u64(3),
            )
            .into_iter()
            .map(|d| (d.name, d.count))
            .collect::<Vec<_>>()
        };
        assert_eq!(
            run("false", 0, 0),
            [
                ("minecraft:mutton".into(), 1),
                ("minecraft:red_wool".into(), 1)
            ]
        );
        assert_eq!(run("true", 1, 2), [("minecraft:cooked_mutton".into(), 3)]);
    }

    #[test]
    fn exploration_map_function_keeps_spec() {
        let mut l = BlockLoot::default();
        l.tables.insert(
            "minecraft:chests/shipwreck_map".into(),
            json!({"pools": [{"rolls": 1, "entries": [
                {"type": "minecraft:item", "name": "minecraft:buried_treasure_map", "modifier": [
                    {"type": "minecraft:exploration_map",
                     "decoration": "minecraft:red_x",
                     "destination": "#minecraft:on_treasure_maps",
                     "skip_existing_chunks": false,
                     "zoom": 1}]}]}]})
            .into(),
        );
        let out = roll(
            &l,
            &Ctx {
                prop: &|_| None,
                table: "minecraft:chests/shipwreck_map",
                block: "",
                tool: None,
                level: &|_| 0,
                entity: None,
                killed_by_player: false,
                smelt: &|_| None,
                tagged: &|_| false,
                location: &|_| false,
            },
            &mut rand::rngs::StdRng::seed_from_u64(1),
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name, "minecraft:buried_treasure_map");
        assert_eq!(
            out[0].exploration,
            Some(ExplorationMapSpec {
                destination: "#minecraft:on_treasure_maps".into(),
                decoration: "minecraft:red_x".into(),
                zoom: 1,
                search_radius: 50,
                skip_existing: false,
            })
        );
    }

    #[test]
    fn slime_balls_only_from_smallest() {
        let mut l = BlockLoot::default();
        // `entities/slime` 26.3 без ветки лягушки (её урона нет — условие ложно).
        l.tables.insert(
            "minecraft:entities/slime".into(),
            json!({"pools": [{"rolls": 1,
                "condition": {"type": "minecraft:entity_properties", "entity": "this",
                    "predicate": {"minecraft:type_specific/cube_mob": {"size": 1}}},
                "entries": [{"type": "minecraft:item", "name": "minecraft:slime_ball",
                    "condition": {"type": "minecraft:inverted", "term": {
                        "type": "minecraft:damage_source_properties",
                        "predicate": {"source_entity": {"minecraft:entity_type": "minecraft:frog"}}}},
                    "modifier": [{"type": "minecraft:set_count",
                        "count": {"type": "minecraft:uniform", "min": 0, "max": 2}}]}]}]}).into(),
);
        let run = |size: &str, rng: &mut rand::rngs::StdRng| {
            let props = |k: &str| (k == "size").then(|| size.to_owned());
            roll(
                &l,
                &Ctx {
                    prop: &|_| None,
                    table: "minecraft:entities/slime",
                    block: "minecraft:entities/slime",
                    tool: None,
                    level: &|_| 0,
                    entity: Some(&props),
                    killed_by_player: true,
                    smelt: &|_| None,
                    tagged: &|_| false,
                    location: &|_| false,
                },
                rng,
            )
            .into_iter()
            .map(|d| (d.name, d.count))
            .collect::<Vec<_>>()
        };
        let mut rng = rand::rngs::StdRng::seed_from_u64(5);
        let small: i32 = (0..300)
            .flat_map(|_| run("1", &mut rng))
            .map(|(_, n)| n)
            .sum();
        assert!((200..400).contains(&small), "{small}");
        assert!((0..50).all(|_| run("2", &mut rng).is_empty()));
    }

    /// `DamageSourcePredicate` из настоящих таблиц: жабий свет по виду лягушки,
    /// пластинка с черепахи от молнии, диск с гаста от отбитого шара.
    #[test]
    fn damage_source_picks_the_drop() {
        let item = |name: &str, predicate: Value| {
            json!({"type": "minecraft:item", "name": name, "condition": {
                "type": "minecraft:damage_source_properties", "predicate": predicate}})
        };
        let frog = |variant: &str| {
            json!({"source_entity": {
                "minecraft:components": {"minecraft:frog/variant": variant},
                "minecraft:entity_type": "minecraft:frog"}})
        };
        let mut l = BlockLoot::default();
        l.tables.insert(
            "minecraft:entities/t".into(),
            json!({"pools": [{"rolls": 1, "entries": [
                item("warm", frog("minecraft:warm")),
                item("cold", frog("minecraft:cold")),
                item("bowl", json!({"tags": [
                    {"expected": true, "id": "#minecraft:is_lightning"}]})),
                item("disc", json!({
                    "direct_entity": {"minecraft:entity_type": "minecraft:fireball"},
                    "tags": [{"expected": true, "id": "#minecraft:is_projectile"}]})),
            ]}]})
            .into(),
        );
        let drop = |props: &[(&str, &str)]| {
            let get = |k: &str| {
                let have = props.iter().find(|(key, _)| *key == k);
                have.map(|(_, v)| (*v).to_owned())
                    .or_else(|| k.starts_with("damage:").then(|| "false".to_owned()))
            };
            let ctx = Ctx {
                prop: &|_| None,
                table: "minecraft:entities/t",
                block: "",
                tool: None,
                level: &|_| 0,
                entity: Some(&get),
                killed_by_player: false,
                smelt: &|_| None,
                tagged: &|_| false,
                location: &|_| false,
            };
            let mut rng = rand::rngs::StdRng::seed_from_u64(1);
            let names = roll(&l, &ctx, &mut rng);
            names.into_iter().map(|d| d.name).collect::<Vec<_>>()
        };
        let variant = "source:minecraft:frog/variant";
        assert_eq!(
            drop(&[("source", "minecraft:frog"), (variant, "minecraft:cold")]),
            ["cold"]
        );
        assert!(drop(&[("source", "minecraft:wolf")]).is_empty());
        assert_eq!(drop(&[("damage:minecraft:is_lightning", "true")]), ["bowl"]);
        let ball = ("direct", "minecraft:fireball");
        assert_eq!(
            drop(&[ball, ("damage:minecraft:is_projectile", "true")]),
            ["disc"]
        );
        assert!(drop(&[ball]).is_empty());
    }

    #[test]
    fn silk_touch_and_fortune() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(1);
        assert_eq!(
            drops("minecraft:diamond_ore", 0, 0, "", &mut rng),
            [("minecraft:diamond".into(), 1)]
        );
        assert_eq!(
            drops("minecraft:diamond_ore", 1, 3, "", &mut rng),
            [("minecraft:diamond_ore".into(), 1)]
        );
        // Удача III: от 1 до 4 алмазов, в среднем 2.2.
        let total: i32 = (0..1000)
            .map(|_| drops("minecraft:diamond_ore", 0, 3, "", &mut rng)[0].1)
            .sum();
        assert!((2000..2400).contains(&total), "{total}");
    }

    #[test]
    fn crop_age() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(2);
        assert_eq!(
            drops("minecraft:wheat", 0, 0, "7", &mut rng)[0].0,
            "minecraft:wheat"
        );
        assert_eq!(
            drops("minecraft:wheat", 0, 0, "3", &mut rng)[0].0,
            "minecraft:wheat_seeds"
        );
        assert!(drops("minecraft:stone", 0, 0, "", &mut rng).is_empty());
    }

    #[test]
    fn unknown_function_stays_until_a_hook_rewrites_the_stack() {
        let mut l = BlockLoot::default();
        l.tables.insert(
            "minecraft:demo".into(),
            json!({"pools": [{"rolls": 1, "entries": [{"type": "minecraft:item", "name": "minecraft:stick",
                "modifier": [
                    {"type": "minecraft:set_lore", "condition": {"type": "minecraft:killed_by_player"}},
                    {"type": "minecraft:set_name"}
                ]}]}]}).into(),
);
        let prop = |_: &str| None;
        let level = |_: &str| 0;
        let smelt = |_: &str| None;
        let ctx = Ctx {
            prop: &prop,
            table: "minecraft:demo",
            block: "",
            tool: None,
            level: &level,
            entity: None,
            killed_by_player: false,
            smelt: &smelt,
            tagged: &|_| false,
            location: &|_| false,
        };
        let plain = roll(&l, &ctx, &mut rand::rngs::StdRng::seed_from_u64(1));
        assert_eq!(plain[0].name, "minecraft:stick");
        assert_eq!(plain[0].count, 1);
        assert_eq!(plain[0].damage, 0);
        assert_eq!(plain[0].extra, 0);
        let hooked = roll_with(
            &l,
            &ctx,
            &mut rand::rngs::StdRng::seed_from_u64(1),
            &mut |_, name, count, damage, _| (format!("{name}_named"), count + 3, damage + 2, 9),
        );
        // Условие `killed_by_player` ложно: `set_lore` не доходит до вызова.
        // `set_name` доходит один раз.
        assert_eq!(hooked[0].name, "minecraft:stick_named");
        assert_eq!(hooked[0].count, 4);
        assert_eq!(hooked[0].damage, 2);
        assert_eq!(hooked[0].extra, 9);
    }

    /// Бутылка падает с капитана патруля, но не с капитана рейда.
    #[test]
    fn only_a_captain_outside_a_raid_drops_the_bottle() {
        let mut l = BlockLoot::default();
        l.tables.insert(
            "minecraft:entities/pillager".into(),
            json!({"pools": [{
                "condition": {"type": "minecraft:entity_properties", "entity": "this",
                    "predicate": {"minecraft:type_specific/raider": {"is_captain": true}}},
                "entries": [{"type": "minecraft:item", "name": "minecraft:ominous_bottle",
                    "modifier": [{"type": "minecraft:set_ominous_bottle_amplifier",
                        "amplifier": {"type": "minecraft:uniform", "min": 0, "max": 4}}]}],
                "rolls": 1}]})
            .into(),
        );
        let mut rng = rand::rngs::StdRng::seed_from_u64(3);
        let mut run = |captain: bool, raid: bool| {
            let props = |k: &str| match k {
                "captain" => Some(captain.to_string()),
                "raid" => Some(raid.to_string()),
                _ => None,
            };
            roll(
                &l,
                &Ctx {
                    prop: &|_| None,
                    table: "minecraft:entities/pillager",
                    block: "",
                    tool: None,
                    level: &|_| 0,
                    entity: Some(&props),
                    killed_by_player: true,
                    smelt: &|_| None,
                    tagged: &|_| false,
                    location: &|_| false,
                },
                &mut rng,
            )
        };
        assert!(run(false, false).is_empty());
        assert!(run(true, true).is_empty());
        let levels: std::collections::BTreeSet<i32> = (0..200)
            .map(|_| {
                let drops = run(true, false);
                chunkwake_protocol::components::get(drops[0].extra)
                    .ominous_amplifier
                    .unwrap_or(0)
            })
            .collect();
        assert_eq!(levels.into_iter().collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
    }

    /// Стопки таблицы, заданной JSON; в руке — алмазная кирка из тега.
    fn run(table: Value, rng: &mut impl Rng) -> Vec<(String, i32)> {
        let mut l = BlockLoot::default();
        l.tables.insert("minecraft:test".into(), table.into());
        l.tables.insert(
            "minecraft:inner".into(),
            json!({"pools": [{"rolls": 1, "entries": [{"type": "minecraft:item", "name": "minecraft:stick"}]}]}).into(),
);
        let c = Ctx {
            prop: &|_| None,
            table: "minecraft:test",
            block: "",
            tool: Some("minecraft:diamond_pickaxe"),
            level: &|_| 0,
            entity: None,
            killed_by_player: false,
            smelt: &|_| None,
            tagged: &|tag| tag == "minecraft:cluster_max_harvestables",
            location: &|c| c.get("offsetY").and_then(Value::as_i64) == Some(1),
        };
        roll(&l, &c, rng)
            .into_iter()
            .map(|d| (d.name, d.count))
            .collect()
    }

    /// `EmptyLootItem` занимает свой вес: шаблон из четырёх бросков один.
    #[test]
    fn an_empty_entry_keeps_its_weight() {
        let table = json!({"pools": [{"rolls": 1, "entries": [
            {"type": "minecraft:empty", "weight": 3},
            {"type": "minecraft:item", "name": "minecraft:stick"}]}]});
        let mut rng = rand::rngs::StdRng::seed_from_u64(1);
        let hits = (0..4000)
            .filter(|_| !run(table.clone(), &mut rng).is_empty())
            .count();
        assert!((880..1120).contains(&hits), "{hits}");
    }

    /// `ContextIntProvider`: края `uniform` так же часты, как середина.
    #[test]
    fn uniform_rolls_are_even_over_integers() {
        let table = json!({"pools": [{"rolls": {"type": "minecraft:uniform", "min": 1, "max": 3},
            "entries": [{"type": "minecraft:item", "name": "minecraft:stick"}]}]});
        let mut rng = rand::rngs::StdRng::seed_from_u64(2);
        let mut seen = [0; 5];
        for _ in 0..3000 {
            seen[run(table.clone(), &mut rng).len()] += 1;
        }
        assert_eq!((seen[0], seen[4]), (0, 0));
        assert!(
            seen[1..4].iter().all(|n| (880..1120).contains(n)),
            "{seen:?}"
        );
    }

    /// Функции записи касаются стопок вложенной таблицы — по имени и по месту.
    #[test]
    fn a_nested_table_takes_the_outer_functions() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(3);
        let set = json!({"type": "minecraft:set_count", "count": 7});
        let inline = json!({"pools": [{"rolls": 1, "entries": [
            {"type": "minecraft:item", "name": "minecraft:stick"}]}]});
        for value in [json!("minecraft:inner"), inline] {
            let table = json!({"pools": [{"rolls": 1, "entries": [
                {"type": "minecraft:loot_table", "value": value, "modifier": set}]}]});
            assert_eq!(run(table, &mut rng), [("minecraft:stick".to_owned(), 7)]);
        }
    }

    /// Тег инструмента и `location_check` спрашивают у вызывающего.
    #[test]
    fn tool_tags_and_places_come_from_the_caller() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(4);
        let mut drops = |condition: Value| {
            let table = json!({"pools": [{"rolls": 1, "condition": condition, "entries": [
                {"type": "minecraft:item", "name": "minecraft:stick"}]}]});
            run(table, &mut rng).len()
        };
        let tool =
            |items: &str| json!({"type": "minecraft:match_tool", "predicate": {"items": items}});
        assert_eq!(drops(tool("#minecraft:cluster_max_harvestables")), 1);
        assert_eq!(drops(tool("#minecraft:hoes")), 0);
        assert_eq!(drops(tool("minecraft:diamond_pickaxe")), 1);
        let place =
            |dy: i32| json!({"type": "minecraft:location_check", "offsetY": dy, "predicate": {}});
        assert_eq!(drops(place(1)), 1);
        assert_eq!(drops(place(-1)), 0);
    }
}
