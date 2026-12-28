//! `Mannequin`: фигура игрока — живая сущность (`Avatar`), но не `Mob`: целей,
//! подбора, поводка и исчезновения у неё нет.
//!
//! `immovable` в ванили гасит `isEffectiveAi` и `isImmobile`, то есть всё то
//! же, что `NoAI` у моба, поэтому хранится в [`Mob::no_ai`].

use super::*;
use chunkwake_mechanics::stack_nbt;
use chunkwake_protocol::components::ItemProfile;
use chunkwake_protocol::play::Meta;
use chunkwake_world::nbt::Compound;

/// `PlayerModelPart` по битам маски.
const LAYERS: [&str; 7] = [
    "cape",
    "jacket",
    "left_sleeve",
    "right_sleeve",
    "left_pants_leg",
    "right_pants_leg",
    "hat",
];
/// `Mannequin.ALL_LAYERS`.
const ALL_LAYERS: u8 = 0x7F;
/// `Mannequin.VALID_POSES`: имя и номер `Pose`.
const POSES: [(&str, u8); 5] = [
    ("standing", POSE_STANDING),
    ("fall_flying", 1),
    ("sleeping", 2),
    ("swimming", 3),
    ("crouching", 5),
];

/// Чего нет у прочих мобов.
#[derive(Clone, Debug, PartialEq)]
pub struct Mannequin {
    pub profile: ItemProfile,
    /// Видимые слои скина (`DATA_PLAYER_MODE_CUSTOMISATION`).
    pub layers: u8,
    pub left_handed: bool,
    /// Подпись под именем; `None` — `entity.minecraft.mannequin.label`.
    pub description: Option<Tag>,
    pub hide_description: bool,
    /// Поля, сменившиеся после появления: их рассылает тик.
    pub changed: Vec<(u8, Meta)>,
}

impl Default for Mannequin {
    fn default() -> Self {
        Self {
            profile: ItemProfile::default(),
            layers: ALL_LAYERS,
            left_handed: false,
            description: None,
            hide_description: false,
            changed: Vec::new(),
        }
    }
}

fn flag(c: &Compound, key: &str) -> Option<bool> {
    c.get(key).and_then(Tag::as_i64).map(|v| v != 0)
}

/// `Mannequin.LAYERS_CODEC`: список спрятанных слоёв; чужое имя портит весь.
fn visible_layers(tag: &Tag) -> Option<u8> {
    tag.as_list()?.iter().try_fold(ALL_LAYERS, |mask, part| {
        let bit = LAYERS.iter().position(|n| Some(*n) == part.as_str())?;
        Some(mask & !(1 << bit))
    })
}

/// Размеры `Avatar.POSES`: ширина, высота, глаза.
pub(super) fn pose_dimensions(m: &Mob) -> (f64, f64, f64) {
    if !m.alive() {
        return (0.2, 0.2, 1.62);
    }
    match m.pose {
        1 | 3 => (0.6, 0.6, 0.4),
        2 => (0.2, 0.2, 0.2),
        5 => (0.6, 1.5, 1.27),
        _ => (0.6, 1.8, 1.62),
    }
}

/// `SynchedEntityData` фигуры целиком: поза (6) и поля `Avatar`/`Mannequin`
/// (15–19).
fn synced(m: &Mob, own: &Mannequin) -> [(u8, Meta); 6] {
    let description = (!own.hide_description).then(|| {
        own.description.as_ref().map_or_else(
            || serde_json::json!({"translate": "entity.minecraft.mannequin.label"}),
            stack_nbt::tag_to_json,
        )
    });
    [
        (6, Meta::Pose(m.pose)),
        (15, Meta::HumanoidArm(!own.left_handed)),
        (16, Meta::Byte(own.layers)),
        (17, Meta::Profile(Box::new(own.profile.clone()))),
        (18, Meta::Bool(m.no_ai)),
        (19, Meta::OptComponent(description)),
    ]
}

