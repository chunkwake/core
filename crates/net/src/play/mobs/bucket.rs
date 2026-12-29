//! Моб в предмете: `Bucketable` и `applyComponentsFromItemStack`.

use super::*;
use chunkwake_protocol::components::DYE_COLORS;
use chunkwake_world::nbt::{Compound, Tag};

/// Перечисления в порядке их номеров в NBT моба.
const AXOLOTL: &[&str] = &["lucy", "wild", "gold", "cyan", "blue"];
const PARROT: &[&str] = &["red_blue", "blue", "green", "yellow_blue", "gray"];
const LLAMA: &[&str] = &["creamy", "white", "brown", "gray"];
const HORSE: &[&str] = &[
    "white",
    "creamy",
    "chestnut",
    "brown",
    "black",
    "gray",
    "dark_brown",
];
/// `TropicalFish.Pattern.packedId`.
const FISH: &[(&str, i32)] = &[
    ("kob", 0),
    ("sunstreak", 0x100),
    ("snooper", 0x200),
    ("dasher", 0x300),
    ("brinely", 0x400),
    ("spotty", 0x500),
    ("flopper", 1),
    ("stripey", 0x101),
    ("glitter", 0x201),
    ("blockfish", 0x301),
    ("betty", 0x401),
    ("clayfish", 0x501),
];

fn index(list: &[&str], value: &str) -> Option<i32> {
    list.iter().position(|v| *v == value).map(|i| i as i32)
}

/// `applyImplicitComponent` вида `kind`: компоненты предмета ключами NBT моба.
/// Чужие виду компоненты пропускаются.
pub(super) fn variant_nbt(parts: &[(String, String)], kind: &str) -> Compound {
    let mut out = Compound::new();
    let kind = kind.trim_start_matches("minecraft:");
    let mut fish = [None::<i32>; 3];
    for (name, value) in parts {
        let name = name.trim_start_matches("minecraft:");
        let Some((_, what)) = name.split_once('/').filter(|(owner, _)| *owner == kind) else {
            continue;
        };
        let value = value.trim_matches('"').trim_start_matches("minecraft:");
        let number = |list| index(list, value).map(|v| ("Variant", Tag::Int(v)));
        let entry = match (kind, what) {
            ("axolotl", "variant") => number(AXOLOTL),
            ("parrot", "variant") => number(PARROT),
            ("llama", "variant") => number(LLAMA),
            // `setVariantAndMarkings`: узор остаётся случайным.
            ("horse", "variant") => index(HORSE, value).map(|v| {
                let markings = rand::random::<u32>() % 5;
                ("Variant", Tag::Int(v | (markings as i32) << 8))
            }),
            ("rabbit", "variant") => {
                let list = &["brown", "white", "black", "white_splotched", "gold", "salt"];
                let id = if value == "evil" {
                    Some(99)
                } else {
                    index(list, value)
                };
                id.map(|v| ("RabbitType", Tag::Int(v)))
            }
            ("fox" | "mooshroom", "variant") => Some(("Type", Tag::String(value.into()))),
            ("salmon", "size") => Some(("type", Tag::String(value.into()))),
            ("tropical_fish", part) => {
                let (at, id) = match part {
                    "pattern" => {
                        let known = FISH.iter().find(|(name, _)| *name == value);
                        (0, known.map(|(_, id)| *id))
                    }
                    "base_color" => (1, index(&DYE_COLORS, value)),
                    _ => (2, index(&DYE_COLORS, value)),
                };
                fish[at] = id;
                None
            }
            (_, "collar") => index(&DYE_COLORS, value).map(|v| ("CollarColor", Tag::Byte(v as i8))),
            (_, "color") => index(&DYE_COLORS, value).map(|v| ("Color", Tag::Byte(v as i8))),
            (_, "variant") => Some(("variant", Tag::String(format!("minecraft:{value}")))),
            (_, "sound_variant") => {
                Some(("sound_variant", Tag::String(format!("minecraft:{value}"))))
            }
            _ => None,
        };
        if let Some((key, tag)) = entry {
            out.insert(key.into(), tag);
        }
    }
    if fish.iter().any(Option::is_some) {
        let [pattern, base, over] = fish.map(|v| v.unwrap_or(0));
        out.insert(
            "Variant".into(),
            Tag::Int(pattern | base << 16 | over << 24),
        );
    }
    out
}

