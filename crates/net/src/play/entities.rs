//! Немобовые сущности для Bukkit API (`World.spawnEntity`, `getEntities`).
//!
//! Плагины видят только те виды, которые уже симулирует Rust: стрелы,
//! трезубцы, ТНТ, сферы опыта, облака зелья, глаза Края, лодки/плоты и
//! вагонетки. Запросы идут через `PlayPlan::world_request` с префиксом
//! `entity `; формат общий для всех видов:
//!
//! - `entity spawn <kind> <x> <y> <z> <yaw>` → `<id> <uuid>`;
//! - `entity list <after-id> [<minX> <minZ> <maxX> <maxZ>]` → строки
//!   `<id> <kind> <uuid> <x> <y> <z> <yaw> <pitch>`; ящик — только стоящие в нём;
//! - `entity get <id>` → `<kind> <uuid> <x> <y> <z> <yaw> <pitch>` или пусто;
//! - `entity remove <id>` → `1`/`0` (через [`PlayPlan::remove_entity`]).
//!
//! `yaw` при спавне принимается для единообразия с `mob spawn`, но хелперы
//! `summon_*` создают сущность без поворота; `entity get` отдаёт фактический
//! поворот (у стрел и глаз — из скорости). UUID выводится из ID
//! детерминированно, как в селекторах команд: у лодок и вагонеток он не
//! совпадает с UUID, разосланным клиентам при спавне.

use super::*;

/// Стабильный UUID сущности плагина: тот же вывод, что `entity_uuid` в
/// `commands/access.rs` и `execute.rs`.
fn plugin_uuid(id: i32) -> Uuid {
    super::entity_uuid(id)
}

/// Немобовая сущность в виде, который получает Java.
pub(super) struct PluginEntity {
    pub id: i32,
    pub kind: String,
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
}

#[chunkwake_units::own_unit]
impl PluginEntity {
    /// Строка `entity list`/`entity get`.
    fn line(&self, uuid: Uuid) -> String {
        let [x, y, z] = self.pos;
        format!(
            "{} {} {} {x} {y} {z} {} {}\n",
            self.id, self.kind, uuid, self.yaw, self.pitch
        )
    }
}

/// Необязательный ящик `list <after> <minX> <minZ> <maxX> <maxZ>` (верхняя грань не входит).
pub(super) fn list_area(f: &[&str]) -> Option<[f64; 4]> {
    let at = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok());
    Some([at(2)?, at(3)?, at(4)?, at(5)?])
}

/// Ящик `list <after> <minX> <minY> <minZ> <maxX> <maxY> <maxZ>`: сущность
/// входит, если её прямоугольник его пересекает (`AABB.intersects`).
pub(super) fn list_box(f: &[&str]) -> Option<[f64; 6]> {
    let at = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok());
    Some([at(2)?, at(3)?, at(4)?, at(5)?, at(6)?, at(7)?])
}

pub(super) fn in_box(
    [x0, y0, z0, x1, y1, z1]: [f64; 6],
    [x, y, z]: [f64; 3],
    (width, height): (f64, f64),
) -> bool {
    let half = width / 2.0;
    x - half < x1 && x + half > x0 && y < y1 && y + height > y0 && z - half < z1 && z + half > z0
}

pub(super) fn in_area(area: Option<[f64; 4]>, [x, _, z]: [f64; 3]) -> bool {
    area.is_none_or(|[x0, z0, x1, z1]| x >= x0 && x < x1 && z >= z0 && z < z1)
}

/// `ResourceLocation.parse`: `id` без пространства имён — ванильный. Рукописный
/// NBT команд пишут коротко, а дальше имена сравниваются целиком.
pub(super) fn full_ids(c: &mut Compound) {
    fn walk(tag: &mut Tag) {
        match tag {
            Tag::Compound(c) => full_ids(c),
            Tag::List(l) => l.iter_mut().for_each(walk),
            _ => {}
        }
    }
    for (key, tag) in c.iter_mut() {
        match tag {
            Tag::String(s) if matches!(key.as_str(), "id" | "potion") => {
                let plain =
                    |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-./".contains(&b);
                if !s.is_empty() && s.bytes().all(plain) {
                    s.insert_str(0, "minecraft:");
                }
            }
            tag => walk(tag),
        }
    }
}

/// `Motion` сущности (`[x, y, z]`), без него — ноль.
pub(super) fn nbt_motion(c: &Compound) -> [f64; 3] {
    let Some(Tag::List(l)) = c.get("Motion") else {
        return [0.0; 3];
    };
    let at = |i: usize| match l.get(i) {
        Some(Tag::Double(v)) => *v,
        Some(Tag::Float(v)) => f64::from(*v),
        Some(t) => t.as_i64().unwrap_or(0) as f64,
        None => 0.0,
    };
    [at(0), at(1), at(2)]
}

/// UUID из `[I; a, b, c, d]`.
pub(super) fn nbt_uuid(tag: Option<&Tag>) -> Option<Uuid> {
    match tag {
        Some(Tag::IntArray(u)) if u.len() == 4 => Some(Uuid::from_u128(
            u.iter().fold(0u128, |acc, &w| acc << 32 | w as u32 as u128),
        )),
        _ => None,
    }
}

#[own_unit]
impl PlayPlan {
    /// `EntityType.create` для немобовых видов: плагины и `/summon`. `None` —
    /// такого вида здесь нет или сущность не встала.
    pub(super) fn summon_object(
        &self,
        kind: &str,
        pos: [f64; 3],
        yaw: f32,
        nbt: Option<&Compound>,
    ) -> Option<i32> {
        // Стойка, рамка и картина читают NBT тем же кодом, что и сохранение.
        if let Some(c) = nbt
            && matches!(
                kind,
                "minecraft:armor_stand"
                    | "minecraft:item_frame"
                    | "minecraft:glow_item_frame"
                    | "minecraft:painting"
            )
        {
            let mut c = c.clone();
            c.insert("id".into(), Tag::String(kind.to_owned()));
            c.insert("Pos".into(), Tag::List(pos.map(Tag::Double).to_vec()));
            return self
                .load_armor_stand(&c)
                .or_else(|| self.load_item_frame(&c))
                .or_else(|| self.load_painting(&c));
        }
        // Остальное читается с NBT ровно как из файла мира.
        if let Some(c) = nbt
            && (matches!(
                kind,
                "minecraft:item"
                    | "minecraft:experience_orb"
                    | "minecraft:tnt"
                    | "minecraft:falling_block"
            ) || self.build_shot(kind, pos, [0.0; 3], None).is_some())
        {
            let mut c = c.clone();
            c.insert("id".into(), Tag::String(kind.to_owned()));
            c.insert("Pos".into(), Tag::List(pos.map(Tag::Double).to_vec()));
            return self.load_loose_id(&c);
        }
        if matches!(kind, props::MARKER | props::CUSHION | props::ITEM_SPAWNER) {
            let mut c = nbt.cloned().unwrap_or_else(|| {
                let turn = vec![Tag::Float(yaw), Tag::Float(0.0)];
                Compound::from([("Rotation".into(), Tag::List(turn))])
            });
            // `/summon` ставит на место уже прочитанную сущность: `setPos`.
            c.remove("block_pos");
            return self.load_prop(kind, pos, &c);
        }
        if kind == "minecraft:leash_knot" {
            let uuid = nbt.and_then(|c| nbt_uuid(c.get("UUID")));
            return Some(self.add_knot(pos.map(|v| v.floor() as i32), uuid));
        }
        let vel = nbt.map_or([0.0; 3], nbt_motion);
        if let Some(shot) = self.build_shot(kind, pos, vel, nbt) {
            return Some(self.summon_shot(shot));
        }
        match kind {
            "minecraft:armor_stand" => Some(self.summon_armor_stand(pos, yaw)),
            "minecraft:item" => self.summon_item(pos),
            "minecraft:falling_block" => self.summon_falling_block(pos, nbt),
            "minecraft:lightning_bolt" => Some(self.summon_lightning(pos)),
            "minecraft:end_crystal" => self.summon_end_crystal(pos),
            "minecraft:item_frame" => self.summon_item_frame(pos, false),
            "minecraft:glow_item_frame" => self.summon_item_frame(pos, true),
            "minecraft:painting" => self.summon_painting(pos),
            "minecraft:villager" => self.summon_villager(pos, nbt),
            _ if nbt.is_some()
                && (kind.ends_with("_display") || kind == "minecraft:interaction") =>
            {
                self.load_display(kind, pos, nbt.unwrap_or(&Compound::new()))
            }
            "minecraft:item_display" => self.summon_display("minecraft:item_display", pos, yaw),
            "minecraft:block_display" => self.summon_display("minecraft:block_display", pos, yaw),
            "minecraft:text_display" => self.summon_display("minecraft:text_display", pos, yaw),
            "minecraft:interaction" => self.summon_display("minecraft:interaction", pos, yaw),
            "minecraft:tnt" => self.summon_tnt(pos, crate::tnt::FUSE),
            "minecraft:experience_orb" => self.summon_orb(pos, 1),
            "minecraft:area_effect_cloud" => self.summon_cloud(pos, nbt),
            "minecraft:eye_of_ender" => self.summon_eye(pos, vel, nbt),
            _ if kind.ends_with("_boat") || kind.ends_with("_raft") => {
                self.summon_boat(kind, pos, nbt)
            }
            _ => self.summon_minecart(kind, pos, nbt),
        }
    }

