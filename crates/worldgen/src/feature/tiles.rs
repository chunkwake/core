//! Блок-сущности готового чанка.
//!
//! В ванили пустую блок-сущность создаёт сам `setBlock`, а при сохранении
//! она пишет все свои поля. Генератор ставит блоки числами, поэтому сущности,
//! которым фича или структура не дала NBT (скалк, сера, сундук Края), и поля
//! по умолчанию дописываются здесь, когда чанк уже никто не изменит.

use super::{Palette, StateSet, template};
use chunkwake_world::nbt::{Compound, Tag};
use std::collections::HashMap;

/// Одна блок-сущность чанка: место, вид и NBT без `id` и координат.
pub type Tile = ([i32; 3], String, Compound);

fn ints(fields: &[(&str, i32)]) -> Compound {
    fields
        .iter()
        .map(|(k, v)| ((*k).to_owned(), Tag::Int(*v)))
        .collect()
}

/// `VibrationSystem.Data` без выбранной вибрации.
fn idle_listener() -> Tag {
    Tag::Compound(Compound::from([
        ("event_delay".into(), Tag::Int(0)),
        (
            "selector".into(),
            Tag::Compound(Compound::from([("tick".into(), Tag::Long(-1))])),
        ),
    ]))
}

/// Поля, которые `saveAdditional` только что созданной блок-сущности пишет
/// всегда. Ключей Paper здесь нет, их дописывает сервер.
pub fn default_nbt(id: &str) -> Compound {
    let empty = || Tag::List(Vec::new());
    let mut nbt = match id {
        "minecraft:campfire" => Compound::from([
            ("CookingTimes".into(), Tag::IntArray(vec![0; 4])),
            ("CookingTotalTimes".into(), Tag::IntArray(vec![0; 4])),
        ]),
        "minecraft:furnace" | "minecraft:blast_furnace" | "minecraft:smoker" => {
            let mut nbt = ints(&[
                ("cooking_time_spent", 0),
                ("cooking_total_time", 0),
                ("lit_time_remaining", 0),
                ("lit_total_time", 0),
            ]);
            nbt.insert("speed_multiplier".into(), Tag::Float(1.0));
            nbt.insert("RecipesUsed".into(), Tag::Compound(Compound::new()));
            nbt
        }
        "minecraft:brewing_stand" => {
            let mut nbt = ints(&[
                ("BrewTime", 0),
                ("total_brew_time", 400),
                ("Fuel", 0),
                ("total_fuel", 20),
            ]);
            nbt.insert("speed_multiplier".into(), Tag::Float(1.0));
            nbt
        }
        "minecraft:chiseled_bookshelf" => ints(&[("last_interacted_slot", -1)]),
        "minecraft:hopper" => ints(&[("TransferCooldown", -1)]),
        "minecraft:comparator" => ints(&[("OutputSignal", 0)]),
        "minecraft:potent_sulfur" => ints(&[("countdown", -1)]),
        "minecraft:end_gateway" => Compound::from([("Age".into(), Tag::Long(0))]),
        "minecraft:sculk_catalyst" => Compound::from([("cursors".into(), empty())]),
        "minecraft:beehive" => Compound::from([("bees".into(), empty())]),
        "minecraft:sculk_sensor" | "minecraft:calibrated_sculk_sensor" => {
            let mut nbt = ints(&[("last_vibration_frequency", 0)]);
            nbt.insert("listener".into(), idle_listener());
            nbt
        }
        "minecraft:sculk_shrieker" => {
            let mut nbt = ints(&[("warning_level", 0)]);
            nbt.insert("listener".into(), idle_listener());
            nbt
        }
        "minecraft:mob_spawner" => super::spawner_nbt(None),
        _ => Compound::new(),
    };
    if matches!(
        id,
        "minecraft:campfire"
            | "minecraft:furnace"
            | "minecraft:blast_furnace"
            | "minecraft:smoker"
            | "minecraft:brewing_stand"
            | "minecraft:chiseled_bookshelf"
            | "minecraft:hopper"
    ) {
        nbt.insert("Items".into(), empty());
    }
    nbt
}

