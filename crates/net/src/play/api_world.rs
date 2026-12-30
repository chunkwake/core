//! Запросы плагинов, которым нужны только данные мира и реестров.

use super::{PlayPlan, unknown_request};
use crate::survival;
use chunkwake_protocol::inventory::{self as inv, Stack};
use chunkwake_protocol::play;
use chunkwake_units::own_unit;
use std::sync::atomic::Ordering;
use uuid::Uuid;

#[own_unit]
impl PlayPlan {
    /// `коробки коллизии\nсвойства\nзвуки`; пусто — нет такого состояния.
    /// Коробки — `x0 y0 z0 x1 y1 z1` через `|`, свойства — строка
    /// `reports/block_traits.csv` (пусто на старом кэше).
    pub(super) fn block_info(&self, spec: &str) -> String {
        let Some(state) = self.parse_state(spec) else {
            return String::new();
        };
        let boxes = self
            .collision_boxes(state)
            .iter()
            .map(|b| b.map(|v| v.to_string()).join(" "))
            .collect::<Vec<_>>()
            .join("|");
        let physics = self.survival.physics.as_deref();
        let traits = physics
            .and_then(|p| p.traits.get(state as usize))
            .map_or("", |line| *line);
        let sound = traits
            .split(';')
            .nth(5)
            .and_then(|i| i.parse::<usize>().ok())
            .and_then(|i| physics?.sounds.get(i))
            .map_or("", String::as_str);
        format!("{boxes}\n{traits}\n{sound}")
    }
}

