//! Слухи, общение, показ товара.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `Sensing.hasLineOfSight`: трассировка взгляда по клеткам.
    pub(super) fn has_line_of_sight(&self, from: [f64; 3], to: [f64; 3]) -> bool {
        let a = [from[0], from[1] + 1.62, from[2]];
        let b = [to[0], to[1] + 1.62, to[2]];
        let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let steps = (len / 0.2).ceil().max(1.0) as usize;
        for i in 1..steps {
            let t = i as f64 / steps as f64;
            let cell = [
                (a[0] + d[0] * t).floor() as i32,
                (a[1] + d[1] * t).floor() as i32,
                (a[2] + d[2] * t).floor() as i32,
            ];
            if self.walk_blocked(cell) {
                return false;
            }
        }
        true
    }

    /// `Villager.countFoodPointsInInventory`.
    pub(super) fn food_points(&self, v: &Villager) -> i32 {
        v.inventory
            .iter()
            .flatten()
            .map(|s| {
                self.survival
                    .items
                    .get(s.item as usize)
                    .and_then(|i| i.food)
                    .map_or(0, |f| f.nutrition * s.count)
            })
            .sum()
    }

    /// `Villager.eatAndDigestFood`: есть из инвентаря, пока `foodLevel < 12`,
    /// затем `digestFood(12)` — `foodLevel -= 12`.
    pub(super) fn eat_and_digest_food(&self, v: &mut Villager) {
        while v.food_level < 12 {
            let Some(ix) = v.inventory.iter().position(|s| {
                s.is_some_and(|st| {
                    self.survival
                        .items
                        .get(st.item as usize)
                        .is_some_and(|i| i.food.is_some())
                })
            }) else {
                break;
            };
            let stack = v.inventory[ix].as_mut().unwrap();
            let nutrition = self
                .survival
                .items
                .get(stack.item as usize)
                .and_then(|i| i.food)
                .map_or(0, |f| f.nutrition);
            v.food_level += nutrition;
            stack.count -= 1;
            if stack.count <= 0 {
                v.inventory[ix] = None;
            }
        }
        v.food_level = digest_food(v.food_level);
    }

    pub(super) fn has_excess_food(&self, v: &Villager) -> bool {
        self.food_points(v) >= 24
    }

    pub(super) fn wants_more_food(&self, v: &Villager) -> bool {
        self.food_points(v) < 12
    }

    /// `VillagerProfession.requestedItems` (в 26.3 только фермер).
    pub(super) fn requested_items(profession: &str) -> &'static [&'static str] {
        if profession == "minecraft:farmer" {
            &[
                "minecraft:wheat",
                "minecraft:wheat_seeds",
                "minecraft:beetroot_seeds",
                "minecraft:bone_meal",
            ]
        } else {
            &[]
        }
    }

    /// `TradeWithVillager.figureOutWhatIAmWillingToTrade`: `requestedItems`
    /// собеседника **минус** собственные (self отдаёт то, что нужно другому,
    /// но не ему самому).
    pub(super) fn willing_to_trade(self_prof: &str, other_prof: &str) -> Vec<&'static str> {
        let mine = Self::requested_items(self_prof);
        Self::requested_items(other_prof)
            .iter()
            .copied()
            .filter(|name| !mine.contains(name))
            .collect()
    }

    /// `TradeWithVillager.throwHalfStack`: половина стака (или всё сверх 24).
    pub(super) fn throw_half_stack(
        &self,
        v: &mut Villager,
        target: [f64; 3],
        predicate: impl Fn(i32) -> bool,
    ) -> Option<Stack> {
        for slot in &mut v.inventory {
            let Some(stack) = slot else { continue };
            if !predicate(stack.item) {
                continue;
            }
            let max = self.max_stack(stack.item).max(1);
            let count = if stack.count > max / 2 {
                stack.count / 2
            } else if stack.count > 24 {
                stack.count - 24
            } else {
                continue;
            };
            if count <= 0 {
                continue;
            }
            stack.count -= count;
            let out = Stack::new(stack.item, count);
            if stack.count <= 0 {
                *slot = None;
            }
            // `BehaviorUtils.throwItem(villager, stack, target.position())`.
            self.drop_item(
                thrown_item_origin(v.pos),
                throw_item_velocity(v.pos, target),
                out,
                items::BLOCK_DELAY,
            );
            return Some(out);
        }
        None
    }

    pub(super) fn trade_step(
        &self,
        v: &mut Villager,
        target: [f64; 3],
        target_profession: &str,
        target_wants_food: bool,
    ) {
        let is_farmer = v.profession == "minecraft:farmer";
        if self.has_excess_food(v) && (is_farmer || target_wants_food) {
            self.throw_half_stack(v, target, |item| {
                self.survival
                    .items
                    .get(item as usize)
                    .is_some_and(|i| i.food.is_some())
            });
        }
        if is_farmer {
            let wheat = self.item_id("minecraft:wheat");
            if let Some(wheat) = wheat {
                let total: i32 = v
                    .inventory
                    .iter()
                    .flatten()
                    .filter(|s| s.item == wheat)
                    .map(|s| s.count)
                    .sum();
                if total > 32 {
                    self.throw_half_stack(v, target, |item| item == wheat);
                }
            }
        }
        // `figureOutWhatIAmWillingToTrade`: requestedItems собеседника минус свои.
        let wanted = Self::willing_to_trade(&v.profession, target_profession);
        if !wanted.is_empty() {
            self.throw_half_stack(v, target, |item| {
                wanted.iter().any(|name| self.item_id(name) == Some(item))
            });
        }
    }

    /// `ShowTradesToPlayer(400, 1600)`: показывает свой предмет сделки,
    /// которую можно совершить за предмет в руке игрока. `lookTime` — 40
    /// на старте, 900 пока предмет показан; смена предмета раз в 40 тиков.
    pub(super) fn show_trades_step(
        &self,
        id: i32,
        v: &mut Villager,
        players: &[(Uuid, [f64; 3], Option<Stack>)],
    ) {
        // `checkExtraStartConditions`: INTERACTION_TARGET = игрок,
        // не малыш, `distanceToSqr <= 17.0`.
        let target = v
            .player_target
            .and_then(|uuid| players.iter().find(|(u, _, _)| *u == uuid).copied());
        let now = self.game_time();
        let Some((uuid, pos, held)) = target else {
            self.stop_showing(id, v);
            return;
        };
        // `Behavior.tickOrStop`: `timedOut` проверяется раньше `canStillUse`.
        if v.show_player == Some(uuid) && now > v.show_end {
            self.stop_showing(id, v);
            return;
        }
        if v.age < 0 || crate::mobs::dist2(v.pos, pos) > 17.0 {
            self.stop_showing(id, v);
            return;
        }
        if v.show_player != Some(uuid) {
            // `start`
            v.show_player = Some(uuid);
            v.show_end = show_trades_end(now, rand::random());
            v.show_items.clear();
            v.show_index = 0;
            v.show_cycle = 0;
            v.show_timer = 40;
            v.show_sent = None;
            v.show_held = None;
        }
        // `tick.findItemsToDisplay`: пересборка при смене предмета в руке.
        let changed = v.show_held.map(|h| h.item) != held.map(|h| h.item);
        if changed {
            v.show_held = held;
            v.show_items.clear();
            if let Some(held) = held {
                v.show_items = v
                    .offers
                    .iter()
                    .filter(|o| !o.out_of_stock())
                    .filter(|o| {
                        o.buy.0 == held.item || o.buy_b.is_some_and(|(item, _)| item == held.item)
                    })
                    .map(|o| o.sell)
                    .collect();
                if !v.show_items.is_empty() {
                    // `displayFirstItem`: показываем и держим 900 тиков.
                    v.show_timer = 900;
                    v.show_index = 0;
                    v.show_cycle = 0;
                    let item = v.show_items[0];
                    v.show_sent = Some(item.item);
                    self.hub.send(
                        None,
                        play::set_equipment(self.ids.set_equipment, id, &[(0, Some(item))]),
                    );
                }
            }
        }
        if v.show_items.is_empty() {
            // `clearHeldItem`; `lookTime = min(lookTime, 40)`.
            if v.show_sent.take().is_some() {
                self.hub.send(
                    None,
                    play::set_equipment(self.ids.set_equipment, id, &[(0, None)]),
                );
            }
            v.show_timer = v.show_timer.min(40);
        } else if v.show_items.len() >= 2 {
            // `displayCyclingItems`: каждые 40 тиков следующий предмет.
            v.show_cycle += 1;
            if v.show_cycle >= 40 {
                v.show_cycle = 0;
                v.show_index = (v.show_index + 1) % v.show_items.len();
                let item = v.show_items[v.show_index];
                if v.show_sent != Some(item.item) {
                    v.show_sent = Some(item.item);
                    self.hub.send(
                        None,
                        play::set_equipment(self.ids.set_equipment, id, &[(0, Some(item))]),
                    );
                }
            }
        }
        v.show_timer -= 1;
        if v.show_timer <= 0 {
            self.stop_showing(id, v);
        }
    }

    /// `ShowTradesToPlayer.stop`: снять предмет, стереть память.
    pub(super) fn stop_showing(&self, id: i32, v: &mut Villager) {
        if v.show_player.is_some() || v.show_sent.is_some() {
            self.hub.send(
                None,
                play::set_equipment(self.ids.set_equipment, id, &[(0, None)]),
            );
        }
        v.show_player = None;
        // `ShowTradesToPlayer.stop`: `brain.eraseMemory(INTERACTION_TARGET)`.
        v.player_target = None;
        v.show_end = 0;
        v.show_items.clear();
        v.show_sent = None;
        v.show_held = None;
        v.show_index = 0;
        v.show_cycle = 0;
        v.show_timer = 0;
    }

    /// `Villager.gossip`: передать до 10 слухов с `decayPerTransfer`,
    /// обновить `lastGossipTime` у обоих.
    pub(super) fn gossip_villagers(&self, id: i32, target_id: i32, now: i64) {
        let mut villagers = self.sim().villagers.lock().unwrap();
        let [Some(a), Some(b)] = villagers.get_disjoint_mut([&id, &target_id]) else {
            return;
        };
        if now < a.last_gossip_time + 1200 || now < b.last_gossip_time + 1200 {
            return;
        }
        a.last_gossip_time = now;
        b.last_gossip_time = now;
        let entries: Vec<(u128, GossipType, i32)> = b
            .gossips
            .iter()
            .flat_map(|(&uuid, values)| {
                GossipType::ALL.into_iter().filter_map(move |kind| {
                    let value = values[kind.id()];
                    (value != 0).then_some((uuid, kind, value))
                })
            })
            .collect();
        let total: i32 = entries
            .iter()
            .map(|(_, kind, value)| (value * kind.weight()).abs())
            .sum();
        if total <= 0 {
            return;
        }
        let mut chosen = std::collections::HashSet::new();
        for _ in 0..10 {
            let mut roll = rand::random::<i32>() % total;
            for &(uuid, kind, value) in &entries {
                roll -= (value * kind.weight()).abs();
                if roll < 0 {
                    chosen.insert((uuid, kind.id()));
                    break;
                }
            }
        }
        for (uuid, idx) in chosen {
            let Some(kind) = GossipType::ALL.into_iter().find(|k| k.id() == idx) else {
                continue;
            };
            let Some((_, _, value)) = entries.iter().find(|(u, k, _)| *u == uuid && k.id() == idx)
            else {
                continue;
            };
            let decayed = value - kind.decay_per_transfer();
            if decayed >= 2 {
                let entry = a.gossips.entry(uuid).or_insert([0; 5]);
                entry[idx] = entry[idx].max(decayed).min(kind.max());
            }
        }
    }

    /// `Villager.canBreed`: еда + инвентарь >= 12, не спит, `age == 0`.
    pub(super) fn can_breed(&self, v: &Villager) -> bool {
        v.food_level + self.food_points(v) >= 12 && v.sleeping.is_none() && v.age == 0
    }

    /// `SecondaryPoiSensor`: есть ли грядка в ±4 по XZ и ±2 по Y.
    pub(super) fn has_secondary_job_site(&self, v: &Villager) -> bool {
        // `secondaryPoi` в 26.3 непуст только у фермера (`Blocks.FARMLAND`).
        if v.profession != "minecraft:farmer" {
            return false;
        }
        !self.secondary_job_sites(v.pos).is_empty()
    }

    /// `SetLookAndInteract(PLAYER, 4)`: запомнить видимого игрока в 4 блоках
    /// (`INTERACTION_TARGET`). Своя задача мозга: идёт каждый тик, даже когда
    /// житель шагает или смотрит на что-то другое.
    pub(super) fn notice_player(
        &self,
        v: &mut Villager,
        players: &[(Uuid, [f64; 3], Option<Stack>)],
    ) {
        if v.player_target.is_some() {
            return;
        }
        let nearest = players
            .iter()
            .filter(|(_, pos, _)| {
                let dist = crate::mobs::dist2(v.pos, *pos);
                // Луч зрения — только к тем, кто уже достаточно близко.
                look_and_interact_near(dist, true)
                    && look_and_interact_near(dist, self.has_line_of_sight(v.pos, *pos))
            })
            .min_by(|a, b| {
                crate::mobs::dist2(v.pos, a.1).total_cmp(&crate::mobs::dist2(v.pos, b.1))
            });
        if let Some(target) = nearest {
            v.player_target = Some(target.0);
        }
    }

    /// `ShowTradesToPlayer.lookAtTarget`: пока житель показывает сделки, он
    /// каждый тик ставит `LOOK_TARGET` на игрока — важнее прочих взглядов.
    pub(super) fn look_at_customer(
        &self,
        v: &Villager,
        players: &[(Uuid, [f64; 3], Option<Stack>)],
    ) -> Option<f32> {
        let customer = v.show_player?;
        players
            .iter()
            .find(|(uuid, _, _)| *uuid == customer)
            .map(|(_, pos, _)| look_yaw(v.pos, *pos))
    }

    /// `getFullLookBehavior`/`getMinimalLookBehavior`: `RunOne` с весами
    /// (кошка 8, житель/игрок 2, категории существ по 1, ничего 2).
    pub(super) fn look_step(
        &self,
        v: &mut Villager,
        others: &[VillagerRef],
        players: &[(Uuid, [f64; 3], Option<Stack>)],
        cats: &[[f64; 3]],
        look_targets: &[([f64; 3], crate::mobs::Category)],
    ) -> Option<f32> {
        if v.look_timer > 0 {
            v.look_timer -= 1;
            if let Some(target) = v.look_at {
                if crate::mobs::dist2(v.pos, target) <= 64.0
                    && self.has_line_of_sight(v.pos, target)
                {
                    return Some(look_yaw(v.pos, target));
                }
                v.look_at = None;
            }
            return None;
        }
        let nearest = |points: &[[f64; 3]]| {
            points
                .iter()
                .filter(|p| crate::mobs::dist2(v.pos, **p) <= 64.0)
                .filter(|p| self.has_line_of_sight(v.pos, **p))
                .min_by(|a, b| {
                    crate::mobs::dist2(v.pos, **a).total_cmp(&crate::mobs::dist2(v.pos, **b))
                })
                .copied()
        };
        let cat = nearest(cats);
        let villager = others
            .iter()
            .filter(|(other, _, _)| *other != -1)
            .map(|(_, _, p)| *p)
            .min_by(|a, b| crate::mobs::dist2(v.pos, *a).total_cmp(&crate::mobs::dist2(v.pos, *b)))
            .filter(|p| crate::mobs::dist2(v.pos, *p) <= 64.0)
            .filter(|p| self.has_line_of_sight(v.pos, *p));
        let player = nearest(&players.iter().map(|(_, pos, _)| *pos).collect::<Vec<_>>());
        let mut candidates: Vec<([f64; 3], u32)> = Vec::new();
        if let Some(c) = cat {
            candidates.push((c, 8));
        }
        if let Some(c) = villager {
            candidates.push((c, 2));
        }
        if let Some(c) = player {
            candidates.push((c, 2));
        }
        // `getFullLookBehavior`: по одному `SetEntityLookTarget(MobCategory, 8)`
        // на категорию (вес 1), берётся ближайшая сущность категории.
        let categories = [
            crate::mobs::Category::Creature,
            crate::mobs::Category::WaterCreature,
            crate::mobs::Category::Axolotls,
            crate::mobs::Category::UndergroundWaterCreature,
            crate::mobs::Category::WaterAmbient,
            crate::mobs::Category::Monster,
        ];
        for category in categories {
            let target = look_targets
                .iter()
                .filter(|(_, c)| *c == category)
                .map(|(pos, _)| *pos)
                .filter(|pos| crate::mobs::dist2(v.pos, *pos) <= 64.0)
                .filter(|pos| self.has_line_of_sight(v.pos, *pos))
                .min_by(|a, b| {
                    crate::mobs::dist2(v.pos, *a).total_cmp(&crate::mobs::dist2(v.pos, *b))
                });
            if let Some(pos) = target {
                candidates.push((pos, 1));
            }
        }
        candidates.push((v.pos, 2));
        let roll = rand::random::<u32>() % candidates.iter().map(|(_, w)| *w).sum::<u32>().max(1);
        let mut r = roll;
        for (pos, weight) in candidates {
            if r < weight {
                if pos == v.pos {
                    // `DoNothing(30, 60)` в look-RunOne.
                    v.look_at = None;
                    v.look_timer = 30 + (rand::random::<u32>() % 31) as i32;
                    return None;
                }
                v.look_at = Some(pos);
                // `LookAtTargetSink(45, 90)`.
                v.look_timer = 45 + (rand::random::<u32>() % 46) as i32;
                return Some(look_yaw(v.pos, pos));
            }
            r -= weight;
        }
        v.look_timer = 30 + (rand::random::<u32>() % 31) as i32;
        None
    }

    /// `InteractWith.of(CAT, 8, INTERACTION_TARGET, speed, 2)`: подойти к
    /// кошке и смотреть на неё.
    pub(super) fn cat_step(&self, v: &mut Villager, cats: &[[f64; 3]]) -> Option<([f64; 3], f32)> {
        if let Some(target) = v.cat_target {
            let nearest = cats.iter().copied().min_by(|a, b| {
                crate::mobs::dist2(*a, target).total_cmp(&crate::mobs::dist2(*b, target))
            });
            let Some(cat) = nearest else {
                v.cat_target = None;
                return None;
            };
            if v.cat_timer > 0 {
                v.cat_timer -= 1;
                if crate::mobs::dist2(v.pos, cat) > 4.0 {
                    return self.walk_step(v, [cat[0], v.pos[1], cat[2]], 0.5);
                }
                let yaw = look_yaw(v.pos, cat);
                v.yaw = yaw;
                return Some((v.pos, yaw));
            }
            v.cat_target = None;
            return None;
        }
        // Пауза между играми с кошкой.
        if !rand::random::<u32>().is_multiple_of(20) {
            return None;
        }
        let cat = cats
            .iter()
            .filter(|p| crate::mobs::dist2(v.pos, **p) <= 8.0 * 8.0)
            .min_by(|a, b| {
                crate::mobs::dist2(v.pos, **a).total_cmp(&crate::mobs::dist2(v.pos, **b))
            })
            .copied()?;
        v.cat_target = Some(cat);
        v.cat_timer = 60;
        if crate::mobs::dist2(v.pos, cat) <= 4.0 {
            let yaw = look_yaw(v.pos, cat);
            v.yaw = yaw;
            Some((v.pos, yaw))
        } else {
            self.walk_step(v, [cat[0], v.pos[1], cat[2]], 0.5)
        }
    }

    /// `LookAndFollowTradingPlayerSink`: пока открыто окно торговли, житель
    /// смотрит на игрока и подходит к нему (close 2).
    pub(super) fn trading_follow_step(
        &self,
        v: &mut Villager,
        uuid: Uuid,
    ) -> Option<([f64; 3], f32)> {
        let player = self.live.lock().unwrap().get(&uuid).map(|l| l.pos)?;
        let cell = [
            v.pos[0].floor() as i32,
            v.pos[1].floor() as i32,
            v.pos[2].floor() as i32,
        ];
        let in_water = self.block(cell).is_some_and(|s| self.water_at(Some(s)));
        let now = self.game_time();
        if !trading_follow_allowed(
            crate::mobs::dist2(v.pos, player),
            in_water,
            was_hurt_recently(now, v.hurt_time),
        ) {
            // `LookAndFollowTradingPlayerSink.stop`: стереть WALK_TARGET
            // и LOOK_TARGET, чтобы житель не шёл по старой цели.
            if v.trading_follow {
                v.trading_follow = false;
                v.move_target = None;
                v.move_speed = 0.0;
                v.look_at = None;
            }
            return None;
        }
        v.trading_follow = true;
        v.look_at = Some(player);
        v.look_timer = 45;
        if let Some(target) = stop_point(v.pos, player, 2.0) {
            v.move_target = Some(target);
            if let Some(step) = self.walk_step(v, target, 0.5) {
                return Some(step);
            }
        }
        v.move_target = None;
        v.move_speed = 0.0;
        let yaw = look_yaw(v.pos, player);
        v.yaw = yaw;
        Some((v.pos, yaw))
    }

    /// `TradeWithVillager.tick` (idle/meet): ведёт `INTERACTION_TARGET`-жителя —
    /// сближение, слухи, еда/requestedItems и взгляд.
    pub(super) fn trade_with_target(
        &self,
        id: i32,
        v: &mut Villager,
        others: &[VillagerRef],
        profiles: &[VillagerProfile],
        gossip: &mut Vec<(i32, i32)>,
    ) -> Option<([f64; 3], f32)> {
        let target = v.interaction_target?;
        let Some((other_id, _, pos)) = others
            .iter()
            .find(|(other, uuid, _)| *other != id && *uuid == target)
        else {
            v.interaction_target = None;
            return None;
        };
        // `BehaviorUtils.targetIsValid`: цель должна оставаться в
        // `NEAREST_VISIBLE_LIVING_ENTITIES` (бокс 16 + видимость).
        if !trade_target_visible(v.pos, *pos, self.has_line_of_sight(v.pos, *pos)) {
            v.interaction_target = None;
            return None;
        }
        // `TradeWithVillager.tick`: сплетни на `distanceToSqr <= 5.0`
        // (≈2.24 блока), иначе идём к партнёру (0.5, close 2).
        if crate::mobs::dist2(v.pos, *pos) > 5.0
            && let Some(step) = stop_point(v.pos, *pos, 2.0)
        {
            return self.walk_step(v, step, 0.5);
        }
        // `TradeWithVillager.tick`: смотреть друг на друга, обмениваться
        // слухами (`Villager.gossip`) и едой/requestedItems.
        gossip.push((id, *other_id));
        if let Some((_, profession, wants_food)) =
            profiles.iter().find(|(pid, _, _)| pid == other_id)
        {
            self.trade_step(v, *pos, profession, *wants_food);
        }
        let yaw = look_yaw(v.pos, *pos);
        v.yaw = yaw;
        Some((v.pos, yaw))
    }

    /// `SocializeAtBell`: раз в 100 тиков у колокола выбрать ближайшего
    /// жителя в 32 блоках, подойти и смотреть на него.
    pub(super) fn socialize_step(
        &self,
        id: i32,
        v: &mut Villager,
        others: &[VillagerRef],
        profiles: &[VillagerProfile],
        gossip: &mut Vec<(i32, i32)>,
    ) -> Option<([f64; 3], f32)> {
        if v.interaction_target.is_some() {
            return self.trade_with_target(id, v, others, profiles, gossip);
        }
        let bell = v.meeting_point?;
        // `SocializeAtBell`: 1% за тик и колокол ближе 4 от центра блока.
        if !rand::random::<u32>().is_multiple_of(100) || !closer_to_center_than(v.pos, bell, 4.0) {
            return None;
        }
        let (_, uuid, pos) = others
            .iter()
            .filter(|(other, _, _)| *other != id)
            .filter(|(_, _, pos)| {
                // `SocializeAtBell`: `distanceToSqr <= 32.0` (≈5.66 блока).
                crate::mobs::dist2(v.pos, *pos) <= 32.0 && self.has_line_of_sight(v.pos, *pos)
            })
            .min_by(|a, b| {
                crate::mobs::dist2(v.pos, a.2).total_cmp(&crate::mobs::dist2(v.pos, b.2))
            })?;
        v.interaction_target = Some(*uuid);
        // `WALK_TARGET = new WalkTarget(new EntityTracker(target, false), 0.3, 1)`.
        if crate::mobs::dist2(v.pos, *pos) <= 1.0 {
            let yaw = look_yaw(v.pos, *pos);
            v.yaw = yaw;
            Some((v.pos, yaw))
        } else {
            self.walk_step(v, *pos, 0.3)
        }
    }
}