/// `copyFrom` в `saveToBucketTag`: вариант моба компонентами ведра.
fn bucket_variant(m: &Mob) -> Vec<(&'static str, &'static str)> {
    let dye = |v: i32| DYE_COLORS[(v & 15) as usize];
    match m.species {
        Species::Axolotl => AXOLOTL
            .get(usize::from(m.axolotl_variant))
            .map(|v| ("minecraft:axolotl/variant", *v))
            .into_iter()
            .collect(),
        Species::Salmon => vec![(
            "minecraft:salmon/size",
            match m.salmon_size {
                0 => "small",
                2 => "large",
                _ => "medium",
            },
        )],
        Species::TropicalFish => {
            let v = m.tropical_variant;
            let pattern = FISH.iter().find(|(_, id)| *id == v & 0xFFFF);
            vec![
                (
                    "minecraft:tropical_fish/pattern",
                    pattern.map_or("kob", |p| p.0),
                ),
                ("minecraft:tropical_fish/base_color", dye(v >> 16 & 255)),
                ("minecraft:tropical_fish/pattern_color", dye(v >> 24 & 255)),
            ]
        }
        _ => Vec::new(),
    }
}

/// `Bucketable.saveToBucketTag`: запись ведра с мобом. `full` — NBT моба.
fn bucket_nbt(m: &Mob, bucket: &str, full: &Compound) -> Compound {
    let mut tag = Compound::new();
    // Флаги уходят только поднятыми.
    for key in [
        "NoAI",
        "Silent",
        "NoGravity",
        "Glowing",
        "Invulnerable",
        "PersistenceRequired",
    ] {
        if matches!(full.get(key), Some(Tag::Byte(v)) if *v != 0) {
            tag.insert(key.into(), Tag::Byte(1));
        }
    }
    tag.insert("Health".into(), Tag::Float(m.health));
    if matches!(m.species, Species::Axolotl | Species::Tadpole) {
        tag.insert("Age".into(), Tag::Int(m.age));
        tag.insert("AgeLocked".into(), Tag::Byte(i8::from(m.age_locked)));
    }
    if m.species == Species::SulfurCube {
        tag.insert("age".into(), Tag::Int(m.age));
        tag.insert("age_locked".into(), Tag::Byte(i8::from(m.age_locked)));
    }
    let mut parts = Compound::new();
    parts.insert("minecraft:bucket_entity_data".into(), Tag::Compound(tag));
    for (name, value) in bucket_variant(m) {
        parts.insert(name.into(), Tag::String(value.into()));
    }
    if let Some(name) = &m.custom_name {
        parts.insert("minecraft:custom_name".into(), Tag::String(name.clone()));
    }
    Compound::from([
        ("id".into(), Tag::String(bucket.into())),
        ("count".into(), Tag::Int(1)),
        ("components".into(), Tag::Compound(parts)),
    ])
}

#[own_unit]
impl PlayPlan {
    /// Ведро с этим мобом (`bucketMobPickup`).
    pub(super) fn bucket_stack(&self, m: &Mob, bucket: &str) -> Option<Stack> {
        let full = mob_to_nbt(m, &self.survival.effects, &self.item_names);
        crate::stack_nbt::from_nbt(&bucket_nbt(m, bucket, &full), |name| self.item_id(name))
    }

