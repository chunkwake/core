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
        let day = self.day_time.load(Ordering::Relaxed).rem_euclid(24000) as f32;
        mb::sky_darken(day, f32::from(u8::from(rain)), f32::from(u8::from(thunder)))
    }

    /// `Monster.isDarkEnoughToSpawn` в клетке.
    pub(in crate::play) fn dark_for_monsters(&self, pos: [i32; 3]) -> bool {
        let weather = self.vars.weather();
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
        if !self.vars.flag("spawn_mobs") {
            return;
        }
        let now = self.game_time.load(Ordering::Relaxed);
        let monsters = self.difficulty() != Difficulty::Peaceful
            && self.vars.flag("spawn_monsters")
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
        for e in self.sim().mobs.lock().unwrap().values() {
            let m = &e.mob;
            let chunk = (
                (m.pos[0].floor() as i32) >> 4,
                (m.pos[2].floor() as i32) >> 4,
            );
            // Кап считает только симуляцию. Дальние записи в карте сюда не входят.
            if !simulated.contains(&chunk) {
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
            }
        }
        let weather = self.vars.weather();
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
            // Как в ванили (`spawnForChunk`): чанки снаружи, категории внутри.
            for &chunk in &chunks {
                cats.retain(|&(cat, _, cap)| counts[slot(cat)] < cap);
                if cats.is_empty() {
                    break;
                }
                let near = mb::players_near_chunk(&players, chunk);
                for &(cat, limit, _) in &cats {
                    // `SpawnState.canSpawnForCategoryLocal`: достаточно одного
                    // nearby-игрока, у которого категория ещё не на лимите.
                    if !near.iter().any(|&i| local_counts[i][slot(cat)] < limit) {
                        continue;
                    }
                    let found = self.spawn_in_chunk(w, cat, chunk, light, &players, &mut potential);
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
        for (species, at, first) in plan {
            let zombie = species.is_zombie_like();
            member = if first { 0 } else { member + 1 };
            if first {
                kin = None;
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
                self.spawn_mob_with(species, pos, yaw, baby, Some("NATURAL"), |m| {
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
        if !self.vars.flag("spawn_phantoms") {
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
        let weather = self.vars.weather();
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

    /// Одна попытка категории в чанке (`spawnCategoryForChunk`): случайная
    /// точка от дна мира до поверхности + 1, список вида по биому этой точки.
    pub(super) fn spawn_in_chunk(
        &self,
        w: &WorldView<'_>,
        cat: mb::Category,
        (cx, cz): (i32, i32),
        light: SpawnLight,
        players: &[[f64; 3]],
        potential: &mut mb::SpawnPotential,
    ) -> Vec<(Species, [i32; 3], bool)> {
        use rand::Rng;
        let mut rng = rand::thread_rng();
        let (x, z) = (
            cx * 16 + rng.gen_range(0..16),
            cz * 16 + rng.gen_range(0..16),
        );
        let Some(top) = self.surface_y(w, x, z) else {
            return Vec::new();
        };
        let start = [x, rng.gen_range(self.min_y()..=top + 1), z];
        let tables = self.spawn_tables();
        let biome = self.biome_in(w, start).map(|b| b as usize);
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
        if w.block(start)
            .is_some_and(|s| mb::full_block(self.shape_at(Some(s), start)))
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
        let sky = w.sky_light_at(pos).unwrap_or(0);
        let block = w.block_light_at(pos).unwrap_or(0);
        // Днём на поверхности монстры (кроме слизней и магмовых кубов) не
        // спавнятся при любом броске: отсекаем до расчёта формы и опоры,
        // иначе перебор всех чанков в ясный полдень стоял сотни микроссекунд.
        if species.category() == mb::Category::Monster
            && !matches!(species, Species::Slime | Species::MagmaCube)
        {
            let darken = if light.thundering { 10 } else { light.darken };
            if i32::from(mb::raw_brightness(sky, block, darken)) > i32::from(light.rules.level.1)
                || (light.rules.block_limit < 15 && block > light.rules.block_limit)
            {
                return false;
            }
        }
        let below = [pos[0], pos[1] - 1, pos[2]];
        let Some(floor) = w.block(below) else {
            return false;
        };
        if !mb::sturdy_top(self.shape_at(Some(floor), below))
            || mb::spawn_floor_forbidden(self.state_name(floor))
        {
            return false;
        }
        for cell in [pos, [pos[0], pos[1] + 1, pos[2]]] {
            let Some(s) = w.block(cell) else {
                return false;
            };
            if mb::full_block(self.shape_at(Some(s), cell))
                || crate::fluids::state_fluid(&self.survival.placement, s).is_some()
                || mb::spawn_cell_forbidden(self.state_name(s))
            {
                return false;
            }
        }
        let (width, height) = species.size();
        let shape = |c: [i32; 3]| self.shape_at(w.block(c), c);
        if !mb::box_free(feet, width, height, &shape) {
            return false;
        }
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
                let chance = mb::cube::surface_spawn_chance(self.day_time.load(Ordering::Relaxed));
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
        // `MagmaCube.checkMagmaCubeSpawnRules` — только сложность; тьма не
        // проверяется, поэтому в крепости Ада они спавнятся при любом свете.
        if species == Species::MagmaCube {
            return true;
        }
        match species.category() {
            mb::Category::Monster => {
                let mut roll = || rng.r#gen::<f64>();
                mb::dark_enough(
                    sky,
                    block,
                    light.darken,
                    light.thundering,
                    light.rules,
                    &mut roll,
                )
            }
            mb::Category::Creature => {
                chunkwake_world::has_flag(floor, chunkwake_world::flags::GRASS)
                    && mb::bright_enough(sky, block)
            }
            _ => false,
        }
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
        let below = [pos[0], pos[1] - 1, pos[2]];
        let Some(floor) = self.block(below) else {
            return false;
        };
        if !mb::sturdy_top(self.shape_at(Some(floor), below))
            || mb::spawn_floor_forbidden(self.state_name(floor))
        {
            return false;
        }
        for cell in [pos, [pos[0], pos[1] + 1, pos[2]]] {
            let Some(s) = self.block(cell) else {
                return false;
            };
            if mb::full_block(self.shape_at(Some(s), cell))
                || crate::fluids::state_fluid(&self.survival.placement, s).is_some()
                || mb::spawn_cell_forbidden(self.state_name(s))
            {
                return false;
            }
        }
        let (width, height) = species.size();
        let feet = [
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]),
            f64::from(pos[2]) + 0.5,
        ];
        let shape = |c: [i32; 3]| self.shape_at(self.block(c), c);
        mb::box_free(feet, width, height, &shape)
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

    /// Биом (сетевой ID) в клетке: палитра 4×4×4 секции.
    pub(super) fn biome_in(&self, w: &WorldView<'_>, [x, y, z]: [i32; 3]) -> Option<u32> {
        let ry = (y - self.min_y()).max(0) as usize;
        let column = match w.columns.get(&(x >> 4, z >> 4)) {
            Some((column, _)) => column,
            None => self.template(),
        };
        let section = column.sections.get(ry / 16)?;
        Some(section.biome_at(
            ((x & 15) / 4) as usize,
            (ry % 16) / 4,
            ((z & 15) / 4) as usize,
        ))
    }
}
