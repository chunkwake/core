//! Поведение раздатчика из данных (26.4): реестр `dispense_behavior`,
//! компонент предмета `minecraft:dispense_behavior` и
//! `minecraft:equippable` предметов по умолчанию.
//!
//! `DispenseBehavior.dispense`: действия списка идут по порядку. Успех или
//! «останавливающая» осечка заканчивают список, простая осечка передаёт ход
//! следующему; кончился список — звук `1001` и дым, предмет остаётся.

use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

pub const COMPONENT: &str = "minecraft:dispense_behavior";
/// `DispenseBehaviorIds.DEFAULT`: у большинства предметов.
pub const DEFAULT: &str = "minecraft:default";
/// `DispenseBehaviorIds.DROPPER`: выбрасыватель не смотрит на компонент.
pub const DROPPER: &str = "minecraft:dropper";

/// `FloatProvider`: громкость и высота звука выстрела.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Float {
    Constant(f32),
    /// `min_inclusive`, `max_exclusive`.
    Uniform(f32, f32),
    /// `min`, `max`, `plateau`.
    Trapezoid(f32, f32, f32),
    /// `mean`, `deviation`, `min`, `max`.
    ClampedNormal(f32, f32, f32, f32),
}

impl Float {
    fn parse(v: &Value) -> Result<Self, String> {
        if let Some(n) = v.as_f64() {
            return Ok(Self::Constant(n as f32));
        }
        let num = |key: &str| {
            v[key]
                .as_f64()
                .map(|n| n as f32)
                .ok_or_else(|| format!("float provider: нет {key}"))
        };
        match ns(v["type"].as_str().unwrap_or("")).as_str() {
            "minecraft:constant" => Ok(Self::Constant(num("value")?)),
            "minecraft:uniform" => Ok(Self::Uniform(num("min_inclusive")?, num("max_exclusive")?)),
            "minecraft:trapezoid" => Ok(Self::Trapezoid(num("min")?, num("max")?, num("plateau")?)),
            "minecraft:clamped_normal" => Ok(Self::ClampedNormal(
                num("mean")?,
                num("deviation")?,
                num("min")?,
                num("max")?,
            )),
            other => Err(format!("float provider {other}")),
        }
    }

    /// `FloatProvider.sample`; `r` — два равномерных числа `[0, 1)`.
    pub fn sample(self, r: [f32; 2]) -> f32 {
        match self {
            Self::Constant(v) => v,
            Self::Uniform(lo, hi) => lo + r[0] * (hi - lo),
            Self::Trapezoid(lo, hi, plateau) => {
                let range = hi - lo;
                let slope = (range - plateau) / 2.0;
                lo + r[0] * (range - slope) + r[1] * slope
            }
            Self::ClampedNormal(mean, deviation, lo, hi) => {
                // Бокс — Мюллер вместо `nextGaussian`: распределение то же.
                let g = (-2.0 * (1.0 - r[0]).ln()).sqrt() * (std::f32::consts::TAU * r[1]).cos();
                (mean + g * deviation).clamp(lo, hi)
            }
        }
    }
}

/// `ShootProjectileDispenseBehavior`.
#[derive(Clone, Debug, PartialEq)]
pub struct Shoot {
    pub offset: [f64; 3],
    pub scale: f64,
    pub uncertainty: f64,
    pub power: f64,
    pub sound: String,
    /// Звук записан в данных, а не взят по умолчанию.
    pub own_sound: bool,
    pub volume: Float,
    pub pitch: Float,
}

/// `BlockTransformer` действия `transform_block`: ключ реестра или список.
#[derive(Clone, Debug, PartialEq)]
pub enum Transformer {
    Key(String),
    Inline(Value),
}

/// Одно действие (`dispense_behavior_type`).
#[derive(Clone, Debug, PartialEq)]
pub enum Behavior {
    BrushArmadillo,
    ChargeRespawnAnchor,
    ConvertToMud,
    DropItem,
    EmptyBucket,
    Equip,
    EquipChest,
    EquipSulfurCube,
    FillBottle,
    FillBucket,
    GrowPlant,
    Ignite,
    InsertIntoContainer,
    PlaceArmorStand,
    PlaceBlock,
    PlaceBoat,
    PlaceMinecart,
    Shear,
    ShootProjectile(Shoot),
    SpawnGolem,
    SpawnMob,
    SpawnTnt,
    SpawnWither,
    TransformBlock(Transformer),
}

fn ns(id: &str) -> String {
    if id.contains(':') {
        id.to_owned()
    } else {
        format!("minecraft:{id}")
    }
}

