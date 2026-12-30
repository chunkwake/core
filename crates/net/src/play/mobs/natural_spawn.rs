//! Естественное появление.

use super::*;

/// `creature` у равнин — для плоского мира без климата.
pub(super) const PLAINS_CREATURES: [(Species, u32, u32); 4] = [
    (Species::Sheep, 12, 4),
    (Species::Pig, 10, 4),
    (Species::Chicken, 10, 4),
    (Species::Cow, 8, 4),
];

/// `creature_world_gen_spawn_probability` по умолчанию.
pub(super) const CREATURE_GEN_CHANCE: f32 = 0.1;

/// Освещение для спавна монстров в этом тике и измерении.
#[derive(Clone, Copy)]
pub(super) struct SpawnLight {
    pub(super) darken: i32,
    pub(super) thundering: bool,
    pub(super) rules: mb::MonsterLight,
    /// Точка спавна мира: ближе 24 блоков к ней никто не появляется.
    pub(super) world_spawn: Option<[f64; 3]>,
}

/// Точка попытки в чанке и что в ней: биом и состояние блока.
#[derive(Clone, Copy)]
struct SpawnStart {
    pos: [i32; 3],
    biome: Option<usize>,
    state: Option<u32>,
}

/// Готовые к выбору списки спавна: категория → биом → записи.
pub(in crate::play) struct SpawnTables {
    biomes: [Vec<Vec<mb::SpawnEntry>>; mb::Category::ALL.len()],
    /// Есть ли структура со своими мобами этой категории.
    structures: [bool; mb::Category::ALL.len()],
}

#[own_unit]
impl PlayPlan {
    /// Затемнение неба сейчас (`Level.skyDarken`): по таймлайну дня и погоде. В Аду и Краю времени суток нет — «светло снаружи» там не
    /// бывает, поэтому 11, как ночью.
    pub(crate) fn sky_darken_now(&self, dim: Dimension, rain: bool, thunder: bool) -> i32 {
        if dim.environment() != DynamicEnvironment::Normal {
            return 11;
        }
        let day = self.day_time().rem_euclid(24000) as f32;
        mb::sky_darken(day, f32::from(u8::from(rain)), f32::from(u8::from(thunder)))
    }

    /// `Monster.isDarkEnoughToSpawn` в клетке.
    pub(in crate::play) fn dark_for_monsters(&self, pos: [i32; 3]) -> bool {
        let weather = self.weather();
        let darken = self.sky_darken_now(self.active_dim(), weather.rain, weather.thunder);
        self.with_world(|w| {
            mb::dark_enough(
                w.sky_light_at(pos).unwrap_or(0),
                w.block_light_at(pos).unwrap_or(0),
                darken,
                weather.thunder,
                mb::MonsterLight::OVERWORLD,
                &mut || rand::random::<f64>(),
            )
        })
    }

    /// Лимиты и периоды спавна мира: свои, затем сервера, затем ванильные.
    /// `None` — только серверные (`Bukkit.getSpawnLimit`).
    pub(super) fn spawn_rules(
        &self,
        dim: Option<Dimension>,
    ) -> [mb::SpawnRule; mb::Category::ALL.len()] {
        let set = self.spawn_rules.lock().unwrap();
        let mut out = [mb::SpawnRule::vanilla(mb::Category::Monster); mb::Category::ALL.len()];
        for cat in mb::Category::ALL {
            let (mut limit, mut period) = (None, None);
            for key in [dim, None] {
                if let Some(&(l, p)) = set.get(&(key, cat as usize)) {
                    limit = limit.or(l);
                    period = period.or(p);
                }
            }
            let vanilla = mb::SpawnRule::vanilla(cat);
            out[cat as usize] = mb::SpawnRule {
                limit: limit.unwrap_or(vanilla.limit),
                period: period.unwrap_or(vanilla.period),
            };
        }
        out
    }

    /// `srv spawnrule мир|* категория [limit|period значение]` → `лимит период`;
    /// отрицательное значение снимает своё.
    pub(in crate::play) fn spawn_rule_request(&self, f: &[&str]) -> String {
        let (Some(&world), Some(cat)) =
            (f.first(), f.get(1).and_then(|k| mb::Category::from_key(k)))
        else {
            return String::new();
        };
        let dim = Dimension::from_key(world);
        if let (Some(&field), Some(value)) =
            (f.get(2), f.get(3).and_then(|v| v.parse::<i64>().ok()))
        {
            let mut set = self.spawn_rules.lock().unwrap();
            let own = set.entry((dim, cat as usize)).or_default();
            if field == "limit" {
                own.0 = u32::try_from(value).ok();
            } else {
                own.1 = (value >= 0).then_some(value);
            }
        }
        let rule = self.spawn_rules(dim)[cat as usize];
        format!("{} {}", rule.limit, rule.period)
    }