    /// Запросы плагинов к немобовым сущностям: `spawn`, `list`, `get`, `remove`.
    pub(super) fn entity_request(&self, line: &str) -> String {
        let f: Vec<&str> = line.split(' ').collect();
        let num = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok());
        match f.first().copied() {
            Some("spawn") => {
                let (Some(kind), Some(x), Some(y), Some(z)) =
                    (f.get(1).copied(), num(2), num(3), num(4))
                else {
                    return String::new();
                };
                // Хелперы уже рассылают пакеты появления и индексируют сущность
                // в своём измерении; `yaw` пока не применяется (см. модуль).
                let id = self.summon_object(kind, [x, y, z], num(5).unwrap_or(0.0) as f32, None);
                id.map_or_else(String::new, |id| format!("{id} {}", self.native_uuid(id)))
            }
            Some("spawnarrow") => {
                let (Some(kind), Some(x), Some(y), Some(z), Some(vx), Some(vy), Some(vz)) = (
                    f.get(1).copied(),
                    num(2),
                    num(3),
                    num(4),
                    num(5),
                    num(6),
                    num(7),
                ) else {
                    return String::new();
                };
                let id = self
                    .build_shot(kind, [x, y, z], [vx, vy, vz], None)
                    .map(|shot| self.summon_shot(shot));
                id.map_or_else(String::new, |id| format!("{id} {}", self.native_uuid(id)))
            }
            // `hold вид uuid|- x y z vx vy vz` — снаряд `launchProjectile`, пока
            // без события; `release id` — вызвать событие и отпустить.
            Some("hold") => {
                let v: [Option<f64>; 6] = std::array::from_fn(|i| num(3 + i));
                let (Some(kind), [Some(x), Some(y), Some(z), Some(vx), Some(vy), Some(vz)]) =
                    (f.get(1), v)
                else {
                    return String::new();
                };
                let Some(mut shot) = self.build_shot(kind, [x, y, z], [vx, vy, vz], None) else {
                    return String::new();
                };
                shot.owner = f.get(2).and_then(|u| u.parse().ok());
                shot.left_owner = shot.owner.is_none();
                // Снаряд моба игрок не подбирает (`AbstractArrow.setOwner`).
                if let Some(owner) = shot.owner {
                    shot.creative_only |= !self.hub.players.lock().unwrap().contains_key(&owner);
                }
                let id = self.hold_plugin_shot(shot);
                format!("{id} {}", plugin_uuid(id))
            }
            // `hook id pull|retrieve` — `FishHook.pullHookedEntity`/`retrieve`.
            Some("hook") => f
                .get(1)
                .and_then(|v| v.parse().ok())
                .map_or_else(String::new, |id| {
                    self.plugin_hook(id, f.get(2).copied().unwrap_or(""))
                }),
            // `falling x y z состояние` — `World.spawnFallingBlock`.
            Some("falling") => {
                let (Some(x), Some(y), Some(z), Some(state)) = (
                    num(1),
                    num(2),
                    num(3),
                    f.get(4).and_then(|s| self.parse_state(s)),
                ) else {
                    return String::new();
                };
                let id = self.add_falling_block([x, y, z], state);
                format!("{id} {}", self.native_uuid(id))
            }
            Some("release") => {
                let id = f.get(1).and_then(|v| v.parse::<i32>().ok());
                u8::from(id.is_some_and(|id| self.release_plugin_shot(id))).to_string()
            }
            // `list после`: сущности с ID больше `после` по возрастанию, кусок до 7 КБ.
            Some("velocity") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                self.plugin_velocity(id)
                    .map_or_else(String::new, |v| format!("{} {} {}", v[0], v[1], v[2]))
            }
            Some("setvelocity") => {
                let (Some(id), Some(vx), Some(vy), Some(vz)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    num(2),
                    num(3),
                    num(4),
                ) else {
                    return "0".into();
                };
                u8::from(self.set_plugin_velocity(id, [vx, vy, vz])).to_string()
            }
            Some("list") => {
                let after = f
                    .get(1)
                    .and_then(|v| v.parse::<i32>().ok())
                    .unwrap_or(i32::MIN);
                let mut entities = self.plugin_entities();
                if let Some(near) = list_box(&f) {
                    entities.retain(|e| {
                        let (w, h) = crate::mobs::type_size(&e.kind).unwrap_or_default();
                        in_box(near, e.pos, (f64::from(w), f64::from(h)))
                    });
                } else {
                    let area = list_area(&f);
                    entities.retain(|e| in_area(area, e.pos));
                }
                entities.sort_unstable_by_key(|e| e.id);
                let mut out = String::new();
                for e in entities.into_iter().filter(|e| e.id > after) {
                    let line = e.line(self.native_uuid(e.id));
                    if out.len() + line.len() > 7000 {
                        break;
                    }
                    out.push_str(&line);
                }
                out
            }
            Some("get") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                self.plugin_entity(id).map_or_else(String::new, |e| {
                    e.line(self.native_uuid(e.id)).trim_end().to_owned()
                })
            }
            Some("display") => self.display_request(&f),
            Some("shooter") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let arrows = self.sim().arrows.lock().unwrap();
                let Some(arrow) = arrows.get(&id) else {
                    return String::new();
                };
                if let Some([x, y, z]) = arrow.owner_block {
                    return format!("b {x} {y} {z}");
                }
                arrow.owner.map_or_else(String::new, |owner| {
                    format!("e {owner} {}", u8::from(arrow.left_owner))
                })
            }
            Some("setshooter") => {
                let (Some(id), Some(owner)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    f.get(2).copied(),
                ) else {
                    return "0".into();
                };
                let owner = match owner {
                    "-" => None,
                    owner => match Uuid::parse_str(owner) {
                        Ok(uuid) => Some(uuid),
                        Err(_) => return "0".into(),
                    },
                };
                let mut arrows = self.sim().arrows.lock().unwrap();
                let Some(arrow) = arrows.get_mut(&id) else {
                    return "0".into();
                };
                arrow.owner = owner;
                arrow.owner_block = None;
                arrow.left_owner = owner.is_none();
                "1".into()
            }
            Some("setshooterblock") => {
                let (Some(id), Some(x), Some(y), Some(z)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    f.get(2).and_then(|v| v.parse::<i32>().ok()),
                    f.get(3).and_then(|v| v.parse::<i32>().ok()),
                    f.get(4).and_then(|v| v.parse::<i32>().ok()),
                ) else {
                    return "0".into();
                };
                let mut arrows = self.sim().arrows.lock().unwrap();
                let Some(arrow) = arrows.get_mut(&id) else {
                    return "0".into();
                };
                arrow.owner = None;
                arrow.owner_block = Some([x, y, z]);
                arrow.left_owner = true;
                "1".into()
            }
            Some("setleftshooter") => {
                let (Some(id), Some(left)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    f.get(2).copied(),
                ) else {
                    return "0".into();
                };
                let mut arrows = self.sim().arrows.lock().unwrap();
                let Some(arrow) = arrows.get_mut(&id) else {
                    return "0".into();
                };
                arrow.left_owner = left == "1";
                "1".into()
            }
            Some("shot") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                self.sim()
                    .arrows
                    .lock()
                    .unwrap()
                    .get(&id)
                    .map_or_else(String::new, |arrow| {
                        u8::from(arrow.has_been_shot).to_string()
                    })
            }
            Some("setshot") => {
                let (Some(id), Some(shot)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    f.get(2).copied(),
                ) else {
                    return "0".into();
                };
                let mut arrows = self.sim().arrows.lock().unwrap();
                let Some(arrow) = arrows.get_mut(&id) else {
                    return "0".into();
                };
                arrow.has_been_shot = shot == "1";
                "1".into()
            }
            Some("xp") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                self.sim()
                    .orbs
                    .lock()
                    .unwrap()
                    .get(&id)
                    .map_or_else(String::new, |orb| {
                        format!(
                            "{} {} {} {} {}",
                            orb.value,
                            orb.count,
                            orb.reason,
                            orb.trigger.map_or_else(|| "-".into(), |u| u.to_string()),
                            orb.source.map_or_else(|| "-".into(), |u| u.to_string())
                        )
                    })
            }
            Some("setxp") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return "0".into();
                };
                let Some(value) = f.get(2).and_then(|v| v.parse::<i32>().ok()) else {
                    return "0".into();
                };
                let count = f
                    .get(3)
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(1)
                    .clamp(1, i32::MAX as u32);
                let mut orbs = self.sim().orbs.lock().unwrap();
                let Some(orb) = orbs.get_mut(&id) else {
                    return "0".into();
                };
                orb.value = value.max(0);
                orb.count = count;
                "1".into()
            }
            Some("remove") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return "0".into();
                };
                u8::from(self.remove_entity(id)).to_string()
            }
            _ => self.entity_api_request(&f, line).unwrap_or_default(),
        }
    }

    /// Все поддерживаемые немобовые сущности, по одной карте за раз.
    pub(super) fn plugin_entities(&self) -> Vec<PluginEntity> {
        let mut out = Vec::new();
        for (&id, item) in self.sim().dropped.lock().unwrap().iter() {
            out.push(PluginEntity {
                id,
                kind: "minecraft:item".into(),
                pos: item.pos,
                yaw: 0.0,
                pitch: 0.0,
            });
        }
        {
            let arrows = self.sim().arrows.lock().unwrap();
            for (&id, arrow) in arrows.iter() {
                let kind = arrow.plugin_kind();
                let (yaw, pitch) = arrow.facing();
                out.push(PluginEntity {
                    id,
                    kind: kind.to_owned(),
                    pos: arrow.pos,
                    yaw,
                    pitch,
                });
            }
        }
        {
            let boats = self.sim().boats.lock().unwrap();
            for (&id, boat) in boats.iter() {
                out.push(PluginEntity {
                    id,
                    kind: boat.kind.clone(),
                    pos: boat.pos,
                    yaw: boat.yaw,
                    pitch: 0.0,
                });
            }
        }
        {
            let carts = self.sim().minecarts.lock().unwrap();
            for (&id, entry) in carts.iter() {
                out.push(PluginEntity {
                    id,
                    kind: entry.variant_name().to_owned(),
                    pos: entry.cart.pos,
                    yaw: entry.cart.yaw,
                    pitch: 0.0,
                });
            }
        }
        {
            let tnt = self.sim().tnt.lock().unwrap();
            for (&id, primed) in tnt.iter() {
                out.push(PluginEntity {
                    id,
                    kind: "minecraft:tnt".into(),
                    pos: primed.pos,
                    yaw: 0.0,
                    pitch: 0.0,
                });
            }
        }
        {
            let orbs = self.sim().orbs.lock().unwrap();
            for (&id, orb) in orbs.iter() {
                out.push(PluginEntity {
                    id,
                    kind: "minecraft:experience_orb".into(),
                    pos: orb.pos,
                    yaw: 0.0,
                    pitch: 0.0,
                });
            }
        }
        {
            let clouds = self.sim().clouds.lock().unwrap();
            for (&id, cloud) in clouds.iter() {
                out.push(PluginEntity {
                    id,
                    kind: "minecraft:area_effect_cloud".into(),
                    pos: cloud.pos,
                    yaw: 0.0,
                    pitch: 0.0,
                });
            }
        }
        {
            let eyes = self.sim().eyes.lock().unwrap();
            for (&id, eye) in eyes.iter() {
                let (yaw, pitch) = crate::arrows::rotation(eye.vel);
                out.push(PluginEntity {
                    id,
                    kind: "minecraft:eye_of_ender".into(),
                    pos: eye.pos,
                    yaw,
                    pitch,
                });
            }
        }
        {
            let stands = self.sim().armor_stands.lock().unwrap();
            for (&id, st) in stands.iter() {
                out.push(PluginEntity {
                    id,
                    kind: "minecraft:armor_stand".into(),
                    pos: st.pos,
                    yaw: st.yaw,
                    pitch: 0.0,
                });
            }
        }
        {
            let blocks = self.sim().falling_blocks.lock().unwrap();
            for (&id, fb) in blocks.iter() {
                out.push(PluginEntity {
                    id,
                    kind: "minecraft:falling_block".into(),
                    pos: fb.pos,
                    yaw: 0.0,
                    pitch: 0.0,
                });
            }
        }
        {
            let flashes = self.sim().lightning.lock().unwrap();
            for &super::lightning::Bolt { id, pos, .. } in flashes.iter() {
                out.push(PluginEntity {
                    id,
                    kind: "minecraft:lightning_bolt".into(),
                    pos,
                    yaw: 0.0,
                    pitch: 0.0,
                });
            }
        }
        {
            let mobs = self.sim().mobs.lock().unwrap();
            for (&id, entry) in mobs.iter() {
                if entry.mob.species == crate::mobs::Species::EndCrystal {
                    out.push(PluginEntity {
                        id,
                        kind: "minecraft:end_crystal".into(),
                        pos: entry.mob.pos,
                        yaw: 0.0,
                        pitch: 0.0,
                    });
                }
            }
        }
        for (id, kind, pos) in self.plugin_item_frames() {
            out.push(PluginEntity {
                id,
                kind: kind.to_owned(),
                pos,
                yaw: 0.0,
                pitch: 0.0,
            });
        }
        for (id, pos) in self.plugin_paintings() {
            out.push(PluginEntity {
                id,
                kind: "minecraft:painting".into(),
                pos,
                yaw: 0.0,
                pitch: 0.0,
            });
        }
        {
            let villagers = self.sim().villagers.lock().unwrap();
            for (&id, villager) in villagers.iter() {
                out.push(PluginEntity {
                    id,
                    kind: villager.trader.entity_name().into(),
                    pos: villager.pos,
                    yaw: villager.yaw,
                    pitch: 0.0,
                });
            }
        }
        for (id, pos) in self.plugin_knots() {
            out.push(PluginEntity {
                id,
                kind: "minecraft:leash_knot".into(),
                pos,
                yaw: 0.0,
                pitch: 0.0,
            });
        }
        let props = self.plugin_props();
        for (id, kind, pos, yaw, pitch) in self.plugin_displays().into_iter().chain(props) {
            out.push(PluginEntity {
                id,
                kind: kind.to_owned(),
                pos,
                yaw,
                pitch,
            });
        }
        out
    }

    /// Одна поддерживаемая сущность по ID: без сборки всего списка.
    /// Скорость поддерживаемой сущности (`Entity.getVelocity`).
    pub(super) fn plugin_velocity(&self, id: i32) -> Option<[f64; 3]> {
        {
            let arrows = self.sim().arrows.lock().unwrap();
            if let Some(a) = arrows.get(&id) {
                return Some(a.vel);
            }
        }
        if let Some(d) = self.sim().dropped.lock().unwrap().get(&id) {
            return Some(d.vel);
        }
        if let Some(b) = self.sim().boats.lock().unwrap().get(&id) {
            return Some(b.vel);
        }
        if let Some(c) = self.sim().minecarts.lock().unwrap().get(&id) {
            return Some(c.cart.vel);
        }
        if let Some(t) = self.sim().tnt.lock().unwrap().get(&id) {
            return Some(t.vel);
        }
        if let Some(o) = self.sim().orbs.lock().unwrap().get(&id) {
            return Some(o.vel);
        }
        if let Some(e) = self.sim().eyes.lock().unwrap().get(&id) {
            return Some(e.vel);
        }
        if let Some(m) = self.sim().mobs.lock().unwrap().get(&id) {
            return Some(m.mob.vel);
        }
        None
    }

    /// Задать скорость и разослать `set_entity_motion`.
    fn set_plugin_velocity(&self, id: i32, vel: [f64; 3]) -> bool {
        let mut found = false;
        {
            let mut arrows = self.sim().arrows.lock().unwrap();
            if let Some(a) = arrows.get_mut(&id) {
                a.vel = vel;
                found = true;
            }
        }
        if !found && let Some(d) = self.sim().dropped.lock().unwrap().get_mut(&id) {
            d.vel = vel;
            d.on_ground = false;
            found = true;
        }
        if !found && let Some(b) = self.sim().falling_blocks.lock().unwrap().get_mut(&id) {
            b.vel = vel;
            found = true;
        }
        if !found && let Some(b) = self.sim().boats.lock().unwrap().get_mut(&id) {
            b.vel = vel;
            found = true;
        }
        if !found && let Some(c) = self.sim().minecarts.lock().unwrap().get_mut(&id) {
            c.cart.vel = vel;
            found = true;
        }
        if !found && let Some(t) = self.sim().tnt.lock().unwrap().get_mut(&id) {
            t.vel = vel;
            found = true;
        }
        if !found && let Some(o) = self.sim().orbs.lock().unwrap().get_mut(&id) {
            o.vel = vel;
            found = true;
        }
        if !found && let Some(e) = self.sim().eyes.lock().unwrap().get_mut(&id) {
            e.vel = vel;
            found = true;
        }
        if !found && let Some(m) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            m.mob.vel = vel;
            found = true;
        }
        if found {
            self.hub.send(
                None,
                play::set_entity_motion(self.ids.set_entity_motion, id, vel),
            );
            self.mark_work();
        }
        found
    }

    pub(super) fn plugin_entity(&self, id: i32) -> Option<PluginEntity> {
        if let Some(item) = self.sim().dropped.lock().unwrap().get(&id) {
            return Some(PluginEntity {
                id,
                kind: "minecraft:item".into(),
                pos: item.pos,
                yaw: 0.0,
                pitch: 0.0,
            });
        }
        if let Some(arrow) = self.sim().arrows.lock().unwrap().get(&id) {
            let kind = arrow.plugin_kind();
            let (yaw, pitch) = arrow.facing();
            return Some(PluginEntity {
                id,
                kind: kind.to_owned(),
                pos: arrow.pos,
                yaw,
                pitch,
            });
        }
        if let Some(boat) = self.sim().boats.lock().unwrap().get(&id) {
            return Some(PluginEntity {
                id,
                kind: boat.kind.clone(),
                pos: boat.pos,
                yaw: boat.yaw,
                pitch: 0.0,
            });
        }
        if let Some(entry) = self.sim().minecarts.lock().unwrap().get(&id) {
            return Some(PluginEntity {
                id,
                kind: entry.variant_name().to_owned(),
                pos: entry.cart.pos,
                yaw: entry.cart.yaw,
                pitch: 0.0,
            });
        }
        if let Some(primed) = self.sim().tnt.lock().unwrap().get(&id) {
            return Some(PluginEntity {
                id,
                kind: "minecraft:tnt".into(),
                pos: primed.pos,
                yaw: 0.0,
                pitch: 0.0,
            });
        }
        if let Some(orb) = self.sim().orbs.lock().unwrap().get(&id) {
            return Some(PluginEntity {
                id,
                kind: "minecraft:experience_orb".into(),
                pos: orb.pos,
                yaw: 0.0,
                pitch: 0.0,
            });
        }
        if let Some(cloud) = self.sim().clouds.lock().unwrap().get(&id) {
            return Some(PluginEntity {
                id,
                kind: "minecraft:area_effect_cloud".into(),
                pos: cloud.pos,
                yaw: 0.0,
                pitch: 0.0,
            });
        }
        if let Some(eye) = self.sim().eyes.lock().unwrap().get(&id) {
            let (yaw, pitch) = crate::arrows::rotation(eye.vel);
            return Some(PluginEntity {
                id,
                kind: "minecraft:eye_of_ender".into(),
                pos: eye.pos,
                yaw,
                pitch,
            });
        }
        if let Some(st) = self.sim().armor_stands.lock().unwrap().get(&id) {
            return Some(PluginEntity {
                id,
                kind: "minecraft:armor_stand".into(),
                pos: st.pos,
                yaw: st.yaw,
                pitch: 0.0,
            });
        }
        if let Some(fb) = self.sim().falling_blocks.lock().unwrap().get(&id) {
            return Some(PluginEntity {
                id,
                kind: "minecraft:falling_block".into(),
                pos: fb.pos,
                yaw: 0.0,
                pitch: 0.0,
            });
        }
        if let Some(pos) = self
            .sim()
            .lightning
            .lock()
            .unwrap()
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.pos)
        {
            return Some(PluginEntity {
                id,
                kind: "minecraft:lightning_bolt".into(),
                pos,
                yaw: 0.0,
                pitch: 0.0,
            });
        }
        if let Some(entry) = self.sim().mobs.lock().unwrap().get(&id)
            && entry.mob.species == crate::mobs::Species::EndCrystal
        {
            return Some(PluginEntity {
                id,
                kind: "minecraft:end_crystal".into(),
                pos: entry.mob.pos,
                yaw: 0.0,
                pitch: 0.0,
            });
        }
        if let Some((kind, pos)) = self.plugin_item_frame(id) {
            return Some(PluginEntity {
                id,
                kind: kind.to_owned(),
                pos,
                yaw: 0.0,
                pitch: 0.0,
            });
        }
        if let Some(pos) = self.plugin_painting(id) {
            return Some(PluginEntity {
                id,
                kind: "minecraft:painting".into(),
                pos,
                yaw: 0.0,
                pitch: 0.0,
            });
        }
        if let Some(villager) = self.sim().villagers.lock().unwrap().get(&id) {
            return Some(PluginEntity {
                id,
                kind: villager.trader.entity_name().into(),
                pos: villager.pos,
                yaw: villager.yaw,
                pitch: 0.0,
            });
        }
        let knot = self.sim().knots.lock().unwrap().get(&id).map(|k| k.pos);
        if let Some(pos) = knot {
            return Some(PluginEntity {
                id,
                kind: "minecraft:leash_knot".into(),
                pos,
                yaw: 0.0,
                pitch: 0.0,
            });
        }
        let still = self.plugin_display(id).or_else(|| self.plugin_prop(id));
        if let Some((kind, pos, yaw, pitch)) = still {
            return Some(PluginEntity {
                id,
                kind: kind.to_owned(),
                pos,
                yaw,
                pitch,
            });
        }
        None
    }
}

