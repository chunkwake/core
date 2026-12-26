//! Игроки на диске: `<level-name>/playerdata/<uuid>.dat` (gzip NBT, как у ванилы).

use chunkwake_net::Uuid;
use chunkwake_net::survival::{Effect, PlayerSave};
use chunkwake_protocol::inventory::Stack;
use chunkwake_world::nbt::{self, Compound, Tag};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Слоты окна игрока под броню и вторую руку → ключи `equipment` ванилы.
const EQUIPMENT: [(usize, &str); 5] = [
    (5, "head"),
    (6, "chest"),
    (7, "legs"),
    (8, "feet"),
    (45, "offhand"),
];
/// Окно: основной инвентарь 9..36, хотбар 36..45. У ванилы хотбар 0..9.
const HOTBAR: usize = 36;

pub struct PlayerFiles {
    dir: PathBuf,
    /// `stats/<uuid>.json` (ванильный формат счётчиков).
    stats_dir: PathBuf,
    /// `advancements/<uuid>.json`.
    advancements_dir: PathBuf,
    data_version: i32,
    item_names: Vec<String>,
    item_ids: HashMap<String, i32>,
    /// Реестр `mob_effect`: имя → ID.
    effects: HashMap<String, i32>,
}

impl PlayerFiles {
    pub fn new(
        world_dir: &Path,
        data_version: i32,
        item_ids: HashMap<String, i32>,
        effects: HashMap<String, i32>,
    ) -> Self {
        let mut item_names =
            vec![String::new(); item_ids.values().max().map_or(0, |&m| m as usize + 1)];
        for (name, &id) in &item_ids {
            item_names[id as usize] = name.clone();
        }
        Self {
            dir: world_dir.join("playerdata"),
            stats_dir: world_dir.join("stats"),
            advancements_dir: world_dir.join("advancements"),
            data_version,
            item_names,
            item_ids,
            effects,
        }
    }

    fn path(&self, uuid: Uuid) -> PathBuf {
        self.dir.join(format!("{}.dat", uuid.hyphenated()))
    }

    pub fn load(&self, uuid: Uuid) -> Result<Option<PlayerSave>, String> {
        let Some(root) = nbt::read_gzip_file(&self.path(uuid))? else {
            return Ok(None);
        };
        let mut s = from_nbt(&root, &self.item_ids);
        if let Some(s) = s.as_mut() {
            s.effects = effects_from(&root, &self.effects);
            s.stats = self.read_stats(uuid);
            s.advancements = self.read_advancements(uuid);
        }
        Ok(s)
    }

    fn stats_path(&self, uuid: Uuid) -> PathBuf {
        self.stats_dir.join(format!("{}.json", uuid.hyphenated()))
    }

    /// `stats/<uuid>.json`: `{"stats":{"<тип>":{"<значение>":N}}}`.
    fn read_stats(&self, uuid: Uuid) -> Vec<((String, String), i32)> {
        let Ok(bytes) = std::fs::read(self.stats_path(uuid)) else {
            return Vec::new();
        };
        let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let Some(map) = json.get("stats").and_then(serde_json::Value::as_object) else {
            return out;
        };
        for (kind, values) in map {
            let Some(values) = values.as_object() else {
                continue;
            };
            for (value, n) in values {
                if let Some(n) = n.as_i64() {
                    out.push(((kind.clone(), value.clone()), n as i32));
                }
            }
        }
        out
    }

    fn write_stats(&self, uuid: Uuid, stats: &[((String, String), i32)]) -> Result<(), String> {
        std::fs::create_dir_all(&self.stats_dir)
            .map_err(|e| format!("create {}: {e}", self.stats_dir.display()))?;
        let mut map = serde_json::Map::new();
        for ((kind, value), n) in stats {
            let entry = map
                .entry(kind.clone())
                .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
            if let Some(values) = entry.as_object_mut() {
                values.insert(value.clone(), serde_json::Value::from(*n));
            }
        }
        let root = serde_json::json!({
            "stats": serde_json::Value::Object(map),
            "DataVersion": self.data_version,
        });
        let bytes = serde_json::to_vec(&root).map_err(|e| format!("stats json: {e}"))?;
        write_json_if_changed(&self.stats_path(uuid), &bytes)
    }

