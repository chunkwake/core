//! Общие поля `Entity`, которые есть у любого вида: имя и его видимость,
//! свечение, тишина, невесомость, неуязвимость, `Bukkit.persist`.
//!
//! У моба они лежат в его записи, у остальных — в реестре по ID. Тут же
//! собственные UUID немобовых сущностей (внутри ядра они ходят под UUID из ID)
//! и то, что сохраняется вместе с ними: метки, PDC и незнакомый NBT.

use super::*;
use chunkwake_world::nbt::{Compound, Tag};

/// `Entity.DATA_SHARED_FLAGS_ID` и соседи.
const META_FLAGS: u8 = 0;
const META_NAME: u8 = 2;
const META_NAME_VISIBLE: u8 = 3;
const META_SILENT: u8 = 4;
const META_NO_GRAVITY: u8 = 5;

const ON_FIRE: u8 = 1;
const INVISIBLE: u8 = 0x20;
const GLOWING: u8 = 0x40;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Shared {
    /// `CustomName`: компонент в NBT.
    pub name: Option<Tag>,
    pub name_visible: bool,
    pub glowing: bool,
    pub silent: bool,
    pub no_gravity: bool,
    pub invulnerable: bool,
    pub visual_fire: bool,
    /// `Bukkit.invisible` (`Entity.setInvisible`).
    pub invisible: bool,
    /// `Bukkit.persist` снят: сущность не пишется в сохранение.
    pub transient: bool,
    /// Присед (0x02), плавание (0x10) и планирование (0x80) от плагина; не сохраняется.
    pub posture: u8,
}

type FlagSlot = fn(&mut Shared) -> &mut bool;

/// Имя в запросах моста, ключ NBT и поле. Порядок — ещё и порядок цифр ответа.
const FLAGS: [(&str, &str, FlagSlot); 8] = [
    ("visible", "CustomNameVisible", |s| &mut s.name_visible),
    ("glowing", "Glowing", |s| &mut s.glowing),
    ("silent", "Silent", |s| &mut s.silent),
    ("nogravity", "NoGravity", |s| &mut s.no_gravity),
    ("invulnerable", "Invulnerable", |s| &mut s.invulnerable),
    ("visualfire", "HasVisualFire", |s| &mut s.visual_fire),
    ("invisible", "Bukkit.invisible", |s| &mut s.invisible),
    ("transient", "Bukkit.persist", |s| &mut s.transient),
];

fn truthy(tag: &Tag) -> bool {
    tag.as_i64().is_some_and(|v| v != 0)
}

#[chunkwake_units::own_unit]
impl Shared {
    pub fn from_nbt(c: &Compound) -> Self {
        let mut out = Self {
            name: c.get("CustomName").cloned(),
            ..Self::default()
        };
        for (field, key, slot) in FLAGS {
            if let Some(tag) = c.get(key) {
                // `Bukkit.persist` хранит обратное значение.
                *slot(&mut out) = truthy(tag) != (field == "transient");
            }
        }
        out
    }

    /// Ванильные ключи: выключенные флаги не пишутся.
    pub fn write(&self, c: &mut Compound) {
        let mut copy = self.clone();
        for (field, key, slot) in FLAGS {
            if *slot(&mut copy) {
                c.insert(key.into(), Tag::Byte(i8::from(field != "transient")));
            } else {
                c.remove(key);
            }
        }
        if let Some(name) = &self.name {
            c.insert("CustomName".into(), name.clone());
        }
    }

    /// Биты общего байта флагов, которые задают эти поля.
    pub fn bits(&self) -> u8 {
        (u8::from(self.visual_fire) * ON_FIRE)
            | (u8::from(self.invisible) * INVISIBLE)
            | (u8::from(self.glowing) * GLOWING)
            | self.posture
    }

    /// Ключ собирается из этих полей: в хвосте `/data` ему не место.
    pub fn owns_key(key: &str) -> bool {
        key == "CustomName" || FLAGS.iter().any(|(_, k, _)| *k == key)
    }

    fn line(&self) -> String {
        let mut copy = self.clone();
        let digits: String = FLAGS
            .iter()
            .map(|(_, _, slot)| if *slot(&mut copy) { '1' } else { '0' })
            .collect();
        let name = self.name.as_ref().map_or_else(String::new, |n| {
            crate::stack_nbt::tag_to_json(n).to_string()
        });
        format!("{digits}\n{name}")
    }
}

/// Видимый текст компонента: по нему узнаём, что имя сменили в обход реестра.
fn plain(tag: &Tag) -> String {
    signs::plain(tag)
}

/// Реестр немобовых сущностей: собственные UUID и общие поля.
#[derive(Default)]
pub(crate) struct Registry {
    /// UUID и тик появления.
    by_id: FastMap<i32, (Uuid, i64)>,
    by_uuid: FastMap<Uuid, i32>,
    shared: FastMap<i32, Shared>,
    /// NBT жителей из сохранения: ID они получают только в тике.
    pending: FastMap<Uuid, Compound>,
    /// Не нашлись при прошлой уборке; второй промах подряд — запись лишняя.
    missing: FastSet<i32>,
}

/// ID сущности из UUID, выведенного `entity_uuid`.
pub(super) fn derived_id(uuid: Uuid) -> Option<i32> {
    let id = uuid.as_u128().rotate_right(32) as u32 as i32;
    (entity_uuid(id) == uuid).then_some(id)
}

fn uuid_tag(uuid: Uuid) -> Tag {
    let u = uuid.as_u128();
    Tag::IntArray(
        (0..4)
            .rev()
            .map(|i| (u >> (32 * i)) as u32 as i32)
            .collect(),
    )
}

