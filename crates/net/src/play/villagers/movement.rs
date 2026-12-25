//! Ходьба, плавание, прогулки.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `InsideBrownianWalk`: под крышей выбирает случайную точку в кубе 3×3×3,
    /// где неба не видно, есть опора и нет коллизии.
    pub(super) fn inside_brownian_target(
        base: [i32; 3],
        can_see_sky: impl Fn([f64; 3]) -> bool,
        standable: impl Fn([i32; 3]) -> bool,
        mut next: impl FnMut(usize) -> usize,
    ) -> Option<[f64; 3]> {
        let center = |c: [i32; 3]| {
            [
                f64::from(c[0]) + 0.5,
                f64::from(c[1]),
                f64::from(c[2]) + 0.5,
            ]
        };
        if can_see_sky(center(base)) {
            return None;
        }
        let mut cells = Vec::with_capacity(27);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    cells.push([base[0] + dx, base[1] + dy, base[2] + dz]);
                }
            }
        }
        for i in (1..cells.len()).rev() {
            let j = next(i + 1).min(i);
            cells.swap(i, j);
        }
        cells
            .into_iter()
            .find(|&c| !can_see_sky(center(c)) && standable(c))
            .map(center)
    }

    /// `InsideBrownianWalk.create(speed)`: под крышей — шаг в случайную
    /// клетку 3×3×3 с опорой и без видимого неба.
    pub(super) fn inside_brownian_point(&self, pos: [f64; 3]) -> Option<[f64; 3]> {
        let base = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        Self::inside_brownian_target(
            base,
            |p| self.can_see_sky(p),
            |c| {
                // `loadedAndEntityCanStandOn(pos)`: опора снизу с прочной
                // верхней гранью (`isFaceSturdy(UP)`); `noCollision(AABB)` —
                // клетка и голова свободны.
                let below = [c[0], c[1] - 1, c[2]];
                self.block(below)
                    .is_some_and(|s| self.survival.placement.sturdy(s, 1))
                    && !self.walk_blocked(c)
                    && !self.walk_blocked([c[0], c[1] + 1, c[2]])
            },
            |n| usize::try_from(rand::random::<u32>()).unwrap_or(0) % n.max(1),
        )
    }

    /// `GoToClosestVillage`: если житель вне деревни, идёт к ближайшей
    /// деревенской точке (колокол/дом/рабочий блок).
    pub(super) fn nearest_village_poi(&self, base: [i32; 3], radius: i32) -> Option<[i32; 3]> {
        let mut types: std::collections::HashSet<String> = poi::job_types();
        types.insert("minecraft:home".into());
        types.insert("minecraft:meeting".into());
        self.nearest_poi(&types, base, radius)
    }

    pub(super) fn closest_village_point(&self, pos: [f64; 3]) -> Option<[f64; 3]> {
        let base = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        let target = self.nearest_village_poi(base, 48)?;
        let center = [
            f64::from(target[0]) + 0.5,
            f64::from(target[1]),
            f64::from(target[2]) + 0.5,
        ];
        // `isVillage`: в пределах 16 блоков от POI деревни уже не уходим.
        if crate::mobs::dist2(pos, center) <= 16.0 * 16.0 {
            return None;
        }
        village_towards(base, target, |p| self.nav_passable(p), rand::random)
    }

    /// `LandRandomPos.getPos(mob, xz, y)`: случайная проходимая точка.
    pub(super) fn land_random_point(&self, pos: [f64; 3], xz: i32, y: i32) -> Option<[f64; 3]> {
        let xz = u32::try_from(xz * 2 + 1).ok()?;
        let y = u32::try_from(y * 2 + 1).ok()?;
        for _ in 0..10 {
            let dx = f64::from(rand::random::<u32>() % xz) - f64::from(xz / 2);
            let dz = f64::from(rand::random::<u32>() % xz) - f64::from(xz / 2);
            let dy = f64::from(rand::random::<u32>() % y) - f64::from(y / 2);
            let target = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
            let cell = target.map(|v| v.floor() as i32);
            let below = [cell[0], cell[1] - 1, cell[2]];
            if self.nav_passable(cell)
                && self
                    .block(below)
                    .is_some_and(|s| self.survival.placement.solid(s))
                && !self.dangerous_block(below)
            {
                return Some(target);
            }
        }
        None
    }

    /// `VillageBoundRandomStroll(speed, maxXZ, maxY)`: в деревне — точка в
    /// `maxXZ × maxY`, вне её — в сторону ближайшей деревенской секции.
    pub(super) fn village_bound_stroll_point(
        &self,
        pos: [f64; 3],
        max_xz: i32,
        max_y: i32,
    ) -> Option<[f64; 3]> {
        let base = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        let target = self.nearest_village_poi(base, 48);
        let in_village = target.is_some_and(|t| {
            crate::mobs::dist2(
                pos,
                [
                    f64::from(t[0]) + 0.5,
                    f64::from(t[1]),
                    f64::from(t[2]) + 0.5,
                ],
            ) <= 16.0 * 16.0
        });
        if !in_village && let Some(target) = target {
            return stroll_towards(
                base,
                target,
                max_xz,
                max_y,
                |p| self.nav_passable(p),
                rand::random,
            );
        }
        self.land_random_point(pos, max_xz, max_y)
    }

    /// `SetWalkTargetAwayFrom`/`LandRandomPos.getPosAway`: случайная точка
    /// в 16 блоках по XZ и 7 по Y, дальше от угрозы.
    pub(super) fn away_point(&self, pos: [f64; 3], threat: [f64; 3]) -> Option<[f64; 3]> {
        for _ in 0..10 {
            let dx = f64::from(rand::random::<u32>() % 33) - 16.0;
            let dz = f64::from(rand::random::<u32>() % 33) - 16.0;
            let dy = f64::from(rand::random::<u32>() % 15) - 7.0;
            let target = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
            let cell = target.map(|v| v.floor() as i32);
            let below = [cell[0], cell[1] - 1, cell[2]];
            if away_from_target(target, pos, threat)
                && !self.walk_blocked(cell)
                && !self.walk_blocked([cell[0], cell[1] + 1, cell[2]])
                && self
                    .block(below)
                    .is_some_and(|s| self.survival.placement.solid(s))
                && !self.dangerous_block(cell)
                && !self.dangerous_block(below)
            {
                return Some(target);
            }
        }
        None
    }

    /// Случайная проходимая точка в 20 блоках по XZ и 8 по Y.
    pub(super) fn flee_point(&self, pos: [f64; 3]) -> Option<[f64; 3]> {
        for _ in 0..10 {
            let dx = f64::from(rand::random::<u32>() % 41) - 20.0;
            let dz = f64::from(rand::random::<u32>() % 41) - 20.0;
            let dy = f64::from(rand::random::<u32>() % 9) - 4.0;
            let target = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
            let cell = target.map(|v| v.floor() as i32);
            let below = [cell[0], cell[1] - 1, cell[2]];
            if !self.walk_blocked(cell)
                && !self.walk_blocked([cell[0], cell[1] + 1, cell[2]])
                && self
                    .block(below)
                    .is_some_and(|s| self.survival.placement.solid(s))
                && !self.dangerous_block(cell)
                && !self.dangerous_block(below)
            {
                return Some(target);
            }
        }
        None
    }

    /// `WalkNodeEvaluator`: клетка ног занята — можно подняться на один блок,
    /// если свободны клетка на уровне ног и над головой. Возвращает высоту
    /// ног после шага или `None`, если проход закрыт.
    pub(super) fn step_up_y(feet: [i32; 3], blocked: impl Fn([i32; 3]) -> bool) -> Option<f64> {
        if !blocked(feet) {
            return Some(f64::from(feet[1]));
        }
        let up = [feet[0], feet[1] + 1, feet[2]];
        if blocked(up) || blocked([up[0], up[1] + 1, up[2]]) {
            return None;
        }
        Some(f64::from(feet[1] + 1))
    }

    /// `InteractWithDoor`: закрытую дверь/калитку можно открыть на пути.
    pub(super) fn nav_blocked(&self, p: [i32; 3]) -> bool {
        if !self.walk_blocked(p) {
            return false;
        }
        self.block(p).is_some_and(|s| {
            let name = self.state_name(s);
            !(name.ends_with("_door") && !name.contains("iron"))
        })
    }

    /// `WalkNodeEvaluator.getBlockPathType`: клетка ног проходима, есть
    /// место над головой, нет опасного блока и есть опора (блок или вода).
    pub(super) fn nav_passable(&self, p: [i32; 3]) -> bool {
        if self.nav_blocked(p) || self.nav_blocked([p[0], p[1] + 1, p[2]]) {
            return false;
        }
        if self.dangerous_block(p) || self.dangerous_block([p[0], p[1] - 1, p[2]]) {
            return false;
        }
        let below = [p[0], p[1] - 1, p[2]];
        self.walk_blocked(below)
            || self.block(below).is_some_and(|s| self.water_at(Some(s)))
            || self.block(p).is_some_and(|s| self.water_at(Some(s)))
    }

    /// Центр блока (`BlockPos.getCenter`): `(x + 0.5, y + 0.5, z + 0.5)`.
    pub(super) fn poi_center([x, y, z]: [i32; 3]) -> [f64; 3] {
        [f64::from(x) + 0.5, f64::from(y) + 0.5, f64::from(z) + 0.5]
    }

    /// Ближайшая проходимая клетка к цели: цель может указывать внутрь
    /// рабочего блока или кровати.
    pub(super) fn nav_goal_near(&self, want: [i32; 3]) -> Option<[i32; 3]> {
        if self.nav_passable(want) {
            return Some(want);
        }
        for dy in [0, 1, -1, 2, -2] {
            for radius in 1_i32..=2 {
                for dx in -radius..=radius {
                    for dz in -radius..=radius {
                        if dx.abs().max(dz.abs()) != radius {
                            continue;
                        }
                        let p = [want[0] + dx, want[1] + dy, want[2] + dz];
                        if self.nav_passable(p) {
                            return Some(p);
                        }
                    }
                }
            }
        }
        None
    }

    /// Жидкость состояния блока: вода/лава (как `state_fluid`).
    pub(in crate::play) fn fluid_kind(&self, p: [i32; 3]) -> Option<crate::fluids::Kind> {
        self.block(p)
            .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
            .map(|f| f.kind)
    }

    /// `Entity.getFluidHeight`: высота жидкости над ногами до поверхности.
    pub(super) fn fluid_height(&self, pos: [f64; 3], kind: crate::fluids::Kind) -> f64 {
        let x = pos[0].floor() as i32;
        let z = pos[2].floor() as i32;
        let feet = pos[1].floor() as i32;
        if self.fluid_kind([x, feet, z]) != Some(kind) {
            return 0.0;
        }
        let mut top = feet + 1;
        while self.fluid_kind([x, top, z]) == Some(kind) {
            top += 1;
        }
        f64::from(top) - pos[1]
    }

    /// Поверхность жидкости, в которой (или на которой) стоят ноги: верх
    /// колонки воды/лавы. `None` — ноги не касаются жидкости.
    pub(super) fn fluid_surface(&self, pos: [f64; 3]) -> Option<f64> {
        let x = pos[0].floor() as i32;
        let z = pos[2].floor() as i32;
        let feet = pos[1].floor() as i32;
        let (kind, start) = match self.fluid_kind([x, feet, z]) {
            Some(kind) => (kind, feet),
            None => (self.fluid_kind([x, feet - 1, z])?, feet - 1),
        };
        let mut top = start + 1;
        while self.fluid_kind([x, top, z]) == Some(kind) {
            top += 1;
        }
        Some(f64::from(top))
    }

    /// `Swim` (core-пакет, приоритет 0): в воде глубже 0.4 блока или в лаве
    /// с шансом 0.8 за тик — `JumpControl.jump()`, то есть +0.04 по Y
    /// (`jumpInLiquid`), но не выше поверхности. Возвращает true, если
    /// позиция изменилась.
    pub(super) fn swim_step(&self, v: &mut Villager) -> bool {
        let feet = [
            v.pos[0].floor() as i32,
            v.pos[1].floor() as i32,
            v.pos[2].floor() as i32,
        ];
        let Some(kind) = self.fluid_kind(feet) else {
            return false;
        };
        let in_lava = kind == crate::fluids::Kind::Lava;
        if !swim_gate(self.fluid_height(v.pos, kind), in_lava) {
            return false;
        }
        if !swim_should_jump(rand::random()) {
            return false;
        }
        let Some(surface) = self.fluid_surface(v.pos) else {
            return false;
        };
        let y = swim_impulse(v.pos[1], surface);
        let moved = y > v.pos[1];
        v.pos[1] = y;
        moved
    }

    /// `LivingEntity.travel` по вертикали: без опоры под ногами житель падает.
    ///
    /// Опору даёт клетка под центром: ходьба считает ноги так же. В жидкости
    /// высоту задаёт [`Self::swim_step`], в прыжке на кровати — сам прыжок.
    pub(super) fn fall_step(&self, v: &mut Villager, weightless: bool) -> Fell {
        let mut fell = Fell::default();
        if weightless || v.jump_phase > 0 || self.fluid_surface(v.pos).is_some() {
            (v.fall_speed, v.fallen) = (0.0, 0.0);
            return fell;
        }
        let (x, z) = (v.pos[0].floor() as i32, v.pos[2].floor() as i32);
        // Ноги ровно на грани стоят на клетке ниже неё. Невыданный чанк — опора.
        let support = |y: f64| {
            let cell = [x, (y - 1e-6).floor() as i32, z];
            (self.block(cell).is_none() || self.walk_blocked(cell)).then_some(cell[1] + 1)
        };
        if support(v.pos[1]).is_none() {
            v.fall_speed = (v.fall_speed + 0.08) * 0.98;
            let to = v.pos[1] - v.fall_speed;
            // Клетки по пути: за тик на большой скорости можно пролететь несколько.
            let mut y = v.pos[1].ceil() - 1.0;
            let mut land = None;
            while y > to && land.is_none() {
                land = support(y).map(f64::from);
                y -= 1.0;
            }
            let land = land.or_else(|| support(to).map(f64::from).filter(|top| *top >= to));
            let next = land.unwrap_or(to).min(v.pos[1]);
            v.fallen += v.pos[1] - next;
            v.pos[1] = next;
            v.airborne = land.is_none();
            fell.moved = true;
            if land.is_none() {
                return fell;
            }
        }
        if v.fallen > 0.0 {
            let damage = crate::mobs::fall_damage(v.fallen, 3.0, crate::mobs::Landing::HARD);
            fell.damage = (damage > 0.0).then_some(damage);
        }
        (v.fall_speed, v.fallen) = (0.0, 0.0);
        fell
    }

    /// `PathNavigation`: строит A*-путь к цели и ведёт жителя по узлам.
    /// Прямой шаг остаётся запасным, если путь не найден.
    ///
    /// `modifier` — множитель поведения (`speedModifier`), а не блоки за тик.
    pub(super) fn walk_step(
        &self,
        v: &mut Villager,
        target: [f64; 3],
        modifier: f64,
    ) -> Option<([f64; 3], f32)> {
        let speed = walk_blocks(v.trader, modifier);
        let dx = target[0] - v.pos[0];
        let dz = target[2] - v.pos[2];
        let dist = (dx * dx + dz * dz).sqrt();
        if dist < ARRIVED {
            v.move_target = None;
            v.move_speed = 0.0;
            v.path_from = None;
            v.path_to = None;
            v.nav_path.clear();
            v.nav_goal = None;
            return None;
        }
        let goal = [
            target[0].floor() as i32,
            target[1].floor() as i32,
            target[2].floor() as i32,
        ];
        let now = self.game_time();
        let from = [
            v.pos[0].floor() as i32,
            v.pos[1].floor() as i32,
            v.pos[2].floor() as i32,
        ];
        // Телепорт/сон могли унести жителя далеко от первого узла.
        let path_near = v.nav_path.first().is_none_or(|n| {
            (n[0] - from[0]).abs() <= 2
                && (n[1] - from[1]).abs() <= 2
                && (n[2] - from[2]).abs() <= 2
        });
        if v.nav_goal != Some(goal) || !path_near || (v.nav_path.is_empty() && now >= v.nav_repath)
        {
            v.nav_goal = Some(goal);
            v.nav_repath = now + 200;
            v.nav_path = self
                .nav_goal_near(goal)
                .and_then(|to| find_path(from, to, |p| self.nav_passable(p)))
                .unwrap_or_default();
        }
        // Узел считается достигнутым чуть раньше прямого шага (0.8), иначе
        // `walk_step_direct` сбросил бы `move_target` на промежуточной точке.
        while let Some(&node) = v.nav_path.first() {
            let ox = f64::from(node[0]) + 0.5 - v.pos[0];
            let oz = f64::from(node[2]) + 0.5 - v.pos[2];
            if ox * ox + oz * oz < 0.9 * 0.9 && (v.pos[1] - f64::from(node[1])).abs() < 1.2 {
                v.nav_path.remove(0);
            } else {
                break;
            }
        }
        if let Some(&node) = v.nav_path.first() {
            let step = [
                f64::from(node[0]) + 0.5,
                f64::from(node[1]),
                f64::from(node[2]) + 0.5,
            ];
            let out = self.walk_step_direct(v, step, speed, ARRIVED);
            if out.is_none() {
                // Путь устарел (дверь/блок/динамическая преграда) —
                // перестроим чуть позже, не каждый тик.
                v.nav_path.clear();
                v.nav_goal = Some(goal);
                v.nav_repath = now + 20;
            }
            return out;
        }
        let out = self.walk_step_direct(v, target, speed, ARRIVED);
        if out.is_none() {
            v.nav_goal = Some(goal);
            v.nav_repath = now + 200;
        }
        out
    }

    /// Шаг к точке по прямой с проверкой коллизий и открыванием дверей.
    pub(super) fn walk_step_direct(
        &self,
        v: &mut Villager,
        target: [f64; 3],
        speed: f64,
        arrived: f64,
    ) -> Option<([f64; 3], f32)> {
        let dx = target[0] - v.pos[0];
        let dz = target[2] - v.pos[2];
        let dist = (dx * dx + dz * dz).sqrt();
        if dist < arrived {
            v.move_target = None;
            v.move_speed = 0.0;
            v.path_from = None;
            v.path_to = None;
            return None;
        }
        let step = speed.min(dist);
        let nx = v.pos[0] + dx / dist * step;
        let nz = v.pos[2] + dz / dist * step;
        let feet_y = v.pos[1].floor() as i32;
        let here = [v.pos[0].floor() as i32, feet_y, v.pos[2].floor() as i32];
        let feet = [nx.floor() as i32, feet_y, nz.floor() as i32];
        v.path_from = Some(here);
        v.path_to = Some(feet);
        self.open_door_on_path(v, here);
        if feet != here {
            self.open_door_on_path(v, feet);
        }
        let stepped_y = Self::step_up_y(feet, |p| self.walk_blocked(p))?;
        let stand = [feet[0], stepped_y.floor() as i32, feet[2]];
        // `WalkNodeEvaluator`: опасные блоки (огонь/лава/магма/кактус…) не
        // проходятся, иначе житель сгорит при прогулке.
        if self.dangerous_block(stand) || self.dangerous_block([stand[0], stand[1] - 1, stand[2]]) {
            return None;
        }
        let yaw = look_yaw(v.pos, target);
        v.pos[0] = nx;
        v.pos[2] = nz;
        if stepped_y > v.pos[1] {
            // Подъём на блок: ноги сразу на его верхней грани.
            v.pos[1] = stepped_y;
        } else if let Some(surface) = self.fluid_surface(v.pos) {
            // В жидкости вертикаль задаёт плавучесть (`Swim`), а не Y узла
            // пути: иначе житель шёл бы по дну водоёма. На суше вниз ведёт
            // только падение, см. [`Self::fall_step`].
            v.pos[1] += (target[1].max(surface) - v.pos[1]).clamp(-0.2, 0.2);
        }
        v.yaw = yaw;
        v.airborne = false;
        Some((v.pos, yaw))
    }
}
