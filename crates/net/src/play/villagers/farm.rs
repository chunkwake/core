//! Фермер: грядки, компостер, подбор.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Максимальный возраст ванильных `CropBlock`.
    pub(super) fn crop_max_age(name: &str) -> Option<i32> {
        Some(match name {
            "minecraft:wheat" | "minecraft:carrots" | "minecraft:potatoes" => 7,
            "minecraft:beetroots" => 3,
            _ => return None,
        })
    }

    /// Есть ли у жителя предмет (по имени) в инвентаре.
    pub(super) fn has_item(&self, v: &Villager, name: &str) -> bool {
        v.inventory
            .iter()
            .flatten()
            .any(|s| self.item_name(s.item) == name)
    }

    /// Забрать один предмет из инвентаря жителя.
    pub(super) fn take_item(&self, v: &mut Villager, name: &str) -> bool {
        for slot in &mut v.inventory {
            let Some(stack) = slot else { continue };
            if self.item_name(stack.item) != name {
                continue;
            }
            stack.count -= 1;
            if stack.count <= 0 {
                *slot = None;
            }
            return true;
        }
        false
    }

    /// Семена, которые фермер может посадить (`#villager_plantable_seeds`),
    /// в порядке слотов инвентаря (как `HarvestFarmland.tick`).
    pub(super) fn plantable_seed(&self, v: &Villager) -> Option<(&'static str, &'static str)> {
        v.inventory
            .iter()
            .flatten()
            .find_map(|stack| plantable_crop(self.item_name(stack.item)))
    }

    /// `HarvestFarmland`/`UseBonemeal`: собрать спелое, посадить семена или
    /// ускорить рост костной мукой в 3×3×3 вокруг фермера.
    pub(super) fn farm_step(&self, v: &mut Villager) -> Option<([f64; 3], f32)> {
        // `HarvestFarmland.checkExtraStartConditions`: только FARMER
        // (MOB_GRIEFING в сервере всегда включён — геймрулов нет) и
        // `SECONDARY_JOB_SITE`. У `UseBonemeal` таких требований нет.
        if v.work_goal == WorkGoal::Harvest
            && (v.profession != "minecraft:farmer" || !self.has_secondary_job_site(v))
        {
            return None;
        }
        let now = self.game_time();
        // `Behavior.canStillUse`: `timeWorkedSoFar < 200` / `80`.
        if v.farm_deadline > 0 && now >= v.farm_deadline {
            self.stop_farm_session(v, now);
            return None;
        }
        // `UseBonemeal.checkExtraStartConditions`: `tickCount % 10`, сессии
        // не чаще 160 тиков. Идущую сессию это условие не прерывает.
        if v.work_goal == WorkGoal::UseBonemeal
            && v.farm_deadline == 0
            && !bonemeal_ready(v.tick_count, v.last_bonemeal)
        {
            return None;
        }
        // `checkExtraStartConditions`: `countItem(BONE_MEAL) > 0` только для
        // нового старта; сессия с уже потраченной мукой доигрывается до 80.
        if v.work_goal == WorkGoal::UseBonemeal
            && v.farm_deadline == 0
            && !self.has_item(v, "minecraft:bone_meal")
        {
            return None;
        }
        if let Some(target) = v.farm_target {
            let center = [
                target[0] as f64 + 0.5,
                target[1] as f64,
                target[2] as f64 + 0.5,
            ];
            // `tick`: `closerToCenterThan(position, 1.0)`.
            if closer_to_center_than(v.pos, target, 1.0) {
                if farm_work_ready(now, v.farm_cooldown, v.work_goal) {
                    match self.farm_action(v, target) {
                        // `nextOkStartTime` не меняется: следующий тик —
                        // посадка (воздух) или перевыбор цели (недозрелая).
                        FarmAct::Harvested | FarmAct::Planted => v.farm_cooldown = now,
                        FarmAct::Immature => self.next_farm_target(v, now),
                        FarmAct::Bonemealed => {
                            v.farm_cooldown = now + farm_action_delay(WorkGoal::UseBonemeal);
                            if !self.repick_bonemeal_target(v) {
                                self.stop_farm_session(v, now);
                            }
                        }
                        FarmAct::Nothing => {}
                    }
                }
                return Some((v.pos, v.yaw));
            }
            // Приподнятая грядка: у самой клетки обычная ходьба уже считает цель
            // достигнутой, а работать можно, только взойдя на неё.
            let (dx, dz) = (center[0] - v.pos[0], center[2] - v.pos[2]);
            if dx * dx + dz * dz < ARRIVED * ARRIVED {
                let at = [center[0], v.pos[1], center[2]];
                return self.walk_step_direct(v, at, walk_blocks(v.trader, 0.5), 0.1);
            }
            // `WalkTarget(aboveFarmlandPos/cropPos, 0.5, 1)`.
            return self.walk_step(v, [center[0], v.pos[1], center[2]], 0.5);
        }
        // `checkExtraStartConditions`/`pickNextTarget`: свежий снимок 3×3×3.
        let targets = if v.work_goal == WorkGoal::UseBonemeal {
            self.bonemeal_targets(v)
        } else {
            self.harvest_targets(v)
        };
        if targets.is_empty() {
            return None;
        }
        let pick = targets[rand::random::<usize>() % targets.len()];
        if v.farm_deadline == 0 {
            // `UseBonemeal.start`: `nextWorkCycleTime = now`; у
            // `HarvestFarmland.start` нужен `gameTime > nextOkStartTime`.
            if v.work_goal == WorkGoal::UseBonemeal {
                v.farm_cooldown = now;
            } else if !farm_work_ready(now, v.farm_cooldown, WorkGoal::Harvest) {
                return None;
            }
            v.farm_deadline = now + farm_session_ticks(v.work_goal);
        }
        v.farm_valid = targets;
        v.farm_target = Some(pick);
        let center = [pick[0] as f64 + 0.5, v.pos[1], pick[2] as f64 + 0.5];
        self.walk_step(v, center, 0.5)
    }

    /// `HarvestFarmland.checkExtraStartConditions`: 3×3×3; спелая культура
    /// или воздух над farmland при наличии `#villager_plantable_seeds`.
    pub(super) fn harvest_targets(&self, v: &Villager) -> Vec<[i32; 3]> {
        let mut targets = Vec::new();
        for p in self.farm_scan(v) {
            let Some(state) = self.block(p) else { continue };
            let name = self.state_name(state);
            if let Some(max) = Self::crop_max_age(name) {
                let age = self
                    .survival
                    .placement
                    .prop(state, "age")
                    .and_then(|a| a.parse::<i32>().ok())
                    .unwrap_or(0);
                if age >= max {
                    targets.push(p);
                }
            } else if name.ends_with(":air")
                && self
                    .block([p[0], p[1] - 1, p[2]])
                    .is_some_and(|s| self.state_name(s).ends_with("farmland"))
                && self.plantable_seed(v).is_some()
            {
                targets.push(p);
            }
        }
        targets
    }

    /// `UseBonemeal.pickNextTarget`: 3×3×3, только недозрелые культуры.
    pub(super) fn bonemeal_targets(&self, v: &Villager) -> Vec<[i32; 3]> {
        let mut targets = Vec::new();
        for p in self.farm_scan(v) {
            let Some(state) = self.block(p) else { continue };
            let Some(max) = Self::crop_max_age(self.state_name(state)) else {
                continue;
            };
            let age = self
                .survival
                .placement
                .prop(state, "age")
                .and_then(|a| a.parse::<i32>().ok())
                .unwrap_or(0);
            if age < max {
                targets.push(p);
            }
        }
        targets
    }

    /// `BlockPos`-обход 3×3×3 от `villager.blockPosition()`.
    pub(super) fn farm_scan(&self, v: &Villager) -> Vec<[i32; 3]> {
        let base = [
            v.pos[0].floor() as i32,
            v.pos[1].floor() as i32,
            v.pos[2].floor() as i32,
        ];
        let mut out = Vec::with_capacity(27);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    out.push([base[0] + dx, base[1] + dy, base[2] + dz]);
                }
            }
        }
        out
    }

    /// `HarvestFarmland.tick`: недозрелая цель убирается из списка, затем
    /// случайная оставшаяся; пустой список — `stop`.
    pub(super) fn next_farm_target(&self, v: &mut Villager, now: i64) {
        if let Some(current) = v.farm_target {
            drop_farm_target(&mut v.farm_valid, current);
        }
        match random_target(&v.farm_valid) {
            Some(next) => {
                v.farm_target = Some(next);
                v.farm_cooldown = now + farm_action_delay(WorkGoal::Harvest);
            }
            None => self.stop_farm_session(v, now),
        }
    }

    /// `UseBonemeal.tick`: после `growCrop` — новый `pickNextTarget`.
    pub(super) fn repick_bonemeal_target(&self, v: &mut Villager) -> bool {
        match random_target(&self.bonemeal_targets(v)) {
            Some(next) => {
                v.farm_target = Some(next);
                true
            }
            None => {
                v.farm_target = None;
                false
            }
        }
    }

    /// `HarvestFarmland.stop`/`UseBonemeal.stop`.
    pub(super) fn stop_farm_session(&self, v: &mut Villager, now: i64) {
        v.farm_target = None;
        v.farm_valid.clear();
        v.farm_deadline = 0;
        v.goal_timer = 0;
        if v.work_goal == WorkGoal::UseBonemeal {
            // `UseBonemeal.stop`: `lastBonemealingSession = tickCount`;
            // своего `nextOkStartTime` у поведения нет.
            v.last_bonemeal = v.tick_count;
            v.farm_cooldown = 0;
        } else {
            // `HarvestFarmland.stop`: `nextOkStartTime = gameTime + 40`.
            v.farm_cooldown = now + 40;
        }
    }

    /// Одно действие на выбранном блоке (`HarvestFarmland.tick`).
    pub(super) fn farm_action(&self, v: &mut Villager, p: [i32; 3]) -> FarmAct {
        let Some(state) = self.block(p) else {
            return FarmAct::Nothing;
        };
        let name = self.state_name(state);
        if let Some(max) = Self::crop_max_age(name) {
            let age = self
                .survival
                .placement
                .prop(state, "age")
                .and_then(|a| a.parse::<i32>().ok())
                .unwrap_or(0);
            let harvest_goal = v.work_goal == WorkGoal::Harvest;
            if age >= max {
                if !harvest_goal {
                    return FarmAct::Nothing;
                }
                self.break_drops(p);
                self.set_block(p, 0);
                // `destroyBlock(..., drop)`: настоящая block
                // loot-таблица (`minecraft:blocks/wheat` и т. п.).
                let short = name.strip_prefix("minecraft:").unwrap_or(name);
                let table = format!("minecraft:blocks/{short}");
                let age_s = age.to_string();
                let prop = |q: &str| (q == "age").then(|| age_s.clone());
                let level = |_: &str| 0;
                let ctx = crate::loot::Ctx {
                    prop: &prop,
                    table: &table,
                    block: name,
                    tool: None,
                    level: &level,
                    entity: None,
                    killed_by_player: false,
                    smelt: &|_| None,
                };
                for drop in crate::loot::roll(&self.survival.loot, &ctx, &mut rand::thread_rng()) {
                    let Some(id) = self.item_id(&drop.name) else {
                        continue;
                    };
                    let Some(extra) = self.loot_extra(&drop, Some(p)) else {
                        continue;
                    };
                    let mut stack = Stack::new(id, drop.count.min(self.max_stack(id).max(1)));
                    stack.extra = extra;
                    self.drop_item(
                        [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5],
                        [0.0, 0.2, 0.0],
                        stack,
                        items::BLOCK_DELAY,
                    );
                }
                return FarmAct::Harvested;
            }
            if harvest_goal {
                // `state` прочитан до разрушения: посадка в тот же тик не
                // выполняется; недозрелая культура — повод сменить цель.
                return FarmAct::Immature;
            }
            if self.has_item(v, "minecraft:bone_meal")
                && self.bonemeal_at(p)
                && self.take_item(v, "minecraft:bone_meal")
            {
                self.hub.send(
                    None,
                    play::level_event(self.ids.level_event, 1505, p, 15, false),
                );
                return FarmAct::Bonemealed;
            }
            return FarmAct::Nothing;
        }
        if v.work_goal == WorkGoal::Harvest && self.plant_crop(v, p) {
            return FarmAct::Planted;
        }
        FarmAct::Nothing
    }

    /// `HarvestFarmland.tick`: посадить `#villager_plantable_seeds` в воздух
    /// над грядкой (сразу после сбора или как цель). `true`, если посадил.
    pub(super) fn plant_crop(&self, v: &mut Villager, p: [i32; 3]) -> bool {
        let air = self
            .block(p)
            .is_some_and(|s| self.state_name(s).ends_with(":air"));
        let farmland = self
            .block([p[0], p[1] - 1, p[2]])
            .is_some_and(|s| self.state_name(s).ends_with("farmland"));
        if !air || !farmland {
            return false;
        }
        let Some((seed, crop)) = self.plantable_seed(v) else {
            return false;
        };
        let Some(block) = self.survival.placement.default_state(crop) else {
            return false;
        };
        if !self.take_item(v, seed) {
            return false;
        }
        self.set_block(p, block);
        self.play_sound(
            None,
            "minecraft:item.crop.plant",
            crate::sounds::BLOCKS,
            [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5],
            1.0,
            1.0,
        );
        true
    }

    /// `UseBonemeal.start/stop`: во время сессии (до 80 тиков) в основной руке
    /// костная мука; конец сессии/смена активности убирают предмет.
    pub(super) fn sync_bonemeal_hand(&self, id: i32, v: &mut Villager) {
        let hold = bonemeal_should_hold(v.work_goal, v.activity, v.farm_deadline > 0);
        if hold == v.bonemeal_holding {
            return;
        }
        v.bonemeal_holding = hold;
        let item = if hold {
            self.item_id("minecraft:bone_meal")
                .map(|item| Stack::new(item, 1))
        } else {
            None
        };
        self.hub.send(
            None,
            play::set_equipment(self.ids.set_equipment, id, &[(0, item)]),
        );
    }

    /// `GoToWantedItem`: идёт к ближайшему нужному предмету в 4 блоках и
    /// подбирает его в инвентарь жителя.
    pub(super) fn pickup_step(&self, v: &mut Villager) -> Option<([f64; 3], f32)> {
        let mut found = None;
        {
            let mut dropped = self.sim().dropped.lock().unwrap();
            if let Some(id) = v.pickup_target {
                if let Some(d) = dropped.get(&id) {
                    if d.free_for_mobs()
                        && villager_wants_item(self.item_name(d.stack.item), &v.profession)
                    {
                        found = Some((id, d.pos, d.stack));
                    } else {
                        v.pickup_target = None;
                    }
                } else {
                    v.pickup_target = None;
                }
            }
            if found.is_none() {
                // `NearestItemSensor`: ближайший видимый нужный предмет в
                // 32 блоках; `GoToWantedItem` идёт к нему, только если он
                // ближе 4 блоков (`closerThan(maxDist = 4)`).
                let nearest = dropped
                    .iter()
                    .filter(|(_, d)| {
                        d.free_for_mobs()
                            && villager_wants_item(self.item_name(d.stack.item), &v.profession)
                            && villager_sees_item(v.pos, d.pos)
                            && self.has_line_of_sight(v.pos, d.pos)
                    })
                    .min_by(|a, b| {
                        crate::mobs::dist2(v.pos, a.1.pos)
                            .total_cmp(&crate::mobs::dist2(v.pos, b.1.pos))
                    })
                    .map(|(&id, d)| (id, d.pos, d.stack));
                if let Some((id, pos, stack)) = nearest
                    && crate::mobs::dist2(v.pos, pos) <= 16.0
                {
                    v.pickup_target = Some(id);
                    found = Some((id, pos, stack));
                }
            }
            if let Some((id, pos, stack)) = found
                && self.vars.flag("mob_griefing")
                && villager_in_reach(v.pos, pos)
            {
                let left = self.give_villager_item(v, stack.item, stack.count);
                v.pickup_target = None;
                if left > 0 {
                    // `AbstractVillager.pickUpItem`: остаток остаётся в `ItemEntity`.
                    if let Some(d) = dropped.get_mut(&id) {
                        d.stack.count = left;
                    }
                } else {
                    dropped.remove(&id);
                    self.hub
                        .send(None, play::remove_entities(self.ids.remove_entities, &[id]));
                }
                return None;
            }
        }
        let (_, pos, _) = found?;
        v.move_target = Some(pos);
        self.walk_step(v, pos, 0.5)
    }

    /// `Mob.aiStep`: каждый тик подбирает предметы, чьи AABB пересекаются с
    /// хитбоксом жителя + `ITEM_PICKUP_REACH` (`mobGriefing` и `wantsToPickUp`).
    pub(super) fn auto_pickup(&self, v: &mut Villager) {
        let mut dropped = self.sim().dropped.lock().unwrap();
        let mut taken = Vec::new();
        for (&id, d) in dropped.iter_mut() {
            if !d.free_for_mobs()
                || !villager_wants_item(self.item_name(d.stack.item), &v.profession)
                || !villager_in_reach(v.pos, d.pos)
            {
                continue;
            }
            let left = self.give_villager_item(v, d.stack.item, d.stack.count);
            if left > 0 {
                d.stack.count = left;
            } else {
                taken.push(id);
            }
        }
        for id in taken {
            dropped.remove(&id);
            self.hub
                .send(None, play::remove_entities(self.ids.remove_entities, &[id]));
        }
    }

    /// `WorkAtComposter.useWorkstation`: хлеб из пшеницы и компостирование.
    pub(super) fn use_workstation(&self, v: &mut Villager) {
        if v.profession != "minecraft:farmer" {
            return;
        }
        let Some(site) = v.job_site else {
            return;
        };
        let Some(state) = self.block(site) else {
            return;
        };
        if self.state_name(state) != "minecraft:composter" {
            return;
        }
        self.composter_bread(v);
        self.composter_fill(v, site, state);
    }

    pub(super) fn villager_item_count(&self, v: &Villager, name: &str) -> i32 {
        v.inventory
            .iter()
            .flatten()
            .filter(|s| self.item_name(s.item) == name)
            .map(|s| s.count)
            .sum()
    }

    /// `SimpleContainer.addItem`: возвращает остаток, не поместившийся в инвентарь.
    pub(super) fn give_villager_item(&self, v: &mut Villager, item: i32, count: i32) -> i32 {
        let mut left = count;
        let max = self.max_stack(item).max(1);
        for slot in &mut v.inventory {
            if left <= 0 {
                break;
            }
            if let Some(stack) = slot
                && stack.item == item
                && stack.count < max
            {
                let add = left.min(max - stack.count);
                stack.count += add;
                left -= add;
            }
        }
        for slot in &mut v.inventory {
            if left <= 0 {
                break;
            }
            if slot.is_none() {
                let add = left.min(max);
                *slot = Some(Stack::new(item, add));
                left -= add;
            }
        }
        left
    }

    pub(super) fn composter_bread(&self, v: &mut Villager) {
        let bread = self.villager_item_count(v, "minecraft:bread");
        let wheat = self.villager_item_count(v, "minecraft:wheat");
        let n = bread_from_wheat(bread, wheat);
        if n <= 0 {
            return;
        }
        let Some(bread_item) = self.item_id("minecraft:bread") else {
            return;
        };
        for _ in 0..n * 3 {
            if !self.take_item(v, "minecraft:wheat") {
                break;
            }
        }
        // `SimpleContainer.addItem` остаток → `spawnAtLocation(..., 0.5)`.
        let left = self.give_villager_item(v, bread_item, n);
        if left > 0 {
            self.drop_item(
                [v.pos[0], v.pos[1] + 0.5, v.pos[2]],
                [0.0, 0.0, 0.0],
                Stack::new(bread_item, left),
                items::BLOCK_DELAY,
            );
        }
    }

    pub(super) fn composter_fill(&self, v: &mut Villager, site: [i32; 3], state: u32) {
        let level = self
            .survival
            .placement
            .prop(state, "level")
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or(0);
        let mut level = level;
        if level >= 8 {
            // `ComposterBlock.extractProduce`: BONE_MEAL выпадает как
            // `ItemEntity` над компостером (не в инвентарь).
            if let Some(bone_meal) = self.item_id("minecraft:bone_meal") {
                self.drop_item(
                    composter_produce_origin(site, rand::random(), rand::random()),
                    [0.0, 0.0, 0.0],
                    Stack::new(bone_meal, 1),
                    items::BLOCK_DELAY,
                );
            }
            if let Some(next) = self.survival.placement.with_prop(state, "level", "0") {
                self.set_block(site, next);
            }
            // `ComposterBlock.extractProduce`: `SoundEvents.COMPOSTER_EMPTY`.
            self.play_sound(
                None,
                "minecraft:block.composter.empty",
                crate::sounds::BLOCKS,
                [
                    f64::from(site[0]) + 0.5,
                    f64::from(site[1]) + 0.5,
                    f64::from(site[2]) + 0.5,
                ],
                1.0,
                1.0,
            );
            level = 0;
        }
        // `WorkAtComposter.compostItems`: компостируется только избыток
        // `wheat_seeds`/`beetroot_seeds` (сверх 10 каждого, с конца инвентаря),
        // до 20 попыток. В 26.3 `insertItem` тратит предмет на каждой попытке
        // (`addLayer` возвращает состояние), а слой добавляется всегда на
        // уровне 0 и с шансом `compostable` (30% для семян) иначе.
        let seeds = [
            self.item_id("minecraft:wheat_seeds"),
            self.item_id("minecraft:beetroot_seeds"),
        ];
        let mut budget = 20;
        let mut counts = [0_i32; 2];
        for i in (0..v.inventory.len()).rev() {
            if budget <= 0 || level >= 7 {
                break;
            }
            let Some(stack) = v.inventory[i] else {
                continue;
            };
            let Some(idx) = seeds.iter().position(|s| *s == Some(stack.item)) else {
                continue;
            };
            let count = stack.count;
            let seen = counts[idx];
            counts[idx] += count;
            let amount = compost_amount(seen, count, budget);
            if amount <= 0 {
                continue;
            }
            budget -= amount;
            let chance = compost_chance(self.item_name(stack.item)).unwrap_or(0.0);
            let mut left = count;
            for _ in 0..amount {
                if level >= 7 {
                    break;
                }
                // `ComposterBlock.insertItem` -> `stack.shrink(1)`.
                left -= 1;
                if composter_raises(level, chance, rand::random()) {
                    level += 1;
                }
                if left <= 0 {
                    break;
                }
            }
            v.inventory[i] = if left <= 0 {
                None
            } else {
                let mut rest = stack;
                rest.count = left;
                Some(rest)
            };
        }
        let original_level = self
            .survival
            .placement
            .prop(state, "level")
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or(0);
        if level != original_level
            && let Some(next) =
                self.survival
                    .placement
                    .with_prop(state, "level", &level.to_string())
        {
            self.set_block(site, next);
        }
        if level == 7 && original_level < 7 {
            // `ComposterBlock.addLayer`: `scheduleTick(pos, COMPOSTER, 20)` —
            // через 20 тиков уровень станет 8 и зазвучит `composter.ready`.
            self.schedule(site, 20);
        }
        // `spawnComposterFillEffects`: `levelEvent(1500, pos, state != original)`.
        self.hub.send(
            None,
            play::level_event(
                self.ids.level_event,
                1500,
                site,
                i32::from(level != original_level),
                false,
            ),
        );
    }
}
