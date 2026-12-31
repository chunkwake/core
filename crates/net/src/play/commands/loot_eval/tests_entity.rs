//! По тесту на семейство подпредикатов и новые условия.

use super::entity::{PlayerFacts, Relation, View, World, check, matches};
use super::{EvalError, Scene, test};
use chunkwake_protocol::inventory::Stack;
use chunkwake_world::nbt::{Compound, Tag};
use serde_json::{Value, json};

struct Fake(Vec<View>);

impl World for Fake {
    fn location(&self, at: [f64; 3], _: &Value) -> Result<bool, EvalError> {
        Ok(at[1] >= 0.0)
    }
    fn type_in_tag(&self, tag: &str, kind: &str) -> bool {
        tag == "minecraft:raiders" && kind == "minecraft:pillager"
    }
    fn item(&self, stack: Stack, spec: &Value) -> Result<bool, EvalError> {
        Ok(spec.get("count").and_then(Value::as_i64) == Some(i64::from(stack.count)))
    }
    fn related(&self, _: &View, relation: Relation) -> Vec<View> {
        if matches!(relation, Relation::Vehicle | Relation::Gaze) {
            self.0.clone()
        } else {
            Vec::new()
        }
    }
    fn stat(&self, _: &View, _: &str, name: &str) -> i32 {
        i32::from(name == "minecraft:jump") * 5
    }
    fn has_recipe(&self, _: &View, id: &str) -> bool {
        id == "minecraft:torch"
    }
    fn advancement(&self, _: &View, id: &str, _: Option<&str>) -> bool {
        id == "minecraft:story/root"
    }
}

fn zombie() -> View {
    let effect = Compound::from([
        ("id".into(), Tag::String("minecraft:speed".into())),
        ("amplifier".into(), Tag::Byte(1)),
    ]);
    View {
        kind: "minecraft:zombie".into(),
        pos: [3.0, 1.0, 4.0],
        nbt: Compound::from([
            ("Health".into(), Tag::Float(20.0)),
            (
                "active_effects".into(),
                Tag::List(vec![Tag::Compound(effect)]),
            ),
        ]),
        flags: vec!["is_baby", "is_on_ground"],
        motion: Some([0.1, 0.0, 0.0]),
        ticks: 40,
        team: Some("red".into()),
        tags: vec!["a".into()],
        slots: vec![("weapon.mainhand".into(), Stack::new(1, 2))],
        ..View::default()
    }
}

fn holds(world: &Fake, view: &View, predicate: Value) -> bool {
    matches(world, view, [0.0; 3], &predicate).unwrap()
}

#[test]
fn type_distance_movement_and_place() {
    let (w, z) = (Fake(Vec::new()), zombie());
    assert!(holds(
        &w,
        &z,
        json!({"minecraft:entity_type": ["minecraft:cow", "zombie"]})
    ));
    assert!(!holds(&w, &z, json!({"entity_type": "#minecraft:raiders"})));
    assert!(holds(
        &w,
        &z,
        json!({"distance": {"horizontal": {"min": 5, "max": 5}}})
    ));
    assert!(holds(
        &w,
        &z,
        json!({"movement": {"horizontal_speed": {"min": 1.9}}})
    ));
    assert!(holds(&w, &z, json!({"location": {}, "stepping_on": {}})));
    assert!(holds(&w, &z, json!({"periodic_tick": 20})));
}

#[test]
fn state_nbt_effects_and_slots() {
    let (w, z) = (Fake(Vec::new()), zombie());
    assert!(holds(
        &w,
        &z,
        json!({"flags": {"is_baby": true, "is_on_fire": false}})
    ));
    assert!(holds(&w, &z, json!({"nbt": "{Health:20.0f}"})));
    assert!(holds(
        &w,
        &z,
        json!({"effects": {"speed": {"amplifier": 1}}})
    ));
    assert!(!holds(&w, &z, json!({"effects": {"slowness": {}}})));
    assert!(holds(
        &w,
        &z,
        json!({"equipment": {"mainhand": {"count": 2}, "offhand": null}})
    ));
    assert!(holds(&w, &z, json!({"slots": {"weapon.*": {"count": 2}}})));
    assert!(holds(
        &w,
        &z,
        json!({"team": "red", "entity_tags": {"any_of": ["a", "b"]}})
    ));
}

#[test]
fn relations_and_player() {
    let boat = View {
        kind: "minecraft:oak_boat".into(),
        ..View::default()
    };
    let w = Fake(vec![boat]);
    let mut z = zombie();
    assert!(holds(
        &w,
        &z,
        json!({"vehicle": {"entity_type": "oak_boat"}})
    ));
    assert!(!holds(&w, &z, json!({"passenger": {}})));
    assert!(!holds(&w, &z, json!({"type_specific/player": {}})));
    z.player = Some(PlayerFacts {
        level: 7,
        food: 20,
        saturation: 5.0,
        gamemode: 1,
        input: 0b100_0001,
    });
    assert!(holds(
        &w,
        &z,
        json!({"minecraft:type_specific/player": {
        "level": {"min": 5}, "gamemode": ["creative"], "food": {"level": 20},
        "stats": [{"type": "custom", "stat": "jump", "value": 5}],
        "recipes": {"torch": true}, "advancements": {"story/root": true}}})
    ));
    // `InputPredicate` и `lookingAt`.
    let part = |v: Value| holds(&w, &z, json!({"type_specific/player": v}));
    assert!(part(
        json!({"input": {"forward": true, "sprint": true, "jump": false}})
    ));
    assert!(!part(json!({"input": {"sneak": true}})));
    assert!(part(json!({"looking_at": {"entity_type": "oak_boat"}})));
    assert!(!part(json!({"looking_at": {"entity_type": "cow"}})));
    assert!(check(&json!({"type_specific/player": {"input": {"fly": true}}})).is_err());
}

#[test]
fn unknown_and_malformed_fail() {
    for bad in [
        json!({"color": 1}),
        json!({"flags": {"is_happy": true}}),
        json!({"distance": 4}),
        json!({"vehicle": {"nope": 1}}),
        json!({"periodic_tick": 0}),
    ] {
        assert!(check(&bad).is_err(), "{bad}");
    }
}

#[test]
fn value_checks_and_missing_context() {
    let mut scene = Scene::bare();
    let mut run = |v: Value| test(&mut scene, &v, &[]).unwrap();
    assert!(run(
        json!({"type": "int_value_check", "value": 3, "test": {"min": 2}})
    ));
    assert!(!run(
        json!({"type": "float_value_check", "value": 3.5, "test": 3})
    ));
    assert!(run(json!({"type": "random_chance_with_enchanted_bonus",
        "unenchanted_chance": 1, "enchanted_chance": 0, "enchantment": "looting"})));
    assert!(run(
        json!({"type": "table_bonus", "enchantment": "fortune", "chances": [1.0, 0.0]})
    ));
    assert!(!run(
        json!({"type": "enchantment_active_check", "active": true})
    ));
    assert!(!run(
        json!({"type": "entity_properties", "entity": "this", "predicate": {}})
    ));
}