#[own_unit]
impl PlayPlan {
    /// `ent <uuid> <операция>`: то о сущности, чего нет в снимке игрока.
    pub(super) fn api_entity_request(&self, line: &str) -> String {
        let mut it = line.splitn(3, ' ');
        let Some(uuid) = it.next().and_then(|s| Uuid::parse_str(s).ok()) else {
            return String::new();
        };
        let uuid = self.core_uuid(uuid);
        let op = it.next().unwrap_or("");
        let arg = it.next().unwrap_or("");
        match op {
            // Имя, свечение, невесомость… и PDC любой сущности.
            "shared" | "pdc" => {
                let Some(id) = self.command_target(uuid).map(|t| t.entity_id) else {
                    return String::new();
                };
                if op == "pdc" {
                    self.object_pdc(id, arg)
                } else {
                    self.shared_request(id, arg)
                }
            }
            "locale" | "brand" => self
                .hub
                .players
                .lock()
                .unwrap()
                .get(&uuid)
                .map_or_else(String::new, |p| {
                    if op == "locale" { &p.locale } else { &p.brand }.clone()
                }),
            "ping" => self
                .pings
                .lock()
                .unwrap()
                .get(&uuid)
                .map_or_else(|| "0".into(), |ms| (*ms as i32).to_string()),
            // `LivingEntity.getKiller`: удар игрока не старше 100 тиков.
            "killer" => {
                let last = self.live.lock().unwrap().get(&uuid).and_then(|l| {
                    l.last_hurt_by
                        .map(|by| (Uuid::from_u128(by), l.last_hurt_by_at))
                });
                let now = self.game_time.load(Ordering::Relaxed);
                last.filter(|&(by, at)| {
                    now - at <= 100 && self.hub.players.lock().unwrap().contains_key(&by)
                })
                .map_or_else(String::new, |(by, _)| by.to_string())
            }
            "waypoint" => self.plugin_waypoint(uuid, arg),
            // `sleep x y z force`: `HumanEntity.sleep`; без `force` — проверки кровати.
            "sleep" => {
                let f: Vec<i32> = arg.split(' ').filter_map(|v| v.parse().ok()).collect();
                let [x, y, z, force] = f[..] else {
                    return "0".into();
                };
                let Some((head, foot)) = self.bed_pair([x, y, z]) else {
                    return "0".into();
                };
                let day = self.day_time().rem_euclid(24_000);
                let weather = self.weather();
                let night = (12_541..23_458).contains(&day) || (weather.rain && weather.thunder);
                let near = self.player_at(uuid).is_some_and(|(feet, _, _)| {
                    super::sleep::bed_in_range(feet, head) || super::sleep::bed_in_range(feet, foot)
                });
                let allowed =
                    force != 0 || (near && night && !self.monster_prevents_rest(uuid, head));
                u8::from(allowed && self.sleep_player(uuid, head)).to_string()
            }
            // `LivingEntity.setKiller`: удар игрока «сейчас»; `-` — забыть.
            "setkiller" => {
                let by = Uuid::parse_str(arg).ok().map(|u| self.core_uuid(u));
                if let Some(l) = self.live.lock().unwrap().get_mut(&uuid) {
                    l.last_hurt_by = by.map(|u| u.as_u128());
                    l.last_hurt_by_at = self.game_time.load(Ordering::Relaxed);
                }
                String::new()
            }
            // `affectsspawning [0|1]`: `Player.getAffectsSpawning`.
            "affectsspawning" => {
                if !arg.is_empty() {
                    self.edit_prefs(uuid, |p| p.no_spawn = arg == "0");
                }
                u8::from(!self.prefs(uuid).no_spawn).to_string()
            }
            // `credits [0|1]`: `Player.hasSeenWinScreen`.
            "credits" => {
                let mut seen = self.seen_credits.lock().unwrap();
                match arg {
                    "1" => {
                        seen.insert(uuid);
                    }
                    "0" => {
                        seen.remove(&uuid);
                    }
                    _ => {}
                }
                u8::from(seen.contains(&uuid)).to_string()
            }
            // Транспорт (первая строка) и пассажиры (остальные) токенами событий.
            "links" => {
                let token = |u: Uuid| {
                    self.command_target(u)
                        .map_or_else(|| "-".into(), |t| self.event_entity(t.entity_id))
                };
                let mut out = self.vehicle_of(uuid).map_or_else(|| "-".into(), token);
                for p in self.passengers_of(uuid) {
                    out.push('\n');
                    out += &token(p);
                }
                out
            }
            "mount" => {
                let Ok(vehicle) = Uuid::parse_str(arg) else {
                    return "0".into();
                };
                let vehicle = self.core_uuid(vehicle);
                u8::from(self.api_mount(uuid, vehicle)).to_string()
            }
            "dismount" => {
                let rider = self.command_target(uuid);
                u8::from(rider.is_some_and(|rider| self.stop_riding(&rider))).to_string()
            }
            // `cd <группа>`: сколько тиков ещё идёт перезарядка.
            "cd" => {
                let now = self.game_time.load(Ordering::Relaxed);
                let left = self
                    .item_use_cooldown
                    .lock()
                    .unwrap()
                    .get(&uuid)
                    .and_then(|groups| groups.get(arg))
                    .map_or(0, |until| (until - now).max(0));
                left.to_string()
            }
            // `setcd <группа> <тики>`: как `Player.setCooldown`.
            "setcd" => {
                let Some((group, ticks)) = arg
                    .split_once(' ')
                    .and_then(|(g, t)| Some((g, t.parse::<i32>().ok()?.max(0))))
                else {
                    return String::new();
                };
                let now = self.game_time.load(Ordering::Relaxed);
                self.item_use_cooldown
                    .lock()
                    .unwrap()
                    .entry(uuid)
                    .or_default()
                    .insert(group.to_owned(), now.saturating_add(i64::from(ticks)));
                self.send_to(uuid, play::cooldown(self.ids.cooldown, group, ticks));
                String::new()
            }
            // Пакеты «только этому игроку»: картинка у клиента, мир не меняется.
            "gameevent" => {
                if let Some((event, param)) = arg.split_once(' ')
                    && let (Ok(event), Ok(param)) = (event.parse::<u8>(), param.parse::<f32>())
                {
                    self.send_to(uuid, play::game_event(self.ids.game_event, event, param));
                }
                String::new()
            }
            "xp" => {
                let f: Vec<&str> = arg.split(' ').collect();
                if let [progress, level, total] = f[..]
                    && let (Ok(progress), Ok(level), Ok(total)) =
                        (progress.parse(), level.parse(), total.parse())
                {
                    let id = self.ids.set_experience;
                    self.send_to(
                        uuid,
                        chunkwake_protocol::inventory::set_experience(id, progress, level, total),
                    );
                }
                String::new()
            }
            "healthfx" => {
                let f: Vec<&str> = arg.split(' ').collect();
                if let [health, food, saturation] = f[..]
                    && let (Ok(health), Ok(food), Ok(saturation)) =
                        (health.parse(), food.parse(), saturation.parse())
                {
                    let id = self.ids.set_health;
                    self.send_to(
                        uuid,
                        chunkwake_protocol::inventory::set_health(id, health, food, saturation),
                    );
                }
                String::new()
            }
            "stopsounds" => {
                self.send_to(uuid, play::stop_sound(self.ids.stop_sound, None, None));
                String::new()
            }
            "hurtself" => {
                if let (Ok(yaw), Some(entity)) = (arg.parse::<f32>(), self.api_entity_id(uuid)) {
                    self.send_to(
                        uuid,
                        play::hurt_animation(self.ids.hurt_animation, entity, yaw),
                    );
                }
                String::new()
            }
            "compass" => {
                let v: Vec<i32> = arg.split(' ').filter_map(|v| v.parse().ok()).collect();
                if let [x, y, z] = v[..] {
                    self.send_to(
                        uuid,
                        play::set_default_spawn_position(
                            self.ids.set_default_spawn_position,
                            self.active_dim().key(),
                            [x, y, z],
                            0.0,
                            0.0,
                        ),
                    );
                }
                String::new()
            }
            // `stat <вид> <значение>` и `setstat <вид> <значение> <число>`.
            "stat" => {
                let Some((kind, value)) = arg.split_once(' ') else {
                    return String::new();
                };
                self.stats
                    .lock()
                    .unwrap()
                    .get(&uuid)
                    .and_then(|s| s.get(&(kind.to_owned(), value.to_owned())))
                    .copied()
                    .unwrap_or(0)
                    .to_string()
            }
            "setstat" => {
                let f: Vec<&str> = arg.split(' ').collect();
                if let [kind, value, count] = f[..]
                    && let Ok(count) = count.parse::<i32>()
                    && self.stat_id(kind, value).is_some()
                {
                    self.stats
                        .lock()
                        .unwrap()
                        .entry(uuid)
                        .or_default()
                        .insert((kind.to_owned(), value.to_owned()), count.max(0));
                }
                String::new()
            }
            "tags" => self
                .command_target(uuid)
                .map_or_else(String::new, |t| t.tags.join("\n")),
            "addtag" | "deltag" => {
                let Some(target) = self.command_target(uuid) else {
                    return "0".into();
                };
                u8::from(if op == "addtag" {
                    self.add_tag(&target, arg)
                } else {
                    self.remove_tag(&target, arg)
                })
                .to_string()
            }
            // Взмах руки: `swing 0|1` (основная/вторая), видят все, и сам игрок.
            // Полоса босса у одного игрока: операции `ClientboundBossEventPacket`.
            "boss" => {
                if let Some(packet) = self.boss_packet(arg) {
                    self.send_to(uuid, packet);
                }
                String::new()
            }
            // `LocalPlayer.openItemGui`: книга на миг в руке, чтобы клиент открыл её.
            "openbook" => {
                let item_id = |name: &str| self.item_id(name);
                if let Some(book) = crate::stack_nbt::from_line(arg, item_id) {
                    self.show_book(uuid, book);
                }
                String::new()
            }
            // `portalcd [тики]`: `Entity.getPortalCooldown`.
            "portalcd" => {
                let now = self.game_time.load(Ordering::Relaxed) as u64;
                let mut cooldowns = self.portal_cooldown.lock().unwrap();
                if let Ok(ticks) = arg.parse::<u64>() {
                    cooldowns.insert(uuid, now + ticks);
                }
                let left = cooldowns.get(&uuid).map_or(0, |at| at.saturating_sub(now));
                left.to_string()
            }
            // Настройки клиента: рука, части скина, обзор, фильтр текста.
            "client" => {
                let players = self.hub.players.lock().unwrap();
                players.get(&uuid).map_or_else(String::new, |p| {
                    format!(
                        "{} {} {} {}",
                        p.model[0],
                        p.model[1],
                        p.view_distance,
                        u8::from(p.text_filtering)
                    )
                })
            }
            // `status <код>`: событие сущности всем, кто её видит, и ей самой.
            "status" => {
                if let (Some(t), Ok(code)) = (self.command_target(uuid), arg.parse::<u8>()) {
                    let packet = inv::entity_event(self.ids.entity_event, t.entity_id, code);
                    self.send_to(uuid, packet.clone());
                    self.hub.send_about(t.entity_id, packet);
                }
                String::new()
            }
            // То же только этому игроку: `showstatus <сущность> <код>`.
            "showstatus" => {
                if let Some((id, code)) = arg.split_once(' ')
                    && let (Ok(id), Ok(code)) = (id.parse(), code.parse::<u8>())
                {
                    self.send_to(uuid, inv::entity_event(self.ids.entity_event, id, code));
                }
                String::new()
            }
            "showhurt" => {
                if let Ok(id) = arg.parse() {
                    self.send_to(uuid, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
                }
                String::new()
            }
            // `take <предмет> <сколько>`: `LivingEntity.take`.
            "take" => {
                let mut f = arg.split(' ').filter_map(|v| v.parse::<i32>().ok());
                if let (Some(t), Some(item), Some(count)) =
                    (self.command_target(uuid), f.next(), f.next())
                {
                    let packet = chunkwake_protocol::inventory::take_item_entity(
                        self.ids.take_item_entity,
                        item,
                        t.entity_id,
                        count,
                    );
                    self.send_to(uuid, packet.clone());
                    self.hub.send_about(t.entity_id, packet);
                }
                String::new()
            }
            "wake" => {
                self.wake_player(uuid);
                String::new()
            }
            "swing" => {
                let Some(target) = self.command_target(uuid) else {
                    return "0".into();
                };
                self.swing(target.entity_id, i32::from(arg == "1"), 0, 6);
                "1".into()
            }
            "hurtanim" => {
                let (Some(target), Ok(yaw)) = (self.command_target(uuid), arg.parse::<f32>())
                else {
                    return "0".into();
                };
                self.broadcast_packet(chunkwake_protocol::play::hurt_animation(
                    self.ids.hurt_animation,
                    target.entity_id,
                    yaw,
                ));
                "1".into()
            }
            _ => {
                unknown_request("ent", line);
                String::new()
            }
        }
    }

    /// `Entity.addPassenger`: без петель и двойной посадки.
    pub(super) fn api_mount(&self, rider: Uuid, vehicle: Uuid) -> bool {
        let (Some(rider), Some(vehicle)) =
            (self.command_target(rider), self.command_target(vehicle))
        else {
            return false;
        };
        self.vehicle_target(&rider).is_none()
            && !self.carries(rider.uuid, vehicle.uuid)
            && self.start_riding(&rider, &vehicle)
    }
}

#[own_unit]
impl PlayPlan {
    /// `blk <операция> x y z …`: запросы `Block`, которым нужна симуляция.
    pub(super) fn api_block_request(&self, line: &str) -> String {
        let mut it = line.splitn(5, ' ');
        let op = it.next().unwrap_or("");
        let mut coord = || it.next().and_then(|v| v.parse::<i32>().ok());
        let (Some(x), Some(y), Some(z)) = (coord(), coord(), coord()) else {
            return String::new();
        };
        let pos = [x, y, z];
        let arg = it.next().unwrap_or("");
        // У `refresh` координаты чанка, а не блока.
        if op != "refresh" {
            self.load_for_plugin(x >> 4, z >> 4);
        }
        match op {
            // `Block.tick`/`randomTick`/`fluidTick`: разовый тик по просьбе плагина.
            "tick" => {
                let now = self.game_time.load(Ordering::Relaxed) as u64;
                match (arg, self.block(pos)) {
                    ("random", Some(state)) => self.random_tick_block(pos, state),
                    ("fluid", _) => self.schedule_fluid(pos, now),
                    _ => self.scheduled_tick(pos, now),
                }
                String::new()
            }
            // `canplace <состояние>`: `BlockState.canSurvive`.
            "canplace" => {
                let Some(state) = self.parse_state(arg) else {
                    return "0".into();
                };
                let pl = &self.survival.placement;
                let at = |q: [i32; 3]| self.block(q).unwrap_or(0);
                let ok = !pl.support.picky(state) || pl.support.holds(pl, state, pos, &at);
                u8::from(ok).to_string()
            }
            // `tree <фича> [сид]`: `World.generateTree`; `treelist` — то же без
            // записи, состояния списком (`BlockStateListPopulator`).
            "tree" | "treelist" => {
                let (name, seed) = arg.split_once(' ').unwrap_or((arg, ""));
                let seed = seed.parse().unwrap_or_else(|_| rand::random());
                super::commands::place_cmd::grow_feature(self, name, pos, seed, op == "tree")
                    .unwrap_or_else(|| "0".into())
            }
            // `refresh` чанка `x z` (y не нужен): кадр заново всем, кто его видит.
            "refresh" => {
                let chunk = (x, z);
                let state = self.dim_state();
                state.chunk_frames.lock().unwrap().remove(&chunk);
                self.hub.send_ready(self.chunk_frame(x, z));
                "1".into()
            }
            // `loot <таблица> <зерно>`: `LootTable.populateLoot`; `?` — таблицы нет.
            "loot" => {
                let (table, seed) = arg.split_once(' ').unwrap_or((arg, "0"));
                if self.survival.loot.table(table).is_none() {
                    return "?".into();
                }
                let loot = self.table_loot(table, Some(pos), None, seed.parse().unwrap_or(0));
                self.stack_lines(String::new(), &loot)
            }
            // `emit <событие>`: `World.sendGameEvent`.
            "emit" => {
                self.emit_game_event(pos.map(|c| f64::from(c) + 0.5), arg);
                String::new()
            }
            // `speed <uuid>`: доля ломки за тик (`Block.getBreakSpeed`).
            "speed" => {
                let live = Uuid::parse_str(arg)
                    .ok()
                    .and_then(|u| Some((u, self.live.lock().unwrap().get(&u)?.clone())));
                let (Some((player, l)), Some(state)) = (live, self.block(pos)) else {
                    return "0".into();
                };
                let mut vitals = survival::Vitals::default();
                vitals.effects = l.effects.clone();
                let hand = survival::HOTBAR + l.selected;
                self.destroy_progress(player, state, &l.slots, hand, &vitals)
                    .to_string()
            }
            // Температура с высотной поправкой и осадки (`Block.getTemperature`).
            "climate" => {
                let biome = self.with_world(|w| w.biome_at(pos));
                let weather = biome
                    .and_then(|b| self.survival.weather_biomes.get(b as usize))
                    .copied()
                    .unwrap_or_default();
                let sea = self.login.spawn.sea_level;
                format!(
                    "{} {} {}",
                    weather.temperature_at(pos, sea),
                    match weather.precipitation_at(pos, sea) {
                        crate::weather::Precipitation::None => "NONE",
                        crate::weather::Precipitation::Rain => "RAIN",
                        crate::weather::Precipitation::Snow => "SNOW",
                    },
                    weather.downfall
                )
            }
            "redstone" => self.api_redstone(pos),
            // `Block.setBiome`: клетка 4×4×4 (`LevelChunk.setBiome`), клиентам
            // Paper её не шлёт: они увидят биом со следующей отправкой чанка.
            "setbiome" => {
                let id = self.survival.biome_names.iter().position(|n| {
                    let n: &str = n.as_ref();
                    n == arg
                });
                let from = pos.map(|v| v & !3);
                let to = from.map(|v| v + 3);
                u8::from(id.is_some_and(|id| self.write_biomes(from, to, id as u32, None).is_ok()))
                    .to_string()
            }
            "bonemeal" => u8::from(self.bonemeal_at(pos)).to_string(),
            // `<предмет>`: скорость инструмента и выпадет ли дроп.
            "tool" => {
                let Some(state) = self.block(pos) else {
                    return String::new();
                };
                let stack = crate::stack_nbt::from_line(arg, |n| self.item_id(n));
                let speed = self
                    .tool(stack)
                    .map_or(1.0, |t| t.speed(self.state_name(state)));
                format!("{speed} {}", u8::from(self.drops_with(state, stack)))
            }
            _ => match self.api_block_state(op, pos, arg) {
                Some(reply) => reply,
                None => {
                    unknown_request("blk", line);
                    String::new()
                }
            },
        }
    }

