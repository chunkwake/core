//! Случайные тики блоков.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Случайные выборки активных секций для растений, листвы и поджога лавой.
    /// Маска состояний со случайным тиком; строится один раз.
    pub(super) fn random_ticking_mask(&self) -> &[bool] {
        self.random_ticking.get_or_init(|| {
            (0..self.survival.block_names.len() as u32)
                .map(|state| {
                    let name = self.state_name(state);
                    let copper = !is_copper_chest(name)
                        && self
                            .survival
                            .transforms
                            .weathering
                            .get(name)
                            .is_some_and(|w| w.1.is_some());
                    // `LeavesBlock.isRandomlyTicking`: только распадающаяся.
                    if name.ends_with("_leaves")
                        && self.survival.placement.prop(state, "distance").is_some()
                    {
                        return self.is_kind(state, kinds::DECAYING);
                    }
                    name == "minecraft:lava"
                        || copper
                        || crate::plants::random_tick_candidate(name)
                        || (name == "minecraft:chorus_flower"
                            && self
                                .survival
                                .placement
                                .prop(state, "age")
                                .and_then(|age| age.parse::<u8>().ok())
                                .is_none_or(|age| age < 5))
                        || name == "minecraft:budding_amethyst"
                        || name == "minecraft:nether_portal"
                        // `RedStoneOreBlock.isRandomlyTicking`: только горящая.
                        || (minerals::is_redstone_ore(name)
                            && self.survival.placement.prop(state, "lit") == Some("true"))
                })
                .collect()
        })
    }

    /// Прогревает таблицы состояний до приёма игроков: иначе первый вход
    /// собирает их в тике и даёт всплеск MSPT.
    pub fn warm(&self) {
        let _ = self.mob_cells();
        let _ = self.kinds();
        let _ = self.random_ticking_mask();
        let _ = self.blocks_precipitation(0);
    }

    pub(super) fn tick_random_blocks(&self) {
        let speed = self.vars.number("random_tick_speed").clamp(0, 4096) as usize;
        if speed == 0 {
            return;
        }
        let simulated = self.block_ticking_set();
        if simulated.is_empty() {
            return;
        }
        let ticking = self.random_ticking_mask();
        let ticks = |state: u32| ticking.get(state as usize).copied().unwrap_or(false);
        // Выборка и решение по дёрну только читают мир: чанки делятся между
        // потоками тика. Мир меняется после, по одной клетке.
        let mut chunks: Vec<(i32, i32)> = simulated.iter().copied().collect();
        let darken = self.sky_dimming();
        let parts = self.with_world(|w| {
            let seed = w.seed();
            crate::par::chunks(&mut chunks, random_tick_part(speed), |part| {
                let w = &seed.view();
                let mut out: Vec<([i32; 3], u32, Option<Soil>)> = Vec::new();
                let mut rng = rand::thread_rng();
                // Номер клетки — 12 равномерных бит; из одного `u64` их пять.
                let (mut bits, mut left) = (0u64, 0u32);
                let mut cell = || {
                    if left == 0 {
                        bits = rand::RngCore::next_u64(&mut rng);
                        left = 5;
                    }
                    let i = (bits & 4095) as usize;
                    bits >>= 12;
                    left -= 1;
                    i
                };
                let mut hit = |[cx, base_y, cz]: [i32; 3], i: usize, state: u32| {
                    let p = [
                        cx * 16 + (i & 15) as i32,
                        base_y + (i >> 8) as i32,
                        cz * 16 + ((i >> 4) & 15) as i32,
                    ];
                    let soil = spreads_as_soil(self.state_name(state))
                        .then(|| self.soil_decision(w, p, darken));
                    if !matches!(soil, Some(Soil::Keep)) {
                        out.push((p, state, soil));
                    }
                };
                // Чанков сотни, и их память между тиками остывает: каждый шаг
                // запрашивает своё звено сразу для пачки.
                let mut lucky: Vec<(&chunkwake_world::Section, [i32; 3], u16)> = Vec::new();
                let mut columns: Vec<((i32, i32), &ChunkColumn)> = Vec::new();
                for batch in part.chunks(64) {
                    columns.clear();
                    columns.extend(batch.iter().filter_map(|&at| {
                        let (column, _) = w.columns.get(&at)?;
                        chunkwake_world::prefetch(column);
                        Some((at, column))
                    }));
                    for (_, column) in &columns {
                        column
                            .ticking_cells(ticks)
                            .iter()
                            .step_by(16)
                            .for_each(chunkwake_world::prefetch);
                    }
                    for &((cx, cz), column) in &columns {
                        for &(sy, count) in column.ticking_cells(ticks) {
                            let section = &column.sections[usize::from(sy)];
                            let at = [cx, w.min_y + i32::from(sy) * 16, cz];
                            // Выборок больше, чем состояний: быстрее по клеткам.
                            if speed > 16 {
                                section
                                    .sample(speed, ticks, &mut cell, |i, state| hit(at, i, state));
                                continue;
                            }
                            // Из 4096 клеток тикают `count`: сначала жребий,
                            // и только попадание читает секцию.
                            for _ in 0..speed {
                                if cell() < usize::from(count) {
                                    chunkwake_world::prefetch(section);
                                    lucky.push((section, at, count));
                                }
                            }
                        }
                    }
                    for stage in 0..2 {
                        for (section, ..) in &lucky {
                            section.prefetch(stage, 0);
                        }
                    }
                    for (section, at, count) in lucky.drain(..) {
                        if let Some((i, state)) = section.pick_state(count, ticks, &mut cell) {
                            hit(at, i, state);
                        }
                    }
                }
                out
            })
        });
        for (p, state, soil) in parts.into_iter().flatten() {
            match soil {
                Some(soil) => {
                    if self.block(p) == Some(state) {
                        self.apply_soil(p, state, soil);
                    }
                }
                None => self.random_tick_block(p, state),
            }
        }
    }

    /// `BlockState.randomTick` одной клетки; состояние могло смениться с выборки.
    pub(crate) fn random_tick_block(&self, p: [i32; 3], sampled_state: u32) {
        if self.block(p) != Some(sampled_state) {
            return;
        }
        if self.is_kind(sampled_state, kinds::DECAYING) {
            self.leaves_decay(p, sampled_state);
            return;
        }
        if self.tick_mineral(p, sampled_state) {
            return;
        }
        if self.is_kind(sampled_state, kinds::WEATHERING) {
            self.tick_weathering(p, sampled_state);
            return;
        }
        if self.state_name(sampled_state) == "minecraft:nether_portal" {
            self.portal_piglin(p);
            return;
        }
        if self.state_name(sampled_state) == dried_ghast::NAME {
            self.soak_dried_ghast(p, sampled_state);
            return;
        }
        if self.state_name(sampled_state) == "minecraft:turtle_egg" {
            self.tick_turtle_egg(p, sampled_state);
            return;
        }
        if !self.is_kind(sampled_state, kinds::LAVA) {
            self.tick_plant(p, sampled_state);
            return;
        }
        let target = crate::redstone::step(p, rand::random::<usize>() % 6);
        if self.fire_fuel(target).is_some() {
            let above = [target[0], target[1] + 1, target[2]];
            if self
                .block(above)
                .is_some_and(|s| self.state_name(s).ends_with(":air"))
                && !self.fire_rained_on(above)
                && !self.ignite_cancelled(above, "LAVA", Some(p), None)
            {
                self.ignite_at(above, 0);
            }
        } else if self
            .block(target)
            .is_some_and(|s| self.state_name(s).ends_with(":air"))
            && !self.fire_rained_on(target)
            && !self.ignite_cancelled(target, "LAVA", Some(p), None)
        {
            self.ignite_at(target, 0);
        }
    }

    /// `TurtleEggBlock.randomTick`: трещина (hatch 0→1→2), затем вылупление
    /// `eggs` детёнышей черепахи с `home_pos` в клетке яйца.
    pub(super) fn tick_turtle_egg(&self, pos: [i32; 3], state: u32) {
        let prop = |key: &str| {
            self.survival
                .placement
                .prop(state, key)
                .and_then(|v| v.parse::<u8>().ok())
        };
        let hatch = prop("hatch").unwrap_or(0);
        let eggs = prop("eggs").unwrap_or(1).clamp(1, 4);
        let day = self.day_time.load(Ordering::Relaxed);
        if rand::random::<f32>() >= crate::plants::turtle_hatch_chance(day) {
            return;
        }
        let below = [pos[0], pos[1] - 1, pos[2]];
        let on_sand = self.block(below).is_some_and(|s| {
            self.survival
                .block_tags
                .get("minecraft:sand")
                .is_some_and(|tag| tag.contains(self.state_name(s)))
        });
        if !on_sand {
            return;
        }
        let sound_pos = [
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]) + 0.5,
            f64::from(pos[2]) + 0.5,
        ];
        let pitch = 0.9 + rand::random::<f32>() * 0.2;
        if hatch < 2 {
            self.play_sound(
                None,
                "minecraft:entity.turtle.egg_crack",
                crate::sounds::BLOCKS,
                sound_pos,
                0.7,
                pitch,
            );
            if let Some(next) =
                self.survival
                    .placement
                    .with_prop(state, "hatch", &(hatch + 1).to_string())
            {
                self.set_block(pos, next);
                self.hub.send(
                    None,
                    play::block_update(self.ids.block_update, pos, next as i32),
                );
            }
            return;
        }
        self.play_sound(
            None,
            "minecraft:entity.turtle.egg_hatch",
            crate::sounds::BLOCKS,
            sound_pos,
            0.7,
            pitch,
        );
        self.set_block(pos, AIR);
        self.hub.send(
            None,
            play::block_update(self.ids.block_update, pos, AIR as i32),
        );
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 2001, pos, state as i32, false),
        );
        for i in 0..eggs {
            let at = [
                f64::from(pos[0]) + 0.3 + f64::from(i) * 0.2,
                f64::from(pos[1]),
                f64::from(pos[2]) + 0.3,
            ];
            self.spawn_mob_with(
                crate::mobs::Species::Turtle,
                at,
                0.0,
                true,
                Some("BREEDING"),
                |m| {
                    m.turtle_home = Some(pos);
                },
            );
        }
    }
}
