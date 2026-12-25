//! `TrialSpawnerConfig`, `TrialSpawner.FullConfig` и `VaultConfig`: разбор из
//! реестра `trial_spawner` (JSON датапака) и из NBT блок-сущности.

use chunkwake_world::nbt::{Compound, Tag};
use serde_json::Value;

/// `BuiltInLootTables`, которые берёт `TrialSpawnerConfig$Builder`.
const CONSUMABLES: &str = "minecraft:spawners/trial_chamber/consumables";
const KEY: &str = "minecraft:spawners/trial_chamber/key";
const OMINOUS_ITEMS: &str = "minecraft:spawners/trial_chamber/items_to_drop_when_ominous";

/// Настройки одного режима испытательного спавнера.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TrialConfig {
    pub spawn_range: i32,
    pub total_mobs: f32,
    pub simultaneous_mobs: f32,
    pub total_per_player: f32,
    pub simultaneous_per_player: f32,
    pub ticks_between_spawn: i64,
    /// `(вес, SpawnData)`.
    pub potentials: Vec<(i32, Compound)>,
    /// `(вес, таблица лута)`.
    pub loot: Vec<(i32, String)>,
    pub ominous_items: String,
}

impl Default for TrialConfig {
    fn default() -> Self {
        Self {
            spawn_range: 4,
            total_mobs: 6.0,
            simultaneous_mobs: 2.0,
            total_per_player: 2.0,
            simultaneous_per_player: 1.0,
            ticks_between_spawn: 40,
            potentials: Vec::new(),
            loot: vec![(1, CONSUMABLES.to_owned()), (1, KEY.to_owned())],
            ominous_items: OMINOUS_ITEMS.to_owned(),
        }
    }
}

impl TrialConfig {
    /// `calculateTargetTotalMobs`.
    pub fn target_total(&self, extra_players: i32) -> i32 {
        (self.total_mobs + self.total_per_player * extra_players as f32).floor() as i32
    }

    /// `calculateTargetSimultaneousMobs`.
    pub fn target_simultaneous(&self, extra_players: i32) -> i32 {
        (self.simultaneous_mobs + self.simultaneous_per_player * extra_players as f32).floor()
            as i32
    }

    /// `TrialSpawnerConfig.DIRECT_CODEC`: чего нет — по умолчанию.
    pub fn from_json(v: &Value) -> Self {
        let mut c = Self::default();
        let num = |k: &str| v.get(k).and_then(Value::as_f64);
        if let Some(n) = num("spawn_range") {
            c.spawn_range = (n as i32).clamp(1, 128);
        }
        if let Some(n) = num("total_mobs") {
            c.total_mobs = n as f32;
        }
        if let Some(n) = num("simultaneous_mobs") {
            c.simultaneous_mobs = n as f32;
        }
        if let Some(n) = num("total_mobs_added_per_player") {
            c.total_per_player = n as f32;
        }
        if let Some(n) = num("simultaneous_mobs_added_per_player") {
            c.simultaneous_per_player = n as f32;
        }
        if let Some(n) = num("ticks_between_spawn") {
            c.ticks_between_spawn = n as i64;
        }
        if let Some(list) = v.get("spawn_potentials").and_then(Value::as_array) {
            c.potentials = list
                .iter()
                .filter_map(|e| {
                    let data = crate::stack_nbt::json_to_tag(e.get("data")?);
                    let weight = e.get("weight").and_then(Value::as_i64).unwrap_or(1) as i32;
                    Some((weight, data.as_compound()?.clone()))
                })
                .collect();
        }
        if let Some(list) = v.get("loot_tables_to_eject").and_then(Value::as_array) {
            c.loot = list
                .iter()
                .filter_map(|e| {
                    let weight = e.get("weight").and_then(Value::as_i64).unwrap_or(1) as i32;
                    Some((weight, e.get("data")?.as_str()?.to_owned()))
                })
                .collect();
        }
        if let Some(t) = v.get("items_to_drop_when_ominous").and_then(Value::as_str) {
            c.ominous_items = t.to_owned();
        }
        c
    }
}