    fn advancements_path(&self, uuid: Uuid) -> PathBuf {
        self.advancements_dir
            .join(format!("{}.json", uuid.hyphenated()))
    }

    /// `advancements/<uuid>.json`: `{ "<id>": {"criteria": {...}, "done": bool} }`.
    fn read_advancements(&self, uuid: Uuid) -> Vec<(String, Vec<(String, i64)>)> {
        let Ok(bytes) = std::fs::read(self.advancements_path(uuid)) else {
            return Vec::new();
        };
        let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            return Vec::new();
        };
        let Some(map) = json.as_object() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (id, progress) in map {
            if id == "DataVersion" {
                continue;
            }
            let Some(criteria) = progress.get("criteria").and_then(|c| c.as_object()) else {
                continue;
            };
            let rows: Vec<(String, i64)> = criteria
                .iter()
                .map(|(name, at)| {
                    let millis = at
                        .as_i64()
                        .or_else(|| {
                            at.as_str().and_then(|s| {
                                chrono::DateTime::parse_from_rfc3339(s)
                                    .ok()
                                    .map(|d| d.timestamp_millis())
                            })
                        })
                        .unwrap_or(0);
                    (name.clone(), millis)
                })
                .collect();
            if !rows.is_empty() {
                out.push((id.clone(), rows));
            }
        }
        out
    }

    fn write_advancements(
        &self,
        uuid: Uuid,
        data: &[(String, Vec<(String, i64)>)],
    ) -> Result<(), String> {
        std::fs::create_dir_all(&self.advancements_dir)
            .map_err(|e| format!("create {}: {e}", self.advancements_dir.display()))?;
        let mut map = serde_json::Map::new();
        for (id, criteria) in data {
            let mut rows = serde_json::Map::new();
            for (name, at) in criteria {
                let stamp = chrono::DateTime::from_timestamp_millis(*at)
                    .map(|d| d.to_rfc3339())
                    .unwrap_or_default();
                rows.insert(name.clone(), serde_json::Value::String(stamp));
            }
            let done = !rows.is_empty();
            map.insert(
                format!("minecraft:{id}"),
                serde_json::json!({
                    "criteria": serde_json::Value::Object(rows),
                    "done": done,
                }),
            );
        }
        map.insert(
            "DataVersion".into(),
            serde_json::Value::from(self.data_version),
        );
        let bytes = serde_json::to_vec(&serde_json::Value::Object(map))
            .map_err(|e| format!("advancements json: {e}"))?;
        write_json_if_changed(&self.advancements_path(uuid), &bytes)
    }

    pub fn save(&self, uuid: Uuid, s: &PlayerSave) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| format!("create {}: {e}", self.dir.display()))?;
        let mut root = to_nbt(s, self.data_version, &self.item_names);
        let names: HashMap<i32, &String> = self.effects.iter().map(|(n, &id)| (id, n)).collect();
        let list: Vec<Tag> = s
            .effects
            .iter()
            .filter_map(|e| {
                Some(Tag::Compound(Compound::from([
                    ("id".into(), Tag::String((*names.get(&e.id)?).clone())),
                    ("amplifier".into(), Tag::Byte(e.amplifier as i8)),
                    ("duration".into(), Tag::Int(e.duration)),
                    ("ambient".into(), Tag::Byte(i8::from(e.ambient))),
                    ("show_particles".into(), Tag::Byte(i8::from(e.particles))),
                    ("show_icon".into(), Tag::Byte(i8::from(e.show_icon))),
                ])))
            })
            .collect();
        if !list.is_empty() {
            root.insert("active_effects".into(), Tag::List(list));
        }
        self.write_stats(uuid, &s.stats)?;
        self.write_advancements(uuid, &s.advancements)?;
        nbt::write_gzip_file(&self.path(uuid), &root)
    }
}

