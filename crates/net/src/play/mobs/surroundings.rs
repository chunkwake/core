//! Блоки вокруг моба: пчёлы, лягушки, звери, двери.

use super::*;

/// Правка блока пчелой, отложенная до конца прохода по мобам.
pub(super) enum BeeWork {
    /// Опылённая культура: клетка и новое состояние.
    Grow([i32; 3], u32),
    /// Вход в улей: клетка и NBT пчелы.
    Hive([i32; 3], Compound),
    /// Вход, о котором сперва спрашивают плагины: пчела ещё в мире.
    AskHive(i32, [i32; 3], Compound),
}

#[own_unit]
impl PlayPlan {
    /// Коробки коллизии блока для моба: `getCollisionShape` 26.3.
    ///
    /// Формы берутся из отчёта `shapes.csv` (`BlockPhysics`), а без него —
    /// старый грубый вариант: всё твёрдое — полный куб, жидкости и
    /// заменяемое — ничего.
    pub(in crate::play) fn shape_at(&self, s: Option<u32>, _: [i32; 3]) -> &[[f64; 6]] {
        let Some(s) = s else {
            // Ниже дна мира пусто: туда падают и гибнут от пустоты.
            return &[];
        };
        if let Some(p) = self.survival.physics.as_deref() {
            return p.boxes_of(s);
        }
        // Без `shapes.csv`: всё твёрдое — полный куб. Флаг считается при
        // сборке мира по именам, сравнения строк здесь нет.
        if chunkwake_world::has_flag(s, chunkwake_world::flags::SOLID) {
            mb::FULL
        } else {
            &[]
        }
    }

    /// Как смягчает падение блок, на который встало тело (`getOnPosLegacy`).
    pub(in crate::play) fn landing(
        &self,
        w: &WorldView<'_>,
        pos: [f64; 3],
        width: f64,
    ) -> mb::Landing {
        self.surface(w.block(self.on_cell(w, pos, width, f64::from(0.2f32))))
            .fall
    }

    /// `Entity.getOnPos(down)` в мире `w`.
    pub(in crate::play) fn on_cell(
        &self,
        w: &WorldView<'_>,
        pos: [f64; 3],
        width: f64,
        down: f64,
    ) -> [i32; 3] {
        self.on_cells(w, pos, width, [down])[0]
    }

    /// То же для нескольких `down` с одним поиском опоры.
    pub(in crate::play) fn on_cells<const N: usize>(
        &self,
        w: &WorldView<'_>,
        pos: [f64; 3],
        width: f64,
        down: [f64; N],
    ) -> [[i32; 3]; N] {
        let shape = |c: [i32; 3]| self.shape_at(w.block(c), c);
        let world = mb::World {
            shape: &shape,
            water: &|_| false,
            cell: None,
            info: None,
            surface: None,
            min_y: self.min_y(),
        };
        let hold = mb::support(pos, width, &world);
        down.map(|down| mb::on_cell_of(hold, pos, down, &world))
    }

    /// Клетка поиска пути: из таблицы состояний, без неё — по форме и воде.
    pub(super) fn cell_at(&self, s: Option<u32>, c: [i32; 3]) -> mb::path::Cell {
        use mb::path::{Cell, PathType};
        let Some(s) = s else {
            return if c[1] < self.min_y() {
                Cell {
                    kind: PathType::Blocked,
                    flags: Cell::SOLID,
                }
            } else {
                Cell::AIR_CELL
            };
        };
        if let Some(t) = self.survival.path_cells.as_deref()
            && let Some(&cell) = t.get(s as usize)
        {
            return cell;
        }
        if self.water_at(Some(s)) {
            Cell {
                kind: PathType::Water,
                flags: Cell::LAND,
            }
        } else if self.shape_at(Some(s), c).is_empty() {
            Cell::AIR_CELL
        } else {
            Cell {
                kind: PathType::Blocked,
                flags: Cell::SOLID,
            }
        }
    }