/// Поля, которые клиент не знает по умолчанию (`packDirty` при появлении).
pub fn mannequin_fields(m: &Mob) -> Vec<(u8, Meta)> {
    let Some(own) = &m.mannequin else {
        return Vec::new();
    };
    let blank = Mob::new(Species::Mannequin, [0.0; 3], 0);
    // Клиентский `Avatar` начинает без единого слоя, их включает конструктор
    // `Mannequin` на сервере.
    let known = Mannequin {
        layers: 0,
        ..Mannequin::default()
    };
    difference(synced(&blank, &known), synced(m, own))
}

fn difference(old: [(u8, Meta); 6], new: [(u8, Meta); 6]) -> Vec<(u8, Meta)> {
    let pairs = old.into_iter().zip(new);
    pairs.filter(|(a, b)| a != b).map(|(_, b)| b).collect()
}

/// `Mannequin.addAdditionalSaveData`.
pub fn write_mannequin(m: &Mob, c: &mut Compound) {
    let Some(own) = &m.mannequin else { return };
    let mut put = |key: &str, tag: Tag| c.insert(key.into(), tag);
    put("profile", stack_nbt::profile_tag(&own.profile));
    let hidden = LAYERS.iter().enumerate();
    let hidden = hidden.filter(|(i, _)| own.layers & (1 << i) == 0);
    put(
        "hidden_layers",
        Tag::List(hidden.map(|(_, n)| Tag::String((*n).into())).collect()),
    );
    let hand = if own.left_handed { "left" } else { "right" };
    put("main_hand", Tag::String(hand.into()));
    let pose = POSES.iter().find(|p| p.1 == m.pose).unwrap_or(&POSES[0]);
    put("pose", Tag::String(pose.0.into()));
    put("immovable", Tag::Byte(i8::from(m.no_ai)));
    if own.hide_description {
        put("hide_description", Tag::Byte(1));
    } else if let Some(text) = &own.description {
        put("description", text.clone());
    }
}