// --- Снимок сущности для Bukkit API (`entity nbt`/`entity nbtset`) -----------
//
// Ключи без префикса — ванильные из `addAdditionalSaveData`, `cw.*` — живые
// поля, которых в сохранении нет. Запись принимает только присланные ключи и
// меняет живое состояние: то, чего сервер не моделирует, не принимается.

/// Поле моба как тег NBT.
trait Field {
    fn tag(&self) -> Tag;
    fn read(&mut self, tag: &Tag);
}

pub(super) fn tag_num(t: &Tag) -> Option<f64> {
    crate::play::commands::snbt::number(t)
}

macro_rules! numeric_field {
    ($($ty:ty => $variant:ident as $repr:ty),* $(,)?) => {$(
        impl Field for $ty {
            fn tag(&self) -> Tag {
                Tag::$variant(*self as $repr)
            }
            fn read(&mut self, t: &Tag) {
                if let Some(v) = tag_num(t) {
                    *self = v as $ty;
                }
            }
        }
    )*};
}
numeric_field!(u8 => Int as i32, u16 => Int as i32, u32 => Int as i32, i32 => Int as i32,
    i64 => Long as i64, f32 => Float as f32, f64 => Double as f64);

impl Field for bool {
    fn tag(&self) -> Tag {
        Tag::Byte(i8::from(*self))
    }
    fn read(&mut self, t: &Tag) {
        if let Some(v) = tag_num(t) {
            *self = v != 0.0;
        }
    }
}

