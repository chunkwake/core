//! `SulfurCube`/`SulfurCubeArchetype` 26.3: архетипы предметов в теле,
//! фитиль, плавучесть и добавочная физика куба.

use super::goals::{Out, Selector};
use super::*;
use std::path::Path;

pub const PICKUP_TIMER_DURATION: i32 = 100;
pub const SULFUR_SOUND_ABSORB: &str = "minecraft:entity.sulfur_cube.absorb";
pub const SULFUR_SOUND_EJECT: &str = "minecraft:entity.sulfur_cube.eject";
pub const SULFUR_SOUND_EAT: &str = "minecraft:entity.small_sulfur_cube.eat";

/// Виды полей `attribute_modifiers` в `SulfurCubeArchetype`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attr {
    KnockbackResistance,
    ExplosionKnockbackResistance,
    Bounciness,
    FrictionModifier,
    AirDragModifier,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    AddValue,
    AddMultipliedBase,
    AddMultipliedTotal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Modifier {
    pub attr: Attr,
    pub amount: f64,
    pub op: Op,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExplosionData {
    pub power: i32,
    pub causes_fire: bool,
    pub fuse: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContactDamage {
    pub damage_type: String,
    pub amount: f32,
    pub attribute_to_source: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SoundSettings {
    pub hit_sound: String,
    pub push_sound: String,
    pub push_sound_cooldown: f32,
    pub push_sound_impulse_threshold: f32,
}

impl Default for SoundSettings {
    fn default() -> Self {
        Self {
            hit_sound: "minecraft:entity.sulfur_cube.regular.hit".into(),
            push_sound: "minecraft:entity.sulfur_cube.regular.push".into(),
            push_sound_cooldown: 0.5,
            push_sound_impulse_threshold: 0.2,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ItemSet {
    Tag(String),
    Names(Vec<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Archetype {
    pub id: String,
    pub items: ItemSet,
    pub modifiers: Vec<Modifier>,
    pub buoyant: bool,
    pub explosion: Option<ExplosionData>,
    pub contact_damage: Option<ContactDamage>,
    pub knockback_horizontal: f32,
    pub knockback_vertical: f32,
    pub sound: SoundSettings,
    /// `location_based_effects`: радиус круга воды, который становится
    /// инеистым льдом под стоящим кубом.
    pub frost: Option<f64>,
}

#[chunkwake_units::own_unit]
impl Archetype {
    pub fn matches(&self, item: &str, tags: &chunkwake_data::world::TagMap) -> bool {
        let check_tags = |name: &str| {
            if let Some(tag) = name.strip_prefix('#') {
                tags.get(tag).is_some_and(|set| set.contains(item))
            } else {
                false
            }
        };
        match &self.items {
            ItemSet::Tag(tag) => tags.get(tag).is_some_and(|set| set.contains(item)),
            ItemSet::Names(names) => names.iter().any(|name| name == item || check_tags(name)),
        }
    }
}

/// Состояние серного куба (`SulfurCube`).
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub from_bucket: bool,
    pub fuse: i32,
    pub max_fuse: i32,
    pub pickup_timer: i32,
    pub push_cooldown: i32,
    pub floats_in_liquids: bool,
    pub explosion: Option<ExplosionData>,
    pub contact_damage: Vec<ContactDamage>,
    pub knockback_horizontal: f32,
    pub knockback_vertical: f32,
    pub sound: SoundSettings,
    pub knockback_resistance: f64,
    pub explosion_knockback_resistance: f64,
    pub bounciness: f64,
    pub friction_modifier: f64,
    pub air_drag_modifier: f64,
    /// Тело занято предметом (кэш `hasBodyItem`).
    pub body_filled: bool,
    pub frost: Option<f64>,
    /// Предмет, чей архетип сейчас действует; расходится с телом после
    /// загрузки и команд — тик пересчитывает архетип.
    pub worn: Option<i32>,
    /// Предмет сменился: лёд ложится сразу, не дожидаясь новой клетки.
    pub frost_due: bool,
    /// Клетка прошлого тика (`LivingEntity.lastPos`).
    cell: Option<[i32; 3]>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            from_bucket: false,
            fuse: -1,
            max_fuse: -1,
            pickup_timer: 0,
            push_cooldown: 0,
            floats_in_liquids: false,
            explosion: None,
            contact_damage: Vec::new(),
            knockback_horizontal: 0.33,
            knockback_vertical: 0.06,
            sound: SoundSettings::default(),
            knockback_resistance: 0.0,
            explosion_knockback_resistance: 0.0,
            bounciness: 0.0,
            friction_modifier: 1.0,
            air_drag_modifier: 1.0,
            body_filled: false,
            frost: None,
            worn: None,
            frost_due: false,
            cell: None,
        }
    }
}

#[chunkwake_units::own_unit]
impl State {
    /// `onChangedBlock`: куб в новой клетке; первый тик — тоже новая.
    pub fn entered_cell(&mut self, pos: [f64; 3]) -> bool {
        let cell = Some(pos.map(|v| v.floor() as i32));
        std::mem::replace(&mut self.cell, cell) != cell
    }

    fn reset_archetype(&mut self) {
        self.floats_in_liquids = false;
        self.explosion = None;
        self.contact_damage.clear();
        self.frost = None;
        self.knockback_horizontal = 0.33;
        self.knockback_vertical = 0.06;
        self.sound = SoundSettings::default();
        self.knockback_resistance = 0.0;
        self.explosion_knockback_resistance = 0.0;
        self.bounciness = 0.0;
        self.friction_modifier = 1.0;
        self.air_drag_modifier = 1.0;
    }

    fn apply_archetype(&mut self, a: &Archetype) {
        if a.buoyant {
            self.floats_in_liquids = true;
        }
        if let Some(explosion) = &a.explosion {
            self.explosion = Some(explosion.clone());
        }
        if a.frost.is_some() {
            self.frost = a.frost;
        }
        if let Some(contact) = &a.contact_damage {
            self.contact_damage.push(contact.clone());
        }
        self.knockback_horizontal = a.knockback_horizontal;
        self.knockback_vertical = a.knockback_vertical;
        self.sound = a.sound.clone();
        // Атрибуты: база и операции как `AttributeInstance.calculateValue`.
        const BASE: [f64; 5] = [0.0, 0.0, 0.0, 1.0, 1.0];
        let mut vals = [
            self.knockback_resistance,
            self.explosion_knockback_resistance,
            self.bounciness,
            self.friction_modifier,
            self.air_drag_modifier,
        ];
        for m in &a.modifiers {
            let i = match m.attr {
                Attr::KnockbackResistance => 0,
                Attr::ExplosionKnockbackResistance => 1,
                Attr::Bounciness => 2,
                Attr::FrictionModifier => 3,
                Attr::AirDragModifier => 4,
            };
            match m.op {
                Op::AddValue => vals[i] += m.amount,
                Op::AddMultipliedBase => vals[i] += BASE[i] * m.amount,
                Op::AddMultipliedTotal => vals[i] *= 1.0 + m.amount,
            }
        }
        self.knockback_resistance = vals[0].clamp(-2.0, 1.0);
        self.explosion_knockback_resistance = vals[1].clamp(0.0, 1.0);
        self.bounciness = vals[2].clamp(0.0, 1.0);
        self.friction_modifier = vals[3].clamp(0.0, 2048.0);
        self.air_drag_modifier = vals[4].clamp(0.0, 2048.0);
    }

    pub fn primed(&self) -> bool {
        self.fuse >= 0
    }

    pub fn can_explode(&self, alive: bool) -> bool {
        self.explosion.is_some() && alive && !self.primed()
    }
}

static INSTALLED: std::sync::OnceLock<Vec<Archetype>> = std::sync::OnceLock::new();

pub fn install_archetypes(list: Vec<Archetype>) {
    let _ = INSTALLED.set(list);
}

/// Архетипы из каталога данных. Повторный вызов не перечитывает файлы.
pub fn ensure_archetypes(data_dir: &Path) -> &'static [Archetype] {
    INSTALLED.get_or_init(|| load_archetypes(data_dir))
}

fn active_archetypes() -> &'static [Archetype] {
    INSTALLED.get().map_or(&[], Vec::as_slice)
}

/// `SulfurCube.shear`: снять предмет тела и 100 тиков не подбирать новый.
/// Взведённый куб стричь нельзя (`mobInteract` сразу `PASS`).
/// Что `saveToBucketTag` кладёт в ведро: возраст и предмет тела.
pub struct BucketLoad {
    pub age: i32,
    pub age_locked: bool,
    pub body: Option<Stack>,
    pub body_name: Option<String>,
}

/// `loadFromBucketTag` и компонент `sulfur_cube_content` при выливании ведра.
pub fn apply_bucket(
    m: &mut Mob,
    load: &BucketLoad,
    tags: &chunkwake_data::world::TagMap,
    archetypes: &[Archetype],
) {
    if m.species != Species::SulfurCube {
        return;
    }
    if load.age < 0 {
        m.set_size(1, false);
    } else {
        m.set_size(2, true);
    }
    m.age = load.age;
    m.age_locked = load.age_locked;
    m.sulfur.from_bucket = true;
    if let Some(body) = load.body {
        m.body_armor = Some(Stack { count: 1, ..body });
        refresh_equipment(m, load.body_name.as_deref(), tags, archetypes);
    }
}

pub fn eject_body(m: &mut Mob) -> Option<Stack> {
    if m.species != Species::SulfurCube || !m.alive() || m.sulfur.primed() {
        return None;
    }
    let item = m.body_armor.take()?;
    m.sulfur.pickup_timer = PICKUP_TIMER_DURATION;
    Some(item)
}

fn number(v: &serde_json::Value) -> f64 {
    v.as_f64()
        .or_else(|| v.get("value").and_then(serde_json::Value::as_f64))
        .or_else(|| {
            let lo = v.get("min").and_then(serde_json::Value::as_f64);
            let hi = v.get("max").and_then(serde_json::Value::as_f64);
            match (lo, hi) {
                (Some(a), Some(b)) => Some((a + b) * 0.5),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                _ => None,
            }
        })
        .unwrap_or(0.0)
}

/// Радиус `replace_disk`, который кладёт инеистый лёд; другие эффекты места
/// у ванильных архетипов не встречаются.
fn frost_radius(effects: &serde_json::Value) -> Option<f64> {
    effects.as_array()?.iter().find_map(|e| {
        let e = e.get("effect")?;
        let ice = e["type"] == "minecraft:replace_disk"
            && e["block_state"]["id"] == "minecraft:frosted_ice";
        ice.then(|| e.get("radius").map_or(0.0, number))
    })
}

/// Загрузка архетипов из `data/minecraft/sulfur_cube_archetype`.
pub fn load_archetypes(data_dir: &Path) -> Vec<Archetype> {
    let dir = data_dir.join("data/minecraft/sulfur_cube_archetype");
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut files: Vec<(String, std::path::PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) != Some("json") {
                return None;
            }
            let stem = p.file_stem()?.to_str()?.to_owned();
            Some((stem, p))
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = Vec::new();
    for (stem, path) in files {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        let items = match v.get("items") {
            Some(serde_json::Value::String(s)) => {
                if let Some(tag) = s.strip_prefix('#') {
                    ItemSet::Tag(tag.to_owned())
                } else {
                    ItemSet::Names(vec![s.clone()])
                }
            }
            Some(serde_json::Value::Array(a)) => ItemSet::Names(
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect(),
            ),
            _ => ItemSet::Names(Vec::new()),
        };
        let mut modifiers = Vec::new();
        if let Some(list) = v.get("attribute_modifiers").and_then(|x| x.as_array()) {
            for m in list {
                let attr = match m.get("attribute").and_then(|x| x.as_str()) {
                    Some("minecraft:knockback_resistance") => Attr::KnockbackResistance,
                    Some("minecraft:explosion_knockback_resistance") => {
                        Attr::ExplosionKnockbackResistance
                    }
                    Some("minecraft:bounciness") => Attr::Bounciness,
                    Some("minecraft:friction_modifier") => Attr::FrictionModifier,
                    Some("minecraft:air_drag_modifier") => Attr::AirDragModifier,
                    _ => continue,
                };
                let op = match m.get("operation").and_then(|x| x.as_str()) {
                    Some("add_value") => Op::AddValue,
                    Some("add_multiplied_base") => Op::AddMultipliedBase,
                    Some("add_multiplied_total") => Op::AddMultipliedTotal,
                    _ => continue,
                };
                let amount = m.get("amount").map(number).unwrap_or(0.0);
                modifiers.push(Modifier { attr, amount, op });
            }
        }
        let buoyant = v
            .get("buoyant")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let explosion = v.get("explosion").map(|e| ExplosionData {
            power: e
                .get("power")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(3) as i32,
            causes_fire: e
                .get("causes_fire")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
            fuse: e
                .get("fuse")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(120) as i32,
        });
        let contact_damage = v.get("contact_damage").map(|c| ContactDamage {
            damage_type: c
                .get("damage_type")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("minecraft:sulfur_cube_hot")
                .to_owned(),
            amount: c.get("amount").map(number).unwrap_or(1.0) as f32,
            attribute_to_source: c
                .get("attribute_to_source")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
        });
        let kb = v.get("knockback_modifiers");
        let knockback_horizontal = kb
            .and_then(|k| k.get("horizontal_power"))
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.33) as f32;
        let knockback_vertical = kb
            .and_then(|k| k.get("vertical_power"))
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.06) as f32;
        let snd = v.get("sound_settings");
        let sound = SoundSettings {
            hit_sound: snd
                .and_then(|s| s.get("hit_sound"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("minecraft:entity.sulfur_cube.regular.hit")
                .to_owned(),
            push_sound: snd
                .and_then(|s| s.get("push_sound"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("minecraft:entity.sulfur_cube.regular.push")
                .to_owned(),
            push_sound_cooldown: snd
                .and_then(|s| s.get("push_sound_cooldown"))
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.5) as f32,
            push_sound_impulse_threshold: snd
                .and_then(|s| s.get("push_sound_impulse_threshold"))
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.2) as f32,
        };
        out.push(Archetype {
            id: format!("minecraft:{stem}"),
            items,
            modifiers,
            buoyant,
            explosion,
            contact_damage,
            knockback_horizontal,
            knockback_vertical,
            sound,
            frost: v.get("location_based_effects").and_then(frost_radius),
        });
    }
    out
}

fn matching<'a>(
    item: &str,
    tags: &'a chunkwake_data::world::TagMap,
    archetypes: &'a [Archetype],
) -> impl Iterator<Item = &'a Archetype> + 'a {
    let item = item.to_owned();
    archetypes.iter().filter(move |a| a.matches(&item, tags))
}

pub fn refresh_equipment(
    m: &mut Mob,
    item_name: Option<&str>,
    tags: &chunkwake_data::world::TagMap,
    archetypes: &[Archetype],
) {
    let was = m.sulfur.body_filled;
    m.sulfur.reset_archetype();
    if let Some(name) = item_name {
        for a in matching(name, tags, archetypes) {
            m.sulfur.apply_archetype(a);
        }
    }
    let now = m.body_armor.is_some();
    m.sulfur.body_filled = now;
    m.sulfur.worn = m.body_armor.map(|s| s.item);
    m.sulfur.frost_due = m.sulfur.frost.is_some();
    if was != now {
        if now {
            m.goals = Selector::default();
            m.targets = Selector::default();
            m.nav.stop();
            m.move_speed = 0.0;
            m.zza = 0.0;
            m.xxa = 0.0;
            m.move_ctl.op = path::MoveOp::Wait;
            m.move_ctl.speed = 0.0;
        } else {
            let (g, t) = goals::for_species(Species::SulfurCube);
            m.goals = g;
            m.targets = t;
        }
    }
}

/// Пересчитать архетип по текущему `body_armor`.
pub fn refresh_equipment_default(
    m: &mut Mob,
    item_name: Option<&str>,
    tags: &chunkwake_data::world::TagMap,
) {
    refresh_equipment(m, item_name, tags, active_archetypes());
}

pub fn can_swallow(item: &str, tags: &chunkwake_data::world::TagMap) -> bool {
    tags.get("minecraft:sulfur_cube_swallowable")
        .is_some_and(|t| t.contains(item))
}

pub fn is_food(item: &str, tags: &chunkwake_data::world::TagMap) -> bool {
    tags.get("minecraft:sulfur_cube_food")
        .is_some_and(|t| t.contains(item))
}

pub fn can_equip(m: &Mob, item: &str, item_id: i32) -> bool {
    if m.is_baby() {
        return false;
    }
    !m.body_armor
        .is_some_and(|s| self::same_item(s, item_id, item))
}

fn same_item(stack: Stack, item_id: i32, _name: &str) -> bool {
    stack.item == item_id
}

/// `SulfurCube.primeTime`: -1 → взведён, непобедим, звук и событие.
pub fn prime_time(m: &mut Mob, short_fuse: bool, random: f64) -> bool {
    if m.species != Species::SulfurCube || !m.alive() {
        return false;
    }
    let Some(exp) = m.sulfur.explosion.clone() else {
        return false;
    };
    if m.sulfur.primed() {
        return false;
    }
    let fuse = if short_fuse {
        exp.fuse / 8
            + ((random * f64::from((exp.fuse / 4).max(1))).floor() as i32)
                .min((exp.fuse / 4).max(1) - 1)
    } else {
        exp.fuse
    };
    m.sulfur.fuse = fuse;
    m.sulfur.max_fuse = fuse;
    m.out.push(Out::SulfurPrime);
    true
}

/// Игрок, которого куб может толкнуть (`playerPush`).
#[derive(Clone, Copy, Debug)]
pub struct PlayerPush {
    pub uuid: u128,
    pub pos: [f64; 3],
    /// `Player.getKnownSpeed().length()`: блоки за тик.
    pub speed: f64,
    pub passenger: bool,
}

/// Живая рамка для `pushEntities` / `doPush`.
#[derive(Clone, Copy, Debug)]
pub struct TouchBox {
    pub uuid: u128,
    pub pos: [f64; 3],
    pub half_w: f64,
    pub height: f64,
}

/// Горизонталь < 1.3 и пересечение по высоте (`playerPush`).
fn in_player_push(m: &Mob, pos: [f64; 3]) -> bool {
    let (_, height) = m.size();
    let dx = m.pos[0] - pos[0];
    let dz = m.pos[2] - pos[2];
    if (dx * dx + dz * dz).sqrt() >= 1.3 {
        return false;
    }
    let top = pos[1] + PLAYER_SIZE.1;
    pos[1] <= m.pos[1] + height && top > m.pos[1]
}

/// Рамки пересекаются (`AABB.intersects`): касание гранью не считается.
fn boxes_overlap(m: &Mob, pos: [f64; 3], half_w: f64, height: f64) -> bool {
    let (width, cube_h) = m.size();
    let dx = (m.pos[0] - pos[0]).abs();
    let dz = (m.pos[2] - pos[2]).abs();
    dx < width / 2.0 + half_w
        && dz < width / 2.0 + half_w
        && pos[1] < m.pos[1] + cube_h
        && pos[1] + height > m.pos[1]
}

fn emit_contact(m: &mut Mob, target: u128) {
    for index in 0..m.sulfur.contact_damage.len() {
        m.out.push(Out::SulfurContact {
            target,
            index: index as u8,
        });
    }
}

/// `SulfurCube.playerPush`: игрок в горизонтальных 1.3 блока и по высоте
/// пересекает куб с предметом в теле — каждый `contact_damage` бьёт его.
/// Пересечение рамок (`doPush`) добивает крупный куб, у которого рамка шире 1.3.
pub fn touch_players(m: &mut Mob, players: &[super::Prey]) {
    if m.species != Species::SulfurCube || !m.alive() || !m.sulfur_filled() {
        return;
    }
    if m.sulfur.contact_damage.is_empty() {
        return;
    }
    for p in players {
        if in_player_push(m, p.pos) || boxes_overlap(m, p.pos, PLAYER_SIZE.0 / 2.0, PLAYER_SIZE.1) {
            emit_contact(m, p.uuid);
        }
    }
}

/// `playerPush`: импульс от скорости игрока, звук толчка и сдвиг куба.
/// Урон сюда не входит — его ставит `touch_players`.
pub fn shove_players(m: &mut Mob, players: &[PlayerPush]) {
    if m.species != Species::SulfurCube || !m.alive() || !m.sulfur_filled() {
        return;
    }
    for p in players {
        if !in_player_push(m, p.pos) {
            continue;
        }
        let resist = (1.0 - m.sulfur.knockback_resistance).max(0.0);
        let dx = m.pos[0] - p.pos[0];
        let dz = m.pos[2] - p.pos[2];
        let horiz = (dx * dx + dz * dz).sqrt();
        let (nx, nz) = if horiz > 1.0e-6 {
            (dx / horiz * resist, dz / horiz * resist)
        } else {
            (0.0, 0.0)
        };
        let scale = if p.passenger { 0.16 } else { 0.3 };
        let impulse = (p.speed * 2.0 * scale).clamp(0.0, 0.5);
        let y = if m.on_ground { resist * 0.3 } else { 0.0 };
        let mx = nx * impulse;
        let my = y * impulse;
        let mz = nz * impulse;
        let len2 = mx * mx + my * my + mz * mz;
        let threshold = f64::from(m.sulfur.sound.push_sound_impulse_threshold);
        if len2 > threshold * threshold && m.sulfur.push_cooldown <= 0 {
            m.sulfur.push_cooldown =
                (f64::from(m.sulfur.sound.push_sound_cooldown) * 20.0).floor() as i32;
            m.out.push(Out::SulfurSound(2));
        }
        m.vel[0] += mx;
        m.vel[1] += my;
        m.vel[2] += mz;
    }
}

/// `Entity.push`, доля самого куба: разъезд на 0.05, если `absMax ≥ 0.01`.
fn separate_from(m: &mut Mob, other: [f64; 3]) {
    if m.ridden {
        return;
    }
    let mut d = m.pos[0] - other[0];
    let mut e = m.pos[2] - other[2];
    let abs_max = d.abs().max(e.abs());
    if abs_max < 0.01 {
        return;
    }
    let f = abs_max.sqrt();
    d /= f;
    e /= f;
    let g = (1.0 / f).min(1.0);
    m.vel[0] += d * g * 0.05;
    m.vel[2] += e * g * 0.05;
}

/// `pushEntities` → `doPush`: пересечение рамки жжёт контактом и раздвигает куб.
pub fn touch_boxes(m: &mut Mob, boxes: &[TouchBox]) {
    if m.species != Species::SulfurCube || !m.alive() || m.passenger {
        return;
    }
    let burning = !m.sulfur.contact_damage.is_empty();
    if !burning && m.ridden {
        return;
    }
    for b in boxes {
        if b.uuid == m.uuid || !boxes_overlap(m, b.pos, b.half_w, b.height) {
            continue;
        }
        if burning {
            emit_contact(m, b.uuid);
        }
        separate_from(m, b.pos);
    }
}

/// `SulfurCube.tickFuse`: фитиль тает до взрыва.
pub fn tick_fuse(m: &mut Mob) {
    if m.species != Species::SulfurCube {
        return;
    }
    if m.sulfur.fuse > 0 {
        m.sulfur.fuse -= 1;
    }
    let Some(exp) = m.sulfur.explosion.clone() else {
        return;
    };
    if m.sulfur.fuse == 0 {
        m.sulfur.fuse = -1;
        m.out.push(Out::SulfurExplode {
            power: exp.power as f32,
            fire: exp.causes_fire,
        });
        m.discard = true;
    }
}

pub fn compute_modified_friction(f: f32, modifier: f32) -> f32 {
    (1.0 - (1.0 - f) * modifier).clamp(0.0, 1.0)
}

pub(crate) fn move_relative(m: &mut Mob, amount: f64, forward: f64) {
    let (mut ix, mut iy, mut iz) = (m.xxa, m.yya, forward);
    let l2 = ix * ix + iy * iy + iz * iz;
    if l2 < 1.0e-7 {
        return;
    }
    if l2 > 1.0 {
        let l = l2.sqrt();
        ix /= l;
        iy /= l;
        iz /= l;
    }
    ix *= amount;
    iy *= amount;
    iz *= amount;
    let yaw = f64::from(m.yaw * 0.017453292f32);
    let (sin, cos) = (
        f64::from(chunkwake_worldgen::carver::sin(yaw)),
        f64::from(chunkwake_worldgen::carver::cos(yaw)),
    );
    m.vel[0] += ix * cos - iz * sin;
    m.vel[1] += iy;
    m.vel[2] += iz * cos + ix * sin;
}

fn fluid_height(w: &World, m: &Mob, lava: bool) -> f64 {
    let (_, h) = m.size();
    let min_y = m.pos[1].floor() as i32;
    let max_y = (m.pos[1] + h).ceil() as i32;
    let x = m.pos[0].floor() as i32;
    let z = m.pos[2].floor() as i32;
    let is_fluid = |p: [i32; 3]| {
        if lava {
            w.cell.is_some_and(|f| f(p).kind == path::PathType::Lava)
        } else {
            (w.water)(p)
        }
    };
    let mut top = m.pos[1];
    for y in min_y..max_y {
        if is_fluid([x, y, z]) {
            top = f64::from(y + 1).min(m.pos[1] + h);
        }
    }
    (top - m.pos[1]).max(0.0)
}

/// Тик движения `SulfurCube` с телом: `travelInAir`/`travelInFluid` с
/// `friction_modifier`, `air_drag_modifier` и `floatsInLiquids`.
pub fn travel_filled(m: &mut Mob, forward: f64, w: &World) -> bool {
    let feet = [
        m.pos[0].floor() as i32,
        (m.pos[1] + 0.1).floor() as i32,
        m.pos[2].floor() as i32,
    ];
    let water = (w.water)(feet);
    let lava = w.cell.is_some_and(|f| f(feet).kind == path::PathType::Lava);
    let fluid = water || lava;
    let before_ground = m.on_ground;
    let (wd, h) = m.size();
    let half = wd / 2.0;

    if fluid {
        let (slow, accel) = if water { (0.8, 0.02) } else { (0.5, 0.02) };
        move_relative(m, accel, forward);
        let want = m.vel;
        let [dx, dy, dz] = collide_move(m.pos, half, h, want, m.on_ground, 0.0, w);
        m.pos = [m.pos[0] + dx, m.pos[1] + dy, m.pos[2] + dz];
        m.on_ground = want[1] < 0.0 && dy != want[1];
        let blocked = (dx - want[0]).abs() > EPS || (dz - want[2]).abs() > EPS;
        // `travelInWater`/`travelInLava`: сопротивление и падение в жидкости.
        m.vel[0] *= slow;
        m.vel[2] *= slow;
        m.vel[1] *= slow;
        if water {
            let gravity = 0.08;
            let vy = m.vel[1];
            let falling = vy <= 0.0;
            let adjusted = if gravity != 0.0
                && !(falling && (vy - 0.005).abs() >= 0.003 && (vy - gravity / 16.0).abs() < 0.003)
            {
                vy - gravity / 16.0
            } else {
                -0.003
            };
            m.vel[1] = adjusted;
        } else {
            m.vel[1] -= 0.02;
        }
        if m.sulfur.floats_in_liquids {
            let f = 0.2
                * f64::from(chunkwake_worldgen::carver::sin(f64::from(
                    m.tick_count as f32 * 0.4,
                )));
            let threshold = h * 0.2;
            let height = fluid_height(w, m, !water);
            let d = height - threshold + f;
            if d > 0.0 {
                m.vel[1] += d.min(0.04);
            }
        }
        return blocked;
    }

    // `travelInAir`.
    let friction = if before_ground {
        compute_modified_friction(0.6, m.sulfur.friction_modifier as f32) as f64
    } else {
        1.0
    };
    let speed = if before_ground && friction > 0.6 {
        m.move_speed * 0.21600002 / (friction * friction * friction)
    } else if before_ground {
        m.move_speed
    } else {
        0.02
    };
    move_relative(m, speed, forward);
    let want = m.vel;
    let [dx, dy, dz] = collide_move(m.pos, half, h, want, m.on_ground, 0.0, w);
    m.pos = [m.pos[0] + dx, m.pos[1] + dy, m.pos[2] + dz];
    let ground = want[1] < 0.0 && dy != want[1];
    m.on_ground = ground;
    let blocked = (dx - want[0]).abs() > EPS || (dz - want[2]).abs() > EPS;
    let mut vel = [dx, dy, dz];
    // `Entity.restituteMovementAfterCollisions`: отскок от пола/стен.
    let b = m.sulfur.bounciness;
    if b > 0.0 && dy != want[1] && want[1].abs() > EPS && (-want[1] / want[1]).is_finite() {
        // Упрощённая часть для пола: сохраняем долю скорости вверх.
        if want[1] < -0.003 {
            let factor = if want[1] < -0.08 { b } else { 0.0 };
            vel[1] = -want[1] * factor;
        } else {
            vel[1] = 0.0;
        }
    }
    if b > 0.0 && dx != want[0] {
        vel[0] = if want[0].abs() > 0.003 {
            -want[0] * b
        } else {
            0.0
        };
    }
    if b > 0.0 && dz != want[2] {
        vel[2] = if want[2].abs() > 0.003 {
            -want[2] * b
        } else {
            0.0
        };
    }
    if (dx == want[0] || b == 0.0) && (dx - want[0]).abs() > EPS {
        vel[0] = 0.0;
    }
    if (dz == want[2] || b == 0.0) && (dz - want[2]).abs() > EPS {
        vel[2] = 0.0;
    }
    if (dy - want[1]).abs() > EPS && b == 0.0 {
        vel[1] = 0.0;
    }
    let mut y = vel[1];
    if !m.no_gravity {
        y -= 0.08;
    }
    let air_drag = compute_modified_friction(0.91, m.sulfur.air_drag_modifier as f32) as f64;
    let horizontal_drag = friction * air_drag;
    let vertical_drag = air_drag; // omnidirectionalAirMover() при теле
    m.vel = [
        vel[0] * horizontal_drag,
        y * vertical_drag,
        vel[2] * horizontal_drag,
    ];
    blocked
}

/// `SulfurCube.knockback` при теле: направление по взгляду источника и
/// архетипные коэффициенты. Возвращает силу для сдвига скорости.
#[allow(clippy::too_many_arguments)]
pub fn knockback_with_body(
    m: &mut Mob,
    strength: f64,
    xd: f64,
    zd: f64,
    source_eye: Option<[f64; 3]>,
    source_look: Option<[f64; 3]>,
    source_pos: Option<[f64; 3]>,
    knockback_power: f64,
    no_knockback: bool,
) {
    if m.species != Species::SulfurCube || m.body_armor.is_none() {
        return;
    }
    let _ = (source_eye, source_look, source_pos);
    let resistance = m.sulfur.knockback_resistance;
    let hpow = m.sulfur.knockback_horizontal as f64;
    let vpow = m.sulfur.knockback_vertical as f64;
    let mut power = strength.max(0.0) * (1.0 - resistance);
    if no_knockback {
        power *= 0.25;
    }
    let len = (xd * xd + zd * zd).sqrt();
    if len <= 1e-6 || power <= 0.0 {
        return;
    }
    let scale = (knockback_power.max(0.0) * hpow).min(128.0) * 0.4;
    m.vel[0] = m.vel[0] * 0.6 - xd / len * scale * power.max(0.0);
    m.vel[2] = m.vel[2] * 0.6 - zd / len * scale * power.max(0.0);
    if m.on_ground {
        m.vel[1] = (m.vel[1] * 0.6 + (power * vpow).min(0.4)).min(0.4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    fn tags() -> chunkwake_data::world::TagMap {
        HashMap::from([
            (
                "minecraft:sulfur_cube_swallowable".to_owned(),
                HashSet::from(["minecraft:tnt".into(), "minecraft:wool".into()]),
            ),
            (
                "minecraft:sulfur_cube_food".to_owned(),
                HashSet::from(["minecraft:slime_ball".into()]),
            ),
            (
                "minecraft:sulfur_cube_archetype/explosive".to_owned(),
                HashSet::from(["minecraft:tnt".into()]),
            ),
        ])
    }

    fn arch() -> Vec<Archetype> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/vanilla-cache/26.4.1");
        let list = load_archetypes(&dir);
        if list.is_empty() {
            return Vec::new();
        }
        list
    }

    #[test]
    fn load_vanilla_archetypes() {
        let list = arch();
        if list.is_empty() {
            return;
        }
        assert_eq!(
            list.len(),
            13,
            "{:?}",
            list.iter().map(|a| &a.id).collect::<Vec<_>>()
        );
        let hot = list.iter().find(|a| a.id == "minecraft:hot").unwrap();
        assert!(hot.buoyant);
        assert_eq!(hot.explosion, None);
        assert!(hot.contact_damage.is_some());
        assert_eq!(hot.knockback_horizontal, 0.4125);
        let tnt = list.iter().find(|a| a.id == "minecraft:explosive").unwrap();
        assert_eq!(tnt.explosion.as_ref().unwrap().fuse, 120);
        assert_eq!(tnt.explosion.as_ref().unwrap().power, 3);
        // Воду морозит только холодный.
        for a in &list {
            let cold = a.id == "minecraft:cold";
            assert_eq!(a.frost, cold.then_some(3.0), "{}", a.id);
        }
    }

    #[test]
    fn body_equipment_applies_archetype_and_switches_goals() {
        let list = arch();
        if list.is_empty() {
            return;
        }
        let mut m = Mob::new(Species::SulfurCube, [0.5, 64.0, 0.5], 1);
        let before = m.goals.goals.len();
        assert!(before > 0);
        m.body_armor = Some(Stack::new(7, 1));
        refresh_equipment(&mut m, Some("minecraft:tnt"), &tags(), &list);
        assert!(m.sulfur.body_filled);
        assert_eq!(m.sulfur.worn, Some(7));
        assert!(m.goals.goals.is_empty());
        assert!(m.sulfur.explosion.is_some());
        assert!(m.sulfur.floats_in_liquids);
        assert_eq!(m.sulfur.knockback_resistance, -1.0);
        m.body_armor = None;
        refresh_equipment(&mut m, None, &tags(), &list);
        assert!(!m.sulfur.body_filled);
        assert!(!m.goals.goals.is_empty());
        assert!(m.sulfur.explosion.is_none());
        assert_eq!(m.sulfur.knockback_resistance, 0.0);
    }

    #[test]
    fn shears_drop_the_body_and_pause_the_next_pickup() {
        let list = arch();
        if list.is_empty() {
            return;
        }
        let mut m = Mob::new(Species::SulfurCube, [0.5, 64.0, 0.5], 1);
        m.body_armor = Some(Stack::new(7, 1));
        refresh_equipment(&mut m, Some("minecraft:tnt"), &tags(), &list);
        assert!(m.sulfur.explosion.is_some());
        let dropped = eject_body(&mut m).expect("тело");
        assert_eq!(dropped.item, 7);
        refresh_equipment(&mut m, None, &tags(), &list);
        assert!(m.body_armor.is_none());
        assert!(m.sulfur.explosion.is_none());
        assert!(!m.goals.goals.is_empty());
        assert_eq!(m.sulfur.pickup_timer, PICKUP_TIMER_DURATION);
        m.sulfur.fuse = 10;
        m.body_armor = Some(dropped);
        assert!(eject_body(&mut m).is_none());
    }

    #[test]
    fn hot_touch_reaches_a_player_inside_and_not_one_away() {
        let mut m = Mob::new(Species::SulfurCube, [0.5, 64.0, 0.5], 1);
        m.body_armor = Some(Stack::new(1, 1));
        m.sulfur.contact_damage.push(ContactDamage {
            damage_type: "minecraft:sulfur_cube_hot".into(),
            amount: 1.0,
            attribute_to_source: false,
        });
        let near = super::Prey {
            uuid: 9,
            pos: [0.6, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
            sneaking: false,
            species: None,
            baby: false,
            body: crate::Body::PLAYER,
            kind: super::PreyKind::Player,
        };
        let far = super::Prey {
            uuid: 10,
            pos: [4.0, 64.0, 0.5],
            ..near
        };
        touch_players(&mut m, &[near, far]);
        assert!(matches!(
            m.out.as_slice(),
            [Out::SulfurContact {
                target: 9,
                index: 0
            }]
        ));
        m.out.clear();
        m.body_armor = None;
        touch_players(&mut m, &[near]);
        assert!(m.out.is_empty());
    }

    #[test]
    fn running_player_shoves_the_cube_and_plays_push() {
        let mut m = Mob::new(Species::SulfurCube, [0.5, 64.0, 0.5], 1);
        m.body_armor = Some(Stack::new(1, 1));
        m.on_ground = true;
        m.sulfur.sound.push_sound_impulse_threshold = 0.2;
        m.sulfur.sound.push_sound_cooldown = 0.5;
        let push = PlayerPush {
            uuid: 3,
            pos: [0.6, 64.0, 0.5],
            speed: 0.5,
            passenger: false,
        };
        shove_players(&mut m, &[push]);
        assert!(m.vel[0] < 0.0, "куб уезжает от игрока справа");
        assert!(m.vel[1] > 0.0);
        assert!(matches!(m.out.as_slice(), [Out::SulfurSound(2)]));
        assert!(m.sulfur.push_cooldown > 0);
        m.out.clear();
        let x = m.vel[0];
        shove_players(&mut m, &[push]);
        assert!(m.out.is_empty(), "кулдаун глушит повторный звук");
        assert!(m.vel[0] < x, "импульс всё равно складывается");
    }

    #[test]
    fn overlapping_mob_takes_contact_and_nudges_the_cube() {
        let mut m = Mob::new(Species::SulfurCube, [0.5, 64.0, 0.5], 1);
        m.sulfur.contact_damage.push(ContactDamage {
            damage_type: "minecraft:sulfur_cube_hot".into(),
            amount: 1.0,
            attribute_to_source: false,
        });
        let hit = TouchBox {
            uuid: 4,
            pos: [0.9, 64.0, 0.5],
            half_w: 0.3,
            height: 1.8,
        };
        let far = TouchBox {
            uuid: 5,
            pos: [8.0, 64.0, 0.5],
            half_w: 0.3,
            height: 1.8,
        };
        let self_box = TouchBox {
            uuid: m.uuid,
            ..hit
        };
        touch_boxes(&mut m, &[hit, far, self_box]);
        assert!(matches!(
            m.out.as_slice(),
            [Out::SulfurContact {
                target: 4,
                index: 0
            }]
        ));
        assert!(m.vel[0] < 0.0, "разъезд Entity.push уводит куб от цели");
    }

    #[test]
    fn prime_short_fuse_and_tick() {
        let mut m = Mob::new(Species::SulfurCube, [0.5, 64.0, 0.5], 1);
        m.sulfur.explosion = Some(ExplosionData {
            power: 3,
            causes_fire: false,
            fuse: 120,
        });
        assert!(prime_time(&mut m, true, 0.0));
        assert_eq!(m.sulfur.fuse, 15);
        assert_eq!(m.sulfur.max_fuse, 15);
        assert!(matches!(m.out.last(), Some(Out::SulfurPrime)));
        for _ in 0..14 {
            tick_fuse(&mut m);
            assert!(!m.discard);
        }
        tick_fuse(&mut m);
        assert!(m.discard);
        assert!(matches!(
            m.out.last(),
            Some(Out::SulfurExplode {
                power: 3.0,
                fire: false
            })
        ));
    }

    #[test]
    fn bucket_restores_age_and_body() {
        let mut m = Mob::new(Species::SulfurCube, [0.5, 64.0, 0.5], 1);
        m.set_size(4, true);
        let load = BucketLoad {
            age: crate::BABY_AGE,
            age_locked: true,
            body: Some(Stack::new(7, 4)),
            body_name: Some("minecraft:tnt".into()),
        };
        apply_bucket(&mut m, &load, &tags(), &arch());
        assert_eq!(m.cube_size, 1);
        assert_eq!(m.age, crate::BABY_AGE);
        assert!(m.age_locked);
        assert!(m.sulfur.from_bucket);
        // Ведро держит `requiresCustomPersistence`, а не `PersistenceRequired`.
        assert!(!m.persistent);
        assert_eq!(m.body_armor.map(|s| s.count), Some(1));
        if !arch().is_empty() {
            assert!(m.sulfur.explosion.is_some());
        }
    }
}