    /// Строки: прямой сигнал и `hasNeighborSignal`; затем по шести сторонам
    /// (порядок `Direction`): сигнал блока в эту сторону, сигнал соседа,
    /// сила провода соседа (-1 — не провод).
    fn api_redstone(&self, pos: [i32; 3]) -> String {
        let at = |p: [i32; 3]| self.block(p).unwrap_or(0);
        let world = crate::redstone::World {
            pl: &self.survival.placement,
            at: &at,
            output: &|p| self.redstone_output(p),
            analog: &|p, d| self.analog_at(p, d),
            frame: &|q, d| self.item_frame_signal(q, d),
        };
        let direct = (0..6)
            .map(|d| world.strong(crate::redstone::step(pos, d), d, true))
            .max()
            .unwrap_or(0);
        let mut out = format!("{direct} {}", u8::from(world.powered(pos)));
        for d in 0..6 {
            let next = crate::redstone::step(pos, d);
            let state = at(next);
            let wire = if self.state_name(state) == "minecraft:redstone_wire" {
                self.survival
                    .placement
                    .prop(state, "power")
                    .and_then(|v| v.parse::<i32>().ok())
                    .unwrap_or(0)
            } else {
                -1
            };
            out += &format!(
                "\n{} {} {wire}",
                world.signal(pos, d, true),
                world.signal(next, d, true)
            );
        }
        out
    }
}

#[own_unit]
impl PlayPlan {
    /// `World.isChunkLoaded`: колонка в памяти (`edited`), в наборе
    /// симуляции или уже закодирована в кадр.
    pub(super) fn api_chunk_loaded(&self, at: (i32, i32)) -> bool {
        let state = self.dim_state();
        let edited = state.edited.read().unwrap().contains_key(&at);
        edited
            || state.simulated.lock().unwrap().contains(&at)
            || state.block_ticking.lock().unwrap().contains(&at)
            || state.chunk_frames.lock().unwrap().contains_key(&at)
    }

