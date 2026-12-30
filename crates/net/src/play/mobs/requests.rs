//! Запросы плагинов к мобам.

use super::super::commands::item_cmd::{BODY, SADDLE};
use super::*;

#[own_unit]
impl PlayPlan {
    /// Запросы плагинов к мобам:
    /// `spawn вид x y z yaw` → id; `get id` → строка состояния (пусто — моба нет);
    /// `list` → строки `id вид x y z`; `set id поле значение…` → `1`/`0`.
    /// Путь для `Pathfinder` API: тот же A*, что у ИИ, но без целей.
    pub(super) fn mob_plugin_path(
        &self,
        id: i32,
        target: [i32; 3],
        reach: i32,
    ) -> Option<crate::mobs::path::Path> {
        let (mob, difficulty) = {
            let mobs = self.sim().mobs.lock().unwrap();
            let e = mobs.get(&id)?;
            (e.mob.clone(), self.difficulty().id())
        };
        if !mob.alive() {
            return None;
        }
        self.with_world(|w| {
            let shape = |c: [i32; 3]| self.shape_at(w.block(c), c);
            let water = |c: [i32; 3]| self.water_at(w.block(c));
            let cell = |c: [i32; 3]| self.cell_at(w.block(c), c);
            let world = mb::World {
                shape: &shape,
                water: &water,
                cell: Some(&cell),
                info: None,
                surface: None,
                min_y: self.min_y(),
            };
            let feet = [
                mob.pos[0].floor() as i32,
                mob.pos[1].floor() as i32,
                mob.pos[2].floor() as i32,
            ];
            let mut walk = mb::walker(&mob, &world, difficulty, water(feet));
            if let Some(v) = mob.nav.can_open_doors {
                walk.can_open_doors = v;
            }
            if let Some(v) = mob.nav.can_pass_doors {
                walk.can_pass_doors = v;
            }
            if let Some(v) = mob.nav.can_float {
                walk.can_float = v;
            }
            mb::path::find_path(
                &world,
                &walk,
                &[target],
                16.0,
                reach.max(0),
                256,
                1.0,
                mob.nav.kind,
            )
        })
    }

