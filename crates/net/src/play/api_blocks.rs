//! Запросы Bukkit API о живом состоянии блок-сущностей и мира: колокол,
//! проводник, проигрыватель, воронка, визгун, POI, структуры, бой с драконом.

use super::*;

/// Правила измерения, которые плагин меняет через `World`.
pub(super) struct ApiRules {
    /// `setAllowMonsterSpawning(false)`.
    pub(super) monsters_off: AtomicBool,
    /// `setSpawnFlags(_, false)`: без дружелюбных мобов.
    pub(super) animals_off: AtomicBool,
    void_off: AtomicBool,
    void_amount: std::sync::atomic::AtomicU32,
    void_offset: std::sync::atomic::AtomicU64,
}

impl Default for ApiRules {
    fn default() -> Self {
        ApiRules {
            monsters_off: AtomicBool::new(false),
            animals_off: AtomicBool::new(false),
            void_off: AtomicBool::new(false),
            void_amount: std::sync::atomic::AtomicU32::new(survival::VOID_DAMAGE.to_bits()),
            void_offset: std::sync::atomic::AtomicU64::new((-survival::VOID_DEPTH).to_bits()),
        }
    }
}

/// Типы блок-сущностей, у которых в ванили есть серверный тикер.
fn tickable(id: &str) -> bool {
    matches!(
        id.trim_start_matches("minecraft:"),
        "furnace"
            | "blast_furnace"
            | "smoker"
            | "hopper"
            | "brewing_stand"
            | "campfire"
            | "beacon"
            | "conduit"
            | "mob_spawner"
            | "trial_spawner"
            | "vault"
            | "beehive"
            | "bell"
            | "crafter"
            | "shulker_box"
            | "sculk_catalyst"
            | "sculk_sensor"
            | "calibrated_sculk_sensor"
            | "sculk_shrieker"
            | "creaking_heart"
            | "piston"
            | "command_block"
            | "end_gateway"
            | "daylight_detector"
            | "jukebox"
            | "test_instance_block"
            | "copper_golem_statue"
    )
}

#[chunkwake_units::own_unit]
impl ApiRules {
    /// Высота, ниже которой бьёт пустота, и урон; `None` — урон выключен.
    pub(super) fn void_damage(&self, min_y: i32) -> Option<(f64, f32)> {
        if self.void_off.load(Ordering::Relaxed) {
            return None;
        }
        Some((
            f64::from(min_y) + f64::from_bits(self.void_offset.load(Ordering::Relaxed)),
            f32::from_bits(self.void_amount.load(Ordering::Relaxed)),
        ))
    }
}

/// Занятость точки интереса против фильтра `PoiType.Occupancy`.
fn occupancy_matches(filter: &str, taken: usize, max: usize) -> bool {
    match filter {
        "HAS_SPACE" => taken < max,
        "IS_OCCUPIED" => taken > 0 && max > 0,
        _ => true,
    }
}

/// `PoiType.getMaxTickets`: у ульев, порталов, магнетита и громоотвода мест нет.
fn api_poi_tickets(kind: &str) -> usize {
    match kind {
        "minecraft:bee_nest"
        | "minecraft:beehive"
        | "minecraft:nether_portal"
        | "minecraft:lodestone"
        | "minecraft:lightning_rod" => 0,
        "minecraft:meeting" => 32,
        _ => 1,
    }
}

fn triple(f: &[&str], at: usize) -> Option<[i32; 3]> {
    let n = |i: usize| f.get(at + i).and_then(|v| v.parse::<i32>().ok());
    Some([n(0)?, n(1)?, n(2)?])
}