impl Field for String {
    fn tag(&self) -> Tag {
        Tag::String(self.clone())
    }
    fn read(&mut self, t: &Tag) {
        if let Tag::String(s) = t {
            self.clone_from(s);
        }
    }
}

/// Пустая строка — нет ссылки. `/data` и сохранение пишут UUID четырьмя
/// числами (`UUIDUtil.CODEC`).
impl Field for Option<u128> {
    fn tag(&self) -> Tag {
        Tag::String(self.map_or_else(String::new, |u| Uuid::from_u128(u).to_string()))
    }
    fn read(&mut self, t: &Tag) {
        match t {
            Tag::String(s) => *self = Uuid::parse_str(s).ok().map(|u| u.as_u128()),
            Tag::IntArray(_) => *self = nbt_uuid(Some(t)).map(|u| u.as_u128()),
            _ => {}
        }
    }
}

/// Пустой массив — нет точки.
impl Field for Option<[i32; 3]> {
    fn tag(&self) -> Tag {
        Tag::IntArray(self.map_or_else(Vec::new, |p| p.to_vec()))
    }
    fn read(&mut self, t: &Tag) {
        if let Tag::IntArray(a) = t {
            *self = <[i32; 3]>::try_from(a.as_slice()).ok();
        }
    }
}

macro_rules! mob_fields {
    ($($name:ident),* $(,)?) => {
        fn write_mob_fields(m: &crate::mobs::Mob, c: &mut Compound) {
            $(c.insert(concat!("cw.", stringify!($name)).into(), Field::tag(&m.$name));)*
        }
        fn read_mob_fields(m: &mut crate::mobs::Mob, c: &Compound) {
            $(if let Some(t) = c.get(concat!("cw.", stringify!($name))) {
                Field::read(&mut m.$name, t);
            })*
        }
    };
}
mob_fields!(
    invulnerable,
    last_damage,
    invulnerable_duration,
    absorption,
    no_physics,
    bat_resting,
    bat_target,
    polar_bear_guard,
    hive_wait,
    death_time,
    aggressive,
    target,
    no_action,
    persistent,
    on_fire,
    climbing,
    sitting,
    tamed,
    owner,
    can_pick_up_loot,
    no_ai,
    no_gravity,
    can_break_doors,
    tick_count,
    chicken_jockey,
    egg_time,
    statue,
    golem_state,
    blaze_charged,
    ghast_charging,
    shulker_attach,
    shulker_peek,
    shulker_color,
    phantom_size,
    phantom_anchor,
    phantom_spawning_entity,
    should_burn_in_day,
    endermite_life,
    hoglin_overworld_time,
    immune_to_zombification,
    player_created,
    has_pumpkin,
    piglin_cannot_hunt,
    hoglin_cannot_be_hunted,
    vindicator_johnny,
    in_water,
    eye_in_water,
    in_powder_snow,
    creaking_home,
    pose,
    armadillo_state,
    armadillo_scute_time,
    ocelot_trusting,
    fox_variant,
    fox_flags,
    goat_screaming,
    goat_left_horn,
    goat_right_horn,
    panda_main_gene,
    panda_hidden_gene,
    panda_flags,
    panda_unhappy,
    panda_sneeze,
    panda_eat,
    frog_variant,
    sniffer_state,
    strider_boost,
    strider_boost_time,
    turtle_has_egg,
    turtle_laying,
    turtle_home,
    allay_dancing,
    allay_can_duplicate,
    allay_duplication_cooldown,
    age_locked,
    camel_dash,
    horse_temper,
    horse_bred,
    horse_eating,
    horse_standing,
    horse_variant,
    horse_markings,
    horse_jump,
    horse_saddle,
    cat_variant,
    cat_sound_variant,
    cat_collar,
    cat_lying,
    cat_relaxed,
    wolf_variant,
    wolf_sound_variant,
    wolf_collar,
    parrot_variant,
    cow_variant,
    cow_sound_variant,
    pig_variant,
    pig_sound_variant,
    chicken_variant,
    chicken_sound_variant,
    more_carrot_ticks,
    mooshroom_brown,
    skeleton_trap,
    skeleton_trap_time,
    llama_strength,
    llama_variant,
    trader_despawn_delay,
    anger_time,
    anger_end,
    angry_at,
    axolotl_play_dead,
    axolotl_air,
    has_nectar,
    crops_grown,
    flower_target,
    hive_pos,
    tropical_variant,
    has_stung,
    time_since_sting,
    puff_state,
    sonic_cooldown,
    spell_cast,
    evoker_spell,
    ravager_attack_tick,
    ravager_stun_tick,
    ravager_roar_tick,
    limited_life,
    dragon_phase,
    patrolling,
    patrol_leader,
    patrol_target,
    raider_wave,
    raider_can_join,
    raider_celebrating,
    swell,
    max_swell,
    explosion_radius,
    powered,
    ignited,
    witch_drink_time,
    husk_conversion_time,
    conversion_time,
    villager_level,
    villager_xp,
    villager_kind,
    villager_profession,
    nautilus_warm,
    age,
    love,
    sheared,
    color,
    yaw,
    head_yaw,
    pitch,
    chested,
    conversion_starter,
    husk_water_time,
    guardian_beam,
    guardian_attack_time,
    guardian_target_id,
    frog_tongue_target,
    strider_suffocating,
    enderman_teleport,
    allay_liked,
    allay_note_block,
    warden_highest_anger,
    piglin_admiring,
    jump,
    zza,
    xxa,
    yya,
    raider_raid_calling,
);

fn typed(c: &Compound) -> String {
    crate::stack_nbt::typed_compound(c).to_string()
}

fn pos_tag(p: [f64; 3]) -> Tag {
    Tag::List(p.into_iter().map(Tag::Double).collect())
}

fn read_pos(t: Option<&Tag>) -> Option<[f64; 3]> {
    let Some(Tag::List(l)) = t else {
        return None;
    };
    let v: Vec<f64> = l.iter().filter_map(tag_num).collect();
    <[f64; 3]>::try_from(v).ok()
}

#[own_unit]
impl PlayPlan {
    /// Стек строкой `stack_nbt`; пустая строка — пусто.
    pub(super) fn line_tag(&self, stack: Option<Stack>) -> Tag {
        Tag::String(stack.map_or_else(String::new, |s| {
            crate::stack_nbt::to_line(s, self.item_name(s.item))
        }))
    }

    /// `None` — ключа нет; `Some(None)` — стек убрать.
    fn line_stack(&self, tag: Option<&Tag>) -> Option<Option<Stack>> {
        let Tag::String(line) = tag? else {
            return None;
        };
        Some(crate::stack_nbt::from_line(line, |n| self.item_id(n)))
    }