/// Начало NBT любой сохранённой сущности.
pub(super) fn entity_head(
    kind: &str,
    uuid: Uuid,
    pos: [f64; 3],
    vel: [f64; 3],
    rot: (f32, f32),
) -> Compound {
    let mut c = Compound::new();
    c.insert("id".into(), Tag::String(kind.to_owned()));
    c.insert("UUID".into(), uuid_tag(uuid));
    c.insert("Pos".into(), Tag::List(pos.map(Tag::Double).to_vec()));
    c.insert("Motion".into(), Tag::List(vel.map(Tag::Double).to_vec()));
    c.insert(
        "Rotation".into(),
        Tag::List(vec![Tag::Float(rot.0), Tag::Float(rot.1)]),
    );
    c
}

pub(super) fn chunk_of(pos: [f64; 3]) -> (i32, i32) {
    (pos[0].floor() as i32 >> 4, pos[2].floor() as i32 >> 4)
}

/// Ключи, которые немобовые виды пишут сами. Часть из них опускается при
/// значении по умолчанию, поэтому копия с загрузки вернула бы старое.
fn known_key(key: &str) -> bool {
    Shared::owns_key(key)
        || matches!(
            key,
            "id" | "UUID"
                | "Pos"
                | "Motion"
                | "Rotation"
                | "Tags"
                | "Passengers"
                | "leash"
                | "Item"
                | "item"
                | "weapon"
                | "Items"
                | "equipment"
                | "ArmorItems"
                | "HandItems"
                | "Offers"
                | "Inventory"
                | "Gossips"
                | "LootTable"
                | "LootTableSeed"
                | "brightness"
                | "Owner"
                | "Thrower"
                | "WanderTarget"
                | "SpawnData"
                | "SpawnPotentials"
                | "LastOutput"
                | "Fuel"
                | "PushX"
                | "PushZ"
                | "color"
                | "block_pos"
                | "spawn_item_after_ticks"
        )
}

#[own_unit]
impl PlayPlan {
    // --- собственные UUID ---

    /// Сущность появилась со своим UUID: под ним её знают плагины и сохранение.
    pub(super) fn note_native(&self, id: i32, uuid: Uuid) {
        let now = self.game_time.load(Ordering::Relaxed);
        let pending = {
            let mut reg = self.registry.lock().unwrap();
            reg.by_id.insert(id, (uuid, now));
            reg.by_uuid.insert(uuid, id);
            if reg.pending.is_empty() {
                None
            } else {
                reg.pending.remove(&uuid)
            }
        };
        if let Some(c) = pending {
            self.restore_extras(id, &c);
        }
    }

    /// То же после рассылки появления: имя из предмета уходит следом.
    pub(super) fn note_spawned(&self, id: i32, uuid: Uuid, named: bool) {
        self.note_native(id, uuid);
        if named {
            self.send_shared(id);
        }
    }

    /// UUID, под которым сущность видят плагины.
    pub(super) fn native_uuid(&self, id: i32) -> Uuid {
        self.registry
            .lock()
            .unwrap()
            .by_id
            .get(&id)
            .map_or_else(|| entity_uuid(id), |&(uuid, _)| uuid)
    }

    /// Номер немобовой сущности по её собственному UUID.
    pub(crate) fn registered_id(&self, uuid: Uuid) -> Option<i32> {
        self.registry.lock().unwrap().by_uuid.get(&uuid).copied()
    }

    /// Собственный UUID немобовой сущности → тот, под которым её знает ядро.
    pub(crate) fn core_uuid(&self, uuid: Uuid) -> Uuid {
        self.registry
            .lock()
            .unwrap()
            .by_uuid
            .get(&uuid)
            .map_or(uuid, |&id| entity_uuid(id))
    }

    // --- общие поля ---

    /// Имя, которое вид хранит сам; `None` — у вида такого поля нет.
    fn own_name(&self, id: i32) -> Option<Option<Tag>> {
        let sim = self.sim();
        let text = |n: &Option<String>| n.clone().map(Tag::String);
        if let Some(e) = sim.mobs.lock().unwrap().get(&id) {
            return Some(text(&e.mob.custom_name));
        }
        if let Some(e) = sim.armor_stands.lock().unwrap().get(&id) {
            return Some(e.custom_name.clone());
        }
        if let Some(e) = sim.villagers.lock().unwrap().get(&id) {
            return Some(text(&e.custom_name));
        }
        if let Some(e) = sim.item_frames.lock().unwrap().get(&id) {
            return Some(e.custom_name.clone());
        }
        if let Some(e) = sim.paintings.lock().unwrap().get(&id) {
            return Some(e.custom_name.clone());
        }
        if let Some(e) = sim.boats.lock().unwrap().get(&id) {
            return Some(e.custom_name.clone());
        }
        if let Some(e) = sim.minecarts.lock().unwrap().get(&id) {
            return Some(e.custom_name.clone());
        }
        None
    }

    fn set_own_name(&self, id: i32, name: Option<&Tag>) {
        let sim = self.sim();
        let text = || name.map(plain);
        if let Some(e) = sim.mobs.lock().unwrap().get_mut(&id) {
            e.mob.custom_name = text();
            e.mob.vindicator_johnny |= e.mob.species == crate::mobs::Species::Vindicator
                && e.mob.custom_name.as_deref() == Some("Johnny");
        } else if let Some(e) = sim.armor_stands.lock().unwrap().get_mut(&id) {
            e.custom_name = name.cloned();
        } else if let Some(e) = sim.villagers.lock().unwrap().get_mut(&id) {
            e.custom_name = text();
        } else if let Some(e) = sim.item_frames.lock().unwrap().get_mut(&id) {
            e.custom_name = name.cloned();
        } else if let Some(e) = sim.paintings.lock().unwrap().get_mut(&id) {
            e.custom_name = name.cloned();
        } else if let Some(e) = sim.boats.lock().unwrap().get_mut(&id) {
            e.custom_name = name.cloned();
        } else if let Some(e) = sim.minecarts.lock().unwrap().get_mut(&id) {
            e.custom_name = name.cloned();
        }
    }

