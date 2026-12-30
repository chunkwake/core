//! Запросы `srv …`: граница мира, тики, достижения, рейды, карты, селекторы
//! и точка возрождения для Bukkit API.

use super::*;
use crate::live::Event;

/// `shuffleAndSplitItems`: стопки случайно делятся, пока хватает слотов.
fn split_loot(items: Vec<Stack>, free: usize, rng: &mut impl rand::Rng) -> Vec<Stack> {
    use rand::seq::SliceRandom;
    let (mut many, mut out): (Vec<Stack>, Vec<Stack>) = items
        .into_iter()
        .filter(|s| s.count > 0)
        .partition(|s| s.count > 1);
    while free > out.len() + many.len() && !many.is_empty() {
        let mut stack = many.remove(rng.gen_range(0..many.len()));
        let mut part = stack;
        part.count = rng.gen_range(1..=stack.count / 2);
        stack.count -= part.count;
        for s in [stack, part] {
            if s.count > 1 && rng.r#gen::<bool>() {
                many.push(s);
            } else {
                out.push(s);
            }
        }
    }
    out.append(&mut many);
    out.shuffle(rng);
    out
}

/// `LootTable.fill`: добыча по случайным пустым слотам.
fn fill_loot(slots: &mut [Slot], items: Vec<Stack>, rng: &mut impl rand::Rng) {
    use rand::seq::SliceRandom;
    let mut free: Vec<usize> = (0..slots.len()).filter(|&i| slots[i].is_none()).collect();
    free.shuffle(rng);
    for stack in split_loot(items, free.len(), rng) {
        let Some(i) = free.pop() else { break };
        slots[i] = Some(stack);
    }
}

#[own_unit]
impl PlayPlan {
    /// Добыча контейнера с `LootTable`: `LootGenerateEvent` и раскладка.
    /// `at` — центр блока или вагонетка (`токен`).
    pub(super) fn fill_container_loot(
        &self,
        slots: &mut [Slot],
        table: &str,
        loot: Vec<Stack>,
        at: &str,
        player: Uuid,
        seed: i64,
    ) {
        let mut items = Vec::new();
        for mut stack in loot {
            let max = self.max_stack(stack.item).max(1);
            while stack.count > max {
                items.push(Stack {
                    count: max,
                    ..stack
                });
                stack.count -= max;
            }
            items.push(stack);
        }
        if self.wants(Event::LootGenerate) {
            let reply = self.sync_player_event(Event::LootGenerate, player, || {
                self.stack_lines(format!("{table} {at}"), &items)
            });
            match reply.as_deref() {
                Some("c") => return,
                Some(r) => items = self.replaced_stacks(r).unwrap_or(items),
                None => {}
            }
        }
        if seed == 0 {
            fill_loot(slots, items, &mut rand::thread_rng());
        } else {
            use rand::SeedableRng;
            fill_loot(
                slots,
                items,
                &mut rand::rngs::StdRng::seed_from_u64(seed as u64),
            );
        }
    }

    /// `srv <что> …` из Java.
    /// `srv <операция>` сверх общих: файлы структур, датапаки, карты.
    pub(super) fn api_server_more(&self, f: &[&str], line: &str) -> Option<String> {
        let dir = || self.world_dir.as_ref();
        Some(match f.first().copied()? {
            "structurefile" => self
                .structure_file(f.get(1)?)
                .map_or_else(String::new, |p| p.display().to_string()),
            "structuredir" => {
                dir().map_or_else(String::new, |d| d.join("generated").display().to_string())
            }
            "datapacks" => commands::datapack::api_list(dir().map(|d| d.join("datapacks"))),
            // `datapack <0|1> <имя>` (имя с пробелами — остаток строки).
            "datapack" => {
                let name = line.splitn(4, ' ').nth(3)?;
                let name = name.strip_prefix("file/").unwrap_or(name);
                let dir = dir()?.join("datapacks");
                commands::datapack::api_set(&dir, name, *f.get(1)? == "1")
                    .is_ok()
                    .to_string()
            }
            // `explorer <x> <z> <значок>`: новая карта к точке; ответ — номер.
            "explorer" => {
                let (x, z) = (f.get(1)?.parse().ok()?, f.get(2)?.parse().ok()?);
                let icon = *self.survival.map_decorations.get(*f.get(3)?)?;
                let map = self.create_map(x, z, 2, true, true);
                self.add_map_target(map, icon, x, z, "+");
                map.to_string()
            }
            _ => return None,
        })
    }