    /// Моб целиком: сохранение плюс живые поля и размеры.
    fn plugin_mob_nbt(&self, id: i32) -> Option<Compound> {
        let players: Vec<u128> = {
            let players = self.hub.players.lock().unwrap();
            players.keys().map(|u| u.as_u128()).collect()
        };
        let mobs = self.sim().mobs.lock().unwrap();
        let e = mobs.get(&id)?;
        let m = &e.mob;
        let mut c = super::mobs::mob_to_nbt(m, &self.survival.effects, &self.item_names);
        write_mob_fields(m, &mut c);
        let (width, height) = m.size();
        let insert = |c: &mut Compound, k: &str, t: Tag| {
            c.insert(k.into(), t);
        };
        insert(&mut c, "cw.width", Tag::Double(width));
        insert(&mut c, "cw.height", Tag::Double(height));
        insert(&mut c, "cw.eye_height", Tag::Double(m.eye_height()));
        insert(&mut c, "cw.max_health", Tag::Float(m.max_health()));
        insert(&mut c, "cw.cube_size", Tag::Int(m.cube_size));
        insert(&mut c, "cw.alive", Tag::Byte(i8::from(m.alive())));
        for kind in ["hurt", "death", "ambient"] {
            insert(
                &mut c,
                &format!("cw.sound_{kind}"),
                Tag::String(m.sound(kind)),
            );
        }
        let carried = m
            .carried_block
            .map_or_else(String::new, |s| self.state_name(s as u32).to_owned());
        insert(&mut c, "cw.carried", Tag::String(carried));
        crate::play::mobs::write_mob_extra(m, &mut c);
        insert(&mut c, "cw.volume", Tag::Float(m.volume()));
        insert(&mut c, "cw.fox_trusted0", Field::tag(&m.fox_trusted[0]));
        insert(&mut c, "cw.fox_trusted1", Field::tag(&m.fox_trusted[1]));
        insert(&mut c, "cw.no_gravity", Tag::Byte(i8::from(m.no_gravity)));
        insert(&mut c, "Air", Tag::Int(e.environment.air));
        insert(&mut c, "cw.max_air", Tag::Int(e.environment.max_air));
        insert(
            &mut c,
            "cw.freeze_locked",
            Tag::Byte(i8::from(e.environment.freeze_locked)),
        );
        insert(&mut c, "TicksFrozen", Tag::Int(e.environment.frozen as i32));
        insert(&mut c, "Fire", Tag::Int(e.environment.burning as i32));
        insert(
            &mut c,
            "Tags",
            Tag::List(e.tags.iter().cloned().map(Tag::String).collect()),
        );
        if let Some(v) = e.vehicle {
            insert(&mut c, "cw.vehicle", Tag::Int(v));
        }
        // `LivingEntity.getKiller` (`lastHurtByPlayer`).
        let killer = e.killer.map(|(u, _)| u.as_u128()).or_else(|| {
            let who = m.last_hurt_by?.0;
            players.contains(&who).then_some(who)
        });
        if killer.is_some() {
            insert(&mut c, "cw.killer", Field::tag(&killer));
        }
        if let Some(reason) = &e.spawn_reason {
            insert(&mut c, "Paper.SpawnReason", Tag::String(reason.to_string()));
        }
        Some(c)
    }