/// `TrialSpawner.FullConfig`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FullConfig {
    pub normal: TrialConfig,
    pub ominous: TrialConfig,
    pub cooldown_length: i32,
    pub player_range: i32,
}

impl Default for FullConfig {
    fn default() -> Self {
        Self {
            normal: TrialConfig::default(),
            ominous: TrialConfig::default(),
            cooldown_length: 36_000,
            player_range: 14,
        }
    }
}

impl FullConfig {
    /// Поля `normal_config`, `ominous_config` (ссылка на реестр или вложенный
    /// объект), `target_cooldown_length`, `required_player_range`.
    pub fn from_nbt<'a>(nbt: &Compound, registry: impl Fn(&str) -> Option<&'a Value>) -> Self {
        let config = |key: &str| match nbt.get(key) {
            Some(Tag::String(id)) => {
                let full = if id.contains(':') {
                    id.clone()
                } else {
                    format!("minecraft:{id}")
                };
                registry(&full)
                    .map(TrialConfig::from_json)
                    .unwrap_or_default()
            }
            Some(t @ Tag::Compound(_)) => TrialConfig::from_json(&crate::stack_nbt::tag_to_json(t)),
            _ => TrialConfig::default(),
        };
        let int = |key: &str| nbt.get(key).and_then(Tag::as_i64).map(|v| v as i32);
        Self {
            normal: config("normal_config"),
            ominous: config("ominous_config"),
            cooldown_length: int("target_cooldown_length").map_or(36_000, |v| v.max(0)),
            player_range: int("required_player_range").map_or(14, |v| v.clamp(1, 128)),
        }
    }
}

/// Случайный элемент `WeightedList`; `roll` — от 0 до 1.
pub(super) fn weighted<T>(list: &[(i32, T)], roll: f64) -> Option<&T> {
    let total: i64 = list.iter().map(|(w, _)| i64::from((*w).max(0))).sum();
    if total <= 0 {
        return None;
    }
    let mut pick = ((roll * total as f64) as i64).clamp(0, total - 1);
    list.iter()
        .find(|(w, _)| {
            pick -= i64::from((*w).max(0));
            pick < 0
        })
        .map(|(_, v)| v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_and_targets() {
        let c = TrialConfig::default();
        assert_eq!((c.target_total(0), c.target_total(2)), (6, 10));
        assert_eq!((c.target_simultaneous(0), c.target_simultaneous(3)), (2, 5));
        let c = TrialConfig::from_json(&json!({"simultaneous_mobs": 1.0,
            "simultaneous_mobs_added_per_player": 0.5, "total_mobs": 2.0,
            "total_mobs_added_per_player": 1.0, "ticks_between_spawn": 20,
            "spawn_potentials": [{"data": {"entity": {"id": "minecraft:breeze"}}, "weight": 1}]}));
        assert_eq!((c.target_total(1), c.target_simultaneous(1)), (3, 1));
        assert_eq!(c.potentials.len(), 1);
        assert_eq!(c.loot.len(), 2);
    }

    #[test]
    fn full_config_resolves_reference_and_inline() {
        let reg = json!({"total_mobs": 3.0});
        let mut inline = Compound::new();
        inline.insert("total_mobs".into(), Tag::Float(9.0));
        let nbt = Compound::from([
            (
                "normal_config".to_owned(),
                Tag::String("trial_chamber/x".into()),
            ),
            ("ominous_config".to_owned(), Tag::Compound(inline)),
            ("required_player_range".to_owned(), Tag::Int(5)),
        ]);
        let full = FullConfig::from_nbt(&nbt, |id| {
            (id == "minecraft:trial_chamber/x").then_some(&reg)
        });
        assert_eq!(full.normal.total_mobs, 3.0);
        assert_eq!(full.ominous.total_mobs, 9.0);
        assert_eq!((full.cooldown_length, full.player_range), (36_000, 5));
    }
}