    /// Предмет в слот снаряжения моба (`mobs::EQUIPMENT_SLOTS`), `false` — моба нет.
    pub(crate) fn dress_mob(&self, id: i32, index: usize, stack: Option<Stack>) -> bool {
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&id) else {
                return false;
            };
            match index {
                BODY => e.mob.body_armor = stack.map(|s| Stack { count: 1, ..s }),
                SADDLE if e.mob.species == Species::CopperGolem => e.mob.antenna = stack,
                SADDLE => {
                    e.mob.horse_saddle =
                        stack.is_some_and(|s| self.item_name(s.item) == "minecraft:saddle");
                }
                _ => e.mob.set_item(index, stack),
            }
            // Модификаторы нового снаряжения видны сразу.
            let worn = e.mob.worn();
            crate::attributes::MobAttrs::refresh(
                &mut e.mob.attrs,
                worn,
                |item| self.survival.items.get(item as usize),
                &self.survival.enchanting,
            );
        }
        let network = mb::EQUIPMENT_SLOTS
            .get(index)
            .map_or(index as u8, |slot| slot.1);
        self.hub.send_about(
            id,
            play::set_equipment(self.ids.set_equipment, id, &[(network, stack)]),
        );
        true
    }

    /// Стопки из слотов снаряжения моба (`mobs::EQUIPMENT_SLOTS`).
    pub(crate) fn mob_worn(&self, id: i32, slots: &[usize]) -> Option<Vec<Slot>> {
        let mobs = self.sim().mobs.lock().unwrap();
        let mob = &mobs.get(&id)?.mob;
        let worn = |i: usize| match i {
            BODY => mob.body_armor,
            SADDLE if mob.species == Species::CopperGolem => mob.antenna,
            SADDLE if mob.horse_saddle => {
                self.item_id("minecraft:saddle").map(|id| Stack::new(id, 1))
            }
            SADDLE => None,
            _ => mob.item(i),
        };
        Some(slots.iter().map(|&i| worn(i)).collect())
    }

    pub(in crate::play) fn mob_request(&self, line: &str) -> String {
        let f: Vec<&str> = line.split(' ').collect();
        let num = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok());
        match f.first().copied() {
            Some("spawn") => {
                let (Some(species), Some(x), Some(y), Some(z)) = (
                    f.get(1).and_then(|n| Species::from_name(n)),
                    num(2),
                    num(3),
                    num(4),
                ) else {
                    return String::new();
                };
                let yaw = num(5).unwrap_or(0.0) as f32;
                // `spawn вид x y z рыскание [причина [метка]]`: по метке Java
                // настраивает моба до `CreatureSpawnEvent` и клиентов.
                SPAWN_INIT.set(f.get(7).and_then(|v| v.parse().ok()).unwrap_or(0));
                let born = self.server_tick();
                let job = self.hooks().map_or(0, |h| h.job());
                let id =
                    self.spawn_mob_with(species, [x, y, z], yaw, false, f.get(6).copied(), |m| {
                        m.born_tick = born;
                        m.born_job = job;
                    });
                SPAWN_INIT.set(0);
                id.map_or(String::new(), |id| id.to_string())
            }
            // `travel id мир x y z рыскание тангаж`: телепорт в любой мир.
            Some("travel") => {
                let (Some(id), Some(dim), Some(x), Some(y), Some(z)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    f.get(2).and_then(|k| Dimension::from_key(k)),
                    num(3),
                    num(4),
                    num(5),
                ) else {
                    return "0".into();
                };
                let look = (num(6).unwrap_or(0.0) as f32, num(7).unwrap_or(0.0) as f32);
                u8::from(self.travel_entity(id, dim, [x, y, z], look, None)).to_string()
            }
            // `list после [minX minZ maxX maxZ]`: мобы с ID больше `после` по
            // возрастанию, кусок до 7 КБ; ящик — только стоящие в нём.
            Some("list") => {
                let after = f
                    .get(1)
                    .and_then(|v| v.parse::<i32>().ok())
                    .unwrap_or(i32::MIN);
                let near = super::entities::list_box(&f);
                let area = super::entities::list_area(&f);
                let mobs = self.sim().mobs.lock().unwrap();
                let mut ids: Vec<i32> = mobs
                    .iter()
                    .filter(|(id, e)| **id > after && e.mob.alive())
                    .filter(|(_, e)| match near {
                        Some(near) => super::entities::in_box(near, e.mob.pos, e.mob.size()),
                        None => super::entities::in_area(area, e.mob.pos),
                    })
                    .map(|(id, _)| *id)
                    .collect();
                ids.sort_unstable();
                let mut out = String::new();
                for id in ids {
                    let e = &mobs[&id];
                    let [x, y, z] = e.mob.pos;
                    let line = format!("{id} {} {x} {y} {z}\n", e.mob.species.short());
                    if out.len() + line.len() > 7000 {
                        break;
                    }
                    out.push_str(&line);
                }
                out
            }
            Some("tags") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let tags = self
                    .sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .get(&id)
                    .map_or_else(Vec::new, |e| e.tags.clone());
                serde_json::to_string(&tags).unwrap_or_else(|_| "[]".into())
            }
            Some("tag") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let Some(action) = f.get(2).copied() else {
                    return String::new();
                };
                let prefix = format!("tag {id} {action} ");
                let Some(tag) = line
                    .strip_prefix(&prefix)
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                else {
                    return String::new();
                };
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id) else {
                    return String::new();
                };
                match action {
                    "add" => {
                        if e.tags.iter().any(|t| t == tag) {
                            "0".into()
                        } else {
                            e.tags.push(tag.to_owned());
                            "1".into()
                        }
                    }
                    "remove" => {
                        let before = e.tags.len();
                        e.tags.retain(|t| t != tag);
                        if e.tags.len() == before { "0" } else { "1" }.into()
                    }
                    _ => String::new(),
                }
            }
            Some("pdc") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let prefix = format!("pdc {id}");
                let json = line.strip_prefix(&prefix).map(str::trim).unwrap_or("");
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id) else {
                    return String::new();
                };
                if json.is_empty() {
                    return e.pdc.as_ref().map_or_else(String::new, |c| {
                        crate::stack_nbt::typed_compound(c).to_string()
                    });
                }
                let Some(c) = serde_json::from_str(json)
                    .ok()
                    .and_then(|v| crate::stack_nbt::untyped_compound(&v))
                else {
                    return "0".into();
                };
                e.pdc = (!c.is_empty()).then_some(c);
                "1".into()
            }
            Some("get") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get(&id) else {
                    return String::new();
                };
                let m = &e.mob;
                let [x, y, z] = m.pos;
                // вид uuid x y z yaw pitch здоровье макс возраст стрижена цвет мёртв любовь размер\nимя
                format!(
                    "{} {} {x} {y} {z} {} {} {} {} {} {} {} {} {} {}\n{}",
                    m.species.short(),
                    Uuid::from_u128(m.uuid),
                    m.yaw,
                    m.pitch,
                    m.health,
                    m.max_health(),
                    m.age,
                    u8::from(m.sheared),
                    m.color,
                    u8::from(!m.alive()),
                    m.love,
                    m.cube_size,
                    m.custom_name.as_deref().unwrap_or("")
                )
            }
            // `fall <id> [значение]`: `Entity.fallDistance`.
            Some("fall") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id) else {
                    return String::new();
                };
                if let Some(v) = num(2) {
                    e.fall = v.max(0.0);
                }
                e.fall.to_string()
            }
            Some("tamed") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get(&id) else {
                    return String::new();
                };
                format!(
                    "{} {}",
                    u8::from(e.mob.tamed),
                    e.mob.owner.map_or_else(
                        || "-".to_owned(),
                        |owner| Uuid::from_u128(owner).to_string()
                    )
                )
            }
            Some("sitting") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.get(&id)
                    .map_or_else(String::new, |e| u8::from(e.mob.sitting).to_string())
            }
            Some("effects") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get(&id) else {
                    return String::new();
                };
                e.mob
                    .effects
                    .iter()
                    .filter_map(|fx| {
                        let name = self.effect_name(fx.id)?;
                        Some(format!(
                            "{name} {} {} {} {} {}",
                            fx.amplifier,
                            fx.duration,
                            u8::from(fx.ambient),
                            u8::from(fx.particles),
                            u8::from(fx.show_icon)
                        ))
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            Some("haseffect") => {
                let (Some(id), Some(name)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    f.get(2).copied(),
                ) else {
                    return "0".into();
                };
                let Some(&effect) = self.survival.effects.get(name) else {
                    return "0".into();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.get(&id).map_or_else(
                    || "0".into(),
                    |e| u8::from(e.mob.has_effect(effect)).to_string(),
                )
            }
            Some("addeffect") => {
                let (Some(id), Some(name)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    f.get(2).copied(),
                ) else {
                    return "0".into();
                };
                let Some(&effect) = self.survival.effects.get(name) else {
                    return "0".into();
                };
                let amplifier = f.get(3).and_then(|v| v.parse::<u8>().ok()).unwrap_or(0);
                let duration = f.get(4).and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
                if duration == 0 {
                    return "0".into();
                }
                let flag = |i: usize| f.get(i).copied() != Some("0");
                let effect = crate::survival::Effect {
                    id: effect,
                    amplifier,
                    duration,
                    ambient: flag(5),
                    particles: flag(6),
                    show_icon: flag(7),
                    age: 0,
                };
                {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let Some(e) = mobs.get_mut(&id) else {
                        return "0".into();
                    };
                    e.mob.add_effect(effect);
                }
                self.refresh_mob_effects(id);
                "1".into()
            }
            Some("removeeffect") => {
                let (Some(id), Some(name)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    f.get(2).copied(),
                ) else {
                    return "0".into();
                };
                let Some(&effect) = self.survival.effects.get(name) else {
                    return "0".into();
                };
                let removed = {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let Some(e) = mobs.get_mut(&id) else {
                        return "0".into();
                    };
                    let before = e.mob.effects.len();
                    e.mob.effects.retain(|fx| fx.id != effect);
                    e.mob.effects.len() != before
                };
                if removed {
                    self.refresh_mob_effects(id);
                }
                u8::from(removed).to_string()
            }
            Some("cleareffects") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return "0".into();
                };
                let cleared = {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let Some(e) = mobs.get_mut(&id) else {
                        return "0".into();
                    };
                    let had = !e.mob.effects.is_empty();
                    e.mob.effects.clear();
                    had
                };
                if cleared {
                    self.refresh_mob_effects(id);
                }
                u8::from(cleared).to_string()
            }
            Some("pathfind") => {
                let (Some(id), Some(x), Some(y), Some(z)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    num(2),
                    num(3),
                    num(4),
                ) else {
                    return String::new();
                };
                let reach = f.get(5).and_then(|v| v.parse::<i32>().ok()).unwrap_or(1);
                let target = [x.floor() as i32, y.floor() as i32, z.floor() as i32];
                self.mob_plugin_path(id, target, reach)
                    .map_or_else(String::new, |p| mob_path_reply(&p))
            }
            Some("path") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get(&id) else {
                    return String::new();
                };
                match &e.mob.nav.path {
                    Some(p) if !p.is_done() => mob_path_reply(p),
                    _ => String::new(),
                }
            }
            // `goals id` → `список номер флаги идёт ключ` по строке на цель;
            // `?` — у моба нет именованных целей, у `Brain`-мобов пусто.
            Some("goals") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return "?".into();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.get(&id)
                    .map_or_else(|| "?".into(), |e| mob_goal_lines(&e.mob))
            }
            // `goal id список номер 0|1`: снять или вернуть одну цель.
            Some("goal") => {
                let n = |i: usize| f.get(i).and_then(|v| v.parse::<i32>().ok());
                let (Some(id), Some(list), Some(at), Some(on)) = (n(1), n(2), n(3), n(4)) else {
                    return "0".into();
                };
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id) else {
                    return "0".into();
                };
                let selector = if list == 1 {
                    &mut e.mob.targets
                } else {
                    &mut e.mob.goals
                };
                match selector.goals.get_mut(at as usize) {
                    Some(g) => {
                        g.removed = on == 0;
                        "1".into()
                    }
                    None => "0".into(),
                }
            }
            // `rest id биты`: ванильные цели моба уступают плагину.
            Some("rest") => {
                let (Some(id), Some(bits)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    f.get(2).and_then(|v| v.parse::<u8>().ok()),
                ) else {
                    return "0".into();
                };
                match self.sim().mobs.lock().unwrap().get_mut(&id) {
                    Some(e) => {
                        e.mob.resting = bits;
                        "1".into()
                    }
                    None => "0".into(),
                }
            }
            Some("stoppath") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return "0".into();
                };
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id) else {
                    return "0".into();
                };
                e.mob.nav.stop();
                e.mob.nav.target = None;
                "1".into()
            }
            Some("pathflags") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get(&id) else {
                    return String::new();
                };
                let open = e.mob.nav.can_open_doors.unwrap_or(e.mob.can_break_doors);
                let pass = e.mob.nav.can_pass_doors.unwrap_or(true);
                let float = e
                    .mob
                    .nav
                    .can_float
                    .unwrap_or_else(|| e.mob.species.can_float());
                format!("{} {} {}", u8::from(open), u8::from(pass), u8::from(float))
            }
            Some("setpathflag") => {
                let (Some(id), Some(name), Some(on)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    f.get(2).copied(),
                    f.get(3).copied(),
                ) else {
                    return "0".into();
                };
                let on = on != "0";
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id) else {
                    return "0".into();
                };
                match name {
                    "open" => e.mob.nav.can_open_doors = Some(on),
                    "pass" => e.mob.nav.can_pass_doors = Some(on),
                    "float" => e.mob.nav.can_float = Some(on),
                    _ => return "0".into(),
                }
                "1".into()
            }
            Some("movepath") => {
                let (Some(id), Some(next), Some(reached), Some(speed)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    f.get(2).and_then(|v| v.parse::<usize>().ok()),
                    f.get(3).and_then(|v| v.parse::<u8>().ok()),
                    f.get(4).and_then(|v| v.parse::<f64>().ok()),
                ) else {
                    return "0".into();
                };
                let nums: Vec<i32> = f
                    .get(5..)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|v| v.parse().ok())
                    .collect();
                if nums.is_empty() || !nums.len().is_multiple_of(3) {
                    return "0".into();
                }
                let nodes: Vec<([i32; 3], crate::mobs::path::PathType)> = nums
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|c| ([c[0], c[1], c[2]], crate::mobs::path::PathType::Walkable))
                    .collect();
                let Some(target) = nodes.last().map(|(p, _)| *p) else {
                    return "0".into();
                };
                let path = crate::mobs::path::Path {
                    nodes,
                    next,
                    target,
                    reached: reached != 0,
                    dist_to_target: 0.0,
                };
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id) else {
                    return "0".into();
                };
                e.mob.nav.path = Some(path);
                e.mob.nav.target = Some(target);
                e.mob.nav.speed = speed;
                e.mob.nav.to_position = None;
                "1".into()
            }
            Some("equip") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let Some(slot) = f.get(2) else {
                    return String::new();
                };
                let Some(index) = mb::EQUIPMENT_SLOTS
                    .iter()
                    .position(|(name, _)| name == slot)
                else {
                    return String::new();
                };
                let network = mb::EQUIPMENT_SLOTS[index].1 as usize;
                let worn = match self.sim().mobs.lock().unwrap().get(&id) {
                    Some(e) => e.mob.item(index),
                    None => self.stand_item(id, network),
                };
                worn.map_or_else(String::new, |stack| {
                    crate::stack_nbt::to_line(stack, self.item_name(stack.item))
                })
            }
            Some("dropchance") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let Some(slot) = f.get(2) else {
                    return String::new();
                };
                let Some(index) = mb::EQUIPMENT_SLOTS
                    .iter()
                    .position(|(name, _)| name == slot)
                else {
                    return String::new();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.get(&id)
                    .map_or_else(String::new, |e| e.mob.drop_chance(index).to_string())
            }
            Some("setequip") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return "0".into();
                };
                let Some(slot) = f.get(2) else {
                    return "0".into();
                };
                let Some(index) = mb::EQUIPMENT_SLOTS
                    .iter()
                    .position(|(name, _)| name == slot)
                else {
                    return "0".into();
                };
                let line = f.get(3..).map_or_else(String::new, |rest| rest.join(" "));
                let stack = if line.trim().is_empty() {
                    None
                } else {
                    crate::stack_nbt::from_line(&line, |name| self.item_id(name))
                };
                let network = mb::EQUIPMENT_SLOTS[index].1 as usize;
                u8::from(self.dress_mob(id, index, stack) || self.dress_stand(id, network, stack))
                    .to_string()
            }
            Some("setdropchance") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return "0".into();
                };
                let Some(slot) = f.get(2) else {
                    return "0".into();
                };
                let Some(index) = mb::EQUIPMENT_SLOTS
                    .iter()
                    .position(|(name, _)| name == slot)
                else {
                    return "0".into();
                };
                let chance = num(3).unwrap_or(f64::from(mb::DEFAULT_DROP_CHANCE)) as f32;
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id) else {
                    return "0".into();
                };
                if let Some(slot) = e.mob.drop_chances.get_mut(index) {
                    *slot = chance.max(0.0);
                }
                "1".into()
            }
            Some("set") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return "0".into();
                };
                if f.get(2) == Some(&"remove") {
                    let gone = self.sim().mobs.lock().unwrap().remove(&id);
                    if let Some(entry) = &gone {
                        if let Some(ids) = self.removed_mob_passengers(id, entry)
                            && let Some(v) = entry.vehicle
                        {
                            self.hub.send_about(
                                v,
                                play::set_passengers(self.ids.set_passengers, v, &ids),
                            );
                        }
                        self.hub.remove_tracked(&[id]);
                    }
                    return if gone.is_some() { "1" } else { "0" }.into();
                }
                // `LivingEntity.damage(amount[, source])`.
                if f.get(2) == Some(&"damage") {
                    let (cause, blame) = crate::live::api_blame(&mut f.iter().skip(4).copied());
                    let from = blame
                        .by
                        .and_then(|u| self.command_target(Uuid::from_u128(u)));
                    let src = mb::Source {
                        from: from.map(|t| t.pos),
                        attacker: blame.by,
                        ..mb::Source::default()
                    }
                    .kind(cause.damage_type())
                    .via(blame.direct);
                    return u8::from(self.hurt_mob_by(id, num(3).unwrap_or(0.0) as f32, src))
                        .to_string();
                }
                let mut moved = None;
                {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let Some(e) = mobs.get_mut(&id) else {
                        return "0".into();
                    };
                    let m = &mut e.mob;
                    match f.get(2).copied() {
                        Some("health") => {
                            let h = num(3).unwrap_or(0.0) as f32;
                            let max = m.max_health();
                            m.health = h.clamp(0.0, max.max(0.0));
                            if m.health <= 0.0 && m.death_time == 0 {
                                m.death_time = 1;
                            }
                        }
                        Some("pos") => {
                            if let (Some(x), Some(y), Some(z)) = (num(3), num(4), num(5)) {
                                m.pos = [x, y, z];
                                m.vel = [0.0; 3];
                                m.yaw = num(6).unwrap_or(m.yaw as f64) as f32;
                                m.pitch = num(7).unwrap_or(m.pitch as f64) as f32;
                                m.head_yaw = m.yaw;
                                m.nav.stop();
                                e.sent = play::quantize(m.pos);
                                moved = Some((m.pos, m.yaw, m.pitch, m.on_ground));
                            }
                        }
                        Some("age") => m.age = num(3).unwrap_or(0.0) as i32,
                        Some("love") => m.love = num(3).unwrap_or(0.0) as i32,
                        Some("sheared") => m.sheared = f.get(3) == Some(&"1"),
                        Some("color") => m.color = num(3).unwrap_or(0.0) as u8 & 15,
                        // `CraftSlime.setSize`: `setSize(size, true)`.
                        Some("size") if m.species.is_cube() => {
                            m.set_size(num(3).unwrap_or(1.0) as i32, true);
                        }
                        Some("name") => {
                            let name = f[3..].join(" ");
                            m.custom_name = (!name.is_empty()).then_some(name);
                            if m.species == Species::Vindicator
                                && m.custom_name.as_deref() == Some("Johnny")
                            {
                                m.vindicator_johnny = true;
                            }
                        }
                        Some("tamed") => {
                            m.set_tame(f.get(3) == Some(&"1"));
                            if !m.tamed {
                                m.owner = None;
                            }
                        }
                        Some("sitting") => m.sitting = f.get(3) == Some(&"1"),
                        Some("owner") => match f.get(3).copied() {
                            Some("-") | None => {
                                m.owner = None;
                                m.set_tame(false);
                            }
                            Some(owner) => {
                                let Ok(owner) = Uuid::parse_str(owner) else {
                                    return "0".into();
                                };
                                m.owner = Some(owner.as_u128());
                                m.set_tame(true);
                            }
                        },
                        _ => return "0".into(),
                    }
                }
                if let Some((pos, yaw, pitch, ground)) = moved {
                    self.hub.send_about(
                        id,
                        play::entity_position_sync(
                            self.ids.entity_position_sync,
                            id,
                            pos,
                            yaw,
                            pitch,
                            ground,
                        ),
                    );
                    self.hub
                        .send(None, play::rotate_head(self.ids.rotate_head, id, yaw));
                }
                self.refresh_mob(id);
                "1".into()
            }
            _ => {
                unknown_request("mob", line);
                String::new()
            }
        }
    }
}