    /// Вода ли в блоке (`state_fluid`).
    /// `Dolphin.ItemGoal`/`PlayWithItemsGoal`: подобрать ближайший предмет
    /// в 8 блоках, поносить 100–160 тиков и выбросить.
    pub(super) fn dolphin_item_tick(&self, m: &mut Mob) {
        if let Some(stack) = m.carried_item {
            if m.play_ticks > 0 {
                m.play_ticks -= 1;
                return;
            }
            m.carried_item = None;
            let vel = [
                rand::random::<f64>() * 0.2 - 0.1,
                0.2,
                rand::random::<f64>() * 0.2 - 0.1,
            ];
            self.drop_item(m.pos, vel, stack, std::time::Duration::ZERO);
            return;
        }
        if let Some(id) = m.item_target_id {
            let hit = {
                let dropped = self.sim().dropped.lock().unwrap();
                dropped.get(&id).map(|d| (d.pos, d.stack))
            };
            let Some((pos, stack)) = hit else {
                m.item_target = None;
                m.item_target_id = None;
                return;
            };
            m.item_target = Some(pos);
            if crate::mobs::dist2(pos, m.pos) < 4.0 {
                self.sim().dropped.lock().unwrap().remove(&id);
                self.hub.remove_tracked(&[id]);
                self.mark_drops_dirty();
                m.item_target = None;
                m.item_target_id = None;
                m.carried_item = Some(stack);
                m.play_ticks = 100 + rand::random::<u32>() % 61;
            }
            return;
        }
        let near = {
            let dropped = self.sim().dropped.lock().unwrap();
            dropped
                .iter()
                .filter(|(_, d)| crate::mobs::dist2(d.pos, m.pos) <= 8.0 * 8.0)
                .min_by(|a, b| {
                    crate::mobs::dist2(a.1.pos, m.pos)
                        .total_cmp(&crate::mobs::dist2(b.1.pos, m.pos))
                })
                .map(|(&id, d)| (id, d.pos))
        };
        if let Some((id, pos)) = near {
            m.item_target_id = Some(id);
            m.item_target = Some(pos);
        }
    }

    /// `BeehiveBlockEntity.addOccupant`: пчела входит в улей, её NBT остаётся
    /// в `bees`; мёд прибавляется на 1 (до 5).
    pub(super) fn bee_enter_hive(&self, hive: [i32; 3], data: Compound) {
        let mut be = self
            .block_entity(hive)
            .unwrap_or(chunkwake_world::BlockEntity {
                id: "minecraft:beehive".into(),
                nbt: Compound::new(),
            });
        let mut list = match be.nbt.get("bees") {
            Some(Tag::List(list)) => list.clone(),
            _ => Vec::new(),
        };
        list.push(Tag::Compound(Compound::from([(
            "entity_data".into(),
            Tag::Compound(data),
        )])));
        be.nbt.insert("bees".into(), Tag::List(list));
        self.set_block_entity(hive, Some(be));
        if let Some(s) = self.block(hive) {
            let level = self
                .survival
                .placement
                .prop(s, "honey_level")
                .and_then(|v| v.parse::<u8>().ok())
                .unwrap_or(0);
            if level < 5
                && let Some(next) =
                    self.survival
                        .placement
                        .with_prop(s, "honey_level", &(level + 1).to_string())
            {
                self.set_block(hive, next);
            }
        }
    }

    /// Ближайший цветок (`#minecraft:flowers`) в радиусе 5 для `BeePollinateGoal`.
    pub(super) fn bee_flower(&self, w: &WorldView<'_>, m: &Mob) -> Option<[i32; 3]> {
        let flowers = self.survival.block_tags.get("minecraft:flowers")?;
        let b = [
            m.pos[0].floor() as i32,
            m.pos[1].floor() as i32,
            m.pos[2].floor() as i32,
        ];
        let mut best = None;
        let mut best_d = f64::MAX;
        for dx in -5..=5 {
            for dy in -3..=3 {
                for dz in -5..=5 {
                    let p = [b[0] + dx, b[1] + dy, b[2] + dz];
                    let Some(s) = w.block(p) else { continue };
                    if !flowers.contains(self.state_name(s)) {
                        continue;
                    }
                    let d = f64::from(dx * dx + dy * dy + dz * dz);
                    if d < best_d {
                        best_d = d;
                        best = Some(p);
                    }
                }
            }
        }
        best
    }

