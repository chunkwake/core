//! Игрок в NBT: то, что ваниль пишет в `playerdata` и показывает `/data`.

use crate::survival::PlayerSave;
use chunkwake_protocol::inventory::Stack;
use chunkwake_world::nbt::{Compound, Tag};

/// Слоты окна игрока под броню и вторую руку → ключи `equipment` ванилы.
pub const EQUIPMENT: [(usize, &str); 5] = [
    (5, "head"),
    (6, "chest"),
    (7, "legs"),
    (8, "feet"),
    (45, "offhand"),
];
/// Окно: основной инвентарь 9..36, хотбар 36..45. У ванилы хотбар 0..9.
pub const HOTBAR: usize = 36;

/// Попугаи на плечах игрока.
pub const SHOULDERS: [&str; 2] = ["ShoulderEntityLeft", "ShoulderEntityRight"];

/// Поля `WardenSpawnTracker` в порядке [`PlayerSave::warden_tracker`].
pub const WARDEN_TRACKER: [&str; 3] = [
    "ticks_since_last_warning",
    "warning_level",
    "cooldown_ticks",
];

/// Стопка в NBT по таблице имён предметов.
pub fn stack_nbt(s: Stack, names: &[String]) -> Option<Compound> {
    crate::stack_nbt::named_nbt(s, names.get(s.item as usize)?, &|id| {
        names.get(id as usize).cloned()
    })
}

