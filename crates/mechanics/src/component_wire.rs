//! Сетевой вид компонентов предмета, у которых нет своего поля в `Extra`.
//!
//! Сервер не вникает в их смысл, но клиент должен их получить: они задают
//! подсказку, удар, модель и починку. Форматы — `STREAM_CODEC` классов
//! `DataComponents`; компонент без своего кодека ваниль шлёт как NBT
//! (`ByteBufCodecs.fromCodecWithRegistries`).

use std::collections::HashMap;
use std::sync::OnceLock;

use chunkwake_protocol::{Writer, components};
use chunkwake_world::nbt::{self, Compound, Tag};

/// Форма значения: из NBT в байты пакета.
enum Wire {
    Nbt,
    Unit,
    Bool(bool),
    Int(i32),
    Float(f32),
    /// Имена по порядку номеров; `(имя, номер)` — для перечислений с пропусками.
    Enum(&'static [(&'static str, i32)]),
    /// `ByteBufCodecs.holderRegistry`: номер записи реестра.
    Entry(&'static str),
    /// `ByteBufCodecs.holder`: номер + 1 (0 — запись на месте, её не шлём).
    Holder(&'static str),
    /// `ByteBufCodecs.holderSet`: 0 и тег или число + 1 и номера.
    Set(&'static str),
    /// `Holder<SoundEvent>`: номер + 1 или 0 и звук со своей дальностью.
    Sound,
    /// `ResolvableInt` и `ResolvableFloat`: число или имя поставщика.
    IntOrKey,
    FloatOrKey,
    Optional(&'static Wire),
    List(&'static Wire),
    Record(&'static [(&'static str, Wire)]),
}

use Wire::*;

const DYE: Wire = Enum(&[
    ("white", 0),
    ("orange", 1),
    ("magenta", 2),
    ("light_blue", 3),
    ("yellow", 4),
    ("lime", 5),
    ("pink", 6),
    ("gray", 7),
    ("light_gray", 8),
    ("cyan", 9),
    ("purple", 10),
    ("blue", 11),
    ("brown", 12),
    ("green", 13),
    ("red", 14),
    ("black", 15),
]);

const SWING: Wire = Record(&[
    ("type", Enum(&[("whack", 1), ("none", 0), ("stab", 2)])),
    ("duration", Int(6)),
]);

const CONDITION: Wire = Record(&[
    ("max_duration_ticks", Int(0)),
    ("min_speed", Float(0.0)),
    ("min_relative_speed", Float(0.0)),
]);

const DAMAGE_REDUCTION: Wire = Record(&[
    ("horizontal_blocking_angle", Float(90.0)),
    ("type", Optional(&Set("damage_type"))),
    ("base", Float(0.0)),
    ("factor", Float(0.0)),
]);

fn wire(name: &str) -> Option<Wire> {
    Some(match name.strip_prefix("minecraft:")? {
        "intangible_projectile"
        | "dispense_behavior"
        | "map_decorations"
        | "debug_stick_state"
        | "lock" => Nbt,
        "waxed" | "creative_slot_lock" => Unit,
        "use_effects" => Record(&[
            ("can_sprint", Bool(false)),
            ("interact_vibrations", Bool(true)),
            ("speed_multiplier", Float(0.2)),
        ]),
        "minimum_attack_charge" | "potion_duration_scale" => Float(0.0),
        "additional_trade_cost" => Int(0),
        "damage_type" => Entry("damage_type"),
        "weapon" => Record(&[
            ("item_damage_per_attack", Int(1)),
            ("disable_blocking_for_seconds", Float(0.0)),
        ]),
        "attack_range" => Record(&[
            ("min_reach", Float(0.0)),
            ("max_reach", Float(3.0)),
            ("min_creative_reach", Float(0.0)),
            ("max_creative_reach", Float(5.0)),
            ("hitbox_margin", Float(0.3)),
            ("mob_factor", Float(1.0)),
        ]),
        "repairable" => Record(&[("items", Set("item"))]),
        "blocks_attacks" => Record(&[
            ("block_delay_seconds", Float(0.0)),
            ("disable_cooldown_scale", Float(1.0)),
            ("damage_reductions", List(&DAMAGE_REDUCTION)),
            (
                "item_damage",
                Record(&[
                    ("threshold", Float(1.0)),
                    ("base", Float(0.0)),
                    ("factor", Float(1.0)),
                ]),
            ),
            ("bypassed_by", Optional(&Set("damage_type"))),
            ("block_sound", Optional(&Sound)),
            ("disabled_sound", Optional(&Sound)),
        ]),
        "piercing_weapon" => Record(&[
            ("deals_knockback", Bool(true)),
            ("dismounts", Bool(false)),
            ("sound", Optional(&Sound)),
            ("hit_sound", Optional(&Sound)),
        ]),
        "kinetic_weapon" => Record(&[
            ("contact_cooldown_ticks", Int(10)),
            ("delay_ticks", Int(0)),
            ("dismount_conditions", Optional(&CONDITION)),
            ("knockback_conditions", Optional(&CONDITION)),
            ("damage_conditions", Optional(&CONDITION)),
            ("forward_movement", Float(0.0)),
            ("damage_multiplier", Float(1.0)),
            ("sound", Optional(&Sound)),
            ("hit_sound", Optional(&Sound)),
        ]),
        "attack_animation" | "interact_animation" => SWING,
        "block_transformer" => Entry("block_transformer"),
        "villager_food" => Record(&[("nutrition", Int(0))]),
        "provides_trim_material" => Holder("trim_material"),
        "provides_banner_patterns" => Set("banner_pattern"),
        "provides_pottery_pattern" => Entry("decorated_pot_pattern"),
        "break_sound" => Sound,
        "compostable" => Record(&[("layers", IntOrKey)]),
        "cooking_fuel" => Record(&[("burn_time", IntOrKey), ("speed_multiplier", FloatOrKey)]),
        "brewing_fuel" => Record(&[("uses", IntOrKey), ("speed_multiplier", FloatOrKey)]),
        "mob_visibility" => Record(&[
            ("targeting_entity_types", Set("entity_type")),
            ("visibility", Float(0.0)),
        ]),
        "dye"
        | "wolf/collar"
        | "cat/collar"
        | "sheep/color"
        | "shulker/color"
        | "cushion/color"
        | "tropical_fish/base_color"
        | "tropical_fish/pattern_color" => DYE,
        "villager/variant" => Entry("villager_type"),
        "wolf/variant" => Entry("wolf_variant"),
        "wolf/sound_variant" => Entry("wolf_sound_variant"),
        "pig/variant" => Entry("pig_variant"),
        "pig/sound_variant" => Entry("pig_sound_variant"),
        "cow/variant" => Entry("cow_variant"),
        "cow/sound_variant" => Entry("cow_sound_variant"),
        "chicken/variant" => Entry("chicken_variant"),
        "chicken/sound_variant" => Entry("chicken_sound_variant"),
        "zombie_nautilus/variant" => Entry("zombie_nautilus_variant"),
        "frog/variant" => Entry("frog_variant"),
        "cat/variant" => Entry("cat_variant"),
        "cat/sound_variant" => Entry("cat_sound_variant"),
        "painting/variant" => Holder("painting_variant"),
        "fox/variant" => Enum(&[("red", 0), ("snow", 1)]),
        "salmon/size" => Enum(&[("small", 0), ("medium", 1), ("large", 2)]),
        "parrot/variant" => Enum(&[
            ("red_blue", 0),
            ("blue", 1),
            ("green", 2),
            ("yellow_blue", 3),
            ("gray", 4),
        ]),
        // `Pattern.packedId`: размер рыбы и номер узора со сдвигом 8.
        "tropical_fish/pattern" => Enum(&[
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
        ]),
        "mooshroom/variant" => Enum(&[("red", 0), ("brown", 1)]),
        "rabbit/variant" => Enum(&[
            ("brown", 0),
            ("white", 1),
            ("black", 2),
            ("white_splotched", 3),
            ("gold", 4),
            ("salt", 5),
            ("evil", 99),
        ]),
        "horse/variant" => Enum(&[
            ("white", 0),
            ("creamy", 1),
            ("chestnut", 2),
            ("brown", 3),
            ("black", 4),
            ("gray", 5),
            ("dark_brown", 6),
        ]),
        "llama/variant" => Enum(&[("creamy", 0), ("white", 1), ("brown", 2), ("gray", 3)]),
        "axolotl/variant" => Enum(&[
            ("lucy", 0),
            ("wild", 1),
            ("gold", 2),
            ("cyan", 3),
            ("blue", 4),
        ]),
        _ => return None,
    })
}

type Registries = HashMap<String, HashMap<String, i32>>;
static REGISTRIES: OnceLock<Registries> = OnceLock::new();

/// Реестры, на записи которых ссылаются компоненты: имя → запись → номер в сети.
pub fn install_registries(all: Registries) {
    let _ = REGISTRIES.set(all);
}

/// Реестры, нужные [`install_registries`]: встроенные и отправляемые клиенту.
pub const REGISTRY_NAMES: &[&str] = &[
    "damage_type",
    "item",
    "entity_type",
    "sound_event",
    "block_transformer",
    "decorated_pot_pattern",
    "trim_material",
    "banner_pattern",
    "painting_variant",
    "villager_type",
    "wolf_variant",
    "wolf_sound_variant",
    "pig_variant",
    "pig_sound_variant",
    "cow_variant",
    "cow_sound_variant",
    "chicken_variant",
    "chicken_sound_variant",
    "zombie_nautilus_variant",
    "frog_variant",
    "cat_variant",
    "cat_sound_variant",
];

fn namespaced(name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

fn entry(registry: &str, name: &str) -> Option<i32> {
    REGISTRIES
        .get()?
        .get(registry)?
        .get(&namespaced(name))
        .copied()
}

fn number(tag: &Tag) -> Option<f64> {
    match tag {
        Tag::Float(v) => Some(f64::from(*v)),
        Tag::Double(v) => Some(*v),
        other => other.as_i64().map(|v| v as f64),
    }
}

/// `tag` — `None`, если поля нет: берётся значение по умолчанию.
fn write(w: &mut Writer, wire: &Wire, tag: Option<&Tag>) -> Option<()> {
    match wire {
        Unit => {}
        Nbt => w.buf.extend_from_slice(&nbt::write_network_tag(tag?)),
        Bool(default) => {
            w.bool(tag.map_or(Some(*default), |t| t.as_i64().map(|v| v != 0))?);
        }
        Int(default) => {
            w.var_int(tag.map_or(Some(*default), |t| number(t).map(|v| v as i32))?);
        }
        Float(default) => {
            w.f32(tag.map_or(Some(*default), |t| number(t).map(|v| v as f32))?);
        }
        Enum(names) => {
            let id = match tag {
                None => names[0].1,
                Some(tag) => names.iter().find(|(n, _)| Some(*n) == tag.as_str())?.1,
            };
            w.var_int(id);
        }
        Entry(registry) => {
            w.var_int(entry(registry, tag?.as_str()?)?);
        }
        Holder(registry) => {
            w.var_int(entry(registry, tag?.as_str()?)? + 1);
        }
        Set(registry) => match tag? {
            Tag::String(one) => match one.strip_prefix('#') {
                Some(tag) => {
                    w.var_int(0).string(&namespaced(tag));
                }
                None => {
                    w.var_int(2).var_int(entry(registry, one)?);
                }
            },
            other => {
                let names = other.as_list()?;
                w.var_int(names.len() as i32 + 1);
                for name in names {
                    w.var_int(entry(registry, name.as_str()?)?);
                }
            }
        },
        Sound => match tag? {
            Tag::Compound(direct) => {
                let name = namespaced(direct.get("sound_id")?.as_str()?);
                w.var_int(0).string(&name);
                match direct.get("range") {
                    Some(range) => w.bool(true).f32(number(range)? as f32),
                    None => w.bool(false),
                };
            }
            name => {
                w.var_int(entry("sound_event", name.as_str()?)? + 1);
            }
        },
        IntOrKey | FloatOrKey => match tag? {
            Tag::String(key) => {
                w.bool(false).string(&namespaced(key));
            }
            value => {
                let value = number(value)?;
                w.bool(true);
                match wire {
                    IntOrKey => w.i32(value as i32),
                    _ => w.f32(value as f32),
                };
            }
        },
        Optional(inner) => {
            w.bool(tag.is_some());
            if tag.is_some() {
                write(w, inner, tag)?;
            }
        }
        List(inner) => {
            // Список с умолчанием — только `damage_reductions`: один заслон.
            const FRONT: Wire = Record(&[
                ("", Float(90.0)),
                ("", Optional(&Unit)),
                ("", Float(0.0)),
                ("", Float(1.0)),
            ]);
            match tag {
                None => {
                    w.var_int(1);
                    write(w, &FRONT, Some(&Tag::Compound(Compound::new())))?;
                }
                Some(list) => {
                    let list = list.as_list()?;
                    w.var_int(list.len() as i32);
                    for value in list {
                        write(w, inner, Some(value))?;
                    }
                }
            }
        }
        Record(fields) => {
            let empty = Compound::new();
            let map = tag.map_or(Some(&empty), Tag::as_compound)?;
            for (name, field) in *fields {
                write(w, field, map.get(*name))?;
            }
        }
    }
    Some(())
}

/// Компонент в виде, готовом для пакета: номер типа и тело. `None` — ваниль
/// такое значение не прочла бы или компонент серверу неизвестен.
pub fn encode(name: &str, tag: &Tag) -> Option<(i32, Vec<u8>)> {
    let kind = components::component_type_id(name)?;
    let mut w = Writer::new();
    write(&mut w, &wire(name)?, Some(tag))?;
    Some((kind, w.buf))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(name: &str, snbt: &str) -> Vec<u8> {
        let tag = crate::snbt::parse_value(snbt).unwrap();
        let mut w = Writer::new();
        write(&mut w, &wire(name).unwrap(), Some(&tag)).unwrap();
        w.buf
    }

    /// `SwingAnimation.STREAM_CODEC`: вид и длительность, у пропущенных полей —
    /// значения `SwingAnimation.DEFAULT`.
    #[test]
    fn swing_animation_fills_defaults() {
        let name = "minecraft:attack_animation";
        assert_eq!(bytes(name, r#"{type:"stab",duration:9}"#), [2, 9]);
        assert_eq!(bytes(name, "{}"), [1, 6]);
    }

    /// Чужое значение не уходит: клиент разорвал бы связь.
    #[test]
    fn wrong_value_is_not_sent() {
        let mut w = Writer::new();
        let wire = wire("minecraft:attack_animation").unwrap();
        assert!(write(&mut w, &wire, Some(&Tag::String("stab".into()))).is_none());
    }
}