    /// `MoveToBlockGoal.findNearestBlock` зомби: черепашье яйцо под открытым
    /// местом в 24 блоках вбок и 3 по высоте. Обходятся только секции с яйцами.
    pub(super) fn turtle_egg_near(&self, w: &WorldView<'_>, at: [f64; 3]) -> Option<[i32; 3]> {
        const SIDE: i32 = 23;
        let egg = |s: u32| self.state_name(s) == "minecraft:turtle_egg";
        let b = at.map(|v| v.floor() as i32);
        // Порядок ванили: слои 0, 1, -1, …, затем квадраты всё шире.
        let turn = |v: i32| if v > 0 { v * 2 - 1 } else { -v * 2 };
        let mut best: Option<([i32; 4], [i32; 3])> = None;
        for cx in (b[0] - SIDE) >> 4..=(b[0] + SIDE) >> 4 {
            for cz in (b[2] - SIDE) >> 4..=(b[2] + SIDE) >> 4 {
                let Some(column) = w.column(cx, cz) else {
                    continue;
                };
                for i in column.sections_with(chunkwake_world::Mark::TurtleEgg, egg) {
                    let base = w.min_y + i as i32 * 16;
                    let (low, high) = (base.max(b[1] - 4), (base + 15).min(b[1] + 2));
                    for y in low..=high {
                        for z in (cz * 16).max(b[2] - SIDE)..=(cz * 16 + 15).min(b[2] + SIDE) {
                            for x in (cx * 16).max(b[0] - SIDE)..=(cx * 16 + 15).min(b[0] + SIDE) {
                                let d = [x - b[0], y - b[1] + 1, z - b[2]];
                                let ring = d[0].abs().max(d[2].abs());
                                let key = [turn(d[1]), ring, turn(d[0]), turn(d[2])];
                                if best.is_some_and(|(k, _)| k <= key)
                                    || !w.block([x, y, z]).is_some_and(egg)
                                {
                                    continue;
                                }
                                let open = |dy| {
                                    w.block([x, y + dy, z])
                                        .is_some_and(|s| self.state_name(s).ends_with(":air"))
                                };
                                if open(1) && open(2) {
                                    best = Some((key, [x, y, z]));
                                }
                            }
                        }
                    }
                }
            }
        }
        best.map(|(_, p)| p)
    }

    /// Крошки яйца под ногами зомби.
    pub(super) fn egg_crumbs(&self, at: [i32; 3]) {
        let (Some(particle), Some(item)) = (
            self.particle_id("minecraft:item"),
            self.item_id("minecraft:egg"),
        ) else {
            return;
        };
        let mut body = chunkwake_protocol::Writer::new();
        // `ItemParticleOption`: `ItemStackTemplate` — предмет, число, правки.
        body.var_int(item).var_int(1).var_int(0).var_int(0);
        let [x, y, z] = at.map(f64::from);
        let side = || (rand::random::<f32>() - 0.5) * 0.08;
        self.hub.send(
            None,
            chunkwake_protocol::play::level_particles_with(
                self.ids.level_particles,
                particle,
                Some(&body.buf),
                false,
                [x + 0.5, y + 0.7, z + 0.5],
                [side(), side(), side()],
                0.15,
                3,
            ),
        );
    }