fn write_json_if_changed(path: &Path, bytes: &[u8]) -> Result<(), String> {
    // Автосейв идёт каждые 30 секунд, а счётчики и достижения у стоящего
    // игрока не меняются. Чтение маленького файла из кеша дешевле его
    // перезаписи с временным файлом и переименованием.
    if std::fs::read(path).is_ok_and(|old| old.as_slice() == bytes) {
        return Ok(());
    }
    chunkwake_net::write_atomic(path, bytes).map_err(|e| format!("write {}: {e}", path.display()))
}

/// `active_effects` ванилы (`MobEffectInstance.CODEC`).
fn effects_from(root: &Compound, ids: &HashMap<String, i32>) -> Vec<Effect> {
    root.get("active_effects")
        .and_then(Tag::as_list)
        .unwrap_or(&[])
        .iter()
        .filter_map(|t| {
            let c = t.as_compound()?;
            let id = *ids.get(c.get("id")?.as_str()?)?;
            let int = |k: &str| c.get(k).and_then(Tag::as_i64);
            Some(Effect {
                id,
                amplifier: int("amplifier").unwrap_or(0).clamp(0, 255) as u8,
                duration: int("duration").unwrap_or(0) as i32,
                ambient: int("ambient").unwrap_or(0) != 0,
                particles: int("show_particles").unwrap_or(1) != 0,
                show_icon: int("show_icon").unwrap_or(1) != 0,
                age: 0,
            })
        })
        .filter(|e| e.duration != 0)
        .collect()
}

fn stack_nbt(s: Stack, names: &[String]) -> Option<Compound> {
    chunkwake_net::stack_nbt::named_nbt(s, names.get(s.item as usize)?, &|id| {
        names.get(id as usize).cloned()
    })
}

fn stack_from(c: &Compound, ids: &HashMap<String, i32>) -> Option<Stack> {
    chunkwake_net::stack_nbt::from_nbt(c, |n| ids.get(n).copied())
}

pub fn to_nbt(s: &PlayerSave, data_version: i32, names: &[String]) -> Compound {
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
        ("DataVersion".into(), Tag::Int(data_version)),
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
            Tag::List(chunkwake_net::attributes::to_nbt(list)),
        );
    }
    root.insert("recipeBook".into(), recipe_book_nbt(s));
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

fn recipe_book_from(root: &Compound) -> (Vec<String>, Vec<String>, [[bool; 2]; 4]) {
    let mut settings = [[false; 2]; 4];
    let Some(c) = root.get("recipeBook").and_then(Tag::as_compound) else {
        return (Vec::new(), Vec::new(), settings);
    };
    let list = |key: &str| -> Vec<String> {
        c.get(key)
            .and_then(Tag::as_list)
            .unwrap_or(&[])
            .iter()
            .filter_map(|t| t.as_str().map(str::to_owned))
            .collect()
    };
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
        settings[i][0] = c.get(*open).and_then(Tag::as_i64).is_some_and(|v| v != 0);
        settings[i][1] = c
            .get(*filtering)
            .and_then(Tag::as_i64)
            .is_some_and(|v| v != 0);
    }
    (list("recipes"), list("toBeDisplayed"), settings)
}

/// Точка возрождения из сохранения.
struct SavedSpawn {
    pos: Option<[i32; 3]>,
    forced: bool,
    dimension: Option<String>,
    angle: [f32; 2],
}

/// `respawn` (26.3) или старые `SpawnX`/`SpawnY`/`SpawnZ`/`SpawnForced`.
fn spawn_from(root: &Compound) -> SavedSpawn {
    if let Some(r) = root.get("respawn").and_then(Tag::as_compound) {
        let pos = match r.get("pos") {
            Some(Tag::IntArray(v)) if v.len() == 3 => Some([v[0], v[1], v[2]]),
            _ => None,
        };
        let f = |k: &str| match r.get(k) {
            Some(Tag::Float(v)) => *v,
            _ => 0.0,
        };
        let dimension = match r.get("dimension") {
            Some(Tag::String(d)) if d != "minecraft:overworld" => Some(d.clone()),
            _ => None,
        };
        return SavedSpawn {
            pos,
            forced: r
                .get("forced")
                .and_then(Tag::as_i64)
                .is_some_and(|v| v != 0),
            dimension,
            angle: [f("yaw"), f("pitch")],
        };
    }
    let n = |k: &str| root.get(k).and_then(Tag::as_i64).map(|v| v as i32);
    let pos = (|| Some([n("SpawnX")?, n("SpawnY")?, n("SpawnZ")?]))();
    SavedSpawn {
        pos,
        forced: root
            .get("SpawnForced")
            .and_then(Tag::as_i64)
            .is_none_or(|v| v != 0),
        dimension: None,
        angle: [0.0; 2],
    }
}