impl Behavior {
    fn parse(v: &Value) -> Result<Self, String> {
        let kind = ns(v["type"].as_str().ok_or("действие без type")?);
        Ok(match kind.strip_prefix("minecraft:").unwrap_or("") {
            "brush_armadillo" => Self::BrushArmadillo,
            "charge_respawn_anchor" => Self::ChargeRespawnAnchor,
            "convert_to_mud" => Self::ConvertToMud,
            "drop_item" => Self::DropItem,
            "empty_bucket" => Self::EmptyBucket,
            "equip" => Self::Equip,
            "equip_chest" => Self::EquipChest,
            "equip_sulfur_cube" => Self::EquipSulfurCube,
            "fill_bottle" => Self::FillBottle,
            "fill_bucket" => Self::FillBucket,
            "grow_plant" => Self::GrowPlant,
            "ignite" => Self::Ignite,
            "insert_into_container" => Self::InsertIntoContainer,
            "place_armor_stand" => Self::PlaceArmorStand,
            "place_block" => Self::PlaceBlock,
            "place_boat" => Self::PlaceBoat,
            "place_minecart" => Self::PlaceMinecart,
            "shear" => Self::Shear,
            "shoot_projectile" => Self::ShootProjectile(Shoot::parse(v)?),
            "spawn_golem_from_carved_pumpkin" => Self::SpawnGolem,
            "spawn_mob" => Self::SpawnMob,
            "spawn_tnt" => Self::SpawnTnt,
            "spawn_wither_from_wither_skeleton_skull" => Self::SpawnWither,
            "transform_block" => Self::TransformBlock(match &v["transformer"] {
                Value::String(key) => Transformer::Key(ns(key)),
                list @ Value::Array(_) => Transformer::Inline(list.clone()),
                _ => return Err("transform_block без transformer".into()),
            }),
            _ => return Err(format!("действие {kind}")),
        })
    }

    /// Список действий: реестр и компонент хранят его одинаково.
    pub fn parse_list(v: &Value) -> Result<Vec<Self>, String> {
        v.as_array()
            .ok_or("ждали список действий")?
            .iter()
            .map(Self::parse)
            .collect()
    }
}

impl Shoot {
    fn parse(v: &Value) -> Result<Self, String> {
        let num = |key: &str| {
            v[key]
                .as_f64()
                .ok_or_else(|| format!("shoot_projectile: нет {key}"))
        };
        let range = |key: &str| {
            num(key).and_then(|n| {
                if (0.0..=128.0).contains(&n) {
                    Ok(n)
                } else {
                    Err(format!("shoot_projectile: {key} вне 0..128"))
                }
            })
        };
        let offset = v["offset"].as_array().filter(|a| a.len() == 3);
        let offset = offset.ok_or("shoot_projectile: нет offset")?;
        let mut at = [0.0; 3];
        for (to, from) in at.iter_mut().zip(offset) {
            *to = from.as_f64().ok_or("shoot_projectile: offset не число")?;
        }
        let sound = &v["sound"];
        // Без `sound` — `DEFAULT_SOUND`: `block.dispenser.launch`, 1.0 и 1.2.
        let (name, volume, pitch) = if sound.is_null() {
            (
                "minecraft:block.dispenser.launch".to_owned(),
                Float::Constant(1.0),
                Float::Constant(1.2),
            )
        } else {
            let id = &sound["sound"];
            let name = id.as_str().or_else(|| id["sound_id"].as_str());
            (
                ns(name.ok_or("shoot_projectile: звук без имени")?),
                Float::parse(&sound["volume"])?,
                Float::parse(&sound["pitch"])?,
            )
        };
        Ok(Self {
            offset: at,
            scale: num("scale")?,
            uncertainty: range("uncertainty")?,
            power: range("power")?,
            sound: name,
            own_sound: !sound.is_null(),
            volume,
            pitch,
        })
    }
}

/// Кому подходит `Equippable`: `None` в поле `allowed` — любому.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Equip {
    pub slot: String,
    /// `#тег` или имена типов сущностей.
    pub allowed: Option<Vec<String>>,
    pub dispensable: bool,
}

/// Реестр и компоненты предметов по умолчанию.
#[derive(Clone, Debug, Default)]
pub struct Dispense {
    sets: HashMap<String, Arc<[Behavior]>>,
    /// Предмет → ключ; у остальных [`DEFAULT`].
    items: HashMap<String, String>,
    equips: HashMap<String, Equip>,
}