    /// Зомби дотоптал яйцо: `EntityInteractEvent`, затем блок исчезает.
    pub(super) fn egg_gone(&self, id: i32, at: [i32; 3]) {
        let is_egg = |s: u32| self.state_name(s) == "minecraft:turtle_egg";
        if !self.block(at).is_some_and(is_egg) {
            return;
        }
        let species = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| e.mob.species);
        let Some(species) = species else { return };
        if self.step_cancelled(&crate::play::entity_events::mob_token(id, species), at) {
            return;
        }
        self.set_block(at, 0);
        self.hub.send(
            None,
            chunkwake_protocol::play::block_update(self.ids.block_update, at, 0),
        );
        if let Some(particle) = self.particle_id("minecraft:poof") {
            let [x, y, z] = at.map(f64::from);
            for _ in 0..20 {
                let push = || (rand::random::<f32>() + rand::random::<f32>() - 1.0) * 0.05;
                self.hub.send(
                    None,
                    chunkwake_protocol::play::level_particles(
                        self.ids.level_particles,
                        particle,
                        false,
                        [x + 0.5, y, z + 0.5],
                        [push(), push(), push()],
                        0.15,
                        1,
                    ),
                );
            }
        }
        let pitch = 0.9 + rand::random::<f32>() * 0.2;
        self.block_sound(None, "minecraft:entity.turtle.egg_break", at, 0.7, pitch);
    }

    /// `BeeGrowCropGoal`: с шансом 0.3 раз в 20 тиков поднимает на 1 возраст
    /// культуры из `#minecraft:bee_growables`.
    pub(super) fn bee_grow_crop(&self, w: &WorldView<'_>, m: &Mob) -> Option<([i32; 3], u32)> {
        if !m.has_nectar
            || m.crops_grown >= 10
            || !m.tick_count.is_multiple_of(20)
            || rand::random::<f32>() >= 0.3
        {
            return None;
        }
        let growables = self.survival.block_tags.get("minecraft:bee_growables")?;
        let b = [
            m.pos[0].floor() as i32,
            m.pos[1].floor() as i32,
            m.pos[2].floor() as i32,
        ];
        for dy in 1..=2 {
            let p = [b[0], b[1] - dy, b[2]];
            let Some(s) = w.block(p) else { continue };
            let name = self.state_name(s);
            if !growables.contains(name) {
                continue;
            }
            let Some(age) = self
                .survival
                .placement
                .prop(s, "age")
                .and_then(|v| v.parse::<u8>().ok())
            else {
                continue;
            };
            let Some(next_age) = bee_crop_next_age(name, age) else {
                continue;
            };
            let next = self
                .survival
                .placement
                .with_prop(s, "age", &next_age.to_string());
            if let Some(next) = next {
                return Some((p, next));
            }
        }
        None
    }

    pub(in crate::play) fn water_at(&self, s: Option<u32>) -> bool {
        let Some(s) = s else { return false };
        match self.mob_cells().get(s as usize) {
            Some(c) => c.water,
            None => crate::fluids::state_fluid(&self.survival.placement, s)
                .is_some_and(|f| f.kind == crate::fluids::Kind::Water),
        }
    }

    /// `FrogAi.TryLaySpawnOnFluidNearLand`: беременная лягушка на земле
    /// ставит икру в соседнюю воду, если сверху свободно.
    pub(in crate::play) fn tick_pregnant_frogs(&self) {
        let frogs: Vec<([f64; 3], i32)> = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.iter()
                .filter(|(_, e)| {
                    e.mob.alive()
                        && e.mob.species == Species::Frog
                        && e.mob.frog_pregnant
                        && e.mob.on_ground
                        && !e.mob.in_water
                })
                .map(|(&id, e)| (e.mob.pos, id))
                .collect()
        };
        if frogs.is_empty() {
            return;
        }
        let Some(&spawn) = self.survival.block_defaults.get("minecraft:frogspawn") else {
            return;
        };
        let feet = |p: [f64; 3]| {
            [
                p[0].floor() as i32,
                p[1].floor() as i32,
                p[2].floor() as i32,
            ]
        };
        for (pos, id) in frogs {
            let below = feet(pos);
            let below = [below[0], below[1] - 1, below[2]];
            for [dx, dz] in [[0, -1], [1, 0], [0, 1], [-1, 0]] {
                let water = [below[0] + dx, below[1], below[2] + dz];
                if !self.block(water).is_some_and(|s| self.water_at(Some(s))) {
                    continue;
                }
                let site = [water[0], water[1] + 1, water[2]];
                if !self.block(site).is_some_and(|s| {
                    matches!(
                        self.state_name(s),
                        "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
                    )
                }) {
                    continue;
                }
                self.set_block(site, spawn);
                self.play_sound(
                    None,
                    "minecraft:entity.frog.lay_spawn",
                    crate::sounds::BLOCKS,
                    pos,
                    1.0,
                    1.0,
                );
                self.emit_vibration(pos, "minecraft:block_place");
                if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
                    e.mob.frog_pregnant = false;
                }
                break;
            }
        }
    }

    /// `FrogspawnBlock.canSurvive`/`mayPlaceOn`.
    pub(in crate::play) fn frogspawn_survives(&self, pos: [i32; 3]) -> bool {
        let below = [pos[0], pos[1] - 1, pos[2]];
        let below_ok = self.block(below).is_some_and(|s| {
            self.water_at(Some(s))
                || self
                    .survival
                    .block_tags
                    .get("minecraft:supports_frogspawn")
                    .is_some_and(|t| t.contains(self.state_name(s)))
        });
        let fluid_free = self
            .block(pos)
            .is_none_or(|s| crate::fluids::state_fluid(&self.survival.placement, s).is_none());
        below_ok && fluid_free
    }

    /// `FrogspawnBlock.hatchFrogspawn`: 2–5 головастиков и звук.
    pub(in crate::play) fn hatch_frogspawn(&self, pos: [i32; 3]) {
        let air = self.survival.block_defaults.get("minecraft:air").copied();
        if let Some(air) = air {
            self.set_block(pos, air);
        }
        self.play_sound(
            None,
            "minecraft:block.frogspawn.hatch",
            crate::sounds::BLOCKS,
            [
                f64::from(pos[0]) + 0.5,
                f64::from(pos[1]) + 0.5,
                f64::from(pos[2]) + 0.5,
            ],
            1.0,
            1.0,
        );
        let count = crate::mobs::frogspawn_tadpole_count(rand::random());
        for _ in 0..count {
            let at = [
                f64::from(pos[0]) + crate::mobs::frogspawn_offset(rand::random()),
                f64::from(pos[1]) - 0.5,
                f64::from(pos[2]) + crate::mobs::frogspawn_offset(rand::random()),
            ];
            let yaw = 1.0 + (rand::random::<u32>() % 360) as f32;
            self.spawn_mob_with(Species::Tadpole, at, yaw, false, Some("BREEDING"), |m| {
                m.persistent = true
            });
        }
    }

    /// Лут и опыт умершего моба (`LivingEntity.dropAllDeathLoot`).
    /// `CopperGolem`: поставить статую на месте голема и выронить предмет.
    pub(super) fn golem_statue(&self, m: &Mob) {
        let pos = [
            m.pos[0].floor() as i32,
            m.pos[1].floor() as i32,
            m.pos[2].floor() as i32,
        ];
        let pl = &self.survival.placement;
        let water = self
            .block(pos)
            .and_then(|s| crate::fluids::state_fluid(pl, s))
            .is_some_and(|f| f.kind == crate::fluids::Kind::Water);
        let replaceable = self.block(pos).is_some_and(|s| {
            matches!(
                self.state_name(s),
                "minecraft:air" | "minecraft:water" | "minecraft:cave_air" | "minecraft:void_air"
            )
        });
        if replaceable
            && let Some(mut st) = pl.default_state("minecraft:oxidized_copper_golem_statue")
        {
            let pose =
                ["standing", "sitting", "running", "star"][rand::random::<u32>() as usize % 4];
            for (key, value) in [
                ("copper_golem_pose", pose),
                ("facing", statue_facing(m.yaw)),
                ("waterlogged", if water { "true" } else { "false" }),
            ] {
                if let Some(next) = pl.with_prop(st, key, value) {
                    st = next;
                }
            }
            self.set_block(pos, st);
        }
        if let Some(stack) = m.item(0) {
            self.drop_item(m.pos, [0.0; 3], stack, items::BLOCK_DELAY);
        }
    }

    /// Поведение животных поверх ИИ: яйца куриц и взросление детёнышей.
    pub(in crate::play) fn tick_animals(&self) {
        let simulated = self.simulated_set();
        if simulated.is_empty()
            && self.hub.players.lock().unwrap().is_empty()
            && self.sim().forced.lock().unwrap().is_empty()
        {
            return;
        }
        let mut eggs = Vec::new();
        let mut grown = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter_mut() {
                let m = &mut e.mob;
                if !m.alive() {
                    continue;
                }
                // Вне симуляции животное не стареет и не несётся.
                if !simulated.is_empty()
                    && !simulated.contains(&(
                        (m.pos[0].floor() as i32) >> 4,
                        (m.pos[2].floor() as i32) >> 4,
                    ))
                {
                    continue;
                }
                if m.age == -1 {
                    grown.push(id);
                }
                // `Chicken.aiStep`: яйцо раз в 6000–11999 тиков.
                if let Some(item) = m.tick_chicken_egg() {
                    eggs.push((m.pos, m.uuid, item));
                }
            }
        }
        for (pos, source, item) in eggs {
            let Some(egg) = self.item_id(item) else {
                continue;
            };
            self.drop_item(pos, popped(), Stack::new(egg, 1), items::BLOCK_DELAY);
            self.play_sound(
                None,
                "minecraft:entity.chicken.egg",
                crate::sounds::NEUTRAL,
                pos,
                1.0,
                mob_pitch("minecraft:entity.chicken.egg", false),
            );
            self.emit_vibration_from(pos, "minecraft:entity_place", Uuid::from_u128(source));
        }
        for id in grown {
            self.refresh_mob(id);
        }
    }

    /// `BreakDoorGoal`: дверь сломана — обе половины, `block_update` зрителям,
    /// звук удара (`levelEvent 1021`) и частицы разрушения (`2001`).
    pub(super) fn break_mob_door(&self, pos: [i32; 3]) {
        let Some(state) = self.block(pos) else {
            return;
        };
        let name = self.state_name(state).to_owned();
        if !name.ends_with("_door") {
            return;
        }
        let Some(offset) = self.survival.placement.partner(state) else {
            return;
        };
        let other = [pos[0] + offset[0], pos[1] + offset[1], pos[2] + offset[2]];
        let Some(air) = self.survival.block_defaults.get("minecraft:air").copied() else {
            return;
        };
        let mut changed = vec![(pos, state)];
        if let Some(s) = self.block(other)
            && self.survival.placement.name(s) == Some(name.as_str())
        {
            changed.push((other, s));
        }
        let _edit = self.world_edit.lock().unwrap();
        for (p, _) in changed {
            self.set_block(p, air);
            self.hub.send(
                None,
                play::block_update(self.ids.block_update, p, air as i32),
            );
        }
        // Ваниль: `levelEvent 2001` только в точке `removeBlock` (верхняя
        // половина), вторая убирается `updateShape`.
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 2001, pos, state as i32, false),
        );
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 1021, pos, 0, false),
        );
    }
}

/// `CropBlock.getStateForAge(age + 1)` для тега `bee_growables`.
pub(super) fn bee_crop_next_age(name: &str, age: u8) -> Option<u8> {
    let max = crate::plants::age_limit(name)?;
    (age < max).then_some(age + 1)
}

/// `Direction.fromYRot`: 0 — юг, 90 — запад, 180 — север, 270 — восток.
pub(super) fn statue_facing(yaw: f32) -> &'static str {
    match ((yaw.rem_euclid(360.0) + 45.0) / 90.0) as i32 % 4 {
        0 => "south",
        1 => "west",
        2 => "north",
        _ => "east",
    }
}