pub fn from_nbt(root: &Compound, ids: &HashMap<String, i32>) -> Option<PlayerSave> {
    let f = |k: &str| match root.get(k) {
        Some(Tag::Float(v)) => Some(*v),
        _ => None,
    };
    let pos = match root.get("Pos")?.as_list()? {
        [Tag::Double(x), Tag::Double(y), Tag::Double(z)] => [*x, *y, *z],
        _ => return None,
    };
    let (yaw, pitch) = match root.get("Rotation").and_then(Tag::as_list) {
        Some([Tag::Float(y), Tag::Float(p)]) => (*y, *p),
        _ => (0.0, 0.0),
    };
    let mut slots = Vec::new();
    for t in root.get("Inventory").and_then(Tag::as_list).unwrap_or(&[]) {
        let Some(c) = t.as_compound() else { continue };
        let Some(slot) = c.get("Slot").and_then(Tag::as_i64) else {
            continue;
        };
        let window = match slot {
            0..9 => slot as usize + HOTBAR,
            9..36 => slot as usize,
            _ => continue,
        };
        if let Some(s) = stack_from(c, ids) {
            slots.push((window, s));
        }
    }
    if let Some(eq) = root.get("equipment").and_then(Tag::as_compound) {
        for (window, key) in EQUIPMENT {
            if let Some(s) = eq
                .get(key)
                .and_then(Tag::as_compound)
                .and_then(|c| stack_from(c, ids))
            {
                slots.push((window, s));
            }
        }
    }
    slots.sort_by_key(|&(i, _)| i);
    let mut ender = Vec::new();
    for t in root.get("EnderItems").and_then(Tag::as_list).unwrap_or(&[]) {
        let Some(c) = t.as_compound() else { continue };
        let Some(slot) = c.get("Slot").and_then(Tag::as_i64) else {
            continue;
        };
        if !(0..27).contains(&slot) {
            continue;
        }
        if let Some(s) = stack_from(c, ids) {
            ender.push((slot as usize, s));
        }
    }
    ender.sort_by_key(|&(i, _)| i);
    let spawn = spawn_from(root);
    let (recipes, recipes_highlight, recipe_book_settings) = recipe_book_from(root);
    Some(PlayerSave {
        pos,
        yaw,
        pitch,
        health: f("Health").unwrap_or(20.0),
        food: root.get("foodLevel").and_then(Tag::as_i64).unwrap_or(20) as i32,
        saturation: f("foodSaturationLevel").unwrap_or(5.0),
        exhaustion: f("foodExhaustionLevel").unwrap_or(0.0),
        selected: root
            .get("SelectedItemSlot")
            .and_then(Tag::as_i64)
            .unwrap_or(0)
            .clamp(0, 8) as usize,
        slots,
        ender,
        game_mode: root
            .get("playerGameType")
            .and_then(Tag::as_i64)
            .filter(|m| (0..4).contains(m))
            .map(|m| m as u8),
        effects: Vec::new(),
        spawn: spawn.pos,
        spawn_forced: spawn.forced,
        spawn_dimension: spawn.dimension,
        spawn_angle: spawn.angle,
        last_death: root
            .get("LastDeathLocation")
            .and_then(Tag::as_compound)
            .and_then(|at| match (at.get("dimension"), at.get("pos")) {
                (Some(Tag::String(dimension)), Some(Tag::IntArray(pos))) => {
                    Some((dimension.clone(), pos[..].try_into().ok()?))
                }
                _ => None,
            }),
        raid_omen_position: match root.get("raid_omen_position") {
            Some(Tag::IntArray(pos)) => pos[..].try_into().ok(),
            _ => None,
        },
        seen_credits: root
            .get("seenCredits")
            .and_then(Tag::as_i64)
            .is_some_and(|v| v != 0),
        bukkit_values: root.get("BukkitValues").and_then(Tag::as_compound).cloned(),
        root_vehicle: root.get("RootVehicle").and_then(Tag::as_compound).cloned(),
        abilities: root.get("abilities").and_then(Tag::as_compound).map(|c| {
            let on = |k: &str| c.get(k).and_then(Tag::as_i64).is_some_and(|v| v != 0);
            let speed = |k: &str, or: f32| match c.get(k) {
                Some(Tag::Float(v)) if v.is_finite() => *v,
                _ => or,
            };
            let base = chunkwake_net::play::Abilities::default();
            chunkwake_net::play::Abilities {
                walk: speed("walkSpeed", base.walk),
                fly: speed("flySpeed", base.fly),
                may_fly: on("mayfly"),
                flying: on("flying"),
            }
        }),
        attributes: chunkwake_net::attributes::from_nbt(root, |_| None),
        stats: Vec::new(),
        advancements: Vec::new(),
        recipes,
        recipes_highlight,
        recipe_book_settings,
        dimension: root
            .get("Dimension")
            .and_then(Tag::as_str)
            .filter(|d| *d != "minecraft:overworld")
            .map(str::to_owned),
        xp: chunkwake_net::xp::Experience {
            level: root
                .get("XpLevel")
                .and_then(Tag::as_i64)
                .unwrap_or(0)
                .max(0) as i32,
            progress: f("XpP").unwrap_or(0.0).clamp(0.0, 1.0),
            total: root
                .get("XpTotal")
                .and_then(Tag::as_i64)
                .unwrap_or(0)
                .max(0) as i32,
            seed: root.get("XpSeed").and_then(Tag::as_i64).unwrap_or(0) as i32,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_with_vanilla_slots() {
        let ids = HashMap::from([
            ("minecraft:stone".to_string(), 1),
            ("minecraft:bread".to_string(), 2),
        ]);
        let names = vec![
            String::new(),
            "minecraft:stone".into(),
            "minecraft:bread".into(),
        ];
        let s = PlayerSave {
            pos: [1.5, 64.0, -3.25],
            yaw: 45.0,
            pitch: 10.0,
            health: 13.0,
            food: 17,
            saturation: 2.5,
            exhaustion: 1.25,
            selected: 3,
            game_mode: Some(1),
            effects: Vec::new(),
            xp: chunkwake_net::xp::Experience {
                level: 7,
                progress: 0.5,
                total: 120,
                seed: -9,
            },
            spawn: Some([8, 64, -2]),
            spawn_forced: false,
            spawn_dimension: Some("minecraft:the_nether".into()),
            spawn_angle: [90.0, 0.0],
            last_death: Some(("minecraft:the_end".into(), [-3, 60, 9])),
            seen_credits: true,
            raid_omen_position: Some([10, 64, -20]),
            bukkit_values: Some(Compound::from([("myplugin:coins".into(), Tag::Int(42))])),
            root_vehicle: Some(Compound::from([(
                "Attach".into(),
                Tag::IntArray(vec![1, 2, 3, 4]),
            )])),
            abilities: Some(chunkwake_net::play::Abilities {
                walk: 0.2,
                fly: 0.1,
                may_fly: true,
                flying: true,
            }),
            attributes: vec![(
                "minecraft:max_health".into(),
                chunkwake_net::attributes::AttrState {
                    base: Some(40.0),
                    modifiers: vec![chunkwake_net::attributes::AttrMod {
                        id: "myplugin:bonus".into(),
                        amount: 0.5,
                        op: 1,
                        transient: false,
                    }],
                },
            )],
            stats: Vec::new(),
            advancements: Vec::new(),
            recipes: Vec::new(),
            recipes_highlight: Vec::new(),
            recipe_book_settings: [[false; 2]; 4],
            dimension: Some("minecraft:the_nether".into()),
            ender: vec![(
                2,
                Stack {
                    item: 2,
                    count: 1,
                    damage: 0,
                    extra: 0,
                },
            )],
            slots: vec![
                (
                    5,
                    Stack {
                        item: 1,
                        count: 1,
                        damage: 0,
                        extra: 0,
                    },
                ),
                (
                    10,
                    Stack {
                        item: 1,
                        count: 64,
                        damage: 0,
                        extra: 0,
                    },
                ),
                (
                    36,
                    Stack {
                        item: 2,
                        count: 1,
                        damage: 7,
                        extra: 0,
                    },
                ),
                (
                    45,
                    Stack {
                        item: 2,
                        count: 1,
                        damage: 0,
                        extra: 0,
                    },
                ),
            ],
        };
        let root = to_nbt(&s, 4000, &names);
        // Хотбар у ванилы — слоты 0..9, вторая рука — в equipment.
        let inv = root["Inventory"].as_list().unwrap();
        let slot_of = |t: &Tag| t.as_compound().unwrap()["Slot"].as_i64().unwrap();
        assert_eq!(inv.iter().map(slot_of).collect::<Vec<_>>(), vec![10, 0]);
        let ender = root["EnderItems"].as_list().unwrap();
        assert_eq!(ender.iter().map(slot_of).collect::<Vec<_>>(), vec![2]);
        assert!(
            root["equipment"]
                .as_compound()
                .unwrap()
                .contains_key("offhand")
        );
        let bytes = nbt::write_root(&root);
        let back = from_nbt(&nbt::read_root(&bytes).unwrap(), &ids).unwrap();
        assert_eq!(back, s);
        let respawn = root["respawn"].as_compound().unwrap();
        assert_eq!(respawn["forced"].as_i64(), Some(0));
        assert_eq!(respawn["pos"], Tag::IntArray(vec![8, 64, -2]));
        assert_eq!(
            respawn["dimension"],
            Tag::String("minecraft:the_nether".into())
        );
        let mut forced = s.clone();
        forced.spawn_forced = true;
        forced.spawn_dimension = None;
        let forced_root = to_nbt(&forced, 4000, &names);
        let respawn = forced_root["respawn"].as_compound().unwrap();
        assert_eq!(respawn["forced"].as_i64(), Some(1));
        assert_eq!(
            respawn["dimension"],
            Tag::String("minecraft:overworld".into())
        );
        assert_eq!(from_nbt(&forced_root, &ids), Some(forced));
        // Старые ключи до 1.21.5: без `SpawnForced` точка принудительная.
        let mut legacy = root.clone();
        legacy.remove("respawn");
        legacy.insert("SpawnX".into(), Tag::Int(8));
        legacy.insert("SpawnY".into(), Tag::Int(64));
        legacy.insert("SpawnZ".into(), Tag::Int(-2));
        let old = from_nbt(&legacy, &ids).unwrap();
        assert_eq!(old.spawn, Some([8, 64, -2]));
        assert!(old.spawn_forced);
        assert_eq!(old.spawn_dimension, None);
    }

    #[test]
    fn empty_progress_overwrites_old_files_like_vanilla() {
        let dir = std::env::temp_dir().join(format!(
            "chunkwake-players-{}-{}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let files = PlayerFiles::new(&dir, 4000, HashMap::new(), HashMap::new());
        let uuid = Uuid::from_u128(0x1234);

        files
            .write_stats(uuid, &[(("minecraft:custom".into(), "x".into()), 1)])
            .unwrap();
        files.write_stats(uuid, &[]).unwrap();
        let stats: serde_json::Value =
            serde_json::from_slice(&std::fs::read(files.stats_path(uuid)).unwrap()).unwrap();
        assert!(stats["stats"].as_object().unwrap().is_empty());

        files
            .write_advancements(uuid, &[("story/root".into(), vec![("done".into(), 1)])])
            .unwrap();
        files.write_advancements(uuid, &[]).unwrap();
        let advancements: serde_json::Value =
            serde_json::from_slice(&std::fs::read(files.advancements_path(uuid)).unwrap()).unwrap();
        assert_eq!(advancements.as_object().unwrap().len(), 1);
        assert!(advancements.get("DataVersion").is_some());

        std::fs::remove_dir_all(dir).unwrap();
    }
}