    /// Естественный спавн по тику (`NaturalSpawner.spawnForChunk`): чанки
    /// симуляции в 128 блоках от игрока, лимит категории `max × чанки / 289`
    /// по мобам, которые могут исчезнуть. Монстры — каждый тик (не в мирной
    /// сложности и при `spawn_monsters`), существа — раз в 400 тиков; всё при
    /// `spawn_mobs`. Мир читается под одним замком, мобы появляются после.
    /// `PlayerNaturallySpawnCreaturesEvent`: кто из игроков участвует в
    /// спавне и квадрат его радиуса (радиус события в чанках, по умолчанию 8).
    fn spawn_reach(&self, dim: Dimension) -> Vec<([f64; 3], f64)> {
        let asked: Vec<(Uuid, [f64; 3])> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.collects && p.dimension == dim)
            .map(|p| (p.entry.uuid, p.pos))
            .collect();
        asked
            .into_iter()
            .filter_map(|(uuid, pos)| {
                let reply =
                    self.sync_player_event(Event::PlayerNaturallySpawn, uuid, || "8".to_owned());
                let radius = match reply.as_deref() {
                    Some("c") => return None,
                    Some(r) => r.parse::<i32>().unwrap_or(8),
                    None => 8,
                };
                let blocks = f64::from(radius.clamp(0, 32) * 16);
                Some((pos, blocks * blocks))
            })
            .collect()
    }

    pub(in crate::play) fn tick_natural_spawn(&self) {
        use rand::Rng;
        use rand::seq::SliceRandom;
        if !self.rule_flag("spawn_mobs") {
            return;
        }
        let now = self.game_time.load(Ordering::Relaxed);
        let monsters = self.difficulty() != Difficulty::Peaceful
            && self.rule_flag("spawn_monsters")
            && !self
                .dim_state()
                .api_rules
                .monsters_off
                .load(std::sync::atomic::Ordering::Relaxed);
        let dim = self.active_dim();
        let rules = self.spawn_rules(Some(dim));
        let players: Vec<[f64; 3]> = {
            let players = self.hub.players.lock().unwrap();
            players
                .values()
                .filter(|p| p.collects && p.dimension == dim && !self.prefs(p.entry.uuid).no_spawn)
                .map(|p| p.pos)
                .collect()
        };
        if players.is_empty() {
            return;
        }
        let simulated = self.simulated_set();
        let near = mb::DESPAWN_DISTANCE * mb::DESPAWN_DISTANCE;
        // Кому какие чанки достаются: без слушателей — всем 128 блоков.
        let reach: Option<Vec<([f64; 3], f64)>> = self
            .wants(Event::PlayerNaturallySpawn)
            .then(|| self.spawn_reach(dim));
        let mut chunks: Vec<(i32, i32)> = simulated
            .iter()
            .copied()
            .filter(|&(cx, cz)| {
                let (x, z) = (f64::from(cx * 16 + 8), f64::from(cz * 16 + 8));
                match &reach {
                    None => players
                        .iter()
                        .any(|p| (p[0] - x).powi(2) + (p[2] - z).powi(2) < near),
                    Some(reach) => reach
                        .iter()
                        .any(|(p, far)| (p[0] - x).powi(2) + (p[2] - z).powi(2) < *far),
                }
            })
            .collect();
        if chunks.is_empty() {
            return;
        }
        let slot = |c: mb::Category| c as usize;
        let mut counts = [0usize; mb::Category::ALL.len()];
        // `NaturalSpawner.createState`: не считаются `isPersistenceRequired`
        // и `requiresCustomPersistence` (наездник, поводок, рейд, эндермен с блоком).
        // `getAllEntities` видит все загруженные чанки, а не только круг
        // симуляции: иначе ушедший дальше игрок собирал новых мобов без конца.
        let mut living: Vec<(Species, [i32; 3])> = Vec::new();
        let mobs = self.sim().mobs.lock().unwrap();
        let world = self.dim_state().edited.read().unwrap();
        for e in mobs.values() {
            let m = &e.mob;
            let chunk = (
                (m.pos[0].floor() as i32) >> 4,
                (m.pos[2].floor() as i32) >> 4,
            );
            if !simulated.contains(&chunk) && !world.contains_key(&chunk) {
                continue;
            }
            let ctx = mb::DespawnCtx {
                passenger: e.vehicle.is_some(),
                in_raid: m.raider_raid_id.is_some(),
            };
            if m.alive()
                && !m.persistent
                && !m.species.is_misc()
                && !mb::requires_custom_persistence(m, ctx)
            {
                counts[slot(m.species.category())] += 1;
                living.push((m.species, m.pos.map(|c| c.floor() as i32)));
            }
        }
        drop(world);
        drop(mobs);
        let weather = self.weather();
        let light = SpawnLight {
            darken: self.sky_darken_now(dim, weather.rain, weather.thunder),
            thundering: weather.thunder,
            rules: if dim.environment() == DynamicEnvironment::Nether {
                mb::MonsterLight::NETHER
            } else {
                mb::MonsterLight::OVERWORLD
            },
            world_spawn: if dim.environment() == DynamicEnvironment::Normal {
                self.vars.world_spawn(dim.key())
            } else {
                None
            },
        };
        let player_chunks: Vec<(i32, i32)> = players
            .iter()
            .map(|p| ((p[0].floor() as i32) >> 4, (p[2].floor() as i32) >> 4))
            .collect();
        let cap_chunks = mb::spawn_cap_chunks(&player_chunks);
        let mut rng = rand::thread_rng();
        chunks.shuffle(&mut rng);
        let mut plan: Vec<(Species, [i32; 3], bool)> = Vec::new();
        // `LocalMobCapCalculator` и `PotentialCalculator` живут один цикл спавна.
        let mut local_counts = vec![[0u32; mb::Category::ALL.len()]; players.len()];
        for &(species, at) in &living {
            for i in mb::players_near_chunk(&players, (at[0] >> 4, at[2] >> 4)) {
                local_counts[i][slot(species.category())] += 1;
            }
        }
        let mut potential = mb::SpawnPotential::default();
        // `NaturalSpawner.getFilteredSpawningCategories`: период и лимит
        // категории задают `bukkit.yml` и плагины.
        let mut cats: Vec<(mb::Category, u32, usize)> = mb::Category::ALL
            .into_iter()
            .map(|cat| (cat, rules[slot(cat)]))
            .filter(|&(cat, rule)| {
                (if cat == mb::Category::Monster {
                    monsters
                } else {
                    !self
                        .dim_state()
                        .api_rules
                        .animals_off
                        .load(std::sync::atomic::Ordering::Relaxed)
                }) && rule.limit != 0
                    && rule.period > 0
                    && now.rem_euclid(rule.period) == 0
            })
            .map(|(cat, rule)| (cat, rule.limit, mb::mob_cap(rule.limit, cap_chunks)))
            .collect();
        self.with_world(|w| {
            // Живые мобы тоже заряжают биом (`MobSpawnSettings.getMobSpawnCost`).
            for &(species, at) in &living {
                let charge = w
                    .biome_at(at)
                    .and_then(|b| self.category_spawns(species.category()).get(b as usize))
                    .and_then(|b| b.costs.iter().find(|c| c.0 == species.name()));
                if let Some(&(_, _, charge)) = charge {
                    potential.add(at, charge);
                }
            }
            /// Чанков, чьи точки готовятся за раз.
            const BATCH: usize = 64;
            let mut starts: Vec<Option<SpawnStart>> = Vec::new();
            let mut wanted: Vec<mb::Category> = Vec::new();
            // Как в ванили (`spawnForChunk`): чанки снаружи, категории внутри.
            for (n, &chunk) in chunks.iter().enumerate() {
                cats.retain(|&(cat, _, cap)| counts[slot(cat)] < cap);
                if cats.is_empty() {
                    break;
                }
                if n % BATCH == 0 {
                    wanted.clear();
                    wanted.extend(cats.iter().map(|c| c.0));
                    let batch = &chunks[n..chunks.len().min(n + BATCH)];
                    self.spawn_starts(w, batch, &wanted, &mut starts);
                }
                let near = mb::players_near_chunk(&players, chunk);
                for &(cat, limit, _) in &cats {
                    // `SpawnState.canSpawnForCategoryLocal`: достаточно одного
                    // nearby-игрока, у которого категория ещё не на лимите.
                    if !near.iter().any(|&i| local_counts[i][slot(cat)] < limit) {
                        continue;
                    }
                    let at = wanted.iter().position(|&c| c == cat);
                    let Some(start) = at.and_then(|i| starts[n % BATCH * wanted.len() + i]) else {
                        continue;
                    };
                    let found = self.spawn_at(w, cat, start, light, &players, &mut potential);
                    for &(_, at, _) in &found {
                        let mob_chunk = (at[0] >> 4, at[2] >> 4);
                        for i in mb::players_near_chunk(&players, mob_chunk) {
                            local_counts[i][slot(cat)] += 1;
                        }
                    }
                    counts[slot(cat)] += found.len();
                    plan.extend(found);
                }
            }
        });
        // `ZombieGroupData`: 5 % на всю группу; доля детёнышей у животных —
        // `AgeableMobGroupData` вида. Кролики и рыбы группы одного вида.
        let mut member = 0;
        let mut kin: Option<(Species, i32)> = None;
        let mut zombie_baby = false;
        let mut tried_camel = false;
        // `SchoolSpawnGroupData`: первая рыба группы — вожак.
        let mut school: Option<(Species, i32)> = None;
        for (species, at, first) in plan {
            let zombie = species.is_zombie_like();
            member = if first { 0 } else { member + 1 };
            if first {
                kin = None;
                school = None;
                tried_camel = false;
                zombie_baby = zombie && rng.r#gen::<f64>() < 0.05;
            }
            let baby = zombie_baby || rng.r#gen::<f32>() < mb::group_baby_chance(species, member);
            let pos = [
                f64::from(at[0]) + 0.5,
                f64::from(at[1]),
                f64::from(at[2]) + 0.5,
            ];
            let yaw = rng.r#gen::<f32>() * 360.0;
            if species == Species::Husk
                && camel_husk_attempt(
                    &mut tried_camel,
                    || {
                        let (width, height) = Species::CamelHusk.size();
                        self.with_world(|w| {
                            mb::box_free(pos, width, height, &|cell| {
                                self.shape_at(w.block(cell), cell)
                            })
                        })
                    },
                    || rng.r#gen(),
                )
            {
                let Some(front) =
                    self.spawn_mob_with(species, pos, yaw, baby, Some("NATURAL"), |m| {
                        // Не резервировать ещё и курицу для детёныша-наездника.
                        m.passenger = true;
                        m.equipment[0] = self
                            .item_id("minecraft:iron_spear")
                            .map(|id| Stack::new(id, 1));
                    })
                else {
                    continue;
                };
                if let Some(mount) =
                    self.spawn_mob(Species::CamelHusk, pos, yaw, false, Some("NATURAL"))
                {
                    let mut riders = vec![front];
                    if let Some(rear) =
                        self.spawn_mob(Species::Parched, pos, yaw, false, Some("NATURAL"))
                    {
                        riders.push(rear);
                    }
                    self.seat_riders(mount, &riders);
                }
            } else {
                let mut own = None;
                let born = self.spawn_mob_with(species, pos, yaw, baby, Some("NATURAL"), |m| {
                    let shared = kin.filter(|k| k.0 == species).map(|k| k.1);
                    match species {
                        Species::Rabbit => {
                            m.rabbit_variant = shared.map_or(m.rabbit_variant, |v| v as u8);
                            own = Some(m.rabbit_variant.into());
                        }
                        // Стая обычной расцветки; редкая рыба стаю не задаёт.
                        Species::TropicalFish => {
                            m.tropical_variant = shared.unwrap_or(m.tropical_variant);
                            own = mb::tropical_is_common(m.tropical_variant)
                                .then_some(m.tropical_variant);
                        }
                        // `AxolotlGroupData`: два цвета на группу.
                        Species::Axolotl => {
                            let pair = shared.unwrap_or_else(|| {
                                i32::from(m.axolotl_variant)
                                    | ((rand::random::<u8>() & 3) as i32) << 2
                            });
                            let half = i32::from(rand::random::<bool>()) * 2;
                            m.axolotl_variant = ((pair >> half) & 3) as u8;
                            own = Some(pair);
                        }
                        _ => {}
                    }
                });
                kin = own.map(|v| (species, v)).or(kin);
                if let Some(id) = born.filter(|_| mb::goals::shoals(species)) {
                    match school.filter(|s| s.0 == species) {
                        Some((_, leader)) => self.join_school(leader, &[id]),
                        None => school = Some((species, id)),
                    }
                }
            }
        }
    }

    /// `PhantomSpawner.tick`: раз в 60..119 секунд (Paper defaults) проверяет
    /// бессонных игроков (`time_since_rest`: `nextInt(t) >= 72000`), ночью и
    /// выше `sea_level` с открытым небом; над каждым с шансом по
    /// `DifficultyInstance` пытается призвать 1..(сложность+1) фантомов в
    /// `pos.above(20 + nextInt(15)).east(±10).south(±10)`. На каждого —
    /// отменяемое `PhantomPreSpawnEvent` (`c` — пропустить, `a` — прервать
    /// группу), затем спавн `NATURAL` с `Paper.SpawningEntity` = UUID игрока.
    pub(in crate::play) fn tick_phantom_spawner(&self) {
        use rand::Rng;
        if !self.rule_flag("spawn_phantoms") {
            return;
        }
        let dim = self.active_dim();
        // `PhantomSpawner` есть только у мира с небом (`Overworld`-подобные);
        // у Ада и Края `hasSkyLight` false и спавнера нет.
        if dim.environment() != DynamicEnvironment::Normal {
            return;
        }
        let state = self.dim_state();
        let prev = state.phantom_next_tick.load(Ordering::Relaxed);
        let now = prev.wrapping_sub(1);
        state.phantom_next_tick.store(now, Ordering::Relaxed);
        if now > 0 {
            return;
        }
        let mut rng = rand::thread_rng();
        let min = mb::PHANTOM_SPAWN_MIN_SECONDS;
        let max = mb::PHANTOM_SPAWN_MAX_SECONDS;
        let delay = (min + rng.gen_range(0..=(max - min).max(0))) * 20;
        state
            .phantom_next_tick
            .store(now + delay, Ordering::Relaxed);
        let has_sky = self.template().has_skylight;
        let weather = self.weather();
        let darken = self.sky_darken_now(dim, weather.rain, weather.thunder);
        if darken < 5 && has_sky {
            return;
        }
        let players: Vec<(Uuid, [f64; 3], u8)> = {
            let players = self.hub.players.lock().unwrap();
            players
                .values()
                .filter(|p| p.collects && p.dimension == dim && !self.prefs(p.entry.uuid).no_spawn)
                .map(|p| (p.entry.uuid, p.pos, p.entry.game_mode as u8))
                .collect()
        };
        if players.is_empty() {
            return;
        }
        let difficulty = self.difficulty();
        let effective = mb::phantom_effective_difficulty(
            difficulty.id(),
            self.game_time.load(Ordering::Relaxed),
        );
        let key = (
            "minecraft:custom".to_owned(),
            "minecraft:time_since_rest".to_owned(),
        );
        let rests: Vec<i32> = {
            let stats = self.stats.lock().unwrap();
            players
                .iter()
                .map(|(uuid, _, _)| {
                    stats
                        .get(uuid)
                        .and_then(|s| s.get(&key))
                        .copied()
                        .unwrap_or(0)
                        .clamp(1, i32::MAX)
                })
                .collect()
        };
        let sea_level = self.login.spawn.sea_level;
        let mut plans: Vec<([i32; 3], i32, Uuid)> = Vec::new();
        for (idx, &(uuid, pos, game_mode)) in players.iter().enumerate() {
            // `phantomsDoNotSpawnOnCreativePlayers` и наблюдатели — не спавнят.
            if game_mode == 1 || game_mode == 3 {
                continue;
            }
            let block = [
                pos[0].floor() as i32,
                pos[1].floor() as i32,
                pos[2].floor() as i32,
            ];
            if has_sky {
                if block[1] < sea_level {
                    continue;
                }
                let top = self
                    .motion_blocking_top(block[0], block[2])
                    .unwrap_or(block[1]);
                if block[1] < top {
                    continue;
                }
            }
            // `difficultyInstance.isHarderThan(random.nextFloat() * 3.0F)`.
            if effective <= rng.r#gen::<f32>() * 3.0 {
                continue;
            }
            // `if (random.nextInt(timeSinceRest) < playerInsomniaStartTicks) continue;`
            let rest = rests[idx];
            if rest <= 1 || rng.gen_range(0..rest) < mb::PHANTOM_INSOMNIA_TICKS {
                continue;
            }
            let spawn_pos = [
                block[0] + rng.gen_range(-10..=10),
                block[1] + 20 + rng.gen_range(0..15),
                block[2] + rng.gen_range(-10..=10),
            ];
            let valid = self.with_world(|w| {
                let Some(state) = w.block(spawn_pos) else {
                    return false;
                };
                let name = self.state_name(state);
                let full = mb::full_block(self.shape_at(Some(state), spawn_pos));
                let fluid = crate::fluids::state_fluid(&self.survival.placement, state).is_some();
                let signal = crate::redstone::is_signal_source(name);
                let prevent = self
                    .survival
                    .block_tags
                    .get("minecraft:prevent_mob_spawning_inside")
                    .is_some_and(|tags| tags.contains(name));
                mb::phantom_spawn_cell_ok(name, full, fluid, signal, prevent)
            });
            if !valid {
                continue;
            }
            let count = 1 + rng.gen_range(0..=i32::from(difficulty.id()));
            plans.push((spawn_pos, count, uuid));
        }
        drop(rng);
        for (spawn_pos, count, uuid) in plans {
            for _ in 0..count {
                if let Some(reply) = self.sync_event(Event::PhantomPreSpawn, || {
                    format!(
                        "{} {} {} {} {}",
                        dim.key(),
                        spawn_pos[0],
                        spawn_pos[1],
                        spawn_pos[2],
                        uuid
                    )
                }) {
                    let reply = reply.trim();
                    if reply == "a" {
                        break;
                    }
                    if reply == "c" {
                        continue;
                    }
                }
                let pos = [
                    f64::from(spawn_pos[0]) + 0.5,
                    f64::from(spawn_pos[1]),
                    f64::from(spawn_pos[2]) + 0.5,
                ];
                let spawner = uuid.as_u128();
                self.spawn_mob_with(Species::Phantom, pos, 0.0, false, Some("NATURAL"), |m| {
                    m.phantom_spawning_entity = Some(spawner);
                });
            }
        }
    }

    /// Списки биомов категории из данных, по сетевому ID биома.
    fn category_spawns(&self, cat: mb::Category) -> &[CreatureSpawns] {
        match cat {
            mb::Category::Monster => &self.survival.monster_spawns,
            mb::Category::Creature => &self.survival.creature_spawns,
            mb::Category::Ambient => &self.survival.ambient_spawns,
            mb::Category::Axolotls => &self.survival.axolotl_spawns,
            mb::Category::UndergroundWaterCreature => &self.survival.underground_water_spawns,
            mb::Category::WaterCreature => &self.survival.water_creature_spawns,
            mb::Category::WaterAmbient => &self.survival.water_ambient_spawns,
        }
    }

    /// Те же списки с видами вместо имён. Раньше имена разбирались на каждую
    /// попытку — сотни раз за тик на каждую категорию.
    fn spawn_tables(&self) -> &SpawnTables {
        self.spawn_tables.get_or_init(|| SpawnTables {
            biomes: mb::Category::ALL.map(|cat| {
                self.category_spawns(cat)
                    .iter()
                    .map(|b| {
                        b.entries
                            .iter()
                            .map(|(name, weight, min, max)| mb::SpawnEntry {
                                species: Species::from_name(name),
                                weight: *weight,
                                min: *min,
                                max: *max,
                            })
                            .collect()
                    })
                    .collect()
            }),
            structures: mb::Category::ALL.map(|cat| {
                self.survival.structure_spawns.values().any(|by| {
                    by.get(cat.key())
                        .is_some_and(|spawn| !spawn.entries.is_empty())
                })
            }),
        })
    }

    /// `Structure.spawnOverrides`: список мобов структуры в точке, если он есть.
    pub(super) fn structure_spawn_entries(
        &self,
        pos: [i32; 3],
        cat: mb::Category,
    ) -> Option<Vec<mb::SpawnEntry>> {
        let at = self.structures_at_fn()?;
        let piece_names = at(pos);
        let full_names = self
            .structures_full_at_fn()
            .map_or_else(std::collections::HashSet::new, |full| full(pos));
        mb::structure_spawn_for(
            &piece_names,
            &full_names,
            &self.survival.structure_spawns,
            cat,
        )
        .map(|spawn| spawn.entries.clone())
    }

    /// Точки попыток (`getRandomPosWithin`) для пачки чанков: случайная клетка
    /// от дна мира до поверхности + 1, по одной на категорию, подряд по чанкам.
    ///
    /// Чанков сотни, и каждый — это несколько обращений к остывшей памяти
    /// подряд. Пачка запрашивает каждое звено сразу для всех.
    fn spawn_starts(
        &self,
        w: &WorldView<'_>,
        chunks: &[(i32, i32)],
        cats: &[mb::Category],
        out: &mut Vec<Option<SpawnStart>>,
    ) {
        use chunkwake_world::prefetch;
        use rand::Rng;
        let mut rng = rand::thread_rng();
        let min_y = self.min_y();
        let mut spots: Vec<(&ChunkColumn, usize, usize, usize)> =
            Vec::with_capacity(chunks.len() * cats.len());
        // Чанка нет — пустая секция за верхом: точка не получится.
        let columns: Vec<Option<&ChunkColumn>> = chunks
            .iter()
            .map(|&(cx, cz)| w.column_or_flat(cx, cz))
            .collect();
        for column in columns.iter().flatten() {
            prefetch(*column);
        }
        for column in &columns {
            for _ in cats {
                let (x, z) = (rng.gen_range(0..16), rng.gen_range(0..16));
                let column = column.unwrap_or(w.template);
                column.prefetch_surface(x, z);
                spots.push((column, x, z, usize::MAX));
            }
        }
        for (i, (column, x, z, y)) in spots.iter_mut().enumerate() {
            if columns[i / cats.len()].is_none() {
                continue;
            }
            if let Some(top) = column.top_surface(*x, *z) {
                *y = rng.gen_range(0..=top + 1);
                if let Some(section) = column.sections.get(*y / 16) {
                    prefetch(section);
                }
            }
        }
        for stage in 0..2 {
            for &(column, x, z, y) in &spots {
                if let Some(section) = column.sections.get(y / 16) {
                    section.prefetch(stage, (y % 16 * 16 + z) * 16 + x);
                }
            }
        }
        out.clear();
        out.extend(spots.iter().enumerate().map(|(i, &(column, x, z, y))| {
            if y == usize::MAX {
                return None;
            }
            let (cx, cz) = chunks[i / cats.len()];
            let section = column.sections.get(y / 16);
            Some(SpawnStart {
                pos: [cx * 16 + x as i32, min_y + y as i32, cz * 16 + z as i32],
                biome: section.map(|s| s.biome_at(x, y % 16, z) as usize),
                state: section.map(|s| s.get((y % 16 * 16 + z) * 16 + x)),
            })
        }));
    }

    /// Одна попытка категории в чанке (`spawnCategoryForChunk`) от точки
    /// `start`: список вида — по биому этой точки.
    fn spawn_at(
        &self,
        w: &WorldView<'_>,
        cat: mb::Category,
        SpawnStart {
            pos: start,
            biome,
            state,
        }: SpawnStart,
        light: SpawnLight,
        players: &[[f64; 3]],
        potential: &mut mb::SpawnPotential,
    ) -> Vec<(Species, [i32; 3], bool)> {
        use rand::Rng;
        let mut rng = rand::thread_rng();
        let tables = self.spawn_tables();
        let spawns = biome.and_then(|b| self.category_spawns(cat).get(b));
        let entries = biome
            .and_then(|b| tables.biomes[cat as usize].get(b))
            .map_or(&[][..], Vec::as_slice);
        // Список биома пуст, и ни одна структура не добавит своих мобов этой
        // категории: дальше не будет ничего, кроме бросков впустую.
        if entries.is_empty()
            && (!tables.structures[cat as usize] || self.structures_at_fn().is_none())
        {
            return Vec::new();
        }
        // Внутри полного блока (`isRedstoneConductor`) чанк пропускается.
        if state.is_some_and(|s| mb::full_block(self.shape_at(Some(s), start))) {
            return Vec::new();
        }
        // Чанк, чьи структуры ещё считаются, подождёт: после перезапуска
        // первая раскладка с чтением шаблонов держала тик почти две секунды.
        if let Some(at) = self.structures_at_fn()
            && !self.structures_warm(&at, start)
        {
            return Vec::new();
        }
        let costs = spawns.map_or(&[][..], |b| b.costs.as_slice());
        let mut nearest = |p: [i32; 3]| {
            let c = [
                f64::from(p[0]) + 0.5,
                f64::from(p[1]),
                f64::from(p[2]) + 0.5,
            ];
            players
                .iter()
                .map(|q| mb::dist2(*q, c))
                .min_by(f64::total_cmp)
        };
        let mut fit_rng = rand::thread_rng();
        let mut fits = |species: Species, pos: [i32; 3], _: f64| {
            if !self.spawn_fits(w, species, pos, light, &mut fit_rng) {
                return false;
            }
            // `SpawnState.canSpawn`: заряд моба в биоме должен оставить
            // потенциальную энергию в пределах `energy_budget`.
            if let Some((_, budget, charge)) =
                costs.iter().find(|(name, _, _)| name == species.name())
            {
                let charge = *charge;
                if potential.energy(pos, charge) > *budget {
                    return false;
                }
                potential.add(pos, charge);
            }
            true
        };
        let mut roll = || rng.r#gen::<f64>();
        let mut override_at = |p: [i32; 3]| self.structure_spawn_entries(p, cat);
        mb::spawn_packs(
            start,
            entries,
            &mut override_at,
            &mut nearest,
            &mut fits,
            &mut roll,
        )
    }

    /// Место для моба (`SpawnPlacementTypes.ON_GROUND`, `noCollision` рамки
    /// и правила вида): прочная опора, не запрещённый пол, свободные клетка и
    /// клетка над ней без жидкости и опасных блоков, место под рамку; монстру —
    /// темнота (`isDarkEnoughToSpawn`), животному — трава и свет больше 8.
    pub(super) fn spawn_fits(
        &self,
        w: &WorldView<'_>,
        species: Species,
        pos: [i32; 3],
        light: SpawnLight,
        rng: &mut impl rand::Rng,
    ) -> bool {
        let feet = [
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]),
            f64::from(pos[2]) + 0.5,
        ];
        if let Some(spawn) = light.world_spawn
            && mb::dist2(spawn, feet) < mb::MIN_SPAWN_DISTANCE * mb::MIN_SPAWN_DISTANCE
        {
            return false;
        }
        // `SpawnPlacementTypes.IN_WATER`: другая ветка правил, без опоры.
        if species.category().is_water() || matches!(species, Species::Guardian | Species::Drowned)
        {
            return self.water_spawn_fits(w, species, pos, light, rng);
        }
        if species == Species::Strider {
            return self.strider_spawn_fits(w, pos);
        }
        let sky = w.sky_light_at(pos).unwrap_or(0);
        let block = w.block_light_at(pos).unwrap_or(0);
        // Днём на поверхности монстры (кроме слизней и магмовых кубов) не
        // спавнятся при любом броске: отсекаем до расчёта формы и опоры,
        // иначе перебор всех чанков в ясный полдень стоял сотни микроссекунд.
        if mb::spawns_in_dark(species) {
            let darken = if light.thundering { 10 } else { light.darken };
            if i32::from(mb::raw_brightness(sky, block, darken)) > i32::from(light.rules.level.1)
                || (light.rules.block_limit < 15 && block > light.rules.block_limit)
            {
                return false;
            }
        }
        if !self.ground_place_ok(species, pos, &|c| w.block(c)) {
            return false;
        }
        let Some(floor) = w.block([pos[0], pos[1] - 1, pos[2]]) else {
            return false;
        };
        // `Bat.checkBatSpawnRules`: ниже поверхности, 50 %, не ярче
        // `nextInt(4)`, опора из `#minecraft:bats_spawnable_on`.
        if species.category() == mb::Category::Ambient {
            let Some(surface) = self.surface_y(w, pos[0], pos[2]) else {
                return false;
            };
            if pos[1] >= surface || rng.r#gen::<bool>() {
                return false;
            }
            let raw = i32::from(mb::raw_brightness(sky, block, light.darken));
            if raw > rng.gen_range(0..4) {
                return false;
            }
            return self
                .survival
                .block_tags
                .get("minecraft:bats_spawnable_on")
                .is_some_and(|tags| tags.contains(self.state_name(floor)));
        }
        // `Slime.checkSlimeSpawnRules`: темнота не нужна. Болото на высоте
        // 51–69 — по шансу луны и свету; иначе слизневый чанк ниже y 40.
        if species == Species::Slime {
            let swamp = self.biome_in(w, pos).is_some_and(|b| {
                let names = &self.survival.biome_names;
                let tags = self
                    .survival
                    .biome_tags
                    .get("minecraft:allows_surface_slime_spawns");
                names
                    .get(b as usize)
                    .is_some_and(|n| tags.is_some_and(|t| t.contains(n.as_str())))
            });
            if swamp && pos[1] > 50 && pos[1] < 70 {
                let chance = mb::cube::surface_spawn_chance(self.day_time());
                if rng.r#gen::<f32>() < chance
                    && i32::from(mb::raw_brightness(sky, block, light.darken))
                        <= rng.gen_range(0..8)
                {
                    return true;
                }
            }
            let roll = rng.gen_range(0..10) == 0;
            return roll
                && mb::cube::slime_chunk(pos[0] >> 4, pos[2] >> 4, self.seed)
                && pos[1] < 40;
        }
        match species.category() {
            mb::Category::Monster => {
                self.monster_spawn_rules(w, species, pos, self.state_name(floor), light, rng)
            }
            mb::Category::Creature => {
                let biome = self.biome_name_in(w, pos);
                self.animal_spawn_rules(species, self.state_name(floor), pos, biome, (sky, block))
            }
            _ => false,
        }
    }

    /// Правила монстров из `SpawnPlacements` при `EntitySpawnReason.NATURAL`.
    fn monster_spawn_rules(
        &self,
        w: &WorldView<'_>,
        species: Species,
        pos: [i32; 3],
        floor: &str,
        light: SpawnLight,
        rng: &mut impl rand::Rng,
    ) -> bool {
        let sky_at = |p: [i32; 3]| w.sky_light_at(p).unwrap_or(0);
        if mb::spawns_in_dark(species) {
            let mut roll = || rng.r#gen::<f64>();
            if !mb::dark_enough(
                sky_at(pos),
                w.block_light_at(pos).unwrap_or(0),
                light.darken,
                light.thundering,
                light.rules,
                &mut roll,
            ) {
                return false;
            }
        }
        match species {
            Species::Ghast => rng.gen_range(0..20) == 0,
            Species::Piglin | Species::Hoglin | Species::ZombifiedPiglin => {
                floor != "minecraft:nether_wart_block"
            }
            // `checkSurfaceMonstersSpawnRules`: под открытым небом.
            Species::Husk | Species::Parched | Species::CamelHusk => sky_at(pos) == 15,
            // `checkColdVariantSpawnRules`: в ледяных пещерах везде, иначе под
            // небом; рыхлый снег над головой его не закрывает.
            Species::Stray | Species::Frostbite => {
                if self.biome_name_in(w, pos).is_some_and(|b| {
                    self.biome_tagged("minecraft:spawns_cold_variants_underground", b)
                }) {
                    return true;
                }
                let mut at = pos;
                while w
                    .block([at[0], at[1] + 1, at[2]])
                    .is_some_and(|s| self.state_name(s) == "minecraft:powder_snow")
                {
                    at[1] += 1;
                }
                sky_at(at) == 15
            }
            _ => true,
        }
    }

    fn biome_name_in(&self, w: &WorldView<'_>, pos: [i32; 3]) -> Option<&str> {
        let id = self.biome_in(w, pos)?;
        self.survival
            .biome_names
            .get(id as usize)
            .map(|n| n.as_str())
    }

    fn biome_tagged(&self, tag: &str, biome: &str) -> bool {
        self.survival
            .biome_tags
            .get(tag)
            .is_some_and(|names| names.contains(biome))
    }

    /// Правила животных: свой тег пола у вида, свет больше 8, у оцелота и
    /// черепахи — свои условия.
    pub(in crate::play) fn animal_spawn_rules(
        &self,
        species: Species,
        floor: &str,
        pos: [i32; 3],
        biome: Option<&str>,
        (sky, block): (u8, u8),
    ) -> bool {
        let sea = self.login.spawn.sea_level;
        let on = |tag: &str| {
            self.survival
                .block_tags
                .get(tag)
                .is_some_and(|names| names.contains(floor))
        };
        // `Ocelot.checkOcelotSpawnRules` + `checkSpawnObstruction`: свет не нужен.
        if species == Species::Ocelot {
            return !rand::random::<u32>().is_multiple_of(3)
                && pos[1] >= sea
                && (floor == "minecraft:grass_block" || on("minecraft:leaves"));
        }
        if !mb::bright_enough(sky, block) {
            return false;
        }
        match species {
            Species::Armadillo => on("minecraft:armadillo_spawnable_on"),
            Species::Camel => on("minecraft:camels_spawnable_on"),
            Species::Fox => on("minecraft:foxes_spawnable_on"),
            Species::Frog => on("minecraft:frogs_spawnable_on"),
            Species::Goat => on("minecraft:goats_spawnable_on"),
            Species::Mooshroom => on("minecraft:mooshrooms_spawnable_on"),
            Species::Parrot => on("minecraft:parrots_spawnable_on"),
            Species::Rabbit => on("minecraft:rabbits_spawnable_on"),
            Species::Wolf => on("minecraft:wolves_spawnable_on"),
            Species::Turtle => pos[1] < sea + 4 && on("minecraft:sand"),
            Species::PolarBear
                if biome.is_some_and(|b| {
                    self.biome_tagged("minecraft:polar_bears_spawn_on_alternate_blocks", b)
                }) =>
            {
                on("minecraft:polar_bears_spawnable_on_alternate")
            }
            _ => on("minecraft:animals_spawnable_on"),
        }
    }

    /// `SpawnPlacementTypes.ON_GROUND` (или `NO_RESTRICTIONS`), свободная рамка
    /// (`noCollision`) и `Mob.checkSpawnObstruction`: в ней нет жидкости.
    pub(super) fn ground_place_ok(
        &self,
        species: Species,
        pos: [i32; 3],
        block: &dyn Fn([i32; 3]) -> Option<u32>,
    ) -> bool {
        let fluid = |s: u32| crate::fluids::state_fluid(&self.survival.placement, s).is_some();
        if !mb::spawns_anywhere(species) {
            let below = [pos[0], pos[1] - 1, pos[2]];
            let Some(floor) = block(below) else {
                return false;
            };
            if !mb::spawn_floor_ok(
                species,
                self.state_name(floor),
                self.shape_at(Some(floor), below),
            ) {
                return false;
            }
            for cell in [pos, [pos[0], pos[1] + 1, pos[2]]] {
                let Some(s) = block(cell) else {
                    return false;
                };
                let name = self.state_name(s);
                if mb::full_block(self.shape_at(Some(s), cell))
                    || crate::redstone::is_signal_source(name)
                    || fluid(s)
                    || mb::spawn_cell_bad(species, name)
                {
                    return false;
                }
            }
        }
        let (width, height) = species.size();
        let feet = [
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]),
            f64::from(pos[2]) + 0.5,
        ];
        let shape = |c: [i32; 3]| self.shape_at(block(c), c);
        if !mb::box_free(feet, width, height, &shape) {
            return false;
        }
        let half = width / 2.0;
        let lo = [feet[0] - half, feet[2] - half].map(|v| v.floor() as i32);
        let hi = [feet[0] + half, feet[2] + half].map(|v| v.ceil() as i32);
        let top = (feet[1] + height).ceil() as i32;
        !(lo[0]..hi[0]).any(|x| {
            (lo[1]..hi[1]).any(|z| (pos[1]..top).any(|y| block([x, y, z]).is_some_and(fluid)))
        })
    }

    /// Страйдер: `IN_LAVA`, над столбом лавы воздух, рамка свободна.
    fn strider_spawn_fits(&self, w: &WorldView<'_>, pos: [i32; 3]) -> bool {
        let lava = |p: [i32; 3]| {
            w.block(p)
                .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
                .is_some_and(|f| f.kind == crate::fluids::Kind::Lava)
        };
        if !lava(pos) {
            return false;
        }
        let mut above = [pos[0], pos[1] + 1, pos[2]];
        while lava(above) {
            above[1] += 1;
        }
        if !w
            .block(above)
            .is_some_and(|s| self.state_name(s).ends_with("air"))
        {
            return false;
        }
        let feet = [
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]),
            f64::from(pos[2]) + 0.5,
        ];
        let (width, height) = Species::Strider.size();
        mb::box_free(feet, width, height, &|c| self.shape_at(w.block(c), c))
    }

    /// Место животного при генерации чанка (`spawnMobsForChunkGeneration`):
    /// верх `MOTION_BLOCKING` (для большинства — без листвы) и правила вида.
    pub(super) fn animal_place_on_top(
        &self,
        w: &WorldView<'_>,
        species: Species,
        x: i32,
        z: i32,
    ) -> Option<[i32; 3]> {
        let kind = if matches!(species, Species::Ocelot | Species::Parrot) {
            "MOTION_BLOCKING"
        } else {
            "MOTION_BLOCKING_NO_LEAVES"
        };
        let mut y = self.surface_y(w, x, z)?;
        while !w
            .block([x, y, z])
            .is_some_and(|s| self.heightmap_counts(kind, s))
        {
            y -= 1;
            if y < self.min_y() {
                return None;
            }
        }
        let is_air = |y: i32| {
            w.block([x, y, z])
                .is_none_or(|s| self.state_name(s).ends_with("air"))
        };
        let mut pos = [x, y + 1, z];
        // `hasCeiling`: первая полость под потолком Ада.
        if self.active_dim().environment() == DynamicEnvironment::Nether {
            let min = self.min_y();
            while pos[1] > min && !is_air(pos[1]) {
                pos[1] -= 1;
            }
            while pos[1] > min && is_air(pos[1]) {
                pos[1] -= 1;
            }
            pos[1] += 1;
        }
        if species == Species::Strider {
            pos[1] -= 1;
            return self.strider_spawn_fits(w, pos).then_some(pos);
        }
        if !self.ground_place_ok(species, pos, &|c| w.block(c)) {
            return None;
        }
        let floor = w.block([pos[0], pos[1] - 1, pos[2]])?;
        let light = (
            w.sky_light_at(pos).unwrap_or(0),
            w.block_light_at(pos).unwrap_or(0),
        );
        let biome = self.biome_name_in(w, pos);
        self.animal_spawn_rules(species, self.state_name(floor), pos, biome, light)
            .then_some(pos)
    }

    /// `WaterAnimal.checkSurfaceWaterAnimalSpawnRules` + `IN_WATER`: y в
    /// `[sea-13, sea]`, вода в клетке и снизу, над клеткой — вода, рамка свободна.
    /// Светящийся спрут — отдельное правило: ниже `sea−33`, абсолютная тьма.
    /// Место под моба без правил света и расстояния до игрока: твёрдая опора
    /// (водному — вода) и свободная рамка. Подкрепления, осады и рейды.
    pub(in crate::play) fn place_fits(&self, species: Species, pos: [i32; 3]) -> bool {
        let water = |p: [i32; 3]| {
            self.block(p)
                .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
                .is_some_and(|f| f.kind == crate::fluids::Kind::Water)
        };
        if species.category().is_water() || matches!(species, Species::Guardian | Species::Drowned)
        {
            if !water(pos) || !water([pos[0], pos[1] - 1, pos[2]]) {
                return false;
            }
            let above = [pos[0], pos[1] + 1, pos[2]];
            return self
                .block(above)
                .is_none_or(|s| !mb::full_block(self.shape_at(Some(s), above)));
        }
        self.ground_place_ok(species, pos, &|c| self.block(c))
    }

    pub(super) fn water_spawn_fits(
        &self,
        w: &WorldView<'_>,
        species: Species,
        pos: [i32; 3],
        light: SpawnLight,
        rng: &mut impl rand::Rng,
    ) -> bool {
        let sea = self.login.spawn.sea_level;
        let water = |p: [i32; 3]| {
            w.block(p)
                .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
                .is_some_and(|f| f.kind == crate::fluids::Kind::Water)
        };
        if species == Species::Guardian {
            // `SpawnPlacements.Type.IN_WATER` без высотного окна WaterAnimal;
            // `Guardian.checkSpawnRules` — только сложность (уже проверена).
            if !water(pos) {
                return false;
            }
            let above = [pos[0], pos[1] + 1, pos[2]];
            return self
                .block(above)
                .is_none_or(|s| !mb::full_block(self.shape_at(Some(s), above)));
        }
        if species == Species::Drowned {
            if !water(pos)
                || !water([pos[0], pos[1] - 1, pos[2]])
                || !mb::dark_enough(
                    w.sky_light_at(pos).unwrap_or(0),
                    w.block_light_at(pos).unwrap_or(0),
                    light.darken,
                    light.thundering,
                    light.rules,
                    &mut || rng.r#gen::<f64>(),
                )
            {
                return false;
            }
            let frequent = self
                .biome_in(w, pos)
                .and_then(|b| self.survival.biome_names.get(b as usize))
                .is_some_and(|name| {
                    self.survival
                        .biome_tags
                        .get(FREQUENT_DROWNED)
                        .is_some_and(|s| s.contains(name.as_str()))
                });
            if !drowned_spawn_roll(pos[1], sea, frequent, |n| rng.gen_range(0..n)) {
                return false;
            }
        } else if species.category() == mb::Category::Axolotls {
            // `Axolotl.checkAxolotlSpawnRules`: только тег
            // `#minecraft:axolotls_spawnable_on` под водой; остальное — IN_WATER.
            if !water(pos) {
                return false;
            }
            let below = [pos[0], pos[1] - 1, pos[2]];
            let Some(floor) = self.block(below) else {
                return false;
            };
            if !self
                .survival
                .block_tags
                .get("minecraft:axolotls_spawnable_on")
                .is_some_and(|tags| tags.contains(self.state_name(floor)))
            {
                return false;
            }
        } else if species.category() == mb::Category::UndergroundWaterCreature {
            if pos[1] > sea - 33 {
                return false;
            }
            let sky = w.sky_light_at(pos).unwrap_or(0);
            let block = w.block_light_at(pos).unwrap_or(0);
            if i32::from(mb::raw_brightness(sky, block, light.darken)) != 0 {
                return false;
            }
            if !water(pos) {
                return false;
            }
            let above = [pos[0], pos[1] + 1, pos[2]];
            if self
                .block(above)
                .is_some_and(|s| mb::full_block(self.shape_at(Some(s), above)))
            {
                return false;
            }
        } else {
            let valid_height = if species == Species::Nautilus {
                nautilus_spawn_height(pos[1], sea)
            } else {
                (sea - 13..=sea).contains(&pos[1])
            };
            if !valid_height {
                return false;
            }
            if !water(pos) || !water([pos[0], pos[1] - 1, pos[2]]) {
                return false;
            }
            if w.block([pos[0], pos[1] + 1, pos[2]])
                .is_none_or(|s| self.state_name(s) != "minecraft:water")
            {
                return false;
            }
        }
        let feet = [
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]),
            f64::from(pos[2]) + 0.5,
        ];
        let (width, height) = species.size();
        let shape = |c: [i32; 3]| self.shape_at(w.block(c), c);
        mb::box_free(feet, width, height, &shape)
    }

    /// Верхний не воздушный блок столбца (карта высот `WORLD_SURFACE`).
    pub(in crate::play) fn surface_y(&self, w: &WorldView<'_>, x: i32, z: i32) -> Option<i32> {
        let column = match w.columns.get(&(x >> 4, z >> 4)) {
            Some((column, _)) => column,
            None if w.flat => w.template,
            None => return None,
        };
        let top = column.top_surface((x & 15) as usize, (z & 15) as usize)?;
        Some(self.min_y() + top as i32)
    }

    /// Биом блока (сетевой ID).
    pub(super) fn biome_in(&self, w: &WorldView<'_>, [x, y, z]: [i32; 3]) -> Option<u32> {
        let ry = (y - self.min_y()).max(0) as usize;
        let column = match w.columns.get(&(x >> 4, z >> 4)) {
            Some((column, _)) => column,
            None => self.template(),
        };
        let section = column.sections.get(ry / 16)?;
        Some(section.biome_at((x & 15) as usize, ry % 16, (z & 15) as usize))
    }
}