/// Прочитать и записать NBT структуры, как это делает сама блок-сущность:
/// недостающие поля берутся по умолчанию, старые `Short`/`Byte` становятся
/// `Int`, а значения по умолчанию у `optionalFieldOf` не пишутся.
fn resaved(id: &str, given: Compound) -> Compound {
    let mut nbt = default_nbt(id);
    for (key, value) in given {
        let value = match (nbt.get(&key), &value) {
            (Some(Tag::Int(_)), Tag::Short(_) | Tag::Byte(_)) => {
                Tag::Int(value.as_i64().unwrap_or(0) as i32)
            }
            _ => value,
        };
        nbt.insert(key, value);
    }
    // `VaultConfig.CODEC`: таблица по умолчанию опускается.
    if id == "minecraft:vault"
        && let Some(Tag::Compound(config)) = nbt.get_mut("config")
        && config.get("loot_table").and_then(Tag::as_str)
            == Some("minecraft:chests/trial_chambers/reward")
    {
        config.remove("loot_table");
    }
    nbt
}

/// Состояния, у блоков которых есть блок-сущность.
pub(super) fn states(pal: &Palette) -> StateSet {
    (0..pal.block_of.len() as u32)
        .map(|s| pal.block_name(s).and_then(template::entity_id).is_some())
        .collect()
}

/// Привести блок-сущности чанка к его блокам: добавить недостающие, убрать
/// оставшиеся от заменённых блоков. `states` — `(y * 16 + z) * 16 + x`.
pub(crate) fn finish(
    pal: &Palette,
    states: &[u32],
    [cx, cz]: [i32; 2],
    min_y: i32,
    tiles: &mut Vec<Tile>,
) {
    // Последняя запись в клетку главнее.
    let mut given: HashMap<[i32; 3], (String, Compound)> =
        tiles.drain(..).map(|(p, id, nbt)| (p, (id, nbt))).collect();
    for (i, &state) in states.iter().enumerate() {
        if !pal.tiles.get(state as usize).copied().unwrap_or(false) {
            continue;
        }
        let Some(id) = pal.block_name(state).and_then(template::entity_id) else {
            continue;
        };
        let pos = [
            cx * 16 + (i % 16) as i32,
            min_y + (i / 256) as i32,
            cz * 16 + (i / 16 % 16) as i32,
        ];
        let nbt = match given.remove(&pos) {
            Some((was, nbt)) if was == id => resaved(id, nbt),
            _ => default_nbt(id),
        };
        tiles.push((pos, id.to_owned(), nbt));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_nbt_is_resaved_like_vanilla() {
        let old = Compound::from([
            ("BrewTime".into(), Tag::Short(7)),
            ("Fuel".into(), Tag::Byte(3)),
        ]);
        let nbt = resaved("minecraft:brewing_stand", old);
        assert_eq!(nbt.get("BrewTime"), Some(&Tag::Int(7)));
        assert_eq!(nbt.get("Fuel"), Some(&Tag::Int(3)));
        assert_eq!(nbt.get("total_brew_time"), Some(&Tag::Int(400)));
    }

    #[test]
    fn vault_keeps_only_a_custom_table() {
        let config = |table: &str| {
            let inner = Compound::from([("loot_table".into(), Tag::String(table.into()))]);
            let nbt = Compound::from([("config".into(), Tag::Compound(inner))]);
            let nbt = resaved("minecraft:vault", nbt);
            let config = nbt.get("config").and_then(Tag::as_compound).unwrap();
            config.contains_key("loot_table")
        };
        assert!(!config("minecraft:chests/trial_chambers/reward"));
        assert!(config("minecraft:chests/trial_chambers/reward_ominous"));
    }

    #[test]
    fn tiles_follow_the_blocks() {
        let Some(data) = std::env::var_os("CHUNKWAKE_DATA").map(std::path::PathBuf::from) else {
            return;
        };
        let blocks = chunkwake_data::world::Blocks::load(&data).unwrap();
        let default = |n: &str| blocks.default_state(n).ok().map(|s| s as u32);
        let pal = Palette::new(&data, &blocks.states(), &default);
        let state = |n: &str| default(n).unwrap();
        let mut states = vec![state("minecraft:air"); 512];
        states[256 + 16 * 2 + 3] = state("minecraft:sculk_sensor");
        states[5] = state("minecraft:bee_nest");
        // Сундук заменили воздухом: его блок-сущность уходит.
        let mut tiles: Vec<Tile> = vec![([16, -64, 32], "minecraft:chest".into(), Compound::new())];
        finish(&pal, &states, [1, 2], -64, &mut tiles);
        let found: Vec<_> = tiles.iter().map(|t| (t.0, t.1.as_str())).collect();
        assert_eq!(
            found,
            [
                ([21, -64, 32], "minecraft:beehive"),
                ([19, -63, 34], "minecraft:sculk_sensor"),
            ]
        );
        assert!(tiles[1].2.contains_key("listener"));
    }
}