/// `Mannequin.readAdditionalSaveData`. Полная запись (`/data`, файл мира)
/// возвращает недостающее к значениям по умолчанию, как в ванили; из
/// частичной правки плагина берутся только присланные ключи.
pub fn read_mannequin(m: &mut Mob, c: &Compound) {
    let Some(own) = m.mannequin.take() else {
        return;
    };
    let whole = c.contains_key("UUID") && c.contains_key("Pos");
    let given = |key: &str| whole || c.contains_key(key);
    let before = synced(m, &own);
    let mut own = *own;
    match c.get("profile") {
        Some(Tag::Compound(p)) if p.is_empty() => own.profile = ItemProfile::default(),
        Some(tag) => {
            if let Some(profile) = stack_nbt::profile_from_tag(tag) {
                own.profile = profile;
            }
        }
        None => {}
    }
    let text = |key: &str| c.get(key).and_then(Tag::as_str);
    if given("hidden_layers") {
        let layers = c.get("hidden_layers").and_then(visible_layers);
        own.layers = layers.unwrap_or(ALL_LAYERS);
    }
    if given("main_hand") {
        own.left_handed = text("main_hand") == Some("left");
    }
    if given("pose") {
        let pose = POSES.iter().find(|p| Some(p.0) == text("pose"));
        m.pose = pose.map_or(POSE_STANDING, |p| p.1);
    }
    if given("hide_description") {
        own.hide_description = flag(c, "hide_description") == Some(true);
    }
    if given("description") {
        own.description = c.get("description").cloned();
    }
    // `NoAI`, возраст, рука и подбор есть только у `Mob`: чужие ключи молчат.
    m.no_ai = if given("immovable") {
        flag(c, "immovable") == Some(true)
    } else {
        before[4].1 == Meta::Bool(true)
    };
    (m.age, m.love) = (0, 0);
    (m.left_handed, m.persistent, m.can_pick_up_loot) = (false, false, false);
    m.leash = None;
    for (index, value) in difference(before, synced(m, &own)) {
        own.changed.retain(|f| f.0 != index);
        own.changed.push((index, value));
    }
    m.mannequin = Some(Box::new(own));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(v: &str) -> Tag {
        Tag::String(v.into())
    }

    fn figure(c: &Compound) -> Mob {
        let mut m = Mob::new(Species::Mannequin, [0.5, 64.0, 0.5], 7);
        read_mannequin(&mut m, c);
        m
    }

    #[test]
    fn untouched_mannequin_sends_only_its_layers() {
        let m = figure(&Compound::new());
        assert_eq!(mannequin_fields(&m), [(16, Meta::Byte(127))]);
        assert!(m.mannequin.as_ref().unwrap().changed.is_empty());
    }

    #[test]
    fn mannequin_nbt_round_trip() {
        let c = Compound::from([
            ("profile".into(), text("Notch")),
            (
                "hidden_layers".into(),
                Tag::List(vec![text("cape"), text("hat")]),
            ),
            ("main_hand".into(), text("left")),
            ("pose".into(), text("crouching")),
            ("immovable".into(), Tag::Byte(1)),
            ("description".into(), text("D")),
        ]);
        let m = figure(&c);
        assert_eq!((m.pose, m.no_ai), (5, true));
        assert_eq!((m.size(), m.eye_height()), ((0.6, 1.5), 1.27));
        assert_eq!(m.mannequin.as_ref().unwrap().layers, 0b011_1110);
        let mut out = Compound::new();
        write_mannequin(&m, &mut out);
        let name = Compound::from([("name".into(), text("Notch"))]);
        assert_eq!(out.get("profile"), Some(&Tag::Compound(name)));
        assert_eq!(out.get("hidden_layers"), c.get("hidden_layers"));
        assert_eq!(out.get("description"), c.get("description"));
        assert!(!out.contains_key("hide_description"));
        let again = figure(&out);
        assert_eq!(mannequin_fields(&again), mannequin_fields(&m));
    }

    #[test]
    fn mob_only_keys_do_not_reach_a_mannequin() {
        let mut m = Mob::new(Species::Mannequin, [0.0; 3], 1);
        (m.age, m.left_handed, m.persistent) = (-5, true, true);
        read_mannequin(&mut m, &Compound::new());
        assert!(!m.is_baby() && !m.left_handed && !m.persistent);
    }

    #[test]
    fn whole_record_resets_what_it_lacks_and_a_patch_does_not() {
        let mut m = figure(&Compound::from([
            ("pose".into(), text("sleeping")),
            ("hide_description".into(), Tag::Byte(1)),
        ]));
        m.mannequin.as_mut().unwrap().changed.clear();
        let patch = Compound::from([("main_hand".into(), text("left"))]);
        read_mannequin(&mut m, &patch);
        assert_eq!(m.pose, 2);
        let changed = m.mannequin.as_ref().unwrap().changed.clone();
        assert_eq!(changed, [(15, Meta::HumanoidArm(false))]);
        let whole = Compound::from([
            ("UUID".into(), Tag::IntArray(vec![0; 4])),
            ("Pos".into(), Tag::List(Vec::new())),
        ]);
        read_mannequin(&mut m, &whole);
        let own = m.mannequin.as_ref().unwrap();
        assert!(m.pose == POSE_STANDING && !own.hide_description && !own.left_handed);
    }

    #[test]
    fn invalid_pose_and_layer_fall_back_to_defaults() {
        let m = figure(&Compound::from([
            ("pose".into(), text("dying")),
            ("hidden_layers".into(), Tag::List(vec![text("cap")])),
        ]));
        assert_eq!(m.pose, POSE_STANDING);
        assert_eq!(m.mannequin.as_ref().unwrap().layers, ALL_LAYERS);
    }
}