#[chunkwake_units::own_unit]
impl Dispense {
    /// Реестр всех пространств имён. Кривой файл пака не роняет сервер: ключ
    /// остаётся без действий, как предмет без компонента.
    pub fn load(data_dir: &Path) -> Self {
        let mut out = Self::default();
        let Ok(spaces) = std::fs::read_dir(data_dir.join("data")) else {
            return out;
        };
        for space in spaces.flatten() {
            let root = space.path().join("dispense_behavior");
            let name = space.file_name().to_string_lossy().into_owned();
            out.read_dir(&root, &name, "");
        }
        out
    }

    fn read_dir(&mut self, dir: &Path, space: &str, prefix: &str) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = e.path();
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if path.is_dir() {
                self.read_dir(&path, space, &format!("{prefix}{stem}/"));
                continue;
            }
            if path.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let list = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string()))
                .and_then(|v| Behavior::parse_list(&v));
            let key = format!("{space}:{prefix}{stem}");
            match list {
                Ok(list) => {
                    self.sets.insert(key, list.into());
                }
                Err(e) => tracing::warn!("dispense_behavior {key}: {e}"),
            }
        }
    }

    /// Компоненты предмета по умолчанию (`reports/minecraft/components/item`).
    pub fn learn(&mut self, item: &str, text: &str) {
        // Полный разбор только там, где есть что запомнить.
        let plain = format!("\"{COMPONENT}\": \"{DEFAULT}\"");
        if text.contains(&plain) && !text.contains("\"minecraft:equippable\"") {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(text) else {
            return;
        };
        let comps = &v["components"];
        if let Some(key) = comps[COMPONENT].as_str().filter(|k| *k != DEFAULT) {
            self.items.insert(item.to_owned(), ns(key));
        }
        let eq = &comps["minecraft:equippable"];
        if let Some(slot) = eq["slot"].as_str() {
            let allowed = match &eq["allowed_entities"] {
                Value::String(one) => Some(vec![one.clone()]),
                Value::Array(list) => Some(
                    list.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect(),
                ),
                _ => None,
            };
            self.equips.insert(
                item.to_owned(),
                Equip {
                    slot: slot.to_owned(),
                    allowed,
                    dispensable: eq["dispensable"].as_bool().unwrap_or(true),
                },
            );
        }
    }

    pub fn set(&self, key: &str) -> Arc<[Behavior]> {
        self.sets.get(&ns(key)).cloned().unwrap_or_default()
    }

    /// Действия предмета без своего компонента.
    pub fn for_item(&self, item: &str) -> Arc<[Behavior]> {
        self.set(self.items.get(item).map_or(DEFAULT, String::as_str))
    }

    /// Действия стопки: компонент стопки, снятый компонент или предмет.
    pub fn for_stack(&self, item: &str, extra: u32) -> Arc<[Behavior]> {
        if extra == 0 {
            return self.for_item(item);
        }
        let e = chunkwake_protocol::components::get(extra);
        if let Some((_, text)) = e.other.iter().find(|(name, _)| name == COMPONENT) {
            let Some(tag) = crate::snbt::parse_value(text) else {
                return Arc::default();
            };
            return match crate::stack_nbt::tag_to_json(&tag) {
                Value::String(key) => self.set(&key),
                list => Behavior::parse_list(&list).unwrap_or_default().into(),
            };
        }
        if e.removed.iter().any(|n| n == COMPONENT) {
            return Arc::default();
        }
        self.for_item(item)
    }

    /// `Equippable` предмета по умолчанию.
    pub fn equip(&self, item: &str) -> Option<&Equip> {
        self.equips.get(item)
    }
}