    /// Правка живого моба; клиентам уходят метаданные и снаряжение.
    fn apply_plugin_mob_nbt(&self, id: i32, patch: &Compound) -> bool {
        let changed = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&id) else {
                return false;
            };
            let changed = self.apply_mob_nbt(&mut e.mob, patch);
            let m = &mut e.mob;
            read_mob_fields(m, patch);
            crate::play::mobs::read_mob_extra(m, patch);
            for (i, key) in ["cw.fox_trusted0", "cw.fox_trusted1"].iter().enumerate() {
                if let Some(t) = patch.get(*key) {
                    m.fox_trusted[i].read(t);
                }
            }
            if let Some(size) = patch.get("cw.cube_size").and_then(tag_num)
                && m.species.is_cube()
            {
                m.set_size(size as i32, true);
            }
            if let Some(Tag::String(name)) = patch.get("cw.carried") {
                m.carried_block = self.survival.block_defaults.get(name).map(|s| *s as i32);
            }
            // Пустое имя снимает подпись (`setCustomName(null)`).
            if m.custom_name.as_deref() == Some("") {
                m.custom_name = None;
            }
            if let Some(v) = patch.get("Air").and_then(tag_num) {
                e.environment.air = v as i32;
            }
            if let Some(v) = patch.get("TicksFrozen").and_then(tag_num) {
                e.environment.frozen = v.max(0.0) as u32;
            }
            if let Some(v) = patch.get("Fire").and_then(tag_num) {
                e.environment.burning = v.max(0.0) as u32;
                e.mob.on_fire = v > 0.0;
            }
            if let Some(v) = patch.get("cw.max_air").and_then(tag_num) {
                e.environment.max_air = v as i32;
            }
            if let Some(v) = patch.get("cw.freeze_locked").and_then(tag_num) {
                e.environment.freeze_locked = v != 0.0;
            }
            // `LivingEntity.setKiller`: удар игрока «сейчас»; пустая строка — забыть.
            if let Some(Tag::String(who)) = patch.get("cw.killer") {
                let who = Uuid::parse_str(who).ok();
                e.killer = who.map(|u| (u, -1));
                e.mob.last_hurt_by = who.map(|u| (u.as_u128(), e.mob.tick_count));
            }
            changed
        };
        if !changed.is_empty() {
            self.hub.send_about(
                id,
                play::set_equipment(self.ids.set_equipment, id, &changed),
            );
        }
        self.refresh_mob_meta(id);
        // `Llama.joinCaravan` / `leaveCaravan`: ноль и меньше — выйти.
        if let Some(head) = patch.get("cw.caravan_join").and_then(tag_num) {
            let now = self
                .sim()
                .mobs
                .lock()
                .unwrap()
                .get(&id)
                .and_then(|e| e.mob.caravan_head);
            if let Some(old) = now {
                self.llama_leave_caravan(id, old);
            }
            if head > 0.0 {
                self.llama_join_caravan(id, head as i32);
            }
        }
        if let Some(pose) = patch.get("cw.pose").and_then(tag_num) {
            self.hub.send_about(
                id,
                inv::set_entity_pose(self.ids.set_entity_data, id, pose as u8),
            );
        }
        self.mark_work();
        true
    }

    /// Снимок любой сущности, кроме игрока.
    fn entity_snapshot(&self, id: i32) -> Option<Compound> {
        if let Some(c) = self.plugin_mob_nbt(id) {
            return Some(c);
        }
        let mut c = Compound::new();
        let mut put = |k: &str, t: Tag| {
            c.insert(k.into(), t);
        };
        if let Some(a) = self.sim().arrows.lock().unwrap().get(&id) {
            put("Pos", pos_tag(a.pos));
            put("Motion", pos_tag(a.vel));
            put("damage", Tag::Double(a.base_damage));
            put("crit", Tag::Byte(i8::from(a.crit)));
            put("PierceLevel", Tag::Int(a.pierce));
            put("cw.punch", Tag::Int(a.punch));
            put("life", Tag::Int(i32::from(a.life)));
            put("inGround", Tag::Byte(i8::from(a.stuck)));
            put("pickup", Tag::Byte(a.pickup()));
            put("HasBeenShot", Tag::Byte(i8::from(a.has_been_shot)));
            put("DealtDamage", Tag::Byte(i8::from(a.dealt_damage)));
            put("cw.loyalty", Tag::Int(i32::from(a.loyalty)));
            put("Fire", Tag::Int(a.fire_ticks as i32));
            put("LifeTime", Tag::Int(i32::from(a.lifetime)));
            put("ShotAtAngle", Tag::Byte(i8::from(a.angled)));
            put("cw.explosions", Tag::Int(i32::from(a.explosions)));
            put("cw.firework", Tag::Byte(i8::from(a.firework)));
            put("cw.attached", Field::tag(&a.attached.map(|u| u.as_u128())));
            put("cw.owner", Field::tag(&a.owner.map(|u| u.as_u128())));
            let item = a
                .trident_item
                .or(a.firework_item)
                .or(a.pickup_item)
                .or_else(|| self.thrown_stack(a));
            put("cw.item", self.line_tag(item));
            put("cw.weapon", self.line_tag(a.weapon));
            if let Some((power, fire)) = a.blast {
                put("cw.power", Tag::Float(power));
                put("cw.fire", Tag::Byte(i8::from(fire)));
            }
            if let Some((effect, amplifier, duration)) = a.arrow_effect {
                let mut e = survival::Effect::plain(effect, amplifier as u8, duration);
                e.particles = true;
                put("cw.effects", self.effects_tag(&[e]));
            }
        } else if let Some(t) = self.sim().tnt.lock().unwrap().get(&id) {
            put("Pos", pos_tag(t.pos));
            put("Motion", pos_tag(t.vel));
            put("fuse", Tag::Int(t.fuse));
            put("cw.power", Tag::Float(t.power));
            put("cw.fire", Tag::Byte(i8::from(t.incendiary)));
            put("cw.owner", Field::tag(&t.source));
        } else if let Some(o) = self.sim().orbs.lock().unwrap().get(&id) {
            put("Pos", pos_tag(o.pos));
            put("Value", Tag::Int(o.value));
            put("Count", Tag::Int(o.count as i32));
            put("Age", Tag::Int(o.age as i32));
        } else if let Some(cl) = self.sim().clouds.lock().unwrap().get(&id) {
            put("Pos", pos_tag(cl.pos));
            put("Age", Tag::Int(cl.age));
            put("Duration", Tag::Int(cl.duration));
            put("WaitTime", Tag::Int(cl.wait));
            put("ReapplicationDelay", Tag::Int(cl.reapply));
            put("DurationOnUse", Tag::Int(cl.duration_on_use));
            put("RadiusOnUse", Tag::Float(cl.radius_on_use));
            put("RadiusPerTick", Tag::Float(cl.radius_per_tick));
            put("Radius", Tag::Float(cl.radius));
            put("cw.effects", self.effects_tag(&cl.effects));
            put("cw.owner", Field::tag(&cl.owner));
            if let Some(particle) = &cl.particle {
                put(
                    "cw.particle",
                    Tag::ByteArray(particle.iter().map(|&b| b as i8).collect()),
                );
            }
        } else if let Some(fb) = self.sim().falling_blocks.lock().unwrap().get(&id) {
            put("Pos", pos_tag(fb.pos));
            put("Motion", pos_tag(fb.vel));
            put("Time", Tag::Int(fb.age as i32));
            put("cw.block", Tag::String(self.state_string(fb.state)));
            let flag = |b: bool| Tag::Byte(i8::from(b));
            put("DropItem", flag(fb.drop_item));
            put("CancelDrop", flag(fb.cancel_drop));
            put("HurtEntities", flag(fb.hurts));
            put("FallHurtAmount", Tag::Float(fb.hurt_per_block));
            put("FallHurtMax", Tag::Int(fb.hurt_max));
            put("Paper.AutoExpire", flag(fb.auto_expire));
        } else if let Some(d) = self.sim().dropped.lock().unwrap().get(&id) {
            put("Pos", pos_tag(d.pos));
            put("Motion", pos_tag(d.vel));
            put("Age", Tag::Int(d.age as i32));
            put("PickupDelay", Tag::Int(d.pickup_delay as i32));
            put("Health", Tag::Int(i32::from(d.health)));
            put("Fire", Tag::Int(d.fire as i32));
            put("Owner", Field::tag(&d.target));
            put("Thrower", Field::tag(&d.owner));
            put("cw.mob_pickup", Tag::Byte(i8::from(d.mob_pickup)));
            put("OnGround", Tag::Byte(i8::from(d.on_ground)));
            put("cw.item", self.line_tag(Some(d.stack)));
        } else if let Some(e) = self.sim().eyes.lock().unwrap().get(&id) {
            put("Pos", pos_tag(e.pos));
            put("cw.drop", Tag::Byte(i8::from(e.survive)));
            put("cw.life", Tag::Int(e.life as i32));
            if let Some(t) = e.target {
                put("cw.target", pos_tag(t));
            }
            put("cw.item", self.line_tag(Some(e.stack)));
        } else if let Some(b) = self.sim().fish.lock().unwrap().get(&id) {
            put("Pos", pos_tag(b.pos));
            put("cw.lured", Tag::Int(b.time_until_lured));
            put("cw.hooked_time", Tag::Int(b.time_until_hooked));
            put("cw.nibble", Tag::Int(b.nibble));
            put("cw.open_water", Tag::Byte(i8::from(b.open_water)));
            put("cw.on_ground", Tag::Byte(i8::from(b.on_ground)));
            put("cw.hooked", Tag::Int(b.hooked.unwrap_or(0)));
            put("cw.owner", Field::tag(&Some(b.owner.as_u128())));
            put(
                "cw.mode",
                Tag::Int(match b.mode {
                    fishing::Mode::Flying => 0,
                    fishing::Mode::Hooked => 1,
                    fishing::Mode::Bobbing => 2,
                }),
            );
            for (i, side) in ["min", "max"].iter().enumerate() {
                put(&format!("cw.{side}_wait"), Tag::Int(b.wait[i]));
                put(&format!("cw.{side}_lure"), Tag::Int(b.lure_time[i]));
                put(&format!("cw.{side}_angle"), Tag::Float(b.lure_angle[i]));
            }
            let flag = |v: bool| Tag::Byte(i8::from(v));
            put("cw.apply_lure", flag(b.apply_lure));
            put("cw.sky", flag(b.sky));
            put("cw.rain", flag(b.rain));
        } else if let Some(s) = self.sim().armor_stands.lock().unwrap().get(&id) {
            put("Pos", pos_tag(s.pos));
            for (k, v) in [
                ("Small", s.small),
                ("ShowArms", s.show_arms),
                ("NoBasePlate", s.no_base_plate),
                ("Marker", s.marker),
                ("Invisible", s.invisible),
            ] {
                put(k, Tag::Byte(i8::from(v)));
            }
            put("DisabledSlots", Tag::Int(s.disabled_slots));
            for (i, r) in s.pose.iter().enumerate() {
                put(
                    &format!("cw.pose{i}"),
                    Tag::List(r.iter().map(|v| Tag::Float(*v)).collect()),
                );
            }
        } else if let Some(f) = self.sim().item_frames.lock().unwrap().get(&id) {
            put("Pos", pos_tag(f.pos.map(f64::from)));
            put("Facing", Tag::Byte(f.facing as i8));
            put("ItemRotation", Tag::Byte(f.rotation as i8));
            put("ItemDropChance", Tag::Float(f.drop_chance));
            put("Invisible", Tag::Byte(i8::from(f.invisible)));
            put("Fixed", Tag::Byte(i8::from(f.fixed)));
            put("cw.item", self.line_tag(f.item));
        } else if let Some(p) = self.sim().paintings.lock().unwrap().get(&id) {
            put("Pos", pos_tag(p.pos.map(f64::from)));
            put("facing", Tag::Byte(p.facing as i8));
            put("variant", Tag::String(p.variant.name.clone()));
        } else if let Some(cart) = self.sim().minecarts.lock().unwrap().get(&id) {
            // Закрытые поля вагонетки берутся из её сохранения (вне замка).
            let pos = cart.cart.pos;
            put("Pos", pos_tag(pos));
            put("Motion", pos_tag(cart.cart.vel));
            put("cw.max_speed", Tag::Double(cart.cart.max_speed_limit));
            put("cw.damage", Tag::Float(cart.damage()));
            put("cw.on_ground", Tag::Byte(i8::from(cart.cart.on_ground)));
            if let Some(max) = cart.cart.max_speed {
                put("cw.speed", Tag::Double(max));
            }
            put(
                "cw.slow_empty",
                Tag::Byte(i8::from(cart.cart.slow_when_empty)),
            );
            put("cw.derailed", pos_tag(cart.cart.derailed));
            put("cw.flying", pos_tag(cart.cart.flying));
            if let Some(state) = cart.display {
                put("cw.display", Tag::String(self.state_string(state)));
            }
            put(
                "cw.display_offset",
                Tag::Int(cart.display_offset.unwrap_or(cart.display_offset_default())),
            );
        } else if let Some(b) = self.sim().boats.lock().unwrap().get(&id) {
            put("Pos", pos_tag(b.pos));
            put("Motion", pos_tag(b.vel));
        } else {
            let nbt = self.villager_nbt_of(id)?;
            for (k, v) in nbt {
                put(&k, v);
            }
            if let Some(v) = self.sim().villagers.lock().unwrap().get(&id) {
                put("Health", Tag::Float(v.health));
                if let Some(player) = v.trading_player {
                    put("cw.trader", Tag::String(player.to_string()));
                }
            }
        }
        // Вагонетка: всё остальное из сохранения.
        if c.contains_key("cw.max_speed") {
            let pos = c.get("Pos").cloned();
            if let Some((_, full)) = self
                .minecarts_nbt()
                .into_iter()
                .find(|(_, full)| full.get("Pos") == pos.as_ref())
            {
                for (k, v) in full {
                    c.entry(k).or_insert(v);
                }
            }
        }
        Some(c)
    }

    /// Стек брошенного предмета (`ThrowableItemProjectile.getItem`).
    fn thrown_stack(&self, a: &crate::arrows::Arrow) -> Option<Stack> {
        if !a.thrown {
            return None;
        }
        let name = match a.entity_name() {
            "minecraft:fireball" | "minecraft:small_fireball" => "minecraft:fire_charge",
            other => other,
        };
        let mut stack = Stack::new(self.item_id(name)?, 1);
        stack.extra = a.potion_extra;
        Some(stack)
    }

    /// Эффекты строками `имя уровень тики фон частицы значок`.
    fn effects_tag(&self, effects: &[survival::Effect]) -> Tag {
        Tag::List(
            effects
                .iter()
                .filter_map(|e| {
                    let (name, _) = self.survival.effects.iter().find(|(_, id)| **id == e.id)?;
                    Some(Tag::String(format!(
                        "{name} {} {} {} {} {}",
                        e.amplifier,
                        e.duration,
                        u8::from(e.ambient),
                        u8::from(e.particles),
                        u8::from(e.show_icon)
                    )))
                })
                .collect(),
        )
    }

    fn read_effects(&self, tag: Option<&Tag>) -> Option<Vec<survival::Effect>> {
        let Tag::List(list) = tag? else {
            return None;
        };
        let read = |t: &Tag| {
            let Tag::String(s) = t else {
                return None;
            };
            let f: Vec<&str> = s.split(' ').collect();
            let id = *self.survival.effects.get(*f.first()?)?;
            let mut e =
                survival::Effect::plain(id, f.get(1)?.parse().ok()?, f.get(2)?.parse().ok()?);
            e.ambient = f.get(3) == Some(&"1");
            e.particles = f.get(4) != Some(&"0");
            e.show_icon = f.get(5) != Some(&"0");
            Some(e)
        };
        Some(list.iter().filter_map(read).collect())
    }

    /// Правка любой сущности, кроме игрока.
    pub(super) fn apply_entity_snapshot(&self, id: i32, patch: &Compound) -> bool {
        if self.sim().mobs.lock().unwrap().contains_key(&id) {
            return self.apply_plugin_mob_nbt(id, patch);
        }
        let num = |k: &str| patch.get(k).and_then(tag_num);
        let flag = |k: &str| num(k).map(|v| v != 0.0);
        let stack = |k: &str| self.line_stack(patch.get(k));
        let pos = read_pos(patch.get("Pos"));
        let motion = read_pos(patch.get("Motion"));
        if let Some(a) = self.sim().arrows.lock().unwrap().get_mut(&id) {
            a.pos = pos.unwrap_or(a.pos);
            a.vel = motion.unwrap_or(a.vel);
            if let Some(v) = num("damage") {
                a.base_damage = v;
            }
            a.crit = flag("crit").unwrap_or(a.crit);
            a.pierce = num("PierceLevel").map_or(a.pierce, |v| v as i32);
            a.punch = num("cw.punch").map_or(a.punch, |v| v as i32);
            a.life = num("life").map_or(a.life, |v| v as u16);
            if let Some(v) = num("pickup") {
                a.set_pickup(v as i64);
            }
            a.has_been_shot = flag("HasBeenShot").unwrap_or(a.has_been_shot);
            a.dealt_damage = flag("DealtDamage").unwrap_or(a.dealt_damage);
            a.loyalty = num("cw.loyalty").map_or(a.loyalty, |v| v as u8);
            a.fire_ticks = num("Fire").map_or(a.fire_ticks, |v| v.max(0.0) as u32);
            a.lifetime = num("LifeTime").map_or(a.lifetime, |v| v as u16);
            a.angled = flag("ShotAtAngle").unwrap_or(a.angled);
            a.explosions = num("cw.explosions").map_or(a.explosions, |v| v as u8);
            if let Some(s) = stack("cw.item") {
                if a.trident {
                    a.trident_item = s;
                } else if a.firework {
                    a.firework_item = s;
                } else {
                    a.pickup_item = s;
                    if a.thrown {
                        a.potion_extra = s.map_or(0, |s| s.extra);
                    }
                }
            }
            if let Some(s) = stack("cw.weapon") {
                a.weapon = s;
            }
            if num("cw.power").is_some() || num("cw.fire").is_some() {
                let (power, fire) = a
                    .blast
                    .unwrap_or((1.0, a.entity_name() != "minecraft:wither_skull"));
                a.blast = Some((
                    num("cw.power").map_or(power, |v| v as f32),
                    flag("cw.fire").unwrap_or(fire),
                ));
            }
            if let Some(effects) = self.read_effects(patch.get("cw.effects")) {
                a.arrow_effect = effects
                    .first()
                    .map(|e| (e.id, i32::from(e.amplifier), e.duration));
            }
            let mut attached = a.attached.map(|u| u.as_u128());
            if let Some(t) = patch.get("cw.attached") {
                attached.read(t);
                a.attached = attached.map(Uuid::from_u128);
            }
        } else if let Some(t) = self.sim().tnt.lock().unwrap().get_mut(&id) {
            t.pos = pos.unwrap_or(t.pos);
            t.vel = motion.unwrap_or(t.vel);
            t.fuse = num("fuse").map_or(t.fuse, |v| v as i32);
            t.power = num("cw.power").map_or(t.power, |v| v as f32);
            t.incendiary = flag("cw.fire").unwrap_or(t.incendiary);
            if let Some(owner) = patch.get("cw.owner") {
                t.source.read(owner);
            }
        } else if let Some(o) = self.sim().orbs.lock().unwrap().get_mut(&id) {
            o.pos = pos.unwrap_or(o.pos);
            o.value = num("Value").map_or(o.value, |v| v as i32);
            o.count = num("Count").map_or(o.count, |v| v.max(1.0) as u32);
            o.age = num("Age").map_or(o.age, |v| v.max(0.0) as u32);
        } else if let Some(c) = self.sim().clouds.lock().unwrap().get_mut(&id) {
            c.pos = pos.unwrap_or(c.pos);
            let int = |k: &str, old: i32| num(k).map_or(old, |v| v as i32);
            c.age = int("Age", c.age);
            c.duration = int("Duration", c.duration);
            c.wait = int("WaitTime", c.wait);
            c.reapply = int("ReapplicationDelay", c.reapply);
            c.duration_on_use = int("DurationOnUse", c.duration_on_use);
            let float = |k: &str, old: f32| num(k).map_or(old, |v| v as f32);
            c.radius_on_use = float("RadiusOnUse", c.radius_on_use);
            c.radius_per_tick = float("RadiusPerTick", c.radius_per_tick);
            c.radius = float("Radius", c.radius).clamp(0.0, 32.0);
            if let Some(effects) = self.read_effects(patch.get("cw.effects")) {
                c.effects = effects;
            }
            if let Some(owner) = patch.get("cw.owner") {
                c.owner.read(owner);
            }
        } else if let Some(fb) = self.sim().falling_blocks.lock().unwrap().get_mut(&id) {
            fb.pos = pos.unwrap_or(fb.pos);
            fb.vel = motion.unwrap_or(fb.vel);
            fb.read_nbt(patch);
            if let Some(s) = patch
                .get("cw.block")
                .and_then(Tag::as_str)
                .and_then(|s| self.parse_state(s))
            {
                fb.state = s;
            }
        } else if let Some(d) = self.sim().dropped.lock().unwrap().get_mut(&id) {
            d.pos = pos.unwrap_or(d.pos);
            d.vel = motion.unwrap_or(d.vel);
            d.age = num("Age").map_or(d.age, |v| v as i64 as u32);
            d.pickup_delay = num("PickupDelay").map_or(d.pickup_delay, |v| v.max(0.0) as u32);
            d.health = num("Health").map_or(d.health, |v| v as i16);
            d.fire = num("Fire").map_or(d.fire, |v| v.max(0.0) as u32);
            if let Some(t) = patch.get("Owner") {
                d.target.read(t);
            }
            if let Some(t) = patch.get("Thrower") {
                d.owner.read(t);
            }
            d.mob_pickup = flag("cw.mob_pickup").unwrap_or(d.mob_pickup);
            if let Some(Some(s)) = stack("cw.item") {
                d.stack = s;
            }
        } else if let Some(e) = self.sim().eyes.lock().unwrap().get_mut(&id) {
            e.pos = pos.unwrap_or(e.pos);
            e.survive = flag("cw.drop").unwrap_or(e.survive);
            e.life = num("cw.life").map_or(e.life, |v| v.max(0.0) as u32);
            if let Some(t) = read_pos(patch.get("cw.target")) {
                e.target = Some(t);
            }
            if let Some(Some(s)) = stack("cw.item") {
                e.stack = s;
            }
        } else if let Some(b) = self.sim().fish.lock().unwrap().get_mut(&id) {
            b.time_until_lured = num("cw.lured").map_or(b.time_until_lured, |v| v as i32);
            b.time_until_hooked = num("cw.hooked_time").map_or(b.time_until_hooked, |v| v as i32);
            b.nibble = num("cw.nibble").map_or(b.nibble, |v| v as i32);
            if let Some(v) = num("cw.hooked") {
                b.hooked = (v != 0.0).then_some(v as i32);
            }
            for (i, side) in ["min", "max"].iter().enumerate() {
                b.wait[i] = num(&format!("cw.{side}_wait")).map_or(b.wait[i], |v| v as i32);
                b.lure_time[i] =
                    num(&format!("cw.{side}_lure")).map_or(b.lure_time[i], |v| v as i32);
                b.lure_angle[i] =
                    num(&format!("cw.{side}_angle")).map_or(b.lure_angle[i], |v| v as f32);
            }
            b.apply_lure = flag("cw.apply_lure").unwrap_or(b.apply_lure);
            b.sky = flag("cw.sky").unwrap_or(b.sky);
            b.rain = flag("cw.rain").unwrap_or(b.rain);
            if num("cw.reset").is_some() {
                b.reset_wait();
                b.time_until_hooked = 0;
            }
        } else if let Some(cart) = self.sim().minecarts.lock().unwrap().get_mut(&id) {
            cart.cart.pos = pos.unwrap_or(cart.cart.pos);
            cart.cart.vel = motion.unwrap_or(cart.cart.vel);
            cart.apply_plugin_fields(patch);
            cart.cart.max_speed_limit = num("cw.max_speed").unwrap_or(cart.cart.max_speed_limit);
            if let Some(x) = num("PushX") {
                cart.cart.push[0] = x;
            }
            if let Some(z) = num("PushZ") {
                cart.cart.push[1] = z;
            }
            if let Some(max) = num("cw.speed") {
                cart.cart.max_speed = Some(max);
            }
            cart.cart.slow_when_empty = flag("cw.slow_empty").unwrap_or(cart.cart.slow_when_empty);
            cart.cart.derailed = read_pos(patch.get("cw.derailed")).unwrap_or(cart.cart.derailed);
            cart.cart.flying = read_pos(patch.get("cw.flying")).unwrap_or(cart.cart.flying);
            if let Some(Tag::String(s)) = patch.get("cw.display") {
                cart.display = self.parse_state(s);
            }
            if let Some(v) = num("cw.display_offset") {
                cart.display_offset = Some(v as i32);
            }
        } else if let Some(b) = self.sim().boats.lock().unwrap().get_mut(&id) {
            b.pos = pos.unwrap_or(b.pos);
            b.vel = motion.unwrap_or(b.vel);
        } else if self.sim().armor_stands.lock().unwrap().contains_key(&id) {
            self.apply_armor_stand_patch(id, patch);
        } else if self.sim().item_frames.lock().unwrap().contains_key(&id) {
            self.apply_item_frame_patch(id, patch);
        } else if self.sim().villagers.lock().unwrap().contains_key(&id) {
            return self.store_villager_nbt(id, patch);
        } else {
            return false;
        }
        // Команда и имя вагонетки — тем же путём, что `/data merge`.
        self.apply_minecart_data(id, patch);
        if (patch.contains_key("cw.display") || patch.contains_key("cw.display_offset"))
            && let Some(packet) = self.minecart_display_packet(id)
        {
            self.hub.send_about(id, packet);
        }
        // `Entity.teleport`: зрители должны увидеть новое место сразу.
        if let Some(to) = pos {
            self.hub.send_about(
                id,
                play::entity_position_sync(self.ids.entity_position_sync, id, to, 0.0, 0.0, false),
            );
        }
        self.mark_work();
        true
    }

    /// Флаги, позы и замки стойки плюс пакеты всем зрителям.
    fn apply_armor_stand_patch(&self, id: i32, patch: &Compound) {
        let flag = |k: &str, old: bool| patch.get(k).and_then(tag_num).map_or(old, |v| v != 0.0);
        let (flags, invisible, pose) = {
            let mut stands = self.sim().armor_stands.lock().unwrap();
            let Some(s) = stands.get_mut(&id) else {
                return;
            };
            s.pos = read_pos(patch.get("Pos")).unwrap_or(s.pos);
            s.small = flag("Small", s.small);
            s.show_arms = flag("ShowArms", s.show_arms);
            s.no_base_plate = flag("NoBasePlate", s.no_base_plate);
            s.marker = flag("Marker", s.marker);
            s.invisible = flag("Invisible", s.invisible);
            if let Some(v) = patch.get("DisabledSlots").and_then(tag_num) {
                s.disabled_slots = v as i32;
            }
            for (i, pose) in s.pose.iter_mut().enumerate() {
                if let Some(Tag::List(l)) = patch.get(&format!("cw.pose{i}")) {
                    let v: Vec<f32> = l.iter().filter_map(tag_num).map(|v| v as f32).collect();
                    if let Ok(v) = <[f32; 3]>::try_from(v) {
                        *pose = v;
                    }
                }
            }
            // Биты `DATA_CLIENT_FLAGS`: маленькая, руки, без плиты, маркер.
            let flags = u8::from(s.small)
                | (u8::from(s.show_arms) << 2)
                | (u8::from(s.no_base_plate) << 3)
                | (u8::from(s.marker) << 4);
            (flags, s.invisible, s.pose)
        };
        let mut meta = vec![(15, play::Meta::Byte(flags))];
        meta.extend(
            pose.iter()
                .enumerate()
                .map(|(i, r)| (16 + i as u8, play::Meta::Rotations(*r))),
        );
        self.hub
            .send_about(id, play::entity_meta(self.ids.set_entity_data, id, &meta));
        self.hub.send_about(
            id,
            inv::set_entity_flags(
                self.ids.set_entity_data,
                id,
                if invisible { 0x20 } else { 0 } | self.shared_of(id).bits(),
            ),
        );
    }

    /// Предмет, поворот, видимость и замок рамки.
    fn apply_item_frame_patch(&self, id: i32, patch: &Compound) {
        let item = self.line_stack(patch.get("cw.item"));
        let packet = {
            let mut frames = self.sim().item_frames.lock().unwrap();
            let Some(f) = frames.get_mut(&id) else {
                return;
            };
            if let Some(item) = item {
                f.item = item;
            }
            if let Some(v) = patch.get("ItemRotation").and_then(tag_num) {
                f.rotation = (v as i32).rem_euclid(8);
            }
            if let Some(v) = patch.get("ItemDropChance").and_then(tag_num) {
                f.drop_chance = v as f32;
            }
            if let Some(v) = patch.get("Invisible").and_then(tag_num) {
                f.invisible = v != 0.0;
            }
            if let Some(v) = patch.get("Fixed").and_then(tag_num) {
                f.fixed = v != 0.0;
            }
            inv::item_frame_data(
                self.ids.set_entity_data,
                id,
                None,
                Some(f.item),
                Some(f.rotation),
                Some(f.invisible),
            )
        };
        self.hub.send_about(id, packet);
    }

    /// `nbt`, `nbtset`, посадка и анимации по ID.
    fn entity_api_request(&self, f: &[&str], line: &str) -> Option<String> {
        let id = f.get(1).and_then(|v| v.parse::<i32>().ok())?;
        let other = || f.get(2).and_then(|v| v.parse::<i32>().ok());
        Some(match f[0] {
            // `posture <id> [маска 0|1]`: присед, плавание и планирование в общем байте.
            "posture" => {
                if let (Some(mask), Some(on)) =
                    (f.get(2).and_then(|v| v.parse::<u8>().ok()), f.get(3))
                {
                    self.edit_shared(id, |s| {
                        s.posture = if *on == "1" {
                            s.posture | mask
                        } else {
                            s.posture & !mask
                        };
                    });
                }
                self.shared_of(id).posture.to_string()
            }
            // `hang <id> face|art <значение> <0|1>`: направление рамки или
            // картины (3D-номер) и вариант картины, `1` — без проверки места.
            "hang" => {
                let force = f.get(4) == Some(&"1");
                let done = match (*f.get(2)?, *f.get(3)?) {
                    ("face", v) => {
                        let facing = v.parse::<usize>().ok()?;
                        self.turn_item_frame(id, facing, force)
                            || self.edit_painting(id, Some(facing), None, force)
                    }
                    ("art", v) => self.edit_painting(id, None, Some(v), force),
                    _ => false,
                };
                u8::from(done).to_string()
            }
            // `food <id> <предмет>`: `Animal.isFood`.
            "food" => {
                let item = f.get(2)?;
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.get(&id)
                    .is_some_and(|e| e.mob.species.is_food(item))
                    .to_string()
            }
            // `nbt <id> [ключ]`: весь снимок или одно поле.
            "nbt" => self.entity_snapshot(id).map_or_else(String::new, |mut c| {
                let Some(key) = f.get(2) else {
                    return typed(&c);
                };
                let one = c.remove(*key).map(|v| ((*key).to_owned(), v));
                typed(&one.into_iter().collect())
            }),
            "nbtset" => {
                let body = line.splitn(3, ' ').nth(2)?;
                let patch = serde_json::from_str(body)
                    .ok()
                    .and_then(|v| crate::stack_nbt::untyped_compound(&v));
                u8::from(patch.is_some_and(|p| self.apply_entity_snapshot(id, &p))).to_string()
            }
            // `vehicle` первой строкой, пассажиры второй.
            "rel" => {
                let me = plugin_uuid(id);
                let entity = |u: Uuid| self.command_target(u).map(|t| t.entity_id);
                let mobs = self.sim().mobs.lock().unwrap();
                let saddle = mobs.get(&id).and_then(|e| e.vehicle);
                let mut riders: Vec<i32> = mobs
                    .iter()
                    .filter(|(_, e)| e.vehicle == Some(id))
                    .map(|(rider, _)| *rider)
                    .collect();
                if let Some(e) = mobs.get(&id) {
                    riders.extend(e.players().map(|r| r.1));
                }
                drop(mobs);
                let vehicle = saddle.or_else(|| self.vehicle_of(me).and_then(entity));
                for linked in self.passengers_of(me).into_iter().filter_map(entity) {
                    if !riders.contains(&linked) {
                        riders.push(linked);
                    }
                }
                let riders: Vec<String> = riders.iter().map(i32::to_string).collect();
                format!(
                    "{}\n{}",
                    vehicle.map_or_else(|| "-".into(), |v| v.to_string()),
                    riders.join(" ")
                )
            }
            // `/ride <id> mount <v>`: связь и пакет пассажиров.
            // `Entity.startRiding`/`stopRiding`: тем же путём, что `/ride`.
            "ride" => {
                let (me, them) = (plugin_uuid(id), plugin_uuid(other()?));
                u8::from(self.api_mount(me, them)).to_string()
            }
            "unride" => {
                let rider = self.command_target(plugin_uuid(id));
                u8::from(rider.is_some_and(|rider| self.stop_riding(&rider))).to_string()
            }
            // `ClientboundAnimatePacket`, `entity_event`, `hurt_animation`.
            "swing" => {
                let action = other()? as u8;
                self.hub
                    .send_about(id, play::animate(self.ids.animate, id, action));
                "1".into()
            }
            // `Mob.doHurtTarget` от плагина (`LivingEntity.attack`).
            "attack" => {
                let target = other()?;
                let player = self
                    .hub
                    .players
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|(_, p)| p.entity_id == target)
                    .map(|(&u, _)| u);
                let target = player
                    .or_else(|| self.mob_uuid(target).map(Uuid::from_u128))
                    .or_else(|| {
                        let sim = self.sim();
                        let villagers = sim.villagers.lock().unwrap();
                        villagers.get(&target).map(|v| v.uuid)
                    })?;
                let (species, uuid, pos, damage) = {
                    let sim = self.sim();
                    let mobs = sim.mobs.lock().unwrap();
                    let m = &mobs.get(&id)?.mob;
                    let base = f64::from(m.base_attack_damage());
                    let damage = m.attr("minecraft:attack_damage", base) as f32;
                    (m.species, Uuid::from_u128(m.uuid), m.pos, damage)
                };
                self.mob_strike(species, uuid, target, pos, damage);
                "1".into()
            }
            "status" => {
                let status = other()? as u8;
                self.hub
                    .send_about(id, inv::entity_event(self.ids.entity_event, id, status));
                "1".into()
            }
            "hurtanim" => {
                let yaw = f.get(2).and_then(|v| v.parse::<f32>().ok())?;
                self.hub
                    .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, yaw));
                "1".into()
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_ids_get_the_vanilla_namespace() {
        let mut c = Compound::new();
        c.insert("id".into(), Tag::String("speed".into()));
        c.insert("CustomName".into(), Tag::String("speed".into()));
        let mut item = Compound::new();
        item.insert("id".into(), Tag::String("mod:thing".into()));
        c.insert("Item".into(), Tag::Compound(item));
        full_ids(&mut c);
        assert_eq!(c.get("id"), Some(&Tag::String("minecraft:speed".into())));
        assert_eq!(c.get("CustomName"), Some(&Tag::String("speed".into())));
        let Some(Tag::Compound(item)) = c.get("Item") else {
            panic!()
        };
        assert_eq!(item.get("id"), Some(&Tag::String("mod:thing".into())));
    }

    #[test]
    fn plugin_uuid_is_stable_and_unique_by_id() {
        assert_eq!(plugin_uuid(1), plugin_uuid(1));
        assert_ne!(plugin_uuid(1), plugin_uuid(2));
        assert_eq!(
            plugin_uuid(1).to_string(),
            "00000000-0000-0000-0000-000100000000"
        );
    }
}