/// Игрок в ключах ванили; `DataVersion` добавляет тот, кто пишет файл.
pub fn to_nbt<'a>(
    s: &PlayerSave,
    names: &[String],
    effect_name: &dyn Fn(i32) -> Option<&'a str>,
) -> Compound {
    let mut inventory = Vec::new();
    let mut equipment = Compound::new();
    for &(i, stack) in &s.slots {
        let Some(mut c) = stack_nbt(stack, names) else {
            continue;
        };
        if let Some(&(_, key)) = EQUIPMENT.iter().find(|(w, _)| *w == i) {
            equipment.insert(key.into(), Tag::Compound(c));
            continue;
        }
        let slot = match i {
            HOTBAR..45 => i - HOTBAR,
            9..HOTBAR => i,
            _ => continue,
        };
        c.insert("Slot".into(), Tag::Byte(slot as i8));
        inventory.push(Tag::Compound(c));
    }
    let mut ender = Vec::new();
    for &(i, stack) in &s.ender {
        if i >= 27 {
            continue;
        }
        let Some(mut c) = stack_nbt(stack, names) else {
            continue;
        };
        c.insert("Slot".into(), Tag::Byte(i as i8));
        ender.push(Tag::Compound(c));
    }
    let mut root = Compound::from([
        (
            "Dimension".into(),
            Tag::String(
                s.dimension
                    .clone()
                    .unwrap_or_else(|| "minecraft:overworld".into()),
            ),
        ),
        (
            "Pos".into(),
            Tag::List(s.pos.iter().map(|&v| Tag::Double(v)).collect()),
        ),
        (
            "Rotation".into(),
            Tag::List(vec![Tag::Float(s.yaw), Tag::Float(s.pitch)]),
        ),
        ("Health".into(), Tag::Float(s.health)),
        ("foodLevel".into(), Tag::Int(s.food)),
        ("foodSaturationLevel".into(), Tag::Float(s.saturation)),
        ("foodExhaustionLevel".into(), Tag::Float(s.exhaustion)),
        ("SelectedItemSlot".into(), Tag::Int(s.selected as i32)),
        ("XpLevel".into(), Tag::Int(s.xp.level)),
        ("XpP".into(), Tag::Float(s.xp.progress)),
        ("XpTotal".into(), Tag::Int(s.xp.total)),
        ("Score".into(), Tag::Int(s.xp.score)),
        ("XpSeed".into(), Tag::Int(s.xp.seed)),
        (
            "playerGameType".into(),
            Tag::Int(s.game_mode.unwrap_or(0) as i32),
        ),
        ("Inventory".into(), Tag::List(inventory)),
        ("EnderItems".into(), Tag::List(ender)),
        ("equipment".into(), Tag::Compound(equipment)),
    ]);
    // `ServerPlayer.RespawnConfig.CODEC`: `GlobalPos` + взгляд + `forced`.
    if let Some([x, y, z]) = s.spawn {
        let dimension = s
            .spawn_dimension
            .clone()
            .unwrap_or_else(|| "minecraft:overworld".into());
        let respawn = Compound::from([
            ("dimension".into(), Tag::String(dimension)),
            ("pos".into(), Tag::IntArray(vec![x, y, z])),
            ("yaw".into(), Tag::Float(s.spawn_angle[0])),
            ("pitch".into(), Tag::Float(s.spawn_angle[1])),
            ("forced".into(), Tag::Byte(u8::from(s.spawn_forced) as i8)),
        ]);
        root.insert("respawn".into(), Tag::Compound(respawn));
    }
    if let Some((dimension, pos)) = &s.last_death {
        root.insert(
            "LastDeathLocation".into(),
            Tag::Compound(Compound::from([
                ("dimension".into(), Tag::String(dimension.clone())),
                ("pos".into(), Tag::IntArray(pos.to_vec())),
            ])),
        );
    }
    if let Some(pos) = s.raid_omen_position {
        root.insert("raid_omen_position".into(), Tag::IntArray(pos.to_vec()));
    }
    let warned = WARDEN_TRACKER.iter().zip(s.warden_tracker);
    root.insert(
        "warden_spawn_tracker".into(),
        Tag::Compound(warned.map(|(&k, v)| (k.into(), Tag::Int(v))).collect()),
    );
    root.insert(
        "seenCredits".into(),
        Tag::Byte(u8::from(s.seen_credits) as i8),
    );
    if let Some(values) = s.bukkit_values.as_ref().filter(|c| !c.is_empty()) {
        root.insert("BukkitValues".into(), Tag::Compound(values.clone()));
    }
    if let Some(v) = &s.root_vehicle {
        root.insert("RootVehicle".into(), Tag::Compound(v.clone()));
    }
    for (key, mob) in SHOULDERS.iter().zip(&s.shoulders) {
        if let Some(mob) = mob {
            root.insert((*key).into(), Tag::Compound(mob.clone()));
        }
    }
    if let Some(a) = s.abilities {
        let mode = s.game_mode.unwrap_or(0);
        let flag = |v: bool| Tag::Byte(i8::from(v));
        root.insert(
            "abilities".into(),
            Tag::Compound(Compound::from([
                ("invulnerable".into(), flag(matches!(mode, 1 | 3))),
                ("flying".into(), flag(a.flying)),
                ("mayfly".into(), flag(a.may_fly)),
                ("instabuild".into(), flag(mode == 1)),
                ("mayBuild".into(), flag(mode < 2)),
                ("flySpeed".into(), Tag::Float(a.fly)),
                ("walkSpeed".into(), Tag::Float(a.walk)),
            ])),
        );
    }
    if !s.attributes.is_empty() {
        let list = s.attributes.iter().map(|(n, a)| (n.as_str(), 0.0, a));
        root.insert(
            "attributes".into(),
            Tag::List(crate::attributes::to_nbt(list)),
        );
    }
    root.insert("recipeBook".into(), recipe_book_nbt(s));
    let effects: Vec<Tag> = s
        .effects
        .iter()
        .filter_map(|e| {
            Some(Tag::Compound(Compound::from([
                ("id".into(), Tag::String(effect_name(e.id)?.to_owned())),
                ("amplifier".into(), Tag::Byte(e.amplifier as i8)),
                ("duration".into(), Tag::Int(e.duration)),
                ("ambient".into(), Tag::Byte(i8::from(e.ambient))),
                ("show_particles".into(), Tag::Byte(i8::from(e.particles))),
                ("show_icon".into(), Tag::Byte(i8::from(e.show_icon))),
            ])))
        })
        .collect();
    if !effects.is_empty() {
        root.insert("active_effects".into(), Tag::List(effects));
    }
    root
}

/// `ServerRecipeBook.pack()`: `recipes`, `toBeDisplayed` и настройки книги.
fn recipe_book_nbt(s: &PlayerSave) -> Tag {
    let list = |v: &[String]| Tag::List(v.iter().map(|x| Tag::String(x.clone())).collect());
    let mut c = Compound::new();
    c.insert("recipes".into(), list(&s.recipes));
    c.insert("toBeDisplayed".into(), list(&s.recipes_highlight));
    let keys = [
        ("isGuiOpen", "isFilteringCraftable"),
        ("isFurnaceGuiOpen", "isFurnaceFilteringCraftable"),
        (
            "isBlastingFurnaceGuiOpen",
            "isBlastingFurnaceFilteringCraftable",
        ),
        ("isSmokerGuiOpen", "isSmokerFilteringCraftable"),
    ];
    for (i, (open, filtering)) in keys.iter().enumerate() {
        c.insert(
            (*open).into(),
            Tag::Byte(i8::from(s.recipe_book_settings[i][0])),
        );
        c.insert(
            (*filtering).into(),
            Tag::Byte(i8::from(s.recipe_book_settings[i][1])),
        );
    }
    Tag::Compound(c)
}
