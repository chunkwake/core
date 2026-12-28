//! Тесты NBT предметов.

use super::*;

/// Тесты делят глобальный реестр эффектов (`components::set_effects`):
/// параллельный прогон иначе затирает имена эффектов друг друга.
static EFFECTS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn effects_guard() -> std::sync::MutexGuard<'static, ()> {
    EFFECTS_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// По стопке на компонент: line, NBT и сеть туда-обратно без потерь.
#[test]
fn every_component_survives_line_nbt_and_network() {
    use chunkwake_protocol::inventory::{read_stack, write_stack};
    use chunkwake_protocol::{Reader, Writer, components as c};
    use std::sync::atomic::Ordering::Relaxed;

    let _effects = effects_guard();
    c::install_component_types(&std::collections::HashMap::from([
        ("minecraft:enchantments".into(), 12),
        ("minecraft:lore".into(), 3),
    ]));
    for (id, component) in [
        &c::ENCHANTMENTS_COMPONENT,
        &c::STORED_ENCHANTMENTS_COMPONENT,
        &c::CUSTOM_NAME_COMPONENT,
        &c::LORE_COMPONENT,
        &c::CUSTOM_DATA_COMPONENT,
        &c::CONTAINER_COMPONENT,
        &c::BUNDLE_CONTENTS_COMPONENT,
        &c::CHARGED_PROJECTILES_COMPONENT,
        &c::USE_REMAINDER_COMPONENT,
        &c::MAX_STACK_SIZE_COMPONENT,
        &c::MAX_DAMAGE_COMPONENT,
        &c::ENCHANTABLE_COMPONENT,
        &c::GLIDER_COMPONENT,
        &c::DAMAGE_RESISTANT_COMPONENT,
        &c::JUKEBOX_PLAYABLE_COMPONENT,
        &c::LODESTONE_TRACKER_COMPONENT,
        &c::ITEM_NAME_COMPONENT,
        &c::ITEM_MODEL_COMPONENT,
        &c::TOOLTIP_STYLE_COMPONENT,
        &c::GLINT_OVERRIDE_COMPONENT,
        &c::DYED_COLOR_COMPONENT,
        &c::INSTRUMENT_COMPONENT,
        &c::POTION_CONTENTS_COMPONENT,
        &c::RECIPES_COMPONENT,
        &c::CONTAINER_LOOT_COMPONENT,
        &c::MAP_ID_COMPONENT,
        &c::REPAIR_COST_COMPONENT,
        &c::UNBREAKABLE_COMPONENT,
    ]
    .into_iter()
    .enumerate()
    {
        component.store(400 + id as i32, Relaxed);
    }
    chunkwake_protocol::inventory::DAMAGE_COMPONENT.store(399, Relaxed);
    c::set_enchantments(vec![
        "minecraft:efficiency".into(),
        "minecraft:unbreaking".into(),
    ]);
    c::set_damage_types(vec!["minecraft:in_fire".into()]);
    c::set_jukebox_songs(vec!["minecraft:cat".into()]);
    c::set_instruments(vec!["minecraft:ponder_goat_horn".into()]);
    c::set_potions(vec!["minecraft:water".into()]);

    let names = |id: i32| Some(format!("minecraft:i{id}"));
    let ids = |name: &str| name.strip_prefix("minecraft:i")?.parse::<i32>().ok();
    let stack = |item: i32, e: Extra| Stack {
        extra: c::intern(e),
        ..Stack::new(item, 1)
    };
    let enchanted = Stack {
        damage: 7,
        ..stack(
            2,
            Extra {
                enchantments: vec![(0, 5), (1, 3)],
                custom_name: Some(r#"{"text":"Кирка"}"#.into()),
                max_damage: Some(5000),
                ..Extra::default()
            },
        )
    };
    let nested = stack(
        3,
        Extra {
            bundle: vec![enchanted, Stack::new(4, 9)],
            bundle_selected: -1,
            ..Extra::default()
        },
    );
    let cases = [
        Extra {
            container: vec![Some(enchanted), None, Some(nested), Some(Stack::new(5, 64))],
            ..Extra::default()
        },
        Extra {
            bundle: vec![enchanted],
            bundle_selected: -1,
            ..Extra::default()
        },
        Extra {
            charged: vec![enchanted],
            ..Extra::default()
        },
        Extra {
            use_remainder: Some(enchanted),
            ..Extra::default()
        },
        Extra {
            max_stack_size: Some(16),
            ..Extra::default()
        },
        Extra {
            max_damage: Some(300),
            ..Extra::default()
        },
        Extra {
            enchantable: Some(15),
            ..Extra::default()
        },
        Extra {
            glider: true,
            ..Extra::default()
        },
        Extra {
            damage_resistant: Some(vec!["#minecraft:is_fire".into()]),
            ..Extra::default()
        },
        Extra {
            damage_resistant: Some(vec!["minecraft:in_fire".into()]),
            ..Extra::default()
        },
        Extra {
            jukebox_playable: Some("minecraft:cat".into()),
            ..Extra::default()
        },
        Extra {
            lodestone: Some(c::Lodestone {
                target: Some(("minecraft:the_nether".into(), [-30_000, -64, 12])),
                tracked: true,
            }),
            ..Extra::default()
        },
        Extra {
            lodestone: Some(c::Lodestone {
                target: None,
                tracked: false,
            }),
            ..Extra::default()
        },
        Extra {
            removed: vec!["minecraft:lore".into()],
            ..Extra::default()
        },
        Extra {
            custom_data: Some(compound_to_net(&Compound::from([(
                "k".into(),
                Tag::Long(1 << 40),
            )]))),
            ..Extra::default()
        },
        Extra {
            item_name: Some(r#""Камень""#.into()),
            item_model: Some("minecraft:apple".into()),
            tooltip_style: Some("minecraft:default".into()),
            glint_override: Some(true),
            dyed_color: Some(0x12_34_56),
            instrument: Some(0),
            unbreakable: true,
            repair_cost: 3,
            map_id: Some(4),
            ..Extra::default()
        },
        Extra {
            stored: vec![(1, 2)],
            lore: vec![r#""строка""#.into()],
            potion: Some(0),
            potion_color: Some(255),
            potion_name: Some("healing".into()),
            ..Extra::default()
        },
        Extra {
            recipes: vec!["minecraft:stick".into()],
            container_loot: Some(r#"{loot_table:"minecraft:chests/igloo",seed:42L}"#.into()),
            ..Extra::default()
        },
    ];
    for e in cases {
        let s = stack(1, e);
        let line = to_line(s, "minecraft:i1");
        assert_eq!(from_line(&line, ids), Some(s), "line: {line}");
        let nbt = named_nbt(s, "minecraft:i1", &names).unwrap();
        assert_eq!(from_nbt(&nbt, ids), Some(s), "nbt: {nbt:?}");
        let mut w = Writer::new();
        write_stack(&mut w, Some(s));
        let mut r = Reader::new(&w.buf);
        let back = read_stack(&mut r).unwrap();
        assert_eq!(back, Some(s), "net: {line}");
        assert!(r.remaining().is_empty(), "хвост: {line}");
    }

    // Непонятые компоненты: в сеть не идут, но line и NBT их не теряют.
    let fish = stack(
        1,
        Extra {
            other: vec![("minecraft:axolotl/variant".into(), "\"cyan\"".into())],
            ..Extra::default()
        },
    );
    assert_eq!(from_line(&to_line(fish, "minecraft:i1"), ids), Some(fish));
    let nbt = named_nbt(fish, "minecraft:i1", &names).unwrap();
    assert_eq!(from_nbt(&nbt, ids), Some(fish));
}

/// Строка, как её шлёт Java: вложенные компоненты в `json`, компас и шалкер
/// (`setData`) в `nbt_components`.
#[test]
fn java_line_nested_json_and_nbt_components() {
    components::set_enchantments(vec![
        "minecraft:efficiency".into(),
        "minecraft:unbreaking".into(),
    ]);
    let ids = |name: &str| name.strip_prefix("minecraft:i")?.parse::<i32>().ok();
    let line = concat!(
        "minecraft:i1 1 {\"container\":[null,{\"item\":2,\"count\":3,\"damage\":4,\"extra\":0,",
        "\"json\":{\"max_stack_size\":5}}],\"nbt_components\":{\"minecraft:lodestone_tracker\":",
        "\"{target:{dimension:\\\"minecraft:overworld\\\",pos:[I;1,64,-2]},tracked:1b}\"}}"
    );
    let e = components::get(from_line(line, ids).unwrap().extra);
    let inner = e.container[1].unwrap();
    assert!(e.container[0].is_none());
    assert_eq!((inner.item, inner.count, inner.damage), (2, 3, 4));
    assert_eq!(components::get(inner.extra).max_stack_size, Some(5));
    let target = e.lodestone.as_ref().unwrap().target.clone().unwrap();
    assert_eq!(target, ("minecraft:overworld".into(), [1, 64, -2]));
    assert!(e.other.is_empty());
}

#[test]
fn hex_roundtrip() {
    let bytes: Vec<u8> = (0u8..=255).collect();
    let text = hex(&bytes);
    assert_eq!(text.len(), 512);
    assert_eq!(unhex(&text).as_deref(), Some(bytes.as_slice()));
    assert!(unhex("abc").is_none());
    assert!(unhex("zz").is_none());
    assert_eq!(hex(&[]), "");
    assert_eq!(unhex("").as_deref(), Some(&[][..]));
}

#[test]
fn banner_patterns_round_trip_through_playerdata() {
    components::set_banner_pattern_names(vec!["minecraft:stripe_bottom".into()]);
    let stack = Stack {
        extra: components::intern(Extra {
            banner_patterns: vec![(0, 14)],
            ..Default::default()
        }),
        ..Stack::new(7, 1)
    };
    let nbt = to_nbt(stack, "minecraft:white_banner").unwrap();
    let back = from_nbt(&nbt, |n| (n == "minecraft:white_banner").then_some(7)).unwrap();
    assert_eq!(back, stack);
}

#[test]
fn base_color_round_trips_through_playerdata() {
    components::set_banner_pattern_names(vec!["minecraft:stripe_bottom".into()]);
    let stack = Stack {
        extra: components::intern(Extra {
            banner_patterns: vec![(0, 14)],
            base_color: Some(14),
            ..Default::default()
        }),
        ..Stack::new(7, 1)
    };
    let nbt = to_nbt(stack, "minecraft:red_banner").unwrap();
    let back = from_nbt(&nbt, |n| (n == "minecraft:red_banner").then_some(7)).unwrap();
    assert_eq!(back, stack);
}

#[test]
fn rarity_round_trips_through_playerdata() {
    let stack = Stack {
        extra: components::intern(Extra {
            rarity: Some(3),
            ..Default::default()
        }),
        ..Stack::new(1, 1)
    };
    let nbt = to_nbt(stack, "minecraft:diamond_sword").unwrap();
    let back = from_nbt(&nbt, |n| (n == "minecraft:diamond_sword").then_some(1)).unwrap();
    assert_eq!(back, stack);
}

#[test]
fn note_block_sound_round_trips_through_playerdata() {
    let stack = Stack {
        extra: components::intern(Extra {
            note_block_sound: Some("minecraft:block.note_block.basedrum".into()),
            ..Default::default()
        }),
        ..Stack::new(7, 1)
    };
    let nbt = to_nbt(stack, "minecraft:player_head").unwrap();
    let back = from_nbt(&nbt, |n| (n == "minecraft:player_head").then_some(7)).unwrap();
    assert_eq!(back, stack);
}

#[test]
fn book_page_count_survives_playerdata_and_lectern_nbt() {
    let stack = Stack {
        extra: components::intern(Extra {
            book_pages: Some(5),
            ..Default::default()
        }),
        ..Stack::new(7, 1)
    };
    let nbt = to_nbt(stack, "minecraft:written_book").unwrap();
    assert_eq!(crate::redstone::book_pages(&nbt), 5);
    let restored = from_nbt(&nbt, |n| (n == "minecraft:written_book").then_some(7)).unwrap();
    assert_eq!(components::get(restored.extra).book_pages, Some(5));
}

#[test]
fn books_round_trip_through_nbt_and_bridge_line() {
    let book = components::Book {
        written: true,
        pages: vec![
            ("{\"text\":\"Hi\"}".into(), None),
            ("\"plain\"".into(), None),
        ],
        title: ("Title".into(), None),
        author: "Steve".into(),
        generation: 2,
        resolved: false,
    };
    let stack = Stack {
        extra: components::intern(Extra {
            book_pages: Some(2),
            book: Some(book),
            ..Default::default()
        }),
        ..Stack::new(7, 1)
    };
    let nbt = to_nbt(stack, "minecraft:written_book").unwrap();
    // Ваниль: страницы подписанной книги — JSON строкой в `{raw: ...}`.
    let comps = nbt.get("components").and_then(Tag::as_compound).unwrap();
    let content = comps
        .get("minecraft:written_book_content")
        .and_then(Tag::as_compound)
        .unwrap();
    assert_eq!(content.get("generation").and_then(Tag::as_i64), Some(2));
    assert_eq!(crate::redstone::book_pages(&nbt), 2);
    let id = |n: &str| (n == "minecraft:written_book").then_some(7);
    assert_eq!(from_nbt(&nbt, id).unwrap(), stack);
    let line = to_line(stack, "minecraft:written_book");
    assert!(line.contains("\"title\":\"Title\""), "{line}");
    assert_eq!(from_line(&line, id).unwrap(), stack);

    let draft = Stack {
        extra: components::intern(Extra {
            book_pages: Some(1),
            book: Some(components::Book::writable(vec![("a {b}".into(), None)])),
            ..Default::default()
        }),
        ..Stack::new(8, 1)
    };
    let id = |n: &str| (n == "minecraft:writable_book").then_some(8);
    let nbt = to_nbt(draft, "minecraft:writable_book").unwrap();
    assert_eq!(from_nbt(&nbt, id).unwrap(), draft);
    assert_eq!(
        from_line(&to_line(draft, "minecraft:writable_book"), id).unwrap(),
        draft
    );
}

#[test]
fn trim_round_trips_through_playerdata() {
    components::set_trim_names(
        vec!["minecraft:gold".into()],
        vec!["minecraft:coast".into()],
    );
    let stack = Stack {
        extra: components::intern(Extra {
            trim: Some((0, 0)),
            ..Default::default()
        }),
        ..Stack::new(7, 1)
    };
    let nbt = to_nbt(stack, "minecraft:diamond_chestplate").unwrap();
    let trim = nbt["components"].as_compound().unwrap()["minecraft:trim"]
        .as_compound()
        .unwrap();
    assert_eq!(trim["material"].as_str(), Some("minecraft:gold"));
    assert_eq!(
        from_nbt(&nbt, |name| (name == "minecraft:diamond_chestplate")
            .then_some(7)),
        Some(stack)
    );
}

#[test]
fn legacy_custom_model_data_and_unbreakable_round_trip() {
    let stack = Stack {
        extra: components::intern(Extra {
            custom_model_data: Some(components::CustomModelData::from_legacy(42)),
            unbreakable: true,
            ..Default::default()
        }),
        ..Stack::new(7, 1)
    };
    let id = |n: &str| (n == "minecraft:diamond_sword").then_some(7);
    let nbt = to_nbt(stack, "minecraft:diamond_sword").unwrap();
    let comps = nbt.get("components").and_then(Tag::as_compound).unwrap();
    let cmd = comps
        .get("minecraft:custom_model_data")
        .and_then(Tag::as_compound)
        .unwrap();
    assert_eq!(
        cmd.get("floats").and_then(Tag::as_list),
        Some(&[Tag::Float(42.0)][..])
    );
    assert_eq!(
        comps.get("minecraft:unbreakable"),
        Some(&Tag::Compound(Compound::new()))
    );
    assert_eq!(from_nbt(&nbt, id), Some(stack));

    let line = to_line(stack, "minecraft:diamond_sword");
    assert!(line.contains("\"custom_model_data\":42"), "{line}");
    assert!(line.contains("\"unbreakable\":true"), "{line}");
    assert_eq!(from_line(&line, id), Some(stack));
}

#[test]
fn custom_model_data_reads_first_float_and_unbreakable_by_presence() {
    let nbt = Compound::from([
        ("id".into(), Tag::String("minecraft:paper".into())),
        ("count".into(), Tag::Int(1)),
        (
            "components".into(),
            Tag::Compound(Compound::from([
                (
                    "minecraft:custom_model_data".into(),
                    Tag::Compound(Compound::from([
                        (
                            "floats".into(),
                            Tag::List(vec![Tag::Float(17.0), Tag::Float(99.0)]),
                        ),
                        ("flags".into(), Tag::List(vec![Tag::Byte(1)])),
                        ("strings".into(), Tag::List(vec![Tag::String("x".into())])),
                        ("colors".into(), Tag::List(vec![Tag::Int(0xff0000)])),
                    ])),
                ),
                (
                    "minecraft:unbreakable".into(),
                    Tag::Compound(Compound::new()),
                ),
            ])),
        ),
    ]);
    let stack = from_nbt(&nbt, |n| (n == "minecraft:paper").then_some(3)).unwrap();
    let e = components::get(stack.extra);
    assert_eq!(
        e.custom_model_data,
        Some(components::CustomModelData {
            floats: vec![17.0f32.to_bits(), 99.0f32.to_bits()],
            flags: vec![true],
            strings: vec!["x".into()],
            colors: vec![0xff0000],
        })
    );
    assert!(e.unbreakable);
    let line = to_line(stack, "minecraft:paper");
    assert!(line.contains("\"strings\":[\"x\"]"), "{line}");
    assert_eq!(
        from_line(&line, |n| (n == "minecraft:paper").then_some(3)),
        Some(stack)
    );
}

#[test]
fn lock_and_container_loot_round_trip_through_nbt_and_line() {
    let lock = r#"{items:"minecraft:paper"}"#;
    let loot = r#"{loot_table:"minecraft:chests/simple_dungeon",seed:42}"#;
    let stack = Stack {
        extra: components::intern(Extra {
            lock: Some(lock.into()),
            container_loot: Some(loot.into()),
            ..Default::default()
        }),
        ..Stack::new(7, 1)
    };
    let id = |n: &str| (n == "minecraft:shulker_box").then_some(7);
    let nbt = to_nbt(stack, "minecraft:shulker_box").unwrap();
    let comps = nbt.get("components").and_then(Tag::as_compound).unwrap();
    assert_eq!(
        comps.get("minecraft:lock").map(crate::snbt::format_tag),
        Some(lock.to_owned())
    );
    assert_eq!(from_nbt(&nbt, id).unwrap(), stack);

    let line = to_line(stack, "minecraft:shulker_box");
    assert_eq!(from_line(&line, id).unwrap(), stack);
}

#[test]
fn block_entity_data_round_trips_through_nbt_and_line() {
    components::set_block_entity_types(vec![
        "minecraft:jukebox".into(),
        "minecraft:chest".into(),
        "minecraft:sign".into(),
    ]);
    let data = Compound::from([(
        "RecordItem".into(),
        Tag::Compound(Compound::from([
            ("id".into(), Tag::String("minecraft:music_disc_cat".into())),
            ("count".into(), Tag::Int(1)),
        ])),
    )]);
    let stack = Stack {
        extra: components::intern(Extra {
            block_entity_data: Some(components::BlockEntityData {
                kind: 0,
                tag: compound_to_net(&data),
            }),
            ..Default::default()
        }),
        ..Stack::new(7, 1)
    };
    let id = |n: &str| (n == "minecraft:jukebox").then_some(7);
    let nbt = to_nbt(stack, "minecraft:jukebox").unwrap();
    let comps = nbt.get("components").and_then(Tag::as_compound).unwrap();
    let tag = comps
        .get("minecraft:block_entity_data")
        .and_then(Tag::as_compound)
        .unwrap();
    assert_eq!(
        tag.get("id").and_then(Tag::as_str),
        Some("minecraft:jukebox")
    );
    assert_eq!(tag.get("RecordItem"), data.get("RecordItem"));
    assert_eq!(from_nbt(&nbt, id).unwrap(), stack);
    let line = to_line(stack, "minecraft:jukebox");
    assert_eq!(from_line(&line, id).unwrap(), stack);
}

#[test]
fn entity_data_round_trips_through_nbt_and_line() {
    components::set_entity_types(vec![
        "minecraft:item_frame".into(),
        "minecraft:glow_item_frame".into(),
    ]);
    let data = Compound::from([
        ("ItemRotation".into(), Tag::Byte(3)),
        ("Invisible".into(), Tag::Byte(1)),
    ]);
    let stack = Stack {
        extra: components::intern(Extra {
            entity_data: Some(components::BlockEntityData {
                kind: 0,
                tag: compound_to_net(&data),
            }),
            ..Default::default()
        }),
        ..Stack::new(7, 1)
    };
    let id = |n: &str| (n == "minecraft:item_frame").then_some(7);
    let nbt = to_nbt(stack, "minecraft:item_frame").unwrap();
    let comps = nbt.get("components").and_then(Tag::as_compound).unwrap();
    let tag = comps
        .get("minecraft:entity_data")
        .and_then(Tag::as_compound)
        .unwrap();
    assert_eq!(
        tag.get("id").and_then(Tag::as_str),
        Some("minecraft:item_frame")
    );
    assert_eq!(tag.get("ItemRotation"), data.get("ItemRotation"));
    assert_eq!(from_nbt(&nbt, id).unwrap(), stack);
    let line = to_line(stack, "minecraft:item_frame");
    assert_eq!(from_line(&line, id).unwrap(), stack);
}

#[test]
fn attribute_modifiers_round_trip_nbt_and_line() {
    let stack = Stack {
        extra: components::intern(Extra {
            attribute_modifiers: vec![
                components::AttributeModifier {
                    attribute: "minecraft:generic.attack_damage".into(),
                    id: "minecraft:test_bonus".into(),
                    amount_bits: 2.5f64.to_bits(),
                    operation: "add_value".into(),
                    slot: Some("mainhand".into()),
                    display: Default::default(),
                },
                components::AttributeModifier {
                    attribute: "minecraft:generic.armor".into(),
                    id: "minecraft:test_armor".into(),
                    amount_bits: 0.25f64.to_bits(),
                    operation: "add_multiplied_base".into(),
                    slot: None,
                    display: Default::default(),
                },
            ],
            ..Default::default()
        }),
        ..Stack::new(7, 1)
    };
    let id = |n: &str| (n == "minecraft:diamond_sword").then_some(7);
    let nbt = to_nbt(stack, "minecraft:diamond_sword").unwrap();
    let comps = nbt.get("components").and_then(Tag::as_compound).unwrap();
    let modifiers = comps
        .get("minecraft:attribute_modifiers")
        .and_then(Tag::as_list)
        .unwrap();
    assert_eq!(modifiers.len(), 2);
    assert_eq!(
        modifiers[0]
            .as_compound()
            .and_then(|c| c.get("id"))
            .and_then(Tag::as_str),
        Some("minecraft:test_bonus")
    );
    assert_eq!(from_nbt(&nbt, id).unwrap(), stack);
    let line = to_line(stack, "minecraft:diamond_sword");
    assert_eq!(from_line(&line, id).unwrap(), stack);
}

#[test]
fn potion_custom_effects_round_trip_nbt_and_line() {
    let _effects = effects_guard();
    components::set_effects(vec![
        "minecraft:speed".into(),
        "minecraft:poison".into(),
        "minecraft:regeneration".into(),
    ]);
    components::set_potions(vec!["minecraft:water".into()]);
    let stack = Stack {
        extra: components::intern(Extra {
            potion: Some(0),
            potion_effects: vec![
                components::PotionEffect {
                    effect: 0,
                    amplifier: 1,
                    duration: 200,
                    ambient: false,
                    show_particles: true,
                    show_icon: true,
                },
                components::PotionEffect {
                    effect: 1,
                    amplifier: 0,
                    duration: 60,
                    ambient: true,
                    show_particles: false,
                    show_icon: true,
                },
            ],
            potion_color: Some(0x12_34_56),
            ..Default::default()
        }),
        ..Stack::new(7, 1)
    };
    let id = |n: &str| (n == "minecraft:potion").then_some(7);
    let nbt = to_nbt(stack, "minecraft:potion").unwrap();
    let comps = nbt.get("components").and_then(Tag::as_compound).unwrap();
    let contents = comps
        .get("minecraft:potion_contents")
        .and_then(Tag::as_compound)
        .unwrap();
    assert_eq!(
        contents.get("custom_color").and_then(Tag::as_i64),
        Some(0x12_34_56)
    );
    let effects = contents
        .get("custom_effects")
        .and_then(Tag::as_list)
        .unwrap();
    assert_eq!(effects.len(), 2);
    assert_eq!(
        effects[0]
            .as_compound()
            .and_then(|c| c.get("id"))
            .and_then(Tag::as_str),
        Some("minecraft:speed")
    );
    assert_eq!(from_nbt(&nbt, id).unwrap(), stack);
    let line = to_line(stack, "minecraft:potion");
    assert_eq!(from_line(&line, id).unwrap(), stack);
}

#[test]
fn suspicious_stew_effect_round_trips_nbt_and_line() {
    let _effects = effects_guard();
    components::set_effects(vec![
        "minecraft:speed".into(),
        "minecraft:poison".into(),
        "minecraft:regeneration".into(),
    ]);
    let stack = Stack {
        extra: components::intern(Extra {
            suspicious: vec![components::PotionEffect {
                effect: 1,
                amplifier: 0,
                duration: 160,
                ambient: false,
                show_particles: true,
                show_icon: true,
            }],
            ..Default::default()
        }),
        ..Stack::new(7, 1)
    };
    let id = |n: &str| (n == "minecraft:suspicious_stew").then_some(7);
    let nbt = to_nbt(stack, "minecraft:suspicious_stew").unwrap();
    let comps = nbt.get("components").and_then(Tag::as_compound).unwrap();
    let effects = comps
        .get("minecraft:suspicious_stew_effects")
        .and_then(Tag::as_list)
        .unwrap();
    assert_eq!(effects.len(), 1);
    assert_eq!(
        effects[0]
            .as_compound()
            .and_then(|c| c.get("id"))
            .and_then(Tag::as_str),
        Some("minecraft:poison")
    );
    assert_eq!(from_nbt(&nbt, id).unwrap(), stack);
    let line = to_line(stack, "minecraft:suspicious_stew");
    assert_eq!(from_line(&line, id).unwrap(), stack);
}

#[test]
fn container_contents_survive_nbt() {
    let names = |id: i32| {
        Some(
            match id {
                10 => "minecraft:dirt",
                11 => "minecraft:stone",
                20 => "minecraft:shulker_box",
                _ => return None,
            }
            .to_owned(),
        )
    };
    let ids = |name: &str| match name {
        "minecraft:dirt" => Some(10),
        "minecraft:stone" => Some(11),
        "minecraft:shulker_box" => Some(20),
        _ => None,
    };
    let stack = Stack {
        extra: components::intern(Extra {
            container: vec![Some(Stack::new(10, 3)), None, Some(Stack::new(11, 1))],
            ..Default::default()
        }),
        ..Stack::new(20, 1)
    };
    let nbt = named_nbt(stack, "minecraft:shulker_box", &names).unwrap();
    assert_eq!(from_nbt(&nbt, ids), Some(stack));
}

#[test]
fn bundle_contents_survive_nbt() {
    let names = |id: i32| {
        Some(
            match id {
                1 => "minecraft:bundle",
                10 => "minecraft:dirt",
                _ => return None,
            }
            .to_owned(),
        )
    };
    let ids = |name: &str| match name {
        "minecraft:bundle" => Some(1),
        "minecraft:dirt" => Some(10),
        _ => None,
    };
    let stack = Stack {
        extra: components::intern(Extra {
            bundle: vec![Stack::new(10, 3)],
            bundle_selected: -1,
            ..Default::default()
        }),
        ..Stack::new(1, 1)
    };
    let nbt = named_nbt(stack, "minecraft:bundle", &names).unwrap();
    assert_eq!(from_nbt(&nbt, ids), Some(stack));
    let line = to_line(stack, "minecraft:bundle");
    assert_eq!(from_line(&line, ids).unwrap(), stack);
}

#[test]
fn knowledge_book_recipes_survive_nbt() {
    let names = |id: i32| (id == 1).then(|| "minecraft:knowledge_book".to_owned());
    let ids = |name: &str| (name == "minecraft:knowledge_book").then_some(1);
    let stack = Stack {
        extra: components::intern(Extra {
            recipes: vec!["minecraft:oak_planks".into(), "minecraft:stick".into()],
            ..Default::default()
        }),
        ..Stack::new(1, 1)
    };
    let nbt = named_nbt(stack, "minecraft:knowledge_book", &names).unwrap();
    assert_eq!(from_nbt(&nbt, ids), Some(stack));
    let line = to_line(stack, "minecraft:knowledge_book");
    assert_eq!(from_line(&line, ids).unwrap(), stack);
}

#[test]
fn head_profile_survive_nbt() {
    let names = |id: i32| (id == 1).then(|| "minecraft:player_head".to_owned());
    let ids = |name: &str| (name == "minecraft:player_head").then_some(1);
    let stack = Stack {
        extra: components::intern(Extra {
            profile: Some(components::ItemProfile {
                name: Some("Ada".into()),
                id: Some(uuid::Uuid::nil()),
                properties: vec![components::ProfileProperty {
                    name: "textures".into(),
                    value: "abc".into(),
                    signature: Some("sig".into()),
                }],
                texture: None,
                cape: None,
                elytra: None,
                slim: Some(false),
            }),
            ..Default::default()
        }),
        ..Stack::new(1, 1)
    };
    let nbt = named_nbt(stack, "minecraft:player_head", &names).unwrap();
    assert_eq!(from_nbt(&nbt, ids), Some(stack));
    let line = to_line(stack, "minecraft:player_head");
    assert_eq!(from_line(&line, ids).unwrap(), stack);
    let tag = profile_tag(components::get(stack.extra).profile.as_ref().unwrap());
    let Tag::Compound(map) = tag else {
        panic!("profile")
    };
    assert!(matches!(map.get("id"), Some(Tag::IntArray(v)) if v == &vec![0, 0, 0, 0]));
}

#[test]
fn pot_decorations_survive_nbt() {
    let names = |id: i32| match id {
        1 => Some("minecraft:decorated_pot".into()),
        4 => Some("minecraft:angler_pottery_sherd".into()),
        5 => Some("minecraft:brick".into()),
        _ => None,
    };
    let ids = |name: &str| match name {
        "minecraft:decorated_pot" => Some(1),
        "minecraft:angler_pottery_sherd" => Some(4),
        "minecraft:brick" => Some(5),
        _ => None,
    };
    let stack = Stack {
        extra: components::intern(Extra {
            pot_decorations: Some([Some(4), Some(5), None, None]),
            ..Default::default()
        }),
        ..Stack::new(1, 1)
    };
    let nbt = named_nbt(stack, "minecraft:decorated_pot", &names).unwrap();
    let sides = nbt["components"].as_compound().unwrap()["minecraft:pot_decorations"]
        .as_compound()
        .unwrap();
    assert_eq!(
        sides
            .get("back")
            .and_then(Tag::as_compound)
            .and_then(|c| c.get("id"))
            .and_then(Tag::as_str),
        Some("minecraft:angler_pottery_sherd")
    );
    assert!(sides.get("right").is_none());
    assert_eq!(from_nbt(&nbt, ids), Some(stack));
    let line = to_line(stack, "minecraft:decorated_pot");
    assert_eq!(from_line(&line, ids).unwrap(), stack);
}

#[test]
fn consumable_round_trips() {
    let _effects = effects_guard();
    components::set_effects(vec![
        "minecraft:speed".into(),
        "minecraft:poison".into(),
        "minecraft:regeneration".into(),
    ]);
    let names = |id: i32| (id == 1).then(|| "minecraft:apple".to_owned());
    let ids = |name: &str| (name == "minecraft:apple").then_some(1);
    let stack = Stack {
        extra: components::intern(Extra {
            consumable: Some(components::Consumable {
                seconds_bits: 0.5f32.to_bits(),
                animation: 2,
                sound: Some("minecraft:entity.generic.drink".into()),
                particles: false,
                effects: vec![components::ConsumeFx {
                    kind: components::ConsumeFx::APPLY,
                    probability_bits: 1.0f32.to_bits(),
                    apply: vec![components::PotionEffect {
                        effect: 0,
                        amplifier: 1,
                        duration: 200,
                        ..components::PotionEffect::default()
                    }],
                    remove: Vec::new(),
                    sound: None,
                    diameter_bits: 16.0f32.to_bits(),
                    directional: true,
                }],
            }),
            ..Extra::default()
        }),
        ..Stack::new(1, 1)
    };
    let nbt = named_nbt(stack, "minecraft:apple", &names).unwrap();
    assert_eq!(from_nbt(&nbt, ids), Some(stack));
    let line = to_line(stack, "minecraft:apple");
    assert_eq!(from_line(&line, ids).unwrap(), stack);
    let empty = consumable_from_tag(&Tag::Compound(Compound::new())).unwrap();
    assert_eq!(empty.seconds(), 1.6);
    assert_eq!(empty.animation, 1);
    assert!(empty.sound.is_none());
    assert!(empty.particles);
    assert!(empty.effects.is_empty());
}

#[test]
fn equippable_round_trips() {
    let names = |id: i32| (id == 1).then(|| "minecraft:stick".to_owned());
    let ids = |name: &str| (name == "minecraft:stick").then_some(1);
    let stack = Stack {
        extra: components::intern(Extra {
            equippable: Some(components::Equippable {
                slot: 4,
                equip_sound: Some("minecraft:item.armor.equip_diamond".into()),
                asset: Some("minecraft:diamond".into()),
                camera_overlay: None,
                allowed: Some(components::BlockSet::Tag(
                    "minecraft:can_wear_horse_armor".into(),
                )),
                dispensable: true,
                swappable: false,
                damage_on_hurt: false,
                equip_on_interact: true,
                can_be_sheared: true,
                shearing_sound: None,
            }),
            ..Extra::default()
        }),
        ..Stack::new(1, 1)
    };
    let nbt = named_nbt(stack, "minecraft:stick", &names).unwrap();
    assert_eq!(from_nbt(&nbt, ids), Some(stack));
    let line = to_line(stack, "minecraft:stick");
    assert_eq!(from_line(&line, ids).unwrap(), stack);
    let bare = equippable_from_tag(&Tag::Compound(Compound::from([(
        "slot".into(),
        Tag::String("head".into()),
    )])))
    .unwrap();
    assert_eq!(bare.slot, 4);
    assert!(bare.equip_sound.is_none());
    assert!(bare.dispensable);
    assert!(!bare.equip_on_interact);
    assert!(equippable_from_tag(&Tag::Compound(Compound::new())).is_none());
}

#[test]
fn tool_round_trips() {
    let names = |id: i32| (id == 1).then(|| "minecraft:stick".to_owned());
    let ids = |name: &str| (name == "minecraft:stick").then_some(1);
    let stack = Stack {
        extra: components::intern(Extra {
            tool: Some(components::ItemTool {
                default_speed_bits: 2.0f32.to_bits(),
                damage_per_block: 2,
                creative: false,
                rules: vec![components::ItemToolRule {
                    blocks: components::BlockSet::Tag("minecraft:mineable/pickaxe".into()),
                    speed_bits: Some(8.0f32.to_bits()),
                    correct: Some(true),
                }],
            }),
            ..Extra::default()
        }),
        ..Stack::new(1, 1)
    };
    let nbt = named_nbt(stack, "minecraft:stick", &names).unwrap();
    assert_eq!(from_nbt(&nbt, ids), Some(stack));
    let line = to_line(stack, "minecraft:stick");
    assert_eq!(from_line(&line, ids).unwrap(), stack);
    assert!(tool_from_tag(&Tag::Compound(Compound::new())).is_none());
    let defaults = tool_from_tag(&Tag::Compound(Compound::from([(
        "rules".into(),
        Tag::List(vec![]),
    )])))
    .unwrap();
    assert_eq!(f32::from_bits(defaults.default_speed_bits), 1.0);
    assert_eq!(defaults.damage_per_block, 1);
    assert!(defaults.creative);
    assert!(defaults.rules.is_empty());
}

#[test]
fn death_protection_round_trips() {
    let _effects = effects_guard();
    components::set_effects(vec![
        "minecraft:speed".into(),
        "minecraft:poison".into(),
        "minecraft:regeneration".into(),
    ]);
    let names = |id: i32| (id == 1).then(|| "minecraft:stick".to_owned());
    let ids = |name: &str| (name == "minecraft:stick").then_some(1);
    let effects = vec![
        components::ConsumeFx {
            kind: components::ConsumeFx::CLEAR,
            probability_bits: 1.0f32.to_bits(),
            apply: Vec::new(),
            remove: Vec::new(),
            sound: None,
            diameter_bits: 16.0f32.to_bits(),
            directional: true,
        },
        components::ConsumeFx {
            kind: components::ConsumeFx::APPLY,
            probability_bits: 1.0f32.to_bits(),
            apply: vec![components::PotionEffect {
                effect: 0,
                amplifier: 1,
                duration: 900,
                ambient: false,
                show_particles: true,
                show_icon: true,
            }],
            remove: Vec::new(),
            sound: None,
            diameter_bits: 16.0f32.to_bits(),
            directional: true,
        },
    ];
    let stack = Stack {
        extra: components::intern(Extra {
            death_protection: Some(effects),
            ..Extra::default()
        }),
        ..Stack::new(1, 1)
    };
    let nbt = named_nbt(stack, "minecraft:stick", &names).unwrap();
    assert_eq!(from_nbt(&nbt, ids), Some(stack));
    let line = to_line(stack, "minecraft:stick");
    assert_eq!(from_line(&line, ids).unwrap(), stack);
    let bare = death_protection_from_tag(&Tag::Compound(Compound::new())).unwrap();
    assert!(bare.is_empty());
}

#[test]
fn use_cooldown_round_trips() {
    let names = |id: i32| (id == 1).then(|| "minecraft:chorus_fruit".to_owned());
    let ids = |name: &str| (name == "minecraft:chorus_fruit").then_some(1);
    let stack = Stack {
        extra: components::intern(Extra {
            use_cooldown: Some(components::UseCooldown {
                seconds_bits: 1.0f32.to_bits(),
                group: Some("minecraft:chorus_fruit".into()),
            }),
            ..Extra::default()
        }),
        ..Stack::new(1, 1)
    };
    let nbt = named_nbt(stack, "minecraft:chorus_fruit", &names).unwrap();
    assert_eq!(from_nbt(&nbt, ids), Some(stack));
    let line = to_line(stack, "minecraft:chorus_fruit");
    assert_eq!(from_line(&line, ids).unwrap(), stack);
    assert!(use_cooldown_from_tag(&Tag::Compound(Compound::new())).is_none());
    let bare = use_cooldown_from_tag(&Tag::Compound(Compound::from([(
        "seconds".into(),
        Tag::Float(0.5),
    )])))
    .unwrap();
    assert_eq!(bare.ticks(), Some(10));
    assert!(bare.group.is_none());
}

#[test]
fn food_round_trips() {
    let names = |id: i32| (id == 1).then(|| "minecraft:apple".to_owned());
    let ids = |name: &str| (name == "minecraft:apple").then_some(1);
    let stack = Stack {
        extra: components::intern(Extra {
            food: Some(components::FoodStats {
                nutrition: 6,
                saturation_bits: 1.2f32.to_bits(),
                can_always_eat: true,
            }),
            ..Extra::default()
        }),
        ..Stack::new(1, 1)
    };
    let nbt = named_nbt(stack, "minecraft:apple", &names).unwrap();
    assert_eq!(from_nbt(&nbt, ids), Some(stack));
    let line = to_line(stack, "minecraft:apple");
    assert_eq!(from_line(&line, ids).unwrap(), stack);
    assert_eq!(
        food_from_tag(&Tag::Compound(Compound::new()))
            .unwrap()
            .nutrition,
        0
    );
    assert!(
        food_from_tag(&Tag::Compound(Compound::from([(
            "nutrition".into(),
            Tag::Int(-1)
        )])))
        .is_none()
    );
}

#[test]
fn use_remainder_round_trips() {
    let names = |id: i32| match id {
        1 => Some("minecraft:honey_bottle".into()),
        10 => Some("minecraft:bucket".into()),
        _ => None,
    };
    let ids = |name: &str| match name {
        "minecraft:honey_bottle" => Some(1),
        "minecraft:bucket" => Some(10),
        _ => None,
    };
    let stack = Stack {
        extra: components::intern(Extra {
            use_remainder: Some(Stack::new(10, 1)),
            ..Extra::default()
        }),
        ..Stack::new(1, 1)
    };
    let nbt = named_nbt(stack, "minecraft:honey_bottle", &names).unwrap();
    assert_eq!(from_nbt(&nbt, ids), Some(stack));
    let line = to_line(stack, "minecraft:honey_bottle");
    assert_eq!(from_line(&line, ids).unwrap(), stack);
}

#[test]
fn adventure_predicate_reads_tag_and_state() {
    let mut state = Compound::new();
    state.insert("axis".into(), Tag::String("y".into()));
    let mut map = Compound::new();
    map.insert("blocks".into(), Tag::String("#mineable/pickaxe".into()));
    map.insert("state".into(), Tag::Compound(state));
    let pred = adventure_from_tag(&Tag::Compound(map)).unwrap();
    assert!(matches!(
        &pred.predicates[0].blocks,
        Some(components::BlockSet::Tag(tag)) if tag == "minecraft:mineable/pickaxe"
    ));
    assert!(matches!(
        &pred.predicates[0].state[..],
        [(axis, components::StateExpect::Exact(value))] if axis == "axis" && value == "y"
    ));
    let mut nbt = Compound::new();
    nbt.insert("nbt".into(), Tag::Compound(Compound::new()));
    assert!(adventure_from_tag(&Tag::Compound(nbt)).is_none());
}

#[test]
fn round_trip_with_components() {
    components::set_enchantments(vec![
        "minecraft:efficiency".into(),
        "minecraft:unbreaking".into(),
    ]);
    components::set_potions(vec!["minecraft:water".into()]);
    components::set_instruments(vec!["minecraft:ponder_goat_horn".into()]);
    let e = Extra {
        enchantments: vec![(0, 5), (1, 3)],
        stored: vec![(1, 2)],
        custom_name: Some(r#"{"text":"Кирка","italic":false}"#.into()),
        repair_cost: 5,
        trim: None,
        banner_patterns: Vec::new(),
        base_color: None,
        book_pages: None,
        book: None,
        lore: vec![r#""строка""#.into()],
        raw: None,
        wire: Vec::new(),
        raw_tail: None,
        rest: None,
        map_id: Some(12),
        map_post_processing: None,
        dyed_color: None,
        item_name: Some(r#""Visual Stone""#.into()),
        item_model: Some("minecraft:apple".into()),
        tooltip_style: Some("minecraft:default".into()),
        note_block_sound: None,
        rarity: None,
        lock: None,
        container_loot: None,
        block_entity_data: None,
        entity_data: None,
        hide_tooltip: true,
        keep_long_lines: true,
        hidden_components: Vec::new(),
        glint_override: Some(false),
        potion: Some(0),
        attribute_modifiers: Vec::new(),
        potion_effects: Vec::new(),
        potion_color: None,
        suspicious: Vec::new(),
        instrument: Some(0),
        fireworks: Some(components::Fireworks {
            flight: 2,
            explosions: vec![components::Explosion {
                shape: 2,
                colors: vec![0xff0000],
                fade: vec![0x0000ff],
                trail: true,
                twinkle: false,
            }],
        }),
        explosion: None,
        charged: Vec::new(),
        container: Vec::new(),
        custom_model_data: Some(components::CustomModelData::from_legacy(9)),
        unbreakable: true,
        ominous_amplifier: None,
        block_state: None,
        bees: Vec::new(),
        sign_front: None,
        sign_back: None,
        bundle: Vec::new(),
        bundle_selected: 0,
        recipes: Vec::new(),
        profile: None,
        pot_decorations: None,
        can_place_on: None,
        can_break: None,
        use_remainder: None,
        food: None,
        consumable: None,
        use_cooldown: None,
        death_protection: None,
        tool: None,
        equippable: None,
        sulfur_content: None,
        bucket_entity: None,
        max_stack_size: None,
        max_damage: None,
        enchantable: None,
        glider: false,
        damage_resistant: None,
        jukebox_playable: None,
        lodestone: None,
        potion_name: None,
        removed: Vec::new(),
        other: Vec::new(),
        custom_data: Some(compound_to_net(&Compound::from([(
            "PublicBukkitValues".into(),
            Tag::Compound(Compound::from([
                ("test:n".into(), Tag::Long(1 << 40)),
                ("test:a".into(), Tag::IntArray(vec![1, -2])),
                ("test:l".into(), Tag::List(vec![Tag::String("x".into())])),
            ])),
        )]))),
    };
    let s = Stack {
        item: 7,
        count: 1,
        damage: 12,
        extra: components::intern(e),
    };
    let c = to_nbt(s, "minecraft:diamond_pickaxe").unwrap();
    let comps = c["components"].as_compound().unwrap();
    assert_eq!(
        comps["minecraft:enchantments"].as_compound().unwrap()["minecraft:efficiency"],
        Tag::Int(5)
    );
    let back = from_nbt(&c, |n| (n == "minecraft:diamond_pickaxe").then_some(7)).unwrap();
    assert_eq!(
        comps["minecraft:item_model"].as_str(),
        Some("minecraft:apple")
    );
    assert_eq!(
        comps["minecraft:tooltip_style"].as_str(),
        Some("minecraft:default")
    );
    assert_eq!(comps["minecraft:item_name"].as_str(), Some("Visual Stone"));
    assert_eq!(
        comps["minecraft:tooltip_display"].as_compound().unwrap()["hide_tooltip"],
        Tag::Byte(1)
    );
    assert_eq!(comps["minecraft:enchantment_glint_override"], Tag::Byte(0));
    assert_eq!(
        comps["minecraft:potion_contents"].as_compound().unwrap()["potion"].as_str(),
        Some("minecraft:water")
    );
    let fw = comps["minecraft:fireworks"].as_compound().unwrap();
    assert_eq!(fw["flight_duration"], Tag::Byte(2));
    let ex = fw["explosions"].as_list().unwrap()[0]
        .as_compound()
        .unwrap();
    assert_eq!(ex["shape"].as_str(), Some("star"));
    assert_eq!(ex["colors"].as_list().unwrap()[0], Tag::Int(0xff0000));
    assert_eq!(ex["has_trail"], Tag::Byte(1));
    assert_eq!(
        comps["minecraft:instrument"].as_str(),
        Some("minecraft:ponder_goat_horn")
    );
    assert_eq!(back, s);
    components::install_component_types(&std::collections::HashMap::from([
        ("minecraft:enchantments".into(), 12),
        ("minecraft:lore".into(), 3),
    ]));
    let hidden = Stack {
        item: 1,
        count: 1,
        damage: 0,
        extra: components::intern(Extra {
            hidden_components: vec![3, 12],
            ..Extra::default()
        }),
    };
    let tagged = to_nbt(hidden, "minecraft:stone").unwrap();
    let names = tagged["components"].as_compound().unwrap()["minecraft:tooltip_display"]
        .as_compound()
        .unwrap()["hidden_components"]
        .as_list()
        .unwrap();
    assert_eq!(
        names,
        &[
            Tag::String("minecraft:lore".into()),
            Tag::String("minecraft:enchantments".into())
        ]
    );
    let restored = from_nbt(&tagged, |n| (n == "minecraft:stone").then_some(1)).unwrap();
    assert_eq!(restored, hidden);
    let line = to_line(s, "minecraft:diamond_pickaxe");
    assert_eq!(
        from_line(&line, |n| (n == "minecraft:diamond_pickaxe").then_some(7)),
        Some(s)
    );

    let potion = Stack {
        item: 3,
        count: 1,
        damage: 0,
        extra: components::intern(Extra {
            raw: Some(vec![1, 0, 42, 7]),
            ..Default::default()
        }),
    };
    let saved = to_nbt(potion, "minecraft:potion").unwrap();
    let loaded = from_nbt(&saved, |n| (n == "minecraft:potion").then_some(3)).unwrap();
    assert_eq!(loaded, potion);

    for st in [s, potion] {
        let line = to_line(st, "minecraft:x");
        assert!(line.starts_with("minecraft:x 1 {"), "{line}");
        assert_eq!(from_line(&line, |_| Some(st.item)), Some(st));
    }
    assert_eq!(
        from_line("minecraft:stone 3", |_| Some(1)),
        Some(Stack::new(1, 3))
    );
}

#[test]
fn canonical_completes_short_names() {
    let s = |v: &str| Tag::String(v.into());
    let parts = Compound::from_iter([("potion_contents".to_owned(), s("water"))]);
    let mut c = Compound::from_iter([
        ("id".to_owned(), s("potion")),
        ("components".to_owned(), Tag::Compound(parts)),
    ]);
    canonical(&mut c);
    assert_eq!(c.get("id"), Some(&s("minecraft:potion")));
    assert_eq!(c.get("count"), Some(&Tag::Int(1)));
    let Some(Tag::Compound(parts)) = c.get("components") else {
        panic!("{c:?}");
    };
    let water = Compound::from_iter([("potion".to_owned(), s("minecraft:water"))]);
    assert_eq!(
        parts.get("minecraft:potion_contents"),
        Some(&Tag::Compound(water))
    );
}

fn stick_with(components: &str) -> components::Extra {
    let text = format!(r#"{{id:"minecraft:stick",count:1,components:{{{components}}}}}"#);
    let Some(Tag::Compound(c)) = crate::snbt::parse_value(&text) else {
        panic!("{text}");
    };
    let stack = from_nbt(&c, |_| Some(1)).unwrap();
    (*components::get(stack.extra)).clone()
}

/// `MobEffectInstance.Details`: частицы и значок по умолчанию видны, а значок
/// без своего поля повторяет частицы.
#[test]
fn custom_potion_effect_shows_by_default() {
    let _effects = effects_guard();
    components::set_effects(vec![
        "minecraft:speed".into(),
        "minecraft:poison".into(),
        "minecraft:regeneration".into(),
    ]);
    let shown = |details: &str| {
        let e = stick_with(&format!(
            r#""minecraft:potion_contents":{{custom_effects:[{{id:"minecraft:speed",duration:5{details}}}]}}"#
        ));
        (
            e.potion_effects[0].show_particles,
            e.potion_effects[0].show_icon,
        )
    };
    assert_eq!(shown(""), (true, true));
    assert_eq!(shown(",show_particles:0b"), (false, false));
    assert_eq!(shown(",show_particles:0b,show_icon:1b"), (false, true));
}

/// `IntList` в NBT — `IntArrayTag`: цвета фейерверка приходят и так.
#[test]
fn firework_colors_read_from_int_array() {
    let e = stick_with(
        r#""minecraft:firework_explosion":{shape:"star",colors:[I;255,16711680],fade_colors:[1,2]}"#,
    );
    let explosion = e.explosion.unwrap();
    assert_eq!(explosion.colors, [255, 16_711_680]);
    assert_eq!(explosion.fade, [1, 2]);
}

/// `ItemAttributeModifiers.CODEC` — список, `display` не теряется.
#[test]
fn attribute_modifiers_are_a_list_with_display() {
    let source = r#"[{type:"minecraft:armor",id:"a:b",amount:1.0d,operation:"add_value",slot:"head",display:{type:"override",value:{text:"x"}}},{type:"minecraft:armor",id:"a:c",amount:2.0d,operation:"add_value",display:{type:"hidden"}}]"#;
    let e = stick_with(&format!(r#""minecraft:attribute_modifiers":{source}"#));
    let displays: Vec<_> = e.attribute_modifiers.iter().map(|m| &m.display).collect();
    assert!(
        matches!(displays[0], components::ModifierDisplay::Override(text) if text.contains("x"))
    );
    assert_eq!(displays[1], &components::ModifierDisplay::Hidden);
    let mut stack = Stack::new(1, 1);
    stack.extra = components::intern(e);
    let nbt = to_nbt(stack, "minecraft:stick").unwrap();
    let list = nbt["components"].as_compound().unwrap()["minecraft:attribute_modifiers"]
        .as_list()
        .unwrap();
    let kind = |i: usize| {
        list[i].as_compound().unwrap()["display"]
            .as_compound()
            .unwrap()["type"]
            .clone()
    };
    assert_eq!(kind(0), Tag::String("override".into()));
    assert_eq!(kind(1), Tag::String("hidden".into()));
}

/// `ExtraCodecs.RGB_COLOR_CODEC`: цвет — число или три доли.
#[test]
fn custom_model_data_color_takes_channels() {
    let tag = crate::snbt::parse_value("{colors:[255,[1.0,0.0,0.0]]}").unwrap();
    let data = parse_custom_model_data(&tag).unwrap().unwrap();
    assert_eq!(data.colors, [255, -65536]);
}