    /// `Chunk.getLoadLevel`: тикают сущности, тикают блоки, просто загружен.
    fn api_load_level(&self, at: (i32, i32)) -> &'static str {
        if self.simulated_set().contains(&at) {
            "ENTITY_TICKING"
        } else if self.block_ticking_set().contains(&at) {
            "TICKING"
        } else if self.api_chunk_loaded(at) {
            "BORDER"
        } else {
            "UNLOADED"
        }
    }

    /// `wq <операция> …`: запросы `World`.
    pub(super) fn api_world_query(&self, line: &str) -> String {
        let f: Vec<&str> = line.split_whitespace().collect();
        let int = |i: usize| f.get(i).and_then(|v| v.parse::<i32>().ok());
        let long = |i: usize| f.get(i).and_then(|v| v.parse::<i64>().ok());
        match f.first().copied().unwrap_or("") {
            // `height`: низ и высота мира (`dimension_type` может быть из датапака).
            "height" => format!("{} {}", self.min_y(), self.template().height()),
            // `top <x> <z> <HeightMap>`: Y верхнего подходящего блока
            // (`CraftWorld.getHighestBlockYAt`); пустой столбец — `min_y - 1`.
            "top" => {
                let (Some(x), Some(z)) = (int(1), int(2)) else {
                    return String::new();
                };
                let kind = f.get(3).copied().unwrap_or("MOTION_BLOCKING");
                self.load_for_plugin(x >> 4, z >> 4);
                let top =
                    self.with_world(|w| w.top_matching(x, z, |s| self.heightmap_counts(kind, s)));
                (top - 1).to_string()
            }
            // `distance <обзор> <симуляция>`: -1 — оставить, 0 — из настроек;
            // ответ — действующие (`World.setViewDistance`).
            "distance" => {
                let own = &self.dim_state().distances;
                for (i, slot) in own.iter().enumerate() {
                    if let Some(v) = int(i + 1).filter(|v| *v >= 0) {
                        slot.store(v, Ordering::Relaxed);
                    }
                }
                let [view, simulation] = self.world_distances(self.active_dim());
                format!("{view} {simulation}")
            }
            "level" => match (int(1), int(2)) {
                (Some(x), Some(z)) => self.api_load_level((x, z)).to_string(),
                _ => String::new(),
            },
            // Чанк есть на диске (`World.isChunkGenerated`).
            "generated" => {
                let (Some(x), Some(z)) = (int(1), int(2)) else {
                    return String::new();
                };
                let there = if self.has_terrain() {
                    self.load_chunk(x, z, false)
                } else {
                    self.ensure_saved(x, z);
                    self.dim_state()
                        .edited
                        .read()
                        .unwrap()
                        .contains_key(&(x, z))
                };
                u8::from(there).to_string()
            }
            // Дождь, гроза и оставшиеся тики: ясно, дождь, гроза.
            "weather" => {
                let w = self.weather();
                format!(
                    "{} {} {} {} {}",
                    u8::from(w.rain),
                    u8::from(w.thunder),
                    w.clear_ticks,
                    w.rain_ticks,
                    w.thunder_ticks
                )
            }
            "setweather" => {
                let (Some(rain), Some(thunder), Some(clear), Some(rain_ticks), Some(thunder_ticks)) =
                    (int(1), int(2), long(3), long(4), long(5))
                else {
                    return String::new();
                };
                let mut w = self.weather();
                w.rain = rain != 0;
                w.thunder = thunder != 0;
                w.clear_ticks = clear;
                w.rain_ticks = rain_ticks;
                w.thunder_ticks = thunder_ticks;
                w.ticks = 0;
                self.set_weather(w);
                String::new()
            }
            "forced" => {
                let mut list: Vec<(i32, i32)> =
                    self.sim().forced.lock().unwrap().iter().copied().collect();
                list.sort_unstable();
                list.iter()
                    .map(|(x, z)| format!("{x} {z}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            // `biome|structure <id> <x> <y> <z>`: как `/locate`.
            // `dims <тип>`: ширина и высота.
            "dims" => f
                .get(1)
                .and_then(|name| crate::mobs::type_size(name))
                .map_or_else(String::new, |(w, h)| format!("{w} {h}")),
            // Живые размеры мобов (детёныши, слизни): `id ширина высота`;
            // ящик `boxes x0 y0 z0 x1 y1 z1` — только пересекающие его.
            "boxes" => {
                let at = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok());
                let near = [1, 2, 3, 4, 5, 6].map(|i| at(i).unwrap_or(f64::NAN));
                let any = near.iter().any(|v| v.is_nan());
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.iter()
                    .filter(|(_, e)| any || super::entities::in_box(near, e.mob.pos, e.mob.size()))
                    .map(|(id, e)| {
                        let (w, h) = e.mob.size();
                        format!("{id} {w} {h}")
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            op @ ("biome" | "structure") => {
                let (Some(name), Some(x), Some(y), Some(z)) = (f.get(1), int(2), int(3), int(4))
                else {
                    return String::new();
                };
                let found = if op == "biome" {
                    self.locate_biome(name, [x, y, z])
                } else {
                    self.locate_structure(name, [x, y, z])
                };
                found.map_or_else(String::new, |[x, y, z]| format!("{x} {y} {z}"))
            }
            _ => self.api_world_more(line),
        }
    }

    /// `LevelReader.getHeight` для кода генерации в живом мире: Y над верхним
    /// блоком столбца, который считает карта `kind`. Пусто — низ мира.
    pub(super) fn height_by(
        &self,
        kind: chunkwake_worldgen::feature::Heightmap,
        (min_y, height): (i32, i32),
        state: impl Fn(i32) -> u32,
    ) -> i32 {
        use chunkwake_worldgen::feature::Heightmap;
        let kind = match kind {
            Heightmap::WorldSurface | Heightmap::WorldSurfaceWg => "WORLD_SURFACE",
            Heightmap::OceanFloor | Heightmap::OceanFloorWg => "OCEAN_FLOOR",
            Heightmap::MotionBlocking => "MOTION_BLOCKING",
            Heightmap::MotionBlockingNoLeaves => "MOTION_BLOCKING_NO_LEAVES",
        };
        (min_y..min_y + height)
            .rev()
            .find(|&y| self.heightmap_counts(kind, state(y)))
            .map_or(min_y, |y| y + 1)
    }

    /// Условия ванильных `Heightmap.Types`.
    pub(super) fn heightmap_counts(&self, kind: &str, state: u32) -> bool {
        match kind {
            "WORLD_SURFACE" | "WORLD_SURFACE_WG" => {
                !chunkwake_world::has_flag(state, chunkwake_world::flags::AIR)
            }
            "OCEAN_FLOOR" | "OCEAN_FLOOR_WG" => {
                chunkwake_world::has_flag(state, chunkwake_world::flags::SOLID)
            }
            "MOTION_BLOCKING_NO_LEAVES" => {
                self.blocks_precipitation(state) && !self.state_name(state).ends_with("_leaves")
            }
            _ => self.blocks_precipitation(state),
        }
    }
}

#[own_unit]
impl PlayPlan {
    /// Сетевой id игрока в сети.
    fn api_entity_id(&self, uuid: Uuid) -> Option<i32> {
        self.hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| p.entity_id)
    }
}

#[own_unit]
impl PlayPlan {
    /// `<uuid полосы> add <доля> <цвет> <деление> <флаги> <имя>` и правки по одной.
    fn boss_packet(&self, line: &str) -> Option<Vec<u8>> {
        let mut it = line.splitn(3, ' ');
        let bar = Uuid::parse_str(it.next()?).ok()?;
        let id = self.ids.boss_event;
        let op = it.next()?;
        let arg = it.next().unwrap_or("");
        let numbers: Vec<i32> = arg.split(' ').filter_map(|v| v.parse().ok()).collect();
        Some(match op {
            "add" => {
                let mut f = arg.splitn(5, ' ');
                let progress = f.next()?.parse().ok()?;
                let color = f.next()?.parse().ok()?;
                let overlay = f.next()?.parse().ok()?;
                let flags = f.next()?.parse().ok()?;
                let name = serde_json::from_str(f.next()?).ok()?;
                play::boss_event_add(id, bar, &name, progress, color, overlay, flags)
            }
            "remove" => play::boss_event_remove(id, bar),
            "progress" => play::boss_event_progress(id, bar, arg.parse().ok()?),
            "name" => play::boss_event_name(id, bar, &serde_json::from_str(arg).ok()?),
            "style" => play::boss_event_style(id, bar, *numbers.first()?, *numbers.get(1)?),
            "flags" => play::boss_event_flags(id, bar, *numbers.first()? as u8),
            _ => return None,
        })
    }

    /// `CraftPlayer.sendBookOpen`: предмет в руке подменяется только у клиента.
    fn show_book(&self, uuid: Uuid, book: Stack) {
        let Some((slot, held)) = self.live.lock().unwrap().get(&uuid).map(|l| {
            let slot = survival::HOTBAR + l.selected;
            (l.selected, l.slots[slot])
        }) else {
            return;
        };
        let set = self.ids.set_player_inventory;
        for packet in [
            inv::set_player_inventory(set, slot as i32, Some(book)),
            play::open_book(self.ids.open_book, 0),
            inv::set_player_inventory(set, slot as i32, held),
        ] {
            self.send_to(uuid, packet);
        }
    }
}