#[own_unit]
impl PlayPlan {
    /// `wq <операция>` сверх общих: структуры, POI, дракон, правила измерения.
    pub(super) fn api_world_more(&self, line: &str) -> String {
        let f: Vec<&str> = line.split_whitespace().collect();
        let num = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok());
        match f.first().copied().unwrap_or("") {
            // `structures <чанк x> <чанк z>`.
            "structures" => {
                let (Some(x), Some(z)) = (num(1), num(2)) else {
                    return String::new();
                };
                self.dim_state()
                    .structure_list_fn()
                    .map_or_else(String::new, |list| list(x as i32, z as i32))
            }
            // `structureat <ключ> <x> <y> <z>`: точка внутри куска структуры.
            "structureat" => {
                let (Some(name), Some(pos)) = (f.get(1), triple(&f, 2)) else {
                    return String::new();
                };
                u8::from(self.structure_start_at(name, pos).is_some()).to_string()
            }
            // `pois <x> <y> <z> <радиус> <занятость> <тип,тип|*>`.
            "pois" => {
                let (Some(origin), Some(radius), Some(filter), Some(types)) =
                    (triple(&f, 1), num(4), f.get(5), f.get(6))
                else {
                    return String::new();
                };
                self.api_pois(origin, radius as i32, filter, types)
            }
            // `monsters [0|1]`: разрешён ли спавн монстров в измерении.
            "monsters" => {
                let off = &self.dim_state().api_rules.monsters_off;
                if let Some(on) = num(1) {
                    off.store(on == 0.0, Ordering::Relaxed);
                }
                u8::from(!off.load(Ordering::Relaxed)).to_string()
            }
            // `animals [0|1]`: то же для дружелюбных.
            "animals" => {
                let off = &self.dim_state().api_rules.animals_off;
                if let Some(on) = num(1) {
                    off.store(on == 0.0, Ordering::Relaxed);
                }
                u8::from(!off.load(Ordering::Relaxed)).to_string()
            }
            // `getTickableTileEntityCount`: блок-сущности с тиком в загруженных чанках.
            "tickables" => self
                .with_world(|w| {
                    w.columns
                        .values()
                        .flat_map(|(column, _)| column.block_entities.values())
                        .filter(|be| tickable(&be.id))
                        .count()
                })
                .to_string(),
            // `count chunks|tiles|entities`: счётчики мира, игроки не в счёт.
            "count" => {
                let state = self.dim_state();
                match f.get(1).copied() {
                    Some("chunks") => state.loaded_chunk_count().to_string(),
                    Some("tiles") => self
                        .with_world(|w| {
                            w.columns
                                .values()
                                .map(|(column, _)| column.block_entities.len())
                                .sum::<usize>()
                        })
                        .to_string(),
                    _ => {
                        let mobs = self.sim().mobs.lock().unwrap();
                        let alive = mobs.values().filter(|e| e.mob.alive()).count();
                        drop(mobs);
                        (alive + self.plugin_entities().len()).to_string()
                    }
                }
            }
            // `void [on|amount|offset <значение>]`: ответ `вкл урон сдвиг`.
            "void" => {
                let rules = &self.dim_state().api_rules;
                match (f.get(1).copied(), num(2)) {
                    (Some("on"), Some(v)) => rules.void_off.store(v == 0.0, Ordering::Relaxed),
                    (Some("amount"), Some(v)) => rules
                        .void_amount
                        .store((v as f32).to_bits(), Ordering::Relaxed),
                    (Some("offset"), Some(v)) => {
                        rules.void_offset.store(v.to_bits(), Ordering::Relaxed);
                    }
                    _ => {}
                }
                format!(
                    "{} {} {}",
                    u8::from(!rules.void_off.load(Ordering::Relaxed)),
                    f32::from_bits(rules.void_amount.load(Ordering::Relaxed)),
                    f64::from_bits(rules.void_offset.load(Ordering::Relaxed)),
                )
            }
            "dragon" => self.api_dragon(&f[1..]),
            _ => String::new(),
        }
    }

    /// `PoiManager.getInRange`: квадрат радиуса, затем расстояние; ближние
    /// впереди. Строки `тип x y z`.
    fn api_pois(&self, origin: [i32; 3], radius: i32, filter: &str, types: &str) -> String {
        let limit = i64::from(radius).saturating_mul(i64::from(radius));
        let chunks = radius / 16 + 1;
        let (cx, cz) = (origin[0] >> 4, origin[2] >> 4);
        let wanted: Vec<&str> = types.split(',').collect();
        let mut found: Vec<(i64, &'static str, [i32; 3])> = Vec::new();
        {
            let map = self.dim_state().pois.lock().unwrap();
            for ((x, z), list) in map.iter() {
                if (x - cx).abs() > chunks || (z - cz).abs() > chunks {
                    continue;
                }
                for &(pos, kind) in list {
                    if types != "*" && !wanted.contains(&kind) {
                        continue;
                    }
                    let dist = (0..3)
                        .map(|i| i64::from(pos[i] - origin[i]).pow(2))
                        .sum::<i64>();
                    if dist <= limit {
                        found.push((dist, kind, pos));
                    }
                }
            }
        }
        if filter != "ANY" {
            let claims = self.dim_state().poi_claims.lock().unwrap();
            found.retain(|&(_, kind, pos)| {
                let taken = claims.get(&pos).map_or(0, Vec::len);
                occupancy_matches(filter, taken, api_poi_tickets(kind))
            });
        }
        found.sort_unstable_by_key(|&(dist, _, pos)| (dist, pos));
        found
            .iter()
            .map(|(_, kind, [x, y, z])| format!("{kind} {x} {y} {z}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// `DragonBattle` поверх состояния боя; пусто — не Край.
    fn api_dragon(&self, f: &[&str]) -> String {
        if self.active_dim() != Dimension::End {
            return String::new();
        }
        let yes = |v: bool| u8::from(v).to_string();
        match f.first().copied().unwrap_or("") {
            "exists" => "1".into(),
            "killed" => {
                if let Some(v) = f.get(1) {
                    self.dragon_fight.lock().unwrap().has_previously_killed = *v == "1";
                }
                yes(self.dragon_fight.lock().unwrap().has_previously_killed)
            }
            "portal" => self
                .api_end_portal()
                .map_or_else(String::new, |[x, y, z]| format!("{x} {y} {z}")),
            // `generate <активный>`: портала ещё нет — поставить.
            "generate" => {
                if self.api_end_portal().is_some() {
                    return "0".into();
                }
                self.spawn_exit_portal(f.get(1) == Some(&"1"));
                "1".into()
            }
            // `respawn [uuid…]`: свой список кристаллов портала не требует.
            "respawn" => {
                let list: Vec<u128> = f[1..]
                    .iter()
                    .filter_map(|u| Uuid::parse_str(u).ok())
                    .map(|u| u.as_u128())
                    .collect();
                if list.is_empty() {
                    self.try_respawn_dragon();
                    return "1".into();
                }
                yes(self.respawn_dragon(list))
            }
            "dragon" => {
                let id = self.dragon_fight.lock().unwrap().dragon;
                id.map_or_else(String::new, |u| Uuid::from_u128(u).to_string())
            }
            // Стадия возрождения; с именем — перейти к ней (`setRespawnPhase`).
            "phase" => {
                let Some(name) = f.get(1) else {
                    let stage = self.dragon_fight.lock().unwrap().stage;
                    return stage.map_or("none", end_fight::Stage::name).into();
                };
                let going = self.dragon_fight.lock().unwrap().stage.is_some();
                let next = end_fight::Stage::parse(name);
                if !going || (next.is_none() && *name != "end") {
                    return "0".into();
                }
                self.set_respawn_stage(next);
                "1".into()
            }
            "reset" => {
                self.reset_spike_crystals();
                String::new()
            }
            "gateways" => self.dragon_fight.lock().unwrap().gateways.len().to_string(),
            // `gateway [x y z]`: следующий по списку или в своей точке.
            "gateway" => {
                let at: Vec<i32> = f[1..].iter().filter_map(|v| v.parse().ok()).collect();
                match <[i32; 3]>::try_from(at) {
                    Ok(at) => self.spawn_gateway(at),
                    Err(_) => return yes(self.spawn_next_gateway()),
                }
                "1".into()
            }
            "crystals" => {
                let list: Vec<u128> = if f.get(1) == Some(&"respawn") {
                    self.dragon_fight.lock().unwrap().respawn_crystals.clone()
                } else {
                    self.spike_crystals().iter().map(|c| c.1).collect()
                };
                let list: Vec<String> = list
                    .iter()
                    .map(|&u| Uuid::from_u128(u).to_string())
                    .collect();
                list.join(" ")
            }
            _ => String::new(),
        }
    }

    /// Выходной портал боя или уже стоящий в мире.
    fn api_end_portal(&self) -> Option<[i32; 3]> {
        let known = self.dragon_fight.lock().unwrap().portal;
        known.or_else(|| self.find_exit_portal())
    }

    /// `blk <операция>` о живой блок-сущности.
    pub(super) fn api_block_state(&self, op: &str, pos: [i32; 3], arg: &str) -> Option<String> {
        let state = self.block(pos)?;
        let name = self.state_name(state);
        let yes = |v: bool| u8::from(v).to_string();
        Some(match op {
            "sedated" => yes(self.smoked_hive(pos)),
            // `spawneractive <дальность>`: `BaseSpawner.isNearPlayer` (блок и вагонетка).
            "spawneractive" => {
                let spawner = super::spawners::SpawnerState {
                    required_player_range: arg.parse().ok()?,
                    ..Default::default()
                };
                let players: Vec<[f64; 3]> = self
                    .trial_players()
                    .into_iter()
                    .filter(|&(_, _, mode)| mode != 3)
                    .map(|(_, at, _)| at)
                    .collect();
                yes(spawner.near(pos, &players))
            }
            // `trialconfig <ключ>`: настройки режима из реестра `trial_spawner`.
            "trialconfig" => self
                .survival
                .loot
                .trial_spawners
                .get(arg)
                .map_or_else(String::new, |config| (**config).to_string()),
            // `releasebees`: `emptyAllLivingFromHive` без виновника.
            "releasebees" => self.release_hive_bees(pos, state, None).to_string(),
            // `Dispenser.dispense` / `Dropper.drop`.
            "dispense" => {
                let ok = matches!(name, "minecraft:dispenser" | "minecraft:dropper");
                if ok {
                    self.dispense(pos);
                }
                yes(ok)
            }
            // `bell [ring <сторона>]`: `качается тики гудит тики`.
            "bell" => {
                if name != "minecraft:bell" {
                    return None;
                }
                match arg.split_once(' ') {
                    Some(("ring", face)) => {
                        yes(self.ring_bell(None, pos, Some(face.parse().ok()?)))
                    }
                    _ => self.bell_status(pos),
                }
            }
            // `conduit`: `активен охотится радиус` и блоки рамки.
            "conduit" => {
                if name != "minecraft:conduit" {
                    return None;
                }
                self.conduit_report(pos)
            }
            // `jukebox [start|stop|eject]`: ответ — играет ли / удалось ли.
            "jukebox" => {
                if name != "minecraft:jukebox" {
                    return None;
                }
                match arg {
                    "start" => yes(self.jukebox_start(pos)),
                    "stop" => {
                        self.jukebox_stop(pos);
                        "1".into()
                    }
                    "eject" => yes(self.jukebox_eject(pos)),
                    _ => yes(self.jukebox_playing(pos)),
                }
            }
            // `hopper [тики]`: задержка передачи.
            "hopper" => {
                if name != "minecraft:hopper" {
                    return None;
                }
                let now = self.server_ticks.load(Ordering::Relaxed);
                let mut queue = self.sim().hopper_ticks.lock().unwrap();
                if let Ok(ticks) = arg.parse::<u64>() {
                    queue.schedule(pos, now + ticks, true);
                    drop(queue);
                    self.mark_work();
                    return Some(ticks.to_string());
                }
                queue
                    .iter()
                    .find(|&(p, _)| p == pos)
                    .map_or(0, |(_, at)| at.saturating_sub(now))
                    .to_string()
            }
            // `shrieker [уровень|shriek [игрок]]`: уровень предупреждения.
            "shrieker" => {
                if name != "minecraft:sculk_shrieker" {
                    return None;
                }
                if let Some(player) = arg.strip_prefix("shriek") {
                    self.try_shriek(pos, player.trim().parse().ok());
                } else if let Ok(level) = arg.parse() {
                    self.set_shrieker_warning(pos, level);
                }
                self.shrieker_warning(pos).to_string()
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn occupancy_filters_follow_free_tickets() {
        assert!(occupancy_matches("ANY", 1, 1));
        assert!(occupancy_matches("HAS_SPACE", 0, 1));
        assert!(!occupancy_matches("HAS_SPACE", 1, 1));
        assert!(!occupancy_matches(
            "HAS_SPACE",
            0,
            api_poi_tickets("minecraft:lodestone")
        ));
        assert!(occupancy_matches("IS_OCCUPIED", 1, 32));
        assert!(!occupancy_matches("IS_OCCUPIED", 0, 32));
    }

    #[test]
    fn void_rules_default_to_vanilla_and_can_be_off() {
        let rules = ApiRules::default();
        assert_eq!(
            rules.void_damage(-64),
            Some((-64.0 - survival::VOID_DEPTH, survival::VOID_DAMAGE))
        );
        rules.void_off.store(true, Ordering::Relaxed);
        assert_eq!(rules.void_damage(-64), None);
    }
}