    /// `MobBucketItem.spawn`: моб из ведра со всем, что оно о нём помнит, и
    /// его голос. `at` — низ клетки по центру.
    pub(in crate::play) fn spawn_from_bucket(
        &self,
        species: Species,
        at: [f64; 3],
        st: Stack,
    ) -> Option<i32> {
        let yaw = rand::random::<f32>() * 360.0 - 180.0;
        let id = if species == Species::SulfurCube {
            self.spawn_sulfur_from_bucket(at, yaw, st)?
        } else {
            let mut nbt = self.item_entity_nbt(st, species.name());
            let extra = chunkwake_protocol::components::get(st.extra);
            let kept = extra.bucket_entity.as_deref();
            if let Some(tag) = kept.and_then(crate::stack_nbt::net_to_compound) {
                nbt.extend(tag);
            }
            self.spawn_mob_with(species, at, yaw, false, Some("BUCKET"), |m| {
                self.apply_mob_nbt(m, &nbt);
            })?
        };
        let voice = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&id)
                .map(|e| (e.mob.sound("ambient"), e.mob.volume(), e.mob.is_baby()))
        };
        // У куба голоса нет, у прочих `getVoicePitch`.
        if let Some((sound, volume, baby)) = voice {
            let spread = (rand::random::<f32>() - rand::random::<f32>()) * 0.2;
            let pitch = spread + if baby { 1.5 } else { 1.0 };
            self.play_sound(None, &sound, crate::sounds::NEUTRAL, at, volume, pitch);
        }
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(list: &[(&str, &str)]) -> Vec<(String, String)> {
        let own = |(k, v): &(&str, &str)| (format!("minecraft:{k}"), format!("\"{v}\""));
        list.iter().map(own).collect()
    }

    /// Ведро и моб помнят один и тот же вид: номера — `Axolotl.Variant`,
    /// `TropicalFish.packVariant`.
    #[test]
    fn bucket_variant_survives_the_round_trip() {
        let mut fish = Mob::new(Species::TropicalFish, [0.0; 3], 1);
        // Клоун: `stripey`, оранжевый с белым.
        fish.tropical_variant = 0x101 | 1 << 16;
        let kept: Vec<_> = bucket_variant(&fish);
        assert_eq!(kept[0].1, "stripey");
        assert_eq!((kept[1].1, kept[2].1), ("orange", "white"));
        let list: Vec<_> = kept
            .iter()
            .map(|(k, v)| (k.to_string(), format!("\"{v}\"")))
            .collect();
        let nbt = variant_nbt(&list, "minecraft:tropical_fish");
        assert_eq!(nbt.get("Variant"), Some(&Tag::Int(fish.tropical_variant)));
        let nbt = variant_nbt(&parts(&[("axolotl/variant", "blue")]), "minecraft:axolotl");
        assert_eq!(nbt.get("Variant"), Some(&Tag::Int(4)));
    }

    /// Компонент чужого вида моба не трогает.
    #[test]
    fn foreign_variant_is_ignored() {
        let list = parts(&[("cow/variant", "cold"), ("sheep/color", "red")]);
        assert!(variant_nbt(&list, "minecraft:pig").is_empty());
        let cow = variant_nbt(&list, "minecraft:cow");
        assert_eq!(
            cow.get("variant"),
            Some(&Tag::String("minecraft:cold".into()))
        );
        let sheep = variant_nbt(&list, "minecraft:sheep");
        assert_eq!(sheep.get("Color"), Some(&Tag::Byte(14)));
    }

    /// `saveDefaultDataToBucketTag`: здоровье всегда, флаги — поднятые, возраст
    /// — у аксолотля и головастика.
    #[test]
    fn bucket_keeps_health_and_age() {
        let mut m = Mob::new(Species::Axolotl, [0.0; 3], 1);
        m.health = 5.0;
        m.age = -300;
        let full = Compound::from([
            ("NoAI".into(), Tag::Byte(1)),
            ("Silent".into(), Tag::Byte(0)),
        ]);
        let nbt = bucket_nbt(&m, "minecraft:axolotl_bucket", &full);
        let Some(Tag::Compound(parts)) = nbt.get("components") else {
            panic!("нет компонентов")
        };
        let Some(Tag::Compound(kept)) = parts.get("minecraft:bucket_entity_data") else {
            panic!("нет данных моба")
        };
        assert_eq!(kept.get("Health"), Some(&Tag::Float(5.0)));
        assert_eq!(kept.get("Age"), Some(&Tag::Int(-300)));
        assert_eq!(kept.get("NoAI"), Some(&Tag::Byte(1)));
        assert!(!kept.contains_key("Silent"));
    }
}