/// `DispenserBlock.getDispensePosition(source, scale, offset)`.
pub fn position(pos: [i32; 3], d: [i32; 3], scale: f64, offset: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| f64::from(pos[i]) + 0.5 + scale * f64::from(d[i]) + offset[i])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn vanilla() -> Option<Dispense> {
        let data = std::env::var_os("CHUNKWAKE_DATA")?;
        let data = Path::new(&data);
        let mut d = Dispense::load(data);
        let items = data.join("reports/minecraft/components/item");
        for e in std::fs::read_dir(items).unwrap().flatten() {
            let path = e.path();
            let stem = path.file_stem().unwrap().to_str().unwrap().to_owned();
            let text = std::fs::read_to_string(&path).unwrap();
            d.learn(&format!("minecraft:{stem}"), &text);
        }
        Some(d)
    }

    /// Все 26 списков ванили разбираются, а предметы ведут к своим.
    #[test]
    fn vanilla_registry_parses() {
        let Some(d) = vanilla() else { return };
        assert_eq!(d.sets.len(), 27);
        assert_eq!(
            *d.for_item("minecraft:stone"),
            [Behavior::EquipSulfurCube, Behavior::DropItem]
        );
        assert_eq!(
            *d.for_item("minecraft:carved_pumpkin"),
            [
                Behavior::SpawnGolem,
                Behavior::EquipSulfurCube,
                Behavior::Equip
            ]
        );
        assert_eq!(*d.for_item("minecraft:shears"), [Behavior::Shear]);
        assert_eq!(
            *d.set(DROPPER),
            [Behavior::InsertIntoContainer, Behavior::DropItem]
        );
        let Behavior::ShootProjectile(shot) = &d.for_item("minecraft:blue_egg")[0] else {
            panic!("синее яйцо летит");
        };
        assert_eq!(
            (shot.power, shot.uncertainty, shot.offset),
            (1.1, 6.0, [0.0, 0.1, 0.0])
        );
        assert_eq!(shot.sound, "minecraft:block.dispenser.launch");
        let Behavior::ShootProjectile(shot) = &d.for_item("minecraft:wind_charge")[0] else {
            panic!("заряд ветра летит");
        };
        assert_eq!(shot.volume, Float::Constant(0.5));
        assert_eq!(shot.pitch, Float::Uniform(0.333_333_34, 0.5));
        assert_eq!(
            d.for_item("minecraft:honeycomb")[0],
            Behavior::TransformBlock(Transformer::Key("minecraft:honeycomb".into()))
        );
        let saddle = d.equip("minecraft:saddle").unwrap();
        assert_eq!(saddle.slot, "saddle");
        assert_eq!(
            saddle.allowed.as_deref(),
            Some(&["#minecraft:can_equip_saddle".to_owned()][..])
        );
        assert!(d.equip("minecraft:stone").is_none());
    }

    /// Компонент стопки важнее предмета: ключ, список на месте и снятый.
    #[test]
    fn stack_component_overrides_the_item() {
        use chunkwake_protocol::components::{Extra, intern};
        let mut d = Dispense::default();
        d.sets
            .insert(DEFAULT.into(), vec![Behavior::DropItem].into());
        d.sets
            .insert("minecraft:tnt".into(), vec![Behavior::SpawnTnt].into());
        let with = |text: &str| {
            intern(Extra {
                other: vec![(COMPONENT.into(), text.into())],
                ..Default::default()
            })
        };
        assert_eq!(*d.for_stack("minecraft:stone", 0), [Behavior::DropItem]);
        assert_eq!(
            *d.for_stack("minecraft:stone", with("\"tnt\"")),
            [Behavior::SpawnTnt]
        );
        assert_eq!(
            *d.for_stack(
                "minecraft:stone",
                with("[{type:\"minecraft:ignite\"},{type:\"drop_item\"}]")
            ),
            [Behavior::Ignite, Behavior::DropItem]
        );
        assert!(
            d.for_stack("minecraft:stone", with("\"no:such\""))
                .is_empty()
        );
        let bare = intern(Extra {
            removed: vec![COMPONENT.into()],
            ..Default::default()
        });
        assert!(d.for_stack("minecraft:stone", bare).is_empty());
    }

    #[test]
    fn bad_behaviours_are_refused() {
        let one = |v: Value| Behavior::parse_list(&json!([v]));
        assert!(one(json!({"type": "minecraft:explode"})).is_err());
        assert!(one(json!({"type": "shoot_projectile"})).is_err());
        assert!(
            one(
                json!({"type": "shoot_projectile", "offset": [0, 0, 0], "scale": 1,
                "uncertainty": 200, "power": 1})
            )
            .is_err()
        );
        assert!(Behavior::parse_list(&json!({"type": "drop_item"})).is_err());
    }

    #[test]
    fn float_providers_stay_in_range() {
        let t = Float::Trapezoid(0.8, 1.2, 0.0);
        assert!((t.sample([0.0, 0.0]) - 0.8).abs() < 1e-6);
        assert!((t.sample([1.0, 1.0]) - 1.2).abs() < 1e-6);
        assert!((t.sample([0.5, 0.5]) - 1.0).abs() < 1e-6);
        assert!((Float::Uniform(1.0, 3.0).sample([0.25, 0.0]) - 1.5).abs() < 1e-6);
        let n = Float::ClampedNormal(1.0, 5.0, 0.5, 1.5);
        for i in 0..20 {
            let v = n.sample([i as f32 / 20.0, i as f32 / 21.0]);
            assert!((0.5..=1.5).contains(&v));
        }
    }

    #[test]
    fn position_matches_get_dispense_position() {
        let at = position([10, 200, 8], [1, 0, 0], 0.7, [0.0, 0.1, 0.0]);
        assert!((at[0] - 11.2).abs() < 1e-9);
        assert!((at[1] - 200.6).abs() < 1e-9);
        assert!((at[2] - 8.5).abs() < 1e-9);
    }
}
