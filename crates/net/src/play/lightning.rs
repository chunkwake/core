//! Осадки и молнии.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `LightningBolt`: удар молнии по цели заклинания «Проводимость» и
    /// триггер `channeled_lightning` по всем задетым сущностям.
    pub(super) fn channel_lightning(&self, owner: Uuid, at: [i32; 3]) {
        let pos = self.thunder_strike(at);
        let center = [pos[0] as f64 + 0.5, pos[1] as f64, pos[2] as f64 + 0.5];
        let inside = |p: [f64; 3]| {
            (p[0] - center[0]).abs() <= 3.0
                && p[1] >= center[1] - 3.0
                && p[1] <= center[1] + 9.0
                && (p[2] - center[2]).abs() <= 3.0
        };
        let mut names: Vec<String> = Vec::new();
        for e in self.sim().mobs.lock().unwrap().values() {
            if e.mob.alive() && inside(e.mob.pos) {
                names.push(e.mob.species.name().to_owned());
            }
        }
        for v in self.sim().villagers.lock().unwrap().values() {
            if inside(v.pos) {
                names.push(v.trader.entity_name().to_owned());
            }
        }
        for p in self.hub.players.lock().unwrap().values() {
            if inside(p.pos) {
                names.push("minecraft:player".to_owned());
            }
        }
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        self.advancement_channeled_lightning(owner, &refs);
    }

    /// `ServerLevel.tickChunk`: `random_tick_speed` проверок на чанк, каждая
    /// с шансом 1/48. Затем `tickPrecipitation` по `MOTION_BLOCKING` и
    /// ванильным `shouldFreeze`/`shouldSnow`/`handlePrecipitation`.
    pub(super) fn tick_precipitation(&self) {
        #[derive(Clone, Copy)]
        struct PrecipitationSample {
            top: [i32; 3],
            top_state: u32,
            below_state: u32,
            biome: u32,
            top_light: u8,
            below_light: u8,
            below_water: bool,
            around_water: bool,
        }
        let speed = self.vars.number("random_tick_speed").clamp(0, 4096) as usize;
        let simulated = self.block_ticking_set();
        if simulated.is_empty() {
            return;
        }
        let sea_level = self.login.spawn.sea_level;
        let max_snow = self.vars.number("max_snow_accumulation_height").clamp(0, 8) as u8;
        let rain = self.vars.weather().rain;
        let mut chunks: Vec<(i32, i32)> = simulated.iter().copied().collect();
        // Как и выборка случайных тиков: чтение мира — по потокам тика.
        let sample_part = |w: &WorldView<'_>, part: &mut [(i32, i32)]| {
            let mut rng = rand::thread_rng();
            let min_y = w.min_y;
            let max_y = min_y + w.template.height() as i32;
            let water = |p: [i32; 3]| {
                w.block(p).is_some_and(|state| {
                    self.state_name(state) == "minecraft:water"
                        || self.survival.placement.prop(state, "waterlogged") == Some("true")
                })
            };
            let mut out = Vec::new();
            for &mut (cx, cz) in part {
                let Some(column) = w
                    .columns
                    .get(&(cx, cz))
                    .map(|(column, _)| column)
                    .or_else(|| w.flat.then_some(w.template))
                else {
                    continue;
                };
                for _ in 0..speed {
                    if rand::Rng::gen_range(&mut rng, 0..48) != 0 {
                        continue;
                    }
                    let x = cx * 16 + rand::Rng::gen_range(&mut rng, 0..16);
                    let z = cz * 16 + rand::Rng::gen_range(&mut rng, 0..16);
                    let top_y = w.top_matching(x, z, |state| self.blocks_precipitation(state));
                    if top_y <= min_y || top_y > max_y {
                        continue;
                    }
                    let top = [x, top_y, z];
                    let below = [x, top_y - 1, z];
                    let (Some(top_state), Some(below_state)) = (w.block(top), w.block(below))
                    else {
                        continue;
                    };
                    let ry = (top_y - min_y) as usize;
                    let Some(section) = column.sections.get(ry / 16) else {
                        continue;
                    };
                    let biome = section.biome_at(
                        (x & 15) as usize / 4,
                        (ry % 16) / 4,
                        (z & 15) as usize / 4,
                    );
                    // Без дождя работа есть только у холодной воды: остальное
                    // (соседи, свет) дальше не читается.
                    let cold = self
                        .survival
                        .weather_biomes
                        .get(biome as usize)
                        .copied()
                        .unwrap_or_default()
                        .cold_enough_to_snow(below, sea_level);
                    // `shouldFreeze`: `getFluidState == Fluids.WATER` (источник,
                    // не текущая) в `LiquidBlock` — водонаполненные не мёрзнут.
                    let below_water = cold
                        && self.state_name(below_state) == "minecraft:water"
                        && self.survival.placement.prop(below_state, "level") == Some("0");
                    if !rain && !below_water {
                        continue;
                    }
                    let around_water = below_water
                        && [[1, 0], [-1, 0], [0, 1], [0, -1]]
                            .iter()
                            .all(|[dx, dz]| water([x + dx, top_y - 1, z + dz]));
                    out.push(PrecipitationSample {
                        top,
                        top_state,
                        below_state,
                        biome,
                        top_light: w.block_light_at(top).unwrap_or(0),
                        below_light: w.block_light_at(below).unwrap_or(0),
                        below_water,
                        around_water,
                    });
                }
            }
            out
        };
        let samples = self.with_world(|w| {
            crate::par::chunks(&mut chunks, random_tick_part(speed), |part| {
                sample_part(w, part)
            })
        });
        for sample in samples.into_iter().flatten() {
            let weather = self
                .survival
                .weather_biomes
                .get(sample.biome as usize)
                .copied()
                .unwrap_or_default();
            // `Biome.shouldFreeze`: холодно, темно, вода и хотя бы один
            // сосед не вода. Иначе открытый океан замёрз бы целиком.
            if sample.below_water
                && !sample.around_water
                && sample.below_light < 10
                && weather.cold_enough_to_snow(
                    [sample.top[0], sample.top[1] - 1, sample.top[2]],
                    sea_level,
                )
                && let Some(&ice) = self.survival.block_defaults.get("minecraft:ice")
            {
                self.form_block([sample.top[0], sample.top[1] - 1, sample.top[2]], ice);
            }
            if rain && max_snow > 0 {
                let name = self.state_name(sample.top_state);
                let snows = weather.precipitation_at(sample.top, sea_level)
                    == crate::weather::Precipitation::Snow;
                let survives = self.snow_survives_on(sample.below_state);
                let can_place = (name == "minecraft:snow" || name.ends_with(":air")) && survives;
                if snows && sample.top_light < 10 && can_place {
                    if name == "minecraft:snow" {
                        let layers = self
                            .survival
                            .placement
                            .prop(sample.top_state, "layers")
                            .and_then(|v| v.parse::<u8>().ok())
                            .unwrap_or(1);
                        if layers < max_snow.min(8)
                            && let Some(next) = self.survival.placement.with_prop(
                                sample.top_state,
                                "layers",
                                &(layers + 1).to_string(),
                            )
                        {
                            self.form_block(sample.top, next);
                        }
                    } else if let Some(&snow) = self.survival.block_defaults.get("minecraft:snow") {
                        self.form_block(sample.top, snow);
                    }
                }
            }
            // `ServerLevel.tickPrecipitation`: `handlePrecipitation` (котлы)
            // вызывается только при дожде; замерзание воды выше идёт всегда.
            if !rain {
                continue;
            }
            let precipitation = weather
                .precipitation_at([sample.top[0], sample.top[1] - 1, sample.top[2]], sea_level);
            if precipitation == crate::weather::Precipitation::None {
                continue;
            }
            let below = [sample.top[0], sample.top[1] - 1, sample.top[2]];
            let name = self.state_name(sample.below_state);
            let level = |state| {
                self.survival
                    .placement
                    .prop(state, "level")
                    .and_then(|v| v.parse::<u8>().ok())
                    .unwrap_or(1)
            };
            let next = match (name, precipitation) {
                ("minecraft:cauldron", crate::weather::Precipitation::Rain)
                    if rand::random::<f32>() < 0.05 =>
                {
                    self.survival
                        .block_defaults
                        .get("minecraft:water_cauldron")
                        .copied()
                }
                ("minecraft:cauldron", crate::weather::Precipitation::Snow)
                    if rand::random::<f32>() < 0.1 =>
                {
                    self.survival
                        .block_defaults
                        .get("minecraft:powder_snow_cauldron")
                        .copied()
                }
                ("minecraft:water_cauldron", crate::weather::Precipitation::Rain)
                    if level(sample.below_state) < 3 && rand::random::<f32>() < 0.05 =>
                {
                    self.survival.placement.with_prop(
                        sample.below_state,
                        "level",
                        &(level(sample.below_state) + 1).to_string(),
                    )
                }
                ("minecraft:powder_snow_cauldron", crate::weather::Precipitation::Snow)
                    if level(sample.below_state) < 3 && rand::random::<f32>() < 0.1 =>
                {
                    self.survival.placement.with_prop(
                        sample.below_state,
                        "level",
                        &(level(sample.below_state) + 1).to_string(),
                    )
                }
                _ => None,
            };
            if let Some(next) = next
                && let Some(next) =
                    self.cauldron_event(below, next, "NATURAL_FILL", || "-".to_owned())
            {
                self.set_block(below, next);
            }
        }
        // `ServerLevel.tickChunk`: молния проверяется вне осадков, раз в
        // чанк с шансом 1/100000.
        if rain && self.vars.weather().thunder {
            for &(cx, cz) in simulated.iter() {
                if !rand::random::<u32>().is_multiple_of(100_000) {
                    continue;
                }
                let x = cx * 16 + (rand::random::<usize>() & 15) as i32;
                let z = cz * 16 + (rand::random::<usize>() & 15) as i32;
                if let Some(y) = self.motion_blocking_top(x, z)
                    && self.raining_at([x, y, z])
                    && !(self.wants(Event::LightningWeather)
                        && self.world_cancelled(Event::LightningWeather, || {
                            world_events::xyz([x, y, z])
                        }))
                {
                    self.thunder_strike([x, y, z]);
                }
            }
        }
    }

    /// В биоме клетки идёт именно дождь (не снег и не пустыня): одна проверка
    /// по уже взятому снимку мира для тика мобов.
    pub(super) fn raining_in_view(&self, w: &WorldView<'_>, pos: [i32; 3]) -> bool {
        let Some(biome) = w.biome_at(pos) else {
            return false;
        };
        self.survival
            .weather_biomes
            .get(biome as usize)
            .copied()
            .unwrap_or_default()
            .precipitation_at(pos, self.login.spawn.sea_level)
            == crate::weather::Precipitation::Rain
    }

    /// Состояние, которое образует поверхность для осадков и молнии.
    ///
    /// Таблица по состояниям: столбец просматривается сверху вниз, и сравнение
    /// имён на каждой клетке стоило миллисекунды тика.
    pub(super) fn blocks_precipitation(&self, state: u32) -> bool {
        let mask = self.precipitation_mask.get_or_init(|| {
            (0..self.survival.block_names.len() as u32)
                .map(|state| {
                    chunkwake_world::has_flag(state, chunkwake_world::flags::SOLID)
                        || matches!(
                            self.state_name(state),
                            "minecraft:water" | "minecraft:lava" | "minecraft:bubble_column"
                        )
                        || self.survival.placement.prop(state, "waterlogged") == Some("true")
                })
                .collect()
        });
        mask.get(state as usize).copied().unwrap_or(false)
    }

    /// Верх `MOTION_BLOCKING` для молнии и посадки дракона.
    pub(super) fn motion_blocking_top(&self, x: i32, z: i32) -> Option<i32> {
        Some(self.with_world(|w| w.top_matching(x, z, |state| self.blocks_precipitation(state))))
    }

    /// `SnowLayerBlock.canSurvive`: теги `cannot_support_snow_layer`
    /// и `support_override_snow_layer`, иначе полная верхняя грань.
    pub(crate) fn snow_survives_on(&self, below: u32) -> bool {
        let below_name = self.state_name(below);
        if matches!(
            below_name,
            "minecraft:ice" | "minecraft:packed_ice" | "minecraft:barrier"
        ) {
            false
        } else {
            matches!(
                below_name,
                "minecraft:honey_block" | "minecraft:soul_sand" | "minecraft:mud"
            ) || below_name == "minecraft:snow"
                || self.survival.placement.sturdy(below, 1)
        }
    }

    /// `Level.isRainingAt`: небо видно (`canSeeSky`) и в биоме именно дождь.
    pub(super) fn raining_at(&self, [x, y, z]: [i32; 3]) -> bool {
        let Some(sky) = self.with_world(|w| w.sky_light_at([x, y, z])) else {
            return false;
        };
        if sky < 15 {
            return false;
        }
        let biome = self.with_world(|w| w.biome_at([x, y, z]));
        biome.is_some_and(|biome| {
            self.survival
                .weather_biomes
                .get(biome as usize)
                .copied()
                .unwrap_or_default()
                .precipitation_at([x, y, z], self.login.spawn.sea_level)
                == crate::weather::Precipitation::Rain
        })
    }

    pub(crate) fn thunder_strike(&self, at: [i32; 3]) -> [i32; 3] {
        self.strike_lightning_bolt(at).1
    }

    /// `World.spawnEntity(LIGHTNING_BOLT)`: только вспышка/удар в точке.
    pub(crate) fn summon_lightning(&self, pos: [f64; 3]) -> i32 {
        self.strike_lightning_bolt([
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ])
        .0
    }

    /// `SkeletonHorseTrapTriggerGoal`: `LightningBolt.setVisualOnly(true)` —
    /// молния видна и звучит, но не ранит, не поджигает и не бьёт мобов.
    pub(crate) fn summon_visual_lightning(&self, pos: [f64; 3]) -> i32 {
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        let pos = [pos[0].floor() + 0.5, pos[1].floor(), pos[2].floor() + 0.5];
        self.sim().lightning.lock().unwrap().push((
            id,
            self.game_time.load(Ordering::Relaxed) + 2,
            pos,
        ));
        self.mark_work();
        if let Some(packets) = self.lightning_spawn(id) {
            let range = self.tracking_range(self.survival.lightning_entity_type);
            self.hub.spawn_tracked(Tracked { id, pos, range }, packets);
        }
        self.play_sound(
            None,
            "minecraft:entity.lightning_bolt.thunder",
            3,
            pos,
            10_000.0,
            0.8,
        );
        self.play_sound(
            None,
            "minecraft:entity.lightning_bolt.impact",
            3,
            pos,
            2.0,
            0.8,
        );
        id
    }

    pub(super) fn strike_lightning_bolt(&self, at: [i32; 3]) -> (i32, [i32; 3]) {
        let target = self.lightning_strike(at).unwrap_or(at);
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        let pos = [
            target[0] as f64 + 0.5,
            target[1] as f64,
            target[2] as f64 + 0.5,
        ];
        self.sim().lightning.lock().unwrap().push((
            id,
            self.game_time.load(Ordering::Relaxed) + 2,
            pos,
        ));
        self.mark_work();
        if let Some(packets) = self.lightning_spawn(id) {
            let range = self.tracking_range(self.survival.lightning_entity_type);
            self.hub.spawn_tracked(Tracked { id, pos, range }, packets);
        }
        self.play_sound(
            None,
            "minecraft:entity.lightning_bolt.thunder",
            3,
            pos,
            10_000.0,
            0.8,
        );
        self.play_sound(
            None,
            "minecraft:entity.lightning_bolt.impact",
            3,
            pos,
            2.0,
            0.8,
        );
        let players: Vec<_> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.collects)
            .map(|p| (p.entry.uuid, p.pos))
            .collect();
        // `LightningBolt`: AABB 6×9×6 от точки удара (x±3, y−3…+6, z±3).
        let lo = [pos[0] - 3.0, pos[1] - 3.0, pos[2] - 3.0];
        let hi = [pos[0] + 3.0, pos[1] + 6.0, pos[2] + 3.0];
        for (uuid, feet) in players {
            let plo = [feet[0] - 0.3, feet[1], feet[2] - 0.3];
            let phi = [feet[0] + 0.3, feet[1] + 1.8, feet[2] + 0.3];
            if (0..3).all(|i| plo[i] < hi[i] && phi[i] > lo[i]) {
                self.push_control(
                    uuid,
                    Control::Hurt(
                        5.0,
                        Cause::Typed("minecraft:lightning_bolt"),
                        Some(pos),
                        0.0,
                        0,
                        crate::survival::Blame::NONE,
                    ),
                );
            }
        }
        self.lightning_mobs(pos, id);
        if target == at && !self.ignite_cancelled(at, "LIGHTNING", None, None) {
            self.ignite_at(at, 0);
        }
        (id, target)
    }

    pub(super) fn tick_lightning(&self) {
        let now = self.game_time.load(Ordering::Relaxed);
        let mut flashes = self.sim().lightning.lock().unwrap();
        let expired: Vec<_> = flashes
            .iter()
            .filter(|(_, due, _)| *due <= now)
            .map(|(id, _, _)| *id)
            .collect();
        flashes.retain(|(_, due, _)| *due > now);
        drop(flashes);
        if !expired.is_empty() {
            self.hub.remove_tracked(&expired);
        }
    }

    /// `LightningRodBlock.onLightningStrike`: стержень включился на 8 тиков.
    ///
    /// Событие `3002` — искры на стороне клиента, данные — ось `facing`.
    /// Соседи обновляются в сторону `facing.getOpposite()`: сигнал идёт в
    /// блок, на котором стержень закреплён.
    pub(super) fn lightning_rod_strike(&self, pos: [i32; 3]) {
        let pl = &self.survival.placement;
        let Some(state) = self.block(pos) else { return };
        if !crate::redstone::is_lightning_rod(self.state_name(state)) {
            return;
        }
        let Some(on) = pl.with_prop(state, "powered", "true") else {
            return;
        };
        self.set_block(pos, on);
        // `updateNeighbours`: только блок за стержнем.
        self.lightning_rod_neighbours(pos, on);
        self.schedule(pos, crate::redstone::LIGHTNING_ROD_TICKS);
        // `levelEvent(3002, pos, axis.ordinal())`: 0 — X, 1 — Y, 2 — Z.
        let axis = match pl.prop(on, "facing") {
            Some("east" | "west") => 0,
            Some("north" | "south") => 2,
            _ => 1,
        };
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 3002, pos, axis, false),
        );
    }

    /// `LightningRodBlock.updateNeighbours`: блок в стороне, противоположной
    /// `facing`, то есть опора стержня.
    pub(super) fn lightning_rod_neighbours(&self, pos: [i32; 3], state: u32) {
        let Some(facing) = self.survival.placement.prop(state, "facing") else {
            return;
        };
        let dir = crate::redstone::hook_reaches(facing);
        let back = crate::redstone::place(pos, crate::redstone::opposite(dir), 1);
        self.redstone_update(&crate::redstone::around(back));
        // Сам стержень тоже меняет слабый выход — соседи читают его.
        self.redstone_update(&crate::redstone::around(pos));
    }

    /// Удар молнии в `pos`: если рядом (в радиусе 128) есть молниеотвод, он
    /// принимает разряд (`LightningBolt` ищет стержень в своём радиусе).
    ///
    /// Возвращает позицию стержня, если разряд принят. Это и есть точка
    /// входа для молнии: её вызывает тик грозы и команды/плагины.
    pub fn lightning_strike(&self, pos: [i32; 3]) -> Option<[i32; 3]> {
        let Some(rod) = self.nearest_lightning_rod(pos) else {
            self.emit_vibration(
                [
                    pos[0] as f64 + 0.5,
                    pos[1] as f64 + 0.5,
                    pos[2] as f64 + 0.5,
                ],
                "minecraft:lightning_strike",
            );
            return None;
        };
        self.emit_vibration(
            [
                rod[0] as f64 + 0.5,
                rod[1] as f64 + 0.5,
                rod[2] as f64 + 0.5,
            ],
            "minecraft:lightning_strike",
        );
        self.lightning_rod_strike(rod);
        Some(rod)
    }

    /// Ближайший молниеотвод в радиусе `LIGHTNING_ROD_RANGE`.
    ///
    /// Кандидаты собираются обходом куба: стержней в мире единицы, а полного
    /// индекса по блокам нет. Выбор ближайшего — `redstone::nearest_rod`,
    /// чтобы правило «только сверху и ближайший» проверялось тестом.
    pub(super) fn nearest_lightning_rod(&self, pos: [i32; 3]) -> Option<[i32; 3]> {
        let range = crate::redstone::LIGHTNING_ROD_RANGE;
        let mut rods = Vec::new();
        for dx in -range..=range {
            for dz in -range..=range {
                for dy in 0..(range / 2) {
                    let p = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
                    let Some(state) = self.block(p) else { continue };
                    if crate::redstone::is_lightning_rod(self.state_name(state)) {
                        rods.push(p);
                    }
                }
            }
        }
        crate::redstone::nearest_rod(pos, &rods).map(|i| rods[i])
    }
}