    pub(super) fn api_server_request(&self, line: &str) -> String {
        let f: Vec<&str> = line.split_whitespace().collect();
        let num = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok());
        let uuid = |i: usize| {
            f.get(i)
                .and_then(|v| Uuid::parse_str(v).ok())
                .map(|u| self.core_uuid(u))
        };
        let yes = |ok: bool| if ok { "1".to_owned() } else { String::new() };
        match f.first().copied().unwrap_or("") {
            "border" => self.api_border(&f),
            // `pborder игрок x z размер цель мс блоки время`: только этому клиенту.
            "pborder" => {
                let Some(player) = uuid(1) else {
                    return String::new();
                };
                let n = |i: usize| num(i).unwrap_or(0.0);
                self.send_to(
                    player,
                    chunkwake_protocol::play::initialize_border_state(
                        self.ids.initialize_border,
                        chunkwake_protocol::play::BorderState {
                            center_x: n(2),
                            center_z: n(3),
                            old_size: n(4),
                            new_size: n(5),
                            lerp_ticks: n(6) as i64,
                            warning_blocks: n(7) as i32,
                            warning_time: n(8) as i32,
                        },
                    ),
                );
                "1".into()
            }
            // `pause [сколько секунд] [сколько плагинов против]`: стоит ли сервер.
            "pause" => {
                use std::sync::atomic::Ordering::Relaxed;
                if let Some(seconds) = num(1) {
                    self.set_pause_when_empty(seconds as i32);
                }
                if let Some(holds) = num(2) {
                    self.empty_pause.holds.store(holds as u32, Relaxed);
                }
                yes(self.empty_pause.paused())
            }
            // `tick`: частота, заморозка, оставшиеся шаги и спринт.
            "tick" => {
                let ticks = self.ticks.lock().unwrap();
                let count = num(2).unwrap_or(0.0).max(0.0);
                match f.get(1).copied() {
                    None => {
                        return format!(
                            "{} {} {} {}",
                            ticks.rate(),
                            u8::from(ticks.frozen()),
                            ticks.steps_pending(),
                            ticks.sprint_left()
                        );
                    }
                    Some("rate") => {
                        drop(ticks);
                        self.set_tick_rate(count);
                    }
                    Some("freeze") => {
                        drop(ticks);
                        self.set_tick_frozen(count > 0.0);
                    }
                    Some("step") => {
                        if !ticks.frozen() {
                            return String::new();
                        }
                        drop(ticks);
                        self.request_steps(count as u64);
                    }
                    Some("stepstop") => {
                        drop(ticks);
                        return yes(self.stop_steps());
                    }
                    Some("sprint") => {
                        drop(ticks);
                        return yes(self.start_sprint(count as u64));
                    }
                    Some("sprintstop") => {
                        drop(ticks);
                        return yes(self.finish_sprint(None).is_some());
                    }
                    Some(_) => return String::new(),
                }
                "1".into()
            }
            // `recipe игрок give|take|has|list id…`: книга рецептов.
            "recipe" => {
                let Some(player) = uuid(1) else {
                    return String::new();
                };
                let ids: Vec<String> = f.iter().skip(3).map(|v| (*v).to_owned()).collect();
                match f.get(2).copied() {
                    Some("give") => self.recipe_give(player, &ids).to_string(),
                    Some("take") => self.recipe_take(player, &ids).to_string(),
                    Some("has") => yes(ids.first().is_some_and(|id| self.recipe_known(player, id))),
                    Some("list") => self.known_recipes(player).join("\n"),
                    _ => String::new(),
                }
            }
            "advlist" => self.api_advancements(),
            // `adv игрок id [grant|revoke критерий]`.
            "adv" => {
                let (Some(player), Some(id)) = (uuid(1), f.get(2)) else {
                    return String::new();
                };
                // Ядро хранит ванильные достижения без пространства имён.
                let id = &id.strip_prefix("minecraft:").unwrap_or(id);
                let have = |c: &str| {
                    let all = self.advancement_progress.lock().unwrap();
                    all.get(&player)
                        .and_then(|p| p.get(*id))
                        .is_some_and(|p| p.contains_key(c))
                };
                match (f.get(3).copied(), f.get(4)) {
                    (Some("grant"), Some(c)) if !have(c) => {
                        self.advancement_grant(player, id, Some(c));
                        yes(have(c))
                    }
                    (Some("revoke"), Some(c)) if have(c) => {
                        self.advancement_revoke(player, id, Some(c));
                        yes(!have(c))
                    }
                    (Some(_), _) => String::new(),
                    (None, _) => {
                        let all = self.advancement_progress.lock().unwrap();
                        all.get(&player)
                            .and_then(|p| p.get(*id))
                            .map_or_else(String::new, |p| {
                                p.iter()
                                    .map(|(c, at)| format!("{c}\t{at}"))
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            })
                    }
                }
            }
            // `loottable <имя>`: есть ли таблица. Чанков не трогает: спрашивают
            // и популяторы, пока чанк ещё создаётся.
            "loottable" => {
                let known = f
                    .get(1)
                    .is_some_and(|t| self.survival.loot.table(t).is_some());
                u8::from(known).to_string()
            }
            // `map`: пустая карта с центром у точки появления (`createMap`).
            "map" => {
                let spawn = self
                    .vars
                    .world_spawn(self.active_dim().key())
                    .unwrap_or(self.spawn);
                self.create_map(spawn[0] as i32, spawn[2] as i32, 3, false, false)
                    .to_string()
            }
            // `raids [id omen|waves значение]`.
            "raids" => {
                let mut raids = self.raids.lock().unwrap();
                if let (Some(id), Some(what), Some(v)) = (num(1), f.get(2), num(3)) {
                    if let Some(raid) = raids.iter_mut().find(|r| f64::from(r.id) == id) {
                        match *what {
                            "omen" => raid.omen_level = v as i32,
                            _ => raid.num_groups = v as i32,
                        }
                    }
                    return String::new();
                }
                let dim = self.active_dim();
                let lines: Vec<String> = raids
                    .iter()
                    .filter(|r| r.dim == dim)
                    .map(raids::Raid::line)
                    .collect();
                lines.join("\n")
            }
            // `respawn игрок [- | x y z yaw pitch принудительно]`.
            "respawn" => {
                let Some(player) = uuid(1) else {
                    return String::new();
                };
                if f.get(2) == Some(&"-") {
                    self.plugin_spawn(player, None);
                } else if let (Some(x), Some(y), Some(z)) = (num(2), num(3), num(4)) {
                    self.plugin_spawn(
                        player,
                        Some(SpawnPoint {
                            dim: self.active_dim(),
                            pos: [x, y, z].map(|v| v.floor() as i32),
                            angle: [num(5).unwrap_or(0.0) as f32, num(6).unwrap_or(0.0) as f32],
                            forced: num(7).is_some_and(|v| v != 0.0),
                        }),
                    );
                }
                let point = self.spawn_points.lock().unwrap().get(&player).copied();
                // Игрок не в сети возрождается по своему сохранению.
                point.flatten().map_or_else(String::new, |p| {
                    let [x, y, z] = p.pos;
                    format!("{} {x} {y} {z} {} {}", p.dim.key(), p.angle[0], p.angle[1])
                })
            }
            // `listing max N` и `listing motd JSON`: список серверов и предел входа.
            "listing" => {
                let rest = line.splitn(3, ' ').nth(2).unwrap_or("");
                let mut listing = self.listing.lock().unwrap();
                match f.get(1).copied() {
                    Some("max") => listing.0 = rest.parse().ok(),
                    Some("motd") => listing.1 = serde_json::from_str(rest).ok(),
                    _ => return String::new(),
                }
                "1".into()
            }
            "spawnrule" => self.spawn_rule_request(&f[1..]),
            // `UnsafeValues.nextEntityId`: номер для сущности из пакетов плагина.
            "nextid" => self
                .next_entity_id
                .fetch_add(1, Ordering::Relaxed)
                .to_string(),
            "gamemode" => {
                if let Some(mode) = num(1) {
                    self.set_default_game_mode(mode as u8);
                }
                String::new()
            }
            // `enchant предмет уровни сокровища`: `EnchantmentHelper.selectEnchantment`.
            "enchant" => {
                let e = &self.survival.enchanting;
                let (Some(item), Some(levels)) = (f.get(1), num(2)) else {
                    return String::new();
                };
                let all: Vec<usize> = (0..e.defs.len()).collect();
                let only: Vec<usize> = match f.get(3).and_then(|a| a.strip_prefix('=')) {
                    Some(names) => all
                        .iter()
                        .copied()
                        .filter(|&id| names.split(',').any(|n| n == self.enchant_name(id as i32)))
                        .collect(),
                    None => Vec::new(),
                };
                let source = match f.get(3) {
                    Some(&"1") => &all,
                    Some(a) if a.starts_with('=') => &only,
                    _ => &e.table,
                };
                let mut rng = crate::enchanting::JavaRandom::new(rand::random());
                let picked = crate::enchanting::enchant_from_source(
                    e,
                    source,
                    item,
                    levels as i32,
                    &mut rng,
                );
                let lines: Vec<String> = picked
                    .iter()
                    .map(|&(id, level)| format!("{} {level}", self.enchant_name(id)))
                    .collect();
                lines.join("\n")
            }
            // `death игрок [x y z | -]`: место последней смерти.
            "death" => {
                let Some(player) = uuid(1) else {
                    return String::new();
                };
                let mut deaths = self.last_deaths.lock().unwrap();
                if f.get(2) == Some(&"-") {
                    deaths.remove(&player);
                } else if let (Some(x), Some(y), Some(z)) = (num(2), num(3), num(4)) {
                    let at = [x, y, z].map(|v| v.floor() as i32);
                    deaths.insert(player, (self.active_dim().key().to_owned(), at));
                }
                deaths
                    .get(&player)
                    .map_or_else(String::new, |(dim, [x, y, z])| format!("{dim} {x} {y} {z}"))
            }
            // `select игрок|- x y z yaw pitch селектор`: UUID целей или `!`.
            "select" => {
                let n = |i: usize| num(i).unwrap_or(0.0);
                let who = uuid(1);
                let source = who.map_or_else(commands::dispatch::Source::console, |u| {
                    commands::dispatch::Source::player(u, "", 4)
                });
                let ctx = commands::Context::at(self, [n(2), n(3), n(4)], n(5) as f32, n(6) as f32);
                let token = line.splitn(8, ' ').nth(7).unwrap_or("");
                match ctx.select_any(&source, token, true) {
                    Ok(list) => list
                        .iter()
                        .map(|t| t.uuid.to_string())
                        .collect::<Vec<_>>()
                        .join("\n"),
                    Err(_) => "!".into(),
                }
            }
            _ => match self.api_server_more(&f, line) {
                Some(reply) => reply,
                None => {
                    unknown_request("srv", line);
                    String::new()
                }
            },
        }
    }

    /// `ServerPlayer.setRespawnPosition(.., PLUGIN)`.
    fn plugin_spawn(&self, player: Uuid, point: Option<SpawnPoint>) {
        let point = match point {
            None => None,
            Some(mut p) => {
                let Some((pos, yaw, forced, _)) =
                    self.set_spawn_event(player, "PLUGIN", p.pos, p.angle[0], p.forced, false)
                else {
                    return;
                };
                p.pos = pos;
                p.angle[0] = yaw;
                p.forced = forced;
                Some(p)
            }
        };
        self.spawn_points.lock().unwrap().insert(player, point);
    }

    /// `border [поле значение…]`: центр, диаметр, урон, буфер, время и дистанция.
    fn api_border(&self, f: &[&str]) -> String {
        let (dim, now) = (self.active_dimension(), self.border_now());
        let v = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok());
        if let (Some(what), Some(value)) = (f.get(1), v(2)) {
            match *what {
                "size" => {
                    let before = self.vars.border_at(dim, now).size_at(now);
                    let ticks = v(3).unwrap_or(0.0) as i64;
                    use commands::state::BorderResize as R;
                    let Some((value, ticks)) = self.border_bounds_event(dim, before, value, ticks)
                    else {
                        return "1".into();
                    };
                    match self.vars.resize_border(dim, value, ticks, now, false) {
                        R::Immediate(size) => self.broadcast_border_size(size),
                        R::Grow { size, ticks } | R::Shrink { size, ticks } => {
                            self.broadcast_border_lerp(before, size, ticks);
                        }
                        _ => return String::new(),
                    }
                }
                "center" => {
                    let z = v(3).unwrap_or(0.0);
                    let Some((value, z)) = self.border_center_event(dim, value, z) else {
                        return "1".into();
                    };
                    if !self.vars.set_border_center(dim, value, z) {
                        return String::new();
                    }
                    self.broadcast_border_center(value, z);
                }
                "damage" => {
                    self.vars.set_border_damage(dim, Some(value as f32), None);
                }
                "buffer" => {
                    self.vars.set_border_damage(dim, None, Some(value as f32));
                }
                "time" => {
                    let ticks = value as i32;
                    if self.vars.set_border_warning(dim, None, Some(ticks)) {
                        self.broadcast_border_warning(None, Some(ticks));
                    }
                }
                "blocks" => {
                    let blocks = value as i32;
                    if self.vars.set_border_warning(dim, Some(blocks), None) {
                        self.broadcast_border_warning(Some(blocks), None);
                    }
                }
                _ => {}
            }
            return "1".into();
        }
        let b = self.vars.border_at(dim, now);
        format!(
            "{} {} {} {} {} {} {}",
            b.center_x,
            b.center_z,
            b.size_at(now),
            b.damage,
            b.buffer,
            b.warning_time,
            b.warning_blocks
        )
    }

    /// Все достижения JSON-списком (Java читает его один раз).
    fn api_advancements(&self) -> String {
        let list: Vec<serde_json::Value> = self
            .survival
            .advancements
            .iter()
            .map(|a| {
                let display = a.display.as_ref().map(|d| {
                    serde_json::json!({
                        "title": d.title,
                        "description": d.description,
                        "icon": d.icon,
                        "frame": d.frame,
                        "background": d.background,
                        "toast": d.show_toast,
                        "announce": d.announce,
                        "hidden": d.hidden,
                        "x": a.x,
                        "y": a.y,
                    })
                });
                serde_json::json!({
                    "id": a.id,
                    "parent": a.parent,
                    "criteria": a.criteria.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
                    "requirements": a.requirements,
                    "display": display,
                })
            })
            .collect();
        serde_json::Value::Array(list).to_string()
    }

    /// `EntityPortalEnterEvent`; `true` — отменено.
    pub(super) fn portal_enter_cancelled(&self, token: &str, block: &str, at: [i32; 3]) -> bool {
        self.wants(Event::EntityPortalEnter)
            && self.world_cancelled(Event::EntityPortalEnter, || {
                let kind = match block {
                    "minecraft:nether_portal" => "NETHER",
                    "minecraft:end_portal" => "ENDER",
                    _ => "END_GATEWAY",
                };
                format!("{token} {kind} {} {} {}", at[0], at[1], at[2])
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    #[test]
    fn loot_is_split_and_scattered_without_loss() {
        for seed in 0..200 {
            let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
            let mut slots: Vec<Slot> = vec![None; 27];
            slots[5] = Some(Stack::new(9, 1));
            let items = vec![Stack::new(1, 30), Stack::new(2, 1), Stack::new(3, 7)];
            fill_loot(&mut slots, items, &mut rng);
            let sum = |item: i32| -> i32 {
                slots
                    .iter()
                    .flatten()
                    .filter(|s| s.item == item)
                    .map(|s| s.count)
                    .sum()
            };
            assert_eq!((sum(1), sum(2), sum(3), sum(9)), (30, 1, 7, 1));
            assert_eq!(slots[5].map(|s| s.item), Some(9), "занятый слот не трогаем");
        }
    }

    #[test]
    fn full_container_drops_extra_loot() {
        let mut slots: Vec<Slot> = vec![Some(Stack::new(9, 1)); 3];
        slots[1] = None;
        fill_loot(
            &mut slots,
            vec![Stack::new(1, 1), Stack::new(2, 1)],
            &mut rand::thread_rng(),
        );
        assert!(slots.iter().all(Option::is_some));
    }
}