    /// Общие поля сущности; имя — то, что видит игрок сейчас.
    /// Помеченные `Invulnerable` из списка немобовых сущностей.
    pub(super) fn mark_invulnerable<'a>(
        &self,
        entities: impl Iterator<Item = (i32, &'a mut bool)>,
    ) {
        let reg = self.registry.lock().unwrap();
        for (id, flag) in entities {
            *flag |= reg.shared.get(&id).is_some_and(|s| s.invulnerable);
        }
    }

    pub(crate) fn shared_of(&self, id: i32) -> Shared {
        let held = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&id).map(|e| e.shared.as_deref().cloned())
        };
        let mut shared = match held {
            Some(own) => own,
            None => self.registry.lock().unwrap().shared.get(&id).cloned(),
        }
        .unwrap_or_default();
        // Бирка и `/data` меняют имя прямо у вида: цвета из реестра верны,
        // только пока текст тот же.
        if let Some(own) = self.own_name(id) {
            shared.name = match (own, shared.name.take()) {
                (Some(own), Some(rich)) if plain(&own) == plain(&rich) => Some(rich),
                (own, _) => own,
            };
        }
        shared
    }

    /// Меняет общие поля и рассылает их.
    pub(crate) fn edit_shared(&self, id: i32, edit: impl FnOnce(&mut Shared)) {
        let mut shared = self.shared_of(id);
        let heavy = !shared.no_gravity;
        edit(&mut shared);
        // Плагин выключает тяжесть сразу после `spawn`, а его поток идёт рядом
        // с тиком: успевшее набраться падение осталось бы навсегда.
        let weightless = heavy && shared.no_gravity && {
            let now = self.game_time.load(Ordering::Relaxed);
            let reg = self.registry.lock().unwrap();
            reg.by_id.get(&id).is_some_and(|&(_, born)| now - born <= 5)
        };
        self.set_own_name(id, shared.name.as_ref());
        let sim = self.sim();
        let is_mob = {
            let mut mobs = sim.mobs.lock().unwrap();
            mobs.get_mut(&id)
                .map(|e| e.set_shared(shared.clone()))
                .is_some()
        };
        if !is_mob {
            if let Some(d) = sim.dropped.lock().unwrap().get_mut(&id) {
                d.no_gravity = shared.no_gravity;
                // Проснуться: лежащий предмет не тикает.
                d.on_ground &= !shared.no_gravity;
            } else if let Some(a) = sim.arrows.lock().unwrap().get_mut(&id) {
                a.no_gravity = shared.no_gravity;
            } else if let Some(b) = sim.boats.lock().unwrap().get_mut(&id) {
                b.no_gravity = shared.no_gravity;
                if weightless {
                    b.vel[1] = b.vel[1].max(0.0);
                }
            } else if let Some(c) = sim.minecarts.lock().unwrap().get_mut(&id) {
                c.cart.no_gravity = shared.no_gravity;
                if weightless {
                    c.cart.vel[1] = c.cart.vel[1].max(0.0);
                }
            } else if let Some(t) = sim.tnt.lock().unwrap().get_mut(&id) {
                t.no_gravity = shared.no_gravity;
            } else if let Some(b) = sim.falling_blocks.lock().unwrap().get_mut(&id) {
                b.no_gravity = shared.no_gravity;
            }
            let mut reg = self.registry.lock().unwrap();
            if shared == Shared::default() {
                reg.shared.remove(&id);
            } else {
                reg.shared.insert(id, shared);
            }
        }
        self.send_shared(id);
    }

    /// Немобовая сущность неуязвима (`Entity.isInvulnerable`).
    pub(super) fn is_immune(&self, id: i32) -> bool {
        let reg = self.registry.lock().unwrap();
        reg.shared.get(&id).is_some_and(|s| s.invulnerable)
    }

    /// `DamageSource.isCreativePlayer`: ему неуязвимость не помеха.
    pub(super) fn is_creative(&self, uuid: Uuid) -> bool {
        let live = self.live.lock().unwrap();
        live.get(&uuid).is_some_and(|l| l.game_mode == 1)
    }

    /// Кто из `ids` не падает (`NoGravity`).
    pub(super) fn weightless(&self, ids: &[i32]) -> std::collections::HashSet<i32> {
        let reg = self.registry.lock().unwrap();
        ids.iter()
            .filter(|id| reg.shared.get(id).is_some_and(|s| s.no_gravity))
            .copied()
            .collect()
    }

    /// Байт флагов, который вид держит сам: невидимость и горение.
    fn own_flags(&self, id: i32) -> u8 {
        let sim = self.sim();
        if let Some(e) = sim.mobs.lock().unwrap().get(&id) {
            return (u8::from(e.environment.burning > 0) * ON_FIRE)
                | (u8::from(e.mob.swims) << 4)
                | (u8::from(e.unseen) * INVISIBLE);
        }
        if let Some(v) = sim.villagers.lock().unwrap().get(&id) {
            let id = self.survival.effects.get("minecraft:invisibility").copied();
            return (u8::from(v.body.environment.burning > 0) * ON_FIRE)
                | (u8::from(v.has_effect(id)) * INVISIBLE);
        }
        if let Some(e) = sim.armor_stands.lock().unwrap().get(&id) {
            return u8::from(e.invisible) * INVISIBLE;
        }
        if let Some(e) = sim.item_frames.lock().unwrap().get(&id) {
            return u8::from(e.invisible) * INVISIBLE;
        }
        if let Some(a) = sim.arrows.lock().unwrap().get(&id) {
            return u8::from(a.on_fire()) * ON_FIRE;
        }
        if let Some(d) = sim.dropped.lock().unwrap().get(&id) {
            return u8::from(d.fire > 0) * ON_FIRE;
        }
        0
    }

    fn shared_packet(&self, id: i32, shared: &Shared) -> Vec<u8> {
        play::entity_meta(
            self.ids.set_entity_data,
            id,
            &[
                (
                    META_FLAGS,
                    play::Meta::Byte(self.own_flags(id) | shared.bits()),
                ),
                (
                    META_NAME,
                    play::Meta::OptComponent(
                        shared.name.as_ref().map(crate::stack_nbt::tag_to_json),
                    ),
                ),
                (META_NAME_VISIBLE, play::Meta::Bool(shared.name_visible)),
                (META_SILENT, play::Meta::Bool(shared.silent)),
                (META_NO_GRAVITY, play::Meta::Bool(shared.no_gravity)),
            ],
        )
    }

    /// Разослать общие поля всем, кто видит сущность.
    pub(super) fn send_shared(&self, id: i32) {
        let packet = self.shared_packet(id, &self.shared_of(id));
        let own = {
            let players = self.hub.players.lock().unwrap();
            players.values().find(|p| p.entity_id == id).map(Online::at)
        };
        // Флаги игрока ведёт `Hub`: здесь только имя, тишина и тяжесть.
        if let Some(me) = own {
            let shared = self.shared_of(id);
            let packet = play::entity_meta(
                self.ids.set_entity_data,
                id,
                &[
                    (META_SILENT, play::Meta::Bool(shared.silent)),
                    (META_NO_GRAVITY, play::Meta::Bool(shared.no_gravity)),
                ],
            );
            self.send_to(me.uuid, packet.clone());
            self.hub.send_about(id, packet);
            return;
        }
        self.hub.send_about(id, packet);
    }

    /// Пакет общих полей новому зрителю; `None` — всё по умолчанию.
    pub(super) fn shared_spawn(&self, id: i32) -> Option<Vec<u8>> {
        let shared = self.shared_of(id);
        (shared != Shared::default() || self.own_flags(id) != 0)
            .then(|| self.shared_packet(id, &shared))
    }

    /// `ent <uuid> shared` → цифры флагов и имя (JSON); `ent <uuid> shared
    /// <поле> <значение>` меняет: имя — JSON или `-`, флаги — `1`/`0`.
    pub(super) fn shared_request(&self, id: i32, arg: &str) -> String {
        let Some((field, value)) = arg.split_once(' ') else {
            return self.shared_of(id).line();
        };
        if field == "name" {
            let name = (value != "-")
                .then(|| serde_json::from_str::<serde_json::Value>(value).ok())
                .flatten()
                .map(|v| crate::stack_nbt::json_to_tag(&v));
            self.edit_shared(id, |s| s.name = name);
            return "1".into();
        }
        let Some((_, _, slot)) = FLAGS.iter().find(|(name, _, _)| *name == field) else {
            return "0".into();
        };
        self.edit_shared(id, |s| *slot(s) = value == "1");
        "1".into()
    }

    /// `ent <uuid> pdc` → `BukkitValues` типизированным JSON; с аргументом — запись.
    pub(super) fn object_pdc(&self, id: i32, json: &str) -> String {
        if self.sim().mobs.lock().unwrap().contains_key(&id) {
            return self.mob_request(format!("pdc {id} {json}").trim_end());
        }
        let key = entity_uuid(id);
        let mut extra = self.entity_extra.lock().unwrap();
        if json.is_empty() {
            return extra
                .get(&key)
                .and_then(|c| c.get("BukkitValues"))
                .and_then(Tag::as_compound)
                .map_or_else(String::new, |c| {
                    crate::stack_nbt::typed_compound(c).to_string()
                });
        }
        let Some(c) = serde_json::from_str(json)
            .ok()
            .and_then(|v| crate::stack_nbt::untyped_compound(&v))
        else {
            return "0".into();
        };
        if !c.is_empty() {
            extra
                .entry(key)
                .or_default()
                .insert("BukkitValues".into(), Tag::Compound(c));
        } else if let Some(own) = extra.get_mut(&key) {
            own.remove("BukkitValues");
            if own.is_empty() {
                extra.remove(&key);
            }
        }
        "1".into()
    }

    // --- сохранение ---

    /// Метки, общие поля и незнакомый NBT сущности, поднятой из сохранения.
    pub(super) fn keep_loaded_nbt(&self, c: &Compound) {
        let Some(uuid) = mobs::compound_uuid(c).map(Uuid::from_u128) else {
            return;
        };
        let id = {
            let mut reg = self.registry.lock().unwrap();
            let id = reg.by_uuid.get(&uuid).copied();
            if id.is_none() {
                reg.pending.insert(uuid, c.clone());
            }
            id
        };
        if let Some(id) = id {
            self.restore_extras(id, c);
        }
    }

    pub(super) fn restore_extras(&self, id: i32, c: &Compound) {
        let key = entity_uuid(id);
        if let Some(Tag::List(tags)) = c.get("Tags") {
            let tags: Vec<String> = tags
                .iter()
                .filter_map(Tag::as_str)
                .map(str::to_owned)
                .collect();
            if !tags.is_empty() {
                self.entity_tags.lock().unwrap().insert(key, tags);
            }
        }
        let extra: Compound = c
            .iter()
            .filter(|(k, _)| !known_key(k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if !extra.is_empty() {
            self.entity_extra.lock().unwrap().insert(key, extra);
        }
        let shared = Shared::from_nbt(c);
        if shared != Shared::default() {
            self.edit_shared(id, |s| *s = shared);
        }
    }

    /// Дописывает к NBT вида метки, общие поля и хвост. `false` — сущность
    /// временная (`setPersistent(false)`), в файл не идёт.
    pub(super) fn finish_saved(&self, c: &mut Compound) -> bool {
        let Some(uuid) = mobs::compound_uuid(c).map(Uuid::from_u128) else {
            return true;
        };
        let id = {
            let reg = self.registry.lock().unwrap();
            reg.by_uuid.get(&uuid).copied()
        };
        let Some(id) = id.or_else(|| derived_id(uuid)) else {
            return true;
        };
        let shared = self.shared_of(id);
        if shared.transient {
            return false;
        }
        shared.write(c);
        let key = entity_uuid(id);
        if let Some(tags) = self.entity_tags.lock().unwrap().get(&key)
            && !tags.is_empty()
        {
            c.insert(
                "Tags".into(),
                Tag::List(tags.iter().cloned().map(Tag::String).collect()),
            );
        }
        if let Some(extra) = self.entity_extra.lock().unwrap().get(&key) {
            for (k, v) in extra {
                c.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        true
    }

    /// Забывает записи сущностей, которых больше нет ни в одном измерении.
    pub(super) fn prune_registry(&self) {
        let mut held: FastSet<i32> = {
            let reg = self.registry.lock().unwrap();
            reg.by_id.keys().chain(reg.shared.keys()).copied().collect()
        };
        let derived = |keys: Vec<Uuid>| keys.into_iter().filter_map(derived_id);
        held.extend(derived(
            self.entity_tags.lock().unwrap().keys().copied().collect(),
        ));
        held.extend(derived(
            self.entity_extra.lock().unwrap().keys().copied().collect(),
        ));
        if held.is_empty() {
            return;
        }
        for state in self.dims.values() {
            let sim = &state.sim;
            macro_rules! alive {
                ($($map:ident),*) => {$(
                    { let map = sim.$map.lock().unwrap(); held.retain(|id| !map.contains_key(id)); }
                )*};
            }
            alive!(
                mobs,
                villagers,
                boats,
                minecarts,
                item_frames,
                paintings,
                armor_stands,
                displays,
                props,
                knots,
                dropped,
                arrows,
                orbs,
                tnt,
                clouds,
                eyes,
                fish,
                falling_blocks
            );
        }
        // Первый промах — ещё не приговор: сущность могла быть между
        // измерениями, пока мы смотрели.
        let gone: Vec<i32> = {
            let mut reg = self.registry.lock().unwrap();
            let gone = held.intersection(&reg.missing).copied().collect::<Vec<_>>();
            for id in &gone {
                reg.shared.remove(id);
                if let Some((uuid, _)) = reg.by_id.remove(id)
                    && reg.by_uuid.get(&uuid) == Some(id)
                {
                    reg.by_uuid.remove(&uuid);
                }
                held.remove(id);
            }
            reg.missing = held;
            gone
        };
        let mut tags = self.entity_tags.lock().unwrap();
        let mut extra = self.entity_extra.lock().unwrap();
        for id in gone {
            tags.remove(&entity_uuid(id));
            extra.remove(&entity_uuid(id));
        }
    }

    /// NBT немобовых видов без собственного модуля сохранения: дисплеи,
    /// маркеры, подушки, лежащие предметы, сферы опыта, стрелы и трезубцы.
    pub(super) fn loose_nbt(&self) -> Vec<((i32, i32), Compound)> {
        let mut out = Vec::new();
        for (&id, d) in self.sim().displays.lock().unwrap().iter() {
            out.push((chunk_of(d.pos), self.display_nbt(id, d)));
        }
        for p in self.sim().props.lock().unwrap().values() {
            out.push((chunk_of(p.pos), self.prop_nbt(p)));
        }
        for (&id, d) in self.sim().dropped.lock().unwrap().iter() {
            if let Some(c) = self.dropped_nbt(id, d) {
                out.push((chunk_of(d.pos), c));
            }
        }
        for (&id, o) in self.sim().orbs.lock().unwrap().iter() {
            let mut c = entity_head(
                "minecraft:experience_orb",
                entity_uuid(id),
                o.pos,
                o.vel,
                (0.0, 0.0),
            );
            c.insert("Age".into(), Tag::Short(o.age.min(6000) as i16));
            c.insert("Health".into(), Tag::Short(items::HEALTH));
            c.insert("Value".into(), Tag::Short(o.value.min(32767) as i16));
            c.insert("Count".into(), Tag::Int(o.count as i32));
            out.push((chunk_of(o.pos), c));
        }
        for (&id, a) in self.sim().arrows.lock().unwrap().iter() {
            if !a.held && !a.stopped {
                out.push((chunk_of(a.pos), self.shot_nbt(id, a)));
            }
        }
        for (&id, t) in self.sim().tnt.lock().unwrap().iter() {
            let uuid = entity_uuid(id);
            let mut c = entity_head("minecraft:tnt", uuid, t.pos, t.vel, (0.0, 0.0));
            c.insert("fuse".into(), Tag::Short(t.fuse as i16));
            c.insert("block_state".into(), Tag::String("minecraft:tnt".into()));
            if t.power != crate::tnt::POWER {
                c.insert("explosion_power".into(), Tag::Float(t.power));
            }
            if let Some(owner) = t.source {
                c.insert("owner".into(), uuid_tag(Uuid::from_u128(owner)));
            }
            out.push((chunk_of(t.pos), c));
        }
        for (&id, cloud) in self.sim().clouds.lock().unwrap().iter() {
            out.push((chunk_of(cloud.pos), self.cloud_nbt(id, cloud)));
        }
        for (&id, f) in self.sim().falling_blocks.lock().unwrap().iter() {
            out.push((chunk_of(f.pos), self.falling_nbt(id, f)));
        }
        out
    }

    fn falling_nbt(&self, id: i32, f: &falling::FallingBlock) -> Compound {
        let kind = "minecraft:falling_block";
        let mut c = entity_head(kind, entity_uuid(id), f.pos, f.vel, (0.0, 0.0));
        f.write_nbt(&mut c);
        c.insert("BlockState".into(), self.state_to_nbt(f.state));
        c
    }

    /// NBT стойки, рамки, картины, дисплея или предмета; `None` — другой вид.
    pub(crate) fn fixture_nbt(&self, id: i32) -> Option<Compound> {
        let sim = self.sim();
        if let Some(d) = sim.displays.lock().unwrap().get(&id) {
            return Some(self.display_nbt(id, d));
        }
        if let Some(p) = sim.props.lock().unwrap().get(&id) {
            return Some(self.prop_nbt(p));
        }
        if let Some(k) = sim.knots.lock().unwrap().get(&id) {
            let kind = "minecraft:leash_knot";
            return Some(entity_head(kind, k.uuid, k.pos, [0.0; 3], (0.0, 0.0)));
        }
        if let Some(d) = sim.dropped.lock().unwrap().get(&id) {
            return self.dropped_nbt(id, d);
        }
        if let Some(f) = sim.falling_blocks.lock().unwrap().get(&id) {
            return Some(self.falling_nbt(id, f));
        }
        // Общий код сохранения отдаёт все сразу: на одну команду это терпимо.
        let list = if sim.armor_stands.lock().unwrap().contains_key(&id) {
            self.armor_stands_nbt()
        } else if sim.item_frames.lock().unwrap().contains_key(&id) {
            self.item_frames_nbt()
        } else if sim.paintings.lock().unwrap().contains_key(&id) {
            self.paintings_nbt()
        } else {
            return None;
        };
        let uuid = self.native_uuid(id).as_u128();
        list.into_iter()
            .map(|(_, c)| c)
            .find(|c| mobs::compound_uuid(c) == Some(uuid))
    }

    /// `/data merge` для видов из [`Self::fixture_nbt`]: `false` — другой вид.
    pub(crate) fn patch_fixture(&self, id: i32, nbt: &Compound) -> bool {
        self.apply_data_pose(id, nbt);
        if self.patch_display(id, nbt) || self.patch_prop(id, nbt) {
            return true;
        }
        if self.knot_block(id).is_some() {
            if let Ok(pos) = <[f64; 3]>::try_from(mobs::list_f64(nbt.get("Pos"))) {
                self.place_knot(id, pos);
            }
            return true;
        }
        let sim = self.sim();
        let stand = sim.armor_stands.lock().unwrap().contains_key(&id);
        let frame = sim.item_frames.lock().unwrap().contains_key(&id);
        let dropped = sim.dropped.lock().unwrap().contains_key(&id);
        if !stand && !frame && !dropped {
            return false;
        }
        // Правка сущности мостом понимает те же ключи, кроме позы и предмета.
        let mut patch = nbt.clone();
        patch.remove("Pos");
        patch.remove("Owner");
        if let Some(Tag::Compound(pose)) = nbt.get("Pose") {
            for (i, key) in armor_stands::POSE_KEYS.iter().enumerate() {
                if let Some(angles) = pose.get(*key) {
                    patch.insert(format!("cw.pose{i}"), angles.clone());
                }
            }
        }
        if !stand {
            let item = nbt
                .get("Item")
                .and_then(Tag::as_compound)
                .and_then(|c| crate::stack_nbt::from_nbt(c, |n| self.item_id(n)));
            if frame || item.is_some() {
                patch.insert("cw.item".into(), self.line_tag(item));
            }
        }
        self.apply_entity_snapshot(id, &patch);
        true
    }

    pub(super) fn dropped_nbt(&self, id: i32, d: &crate::items::Dropped) -> Option<Compound> {
        let item = crate::stack_nbt::to_nbt(d.stack, self.item_name(d.stack.item))?;
        let mut c = entity_head("minecraft:item", entity_uuid(id), d.pos, d.vel, (0.0, 0.0));
        c.insert("Health".into(), Tag::Short(d.health));
        c.insert(
            "Fire".into(),
            Tag::Short(d.fire.min(i16::MAX as u32) as i16),
        );
        c.insert(
            "Age".into(),
            Tag::Short((d.age as i32).clamp(-32768, 6000) as i16),
        );
        c.insert(
            "PickupDelay".into(),
            Tag::Short(d.pickup_delay.min(i16::MAX as u32) as i16),
        );
        if let Some(owner) = d.owner {
            c.insert("Thrower".into(), uuid_tag(Uuid::from_u128(owner)));
        }
        if let Some(target) = d.target {
            c.insert("Owner".into(), uuid_tag(Uuid::from_u128(target)));
        }
        c.insert("OnGround".into(), Tag::Byte(i8::from(d.on_ground)));
        c.insert("Item".into(), Tag::Compound(item));
        Some(c)
    }

    pub(in crate::play) fn shot_nbt(&self, id: i32, a: &crate::arrows::Arrow) -> Compound {
        let (yaw, pitch) = a.facing();
        let mut c = entity_head(a.entity_name(), entity_uuid(id), a.pos, a.vel, (yaw, pitch));
        if let Some(owner) = a.owner {
            c.insert("Owner".into(), uuid_tag(owner));
        }
        c.insert("HasBeenShot".into(), Tag::Byte(i8::from(a.has_been_shot)));
        if a.firework || a.thrown_kind.is_some() {
            self.thrown_nbt(a, &mut c);
            return c;
        }
        c.insert("life".into(), Tag::Short(a.life as i16));
        c.insert("inGround".into(), Tag::Byte(i8::from(a.stuck)));
        c.insert("pickup".into(), Tag::Byte(a.pickup()));
        let base = if a.trident { 2.0 } else { a.base_damage };
        c.insert("damage".into(), Tag::Double(base));
        c.insert("crit".into(), Tag::Byte(i8::from(a.crit)));
        c.insert("PierceLevel".into(), Tag::Byte(a.pierce as i8));
        c.insert(
            "Fire".into(),
            Tag::Short(a.fire_ticks.min(i16::MAX as u32) as i16),
        );
        if a.trident {
            c.insert("DealtDamage".into(), Tag::Byte(i8::from(a.dealt_damage)));
        }
        for (key, stack) in [
            ("item", a.trident_item.or(a.pickup_item)),
            ("weapon", a.weapon),
        ] {
            if let Some(s) = stack
                && let Some(item) = crate::stack_nbt::to_nbt(s, self.item_name(s.item))
            {
                c.insert(key.into(), Tag::Compound(item));
            }
        }
        c
    }

    /// Ракета, снежок и прочие снаряды без `AbstractArrow`.
    fn thrown_nbt(&self, a: &crate::arrows::Arrow, c: &mut Compound) {
        let item = |s: Stack| crate::stack_nbt::to_nbt(s, self.item_name(s.item));
        if a.thrown_kind == Some(crate::arrows::ThrownKind::Fangs) {
            let left = i32::from(a.life) - a.age as i32;
            c.insert("Warmup".into(), Tag::Int(left));
        }
        if a.thrown_kind == Some(crate::arrows::ThrownKind::WitherSkull) {
            c.insert("dangerous".into(), Tag::Byte(i8::from(a.dangerous)));
        }
        if a.firework {
            c.insert("Life".into(), Tag::Int(i32::from(a.life)));
            c.insert("LifeTime".into(), Tag::Int(i32::from(a.lifetime)));
            c.insert("ShotAtAngle".into(), Tag::Byte(i8::from(a.angled)));
            if let Some(stack) = a.firework_item.and_then(item) {
                c.insert("FireworksItem".into(), Tag::Compound(stack));
            }
        } else if a.thrown
            && let Some(id) = self.item_id(a.entity_name())
        {
            let stack = a.pickup_item.unwrap_or(Stack {
                extra: a.potion_extra,
                ..Stack::new(id, 1)
            });
            if let Some(stack) = item(stack) {
                c.insert("Item".into(), Tag::Compound(stack));
            }
        }
        // У заряда вихря радиус свой, ключа в записи нет.
        if let Some((power, _)) = a.blast
            && a.thrown_kind != Some(crate::arrows::ThrownKind::WindCharge)
        {
            c.insert("ExplosionPower".into(), Tag::Byte(power as i8));
        }
        if a.accelerates() {
            c.insert("acceleration_power".into(), Tag::Double(a.acceleration()));
        }
    }

    /// Обратное к [`Self::loose_nbt`]: `false` — вид не отсюда.
    pub(super) fn load_loose_id(&self, c: &Compound) -> Option<i32> {
        let kind = c.get("id").and_then(Tag::as_str)?;
        let pos = <[f64; 3]>::try_from(mobs::list_f64(c.get("Pos"))).ok()?;
        if !pos.iter().all(|v| v.is_finite()) {
            return None;
        }
        let vel = entities::nbt_motion(c);
        let num = |key: &str| c.get(key).and_then(Tag::as_i64);
        let facing = {
            let angles = mobs::list_f64(c.get("Rotation"));
            let angle = |i: usize| angles.get(i).copied().unwrap_or(0.0) as f32;
            (angle(0), angle(1))
        };
        let stack = |key: &str| {
            c.get(key)
                .and_then(Tag::as_compound)
                .and_then(|item| crate::stack_nbt::from_nbt(item, |n| self.item_id(n)))
        };
        let id = match kind {
            "minecraft:item" => {
                let item = stack("Item")?;
                let id = self.drop_item(pos, vel, item, Duration::ZERO);
                if let Some(d) = self.sim().dropped.lock().unwrap().get_mut(&id) {
                    d.age = num("Age").unwrap_or(0) as i32 as u32;
                    d.pickup_delay = num("PickupDelay").unwrap_or(0).max(0) as u32;
                    d.health = num("Health").map_or(items::HEALTH, |v| v as i16);
                    d.fire = num("Fire").unwrap_or(0).max(0) as u32;
                    d.owner = entities::nbt_uuid(c.get("Thrower")).map(|u| u.as_u128());
                    d.target = entities::nbt_uuid(c.get("Owner")).map(|u| u.as_u128());
                }
                id
            }
            "minecraft:experience_orb" => {
                let id = self.summon_orb(pos, num("Value").unwrap_or(1) as i32)?;
                if let Some(o) = self.sim().orbs.lock().unwrap().get_mut(&id) {
                    o.age = num("Age").unwrap_or(0).max(0) as u32;
                    o.count = num("Count").unwrap_or(1).max(1) as u32;
                    o.vel = vel;
                }
                id
            }
            "minecraft:arrow"
            | "minecraft:spectral_arrow"
            | "minecraft:tipped_arrow"
            | "minecraft:trident" => {
                let mut a = self.build_shot(kind, pos, vel, Some(c))?;
                a.stuck = num("inGround") == Some(1);
                a.life = num("life").unwrap_or(0) as u16;
                a.age = u32::from(a.life);
                if let Some(v) = num("pickup") {
                    a.set_pickup(v);
                }
                a.has_been_shot = num("HasBeenShot") == Some(1);
                a.crit = num("crit") == Some(1);
                a.pierce = num("PierceLevel").unwrap_or(0) as i32;
                a.fire_ticks = num("Fire").unwrap_or(0).max(0) as u32;
                a.weapon = stack("weapon");
                if !a.trident
                    && let Some(Tag::Double(v)) = c.get("damage")
                {
                    a.base_damage = *v;
                }
                if !a.trident
                    && let Some(item) = stack("item")
                {
                    a.pickup_item = Some(item);
                    // Зельевая стрела — обычная `arrow` со своим предметом.
                    if self.item_name(item.item) == "minecraft:tipped_arrow" {
                        a.entity = Some("minecraft:tipped_arrow");
                    }
                }
                a.rot = Some(facing);
                self.add_shot(a)
            }
            "minecraft:tnt" => {
                let id = self.summon_tnt(pos, num("fuse").unwrap_or(80) as i32)?;
                if let Some(t) = self.sim().tnt.lock().unwrap().get_mut(&id) {
                    t.vel = vel;
                    t.no_gravity = num("NoGravity") == Some(1);
                    t.source = entities::nbt_uuid(c.get("owner")).map(|u| u.as_u128());
                    if let Some(power) = c.get("explosion_power").and_then(entities::tag_num) {
                        t.power = (power as f32).clamp(0.0, 128.0);
                    }
                }
                id
            }
            "minecraft:falling_block" => self.summon_falling_block(pos, Some(c))?,
            "minecraft:area_effect_cloud" => self.summon_cloud(pos, Some(c))?,
            _ => match self.build_shot(kind, pos, vel, Some(c)) {
                Some(mut a) => {
                    a.has_been_shot = num("HasBeenShot") == Some(1);
                    if let Some(v) = num("Life") {
                        a.life = v as u16;
                    }
                    a.rot = Some(facing);
                    if let Some(v) = num("ExplosionPower") {
                        a.blast = Some((v as f32, a.blast.is_none_or(|b| b.1)));
                    }
                    self.add_shot(a)
                }
                None => self
                    .load_prop(kind, pos, c)
                    .or_else(|| self.load_display(kind, pos, c))?,
            },
        };
        self.restore_extras(id, c);
        Some(id)
    }

    /// Снаряд из файла: уже в полёте, поэтому без события выстрела.
    pub(super) fn add_shot(&self, a: crate::arrows::Arrow) -> i32 {
        let (ty, pos) = (a.entity_name(), a.pos);
        if a.firework {
            self.rocket_sound(pos);
        }
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        self.sim().arrows.lock().unwrap().insert(id, a);
        self.mark_work();
        if let Some(packets) = self.arrow_spawn(id) {
            let range = self
                .survival
                .entity_types
                .get(ty)
                .map_or(DEFAULT_TRACKING_RANGE, |&t| self.tracking_range(t));
            self.hub.spawn_tracked(Tracked { id, pos, range }, packets);
        }
        id
    }

    /// `Entity.getDisplayName` для ответа `/summon`: предмет называется по
    /// стопке, падающий блок — по блоку.
    pub(crate) fn summoned_name(&self, id: i32, kind: &str) -> serde_json::Value {
        let key = |prefix: &str, name: &str| format!("{prefix}.{}", name.replace(':', "."));
        if let Some(name) = self.shared_of(id).name.as_ref() {
            return crate::stack_nbt::tag_to_json(name);
        }
        if let Some(d) = self.sim().dropped.lock().unwrap().get(&id) {
            let name = self.item_name(d.stack.item);
            let block = self.survival.block_defaults.contains_key(name);
            let prefix = if block { "block" } else { "item" };
            return serde_json::json!({"translate": key(prefix, name)});
        }
        if let Some(f) = self.sim().falling_blocks.lock().unwrap().get(&id) {
            return serde_json::json!({
                "translate": "entity.minecraft.falling_block_type",
                "with": [{"translate": key("block", self.state_name(f.state))}],
            });
        }
        // `Villager.getTypeName`: житель называется по профессии.
        if let Some(v) = self.sim().villagers.lock().unwrap().get(&id)
            && v.trader == villagers::TraderKind::Villager
        {
            let job = v.profession.trim_start_matches("minecraft:");
            return serde_json::json!({"translate": format!("{}.{job}", key("entity", kind))});
        }
        serde_json::json!({"translate": key("entity", kind)})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_fields_survive_nbt() {
        let mut name = Compound::new();
        name.insert("text".into(), Tag::String("Босс".into()));
        name.insert("color".into(), Tag::String("red".into()));
        let shared = Shared {
            name: Some(Tag::Compound(name)),
            name_visible: true,
            glowing: true,
            no_gravity: true,
            ..Shared::default()
        };
        let mut c = Compound::new();
        shared.write(&mut c);
        assert_eq!(c.get("CustomNameVisible"), Some(&Tag::Byte(1)));
        assert!(!c.contains_key("Silent"), "выключенное не пишется");
        assert_eq!(Shared::from_nbt(&c), shared);
        assert_eq!(shared.bits(), GLOWING);
    }

    #[test]
    fn persist_flag_is_stored_inverted() {
        let temporary = Shared {
            transient: true,
            ..Shared::default()
        };
        let mut c = Compound::new();
        temporary.write(&mut c);
        assert_eq!(c.get("Bukkit.persist"), Some(&Tag::Byte(0)));
        assert!(Shared::from_nbt(&c).transient);
        c.insert("Bukkit.persist".into(), Tag::Byte(1));
        assert!(!Shared::from_nbt(&c).transient);
    }

    #[test]
    fn derived_uuid_gives_the_id_back() {
        for id in [1, 42, i32::MAX, -7] {
            assert_eq!(derived_id(entity_uuid(id)), Some(id));
        }
        assert_eq!(derived_id(Uuid::from_u128(u128::MAX)), None);
    }
}
