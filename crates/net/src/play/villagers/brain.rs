//! `Brain.tick` жителя: выбор и ход дел.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Один шаг `Brain`/`WalkTarget`: работа, встреча у колокола, отдых дома
    /// и прогулка в `idle`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn villager_ai_step(
        &self,
        id: i32,
        v: &mut Villager,
        others: &[VillagerRef],
        profiles: &[VillagerProfile],
        cats: &[[f64; 3]],
        breedable: &[(i32, bool, String)],
        babies: &[(i32, u128, [f64; 3], Option<u128>)],
        births: &mut Vec<Birth>,
        later: &mut Vec<Later>,
        gossip: &mut Vec<(i32, i32)>,
    ) -> Option<([f64; 3], f32)> {
        // `MEETING_POINT` ищется до выбора цели, иначе стек не увидит встречу.
        if v.activity == Activity::Meet
            && v.meeting_point.is_none()
            && let Some(bell) = self.meeting_point_near(v.pos)
        {
            v.meeting_point = Some(bell);
            // `AcquirePoi(MEETING_POINT)`: `PoiManager.take` (до 32 тикетов).
            self.add_poi_claim(bell, id);
            // `AcquirePoi(MEETING_POINT, …, Optional.of((byte)14))`.
            self.hub
                .send_about(id, inv::entity_event(self.ids.entity_event, id, 14));
        }
        // `WanderingTrader.registerGoals` → `AvoidEntityGoal<Zombie>` и
        // `AvoidEntityGoal<Illager>`: без торговли торговец убегает от
        // зомби/иллагеров/вексов в 8 блоках со множителем 0.5. Это идёт раньше
        // `VillagerPanicTrigger`, иначе паника съедает ход.
        if v.trader == TraderKind::Wandering
            && v.trading_player.is_none()
            && let Some(threat) = self.trader_threat(v)
        {
            let away = trader_flee_target(v.pos, threat);
            v.move_target = Some(away);
            v.move_speed = 0.5;
            return self.walk_step(v, away, 0.5);
        }
        // `VillagerPanicTrigger` (core, priority 0): `HURT_BY` или
        // `NEAREST_HOSTILE` включают `Activity.PANIC`; `start` один раз
        // стирает PATH/WALK_TARGET/LOOK_TARGET/BREED_TARGET/INTERACTION_TARGET.
        let now = self.game_time();
        if !v.panicking && panic_trigger_active(v.hurt_by, v.nearest_hostile) {
            v.panicking = true;
            v.interaction_target = None;
            v.tag_target = None;
            v.look_at = None;
            v.look_timer = 0;
            v.move_target = None;
            v.move_speed = 0.0;
            v.nav_path.clear();
            v.nav_goal = None;
            v.path_from = None;
            v.path_to = None;
        }
        if v.panicking {
            if !still_scared(v.pos, v.hurt_by, v.nearest_hostile, v.hurt_from) {
                v.hurt_by = false;
                v.hurt_entity = None;
                v.hurt_from = None;
                v.panicking = false;
            } else if let Some(from) = panic_threat(v.nearest_hostile, v.hurt_from) {
                // `SetWalkTargetAwayFrom(NEAREST_HOSTILE)` идёт раньше
                // `SetWalkTargetAwayFrom(HURT_BY_ENTITY)`; обе — priority 1.
                if panic_away_ready(crate::mobs::dist2(v.pos, from)) {
                    let target = v
                        .move_target
                        .filter(|t| away_from_target(*t, v.pos, from))
                        .or_else(|| self.away_point(v.pos, from));
                    v.move_target = target;
                    v.move_speed = if target.is_some() { 0.75 } else { 0.0 };
                    return target.and_then(|target| self.walk_step(v, target, 0.75));
                }
            }
            // Priority 3: `VillageBoundRandomStroll(0.75, 2, 2)`.
            if let Some(target) = self.village_bound_stroll_point(v.pos, 2, 2) {
                v.move_target = Some(target);
                v.move_speed = 0.75;
                return self.walk_step(v, target, 0.75);
            }
            v.move_target = None;
            v.move_speed = 0.0;
            return None;
        }
        // `SetRaidStatus`: пре-рейд/укрытие важнее расписания.
        if v.raid_phase != RaidPhase::None
            && let Some(step) = self.raid_step(id, v, later)
        {
            return Some(step);
        }
        // `ReactToBell`: звон без рейда — HIDE на 300 тиков; `SetHiddenState`
        // выходит по `counter > 300 || HEARD_BELL_TIME + 300 <= now`, счётчик
        // растёт только когда укрытие ближе 3 блоков.
        if v.raid_phase == RaidPhase::None && v.bell_hide_until != 0 {
            if !hidden_state_should_end(v.hide_counter, v.bell_hide_until, now) {
                let feet = [
                    v.pos[0].floor() as i32,
                    v.pos[1].floor() as i32,
                    v.pos[2].floor() as i32,
                ];
                if v.hiding_place
                    .is_some_and(|place| block_closer_than(feet, place, HIDDEN_STATE_CLOSE_ENOUGH))
                {
                    v.hide_counter += 1;
                }
                // `getHidePackage`: `LocateHidingPlace(32, 0.625, 2)`.
                if let Some(step) = self.hide_step(v, 32, 0.625, 2.0) {
                    return Some(step);
                }
                // Укрытие ещё не найдено (`LocateHidingPlace`) — HIDE живёт.
                return None;
            }
            // `SetHiddenState`: стереть HEARD_BELL_TIME/HIDING_PLACE и
            // вернуться к расписанию (`updateActivityFromSchedule`).
            v.bell_hide_until = 0;
            v.hiding_place = None;
            v.hide_counter = 0;
        }
        // `LookAndFollowTradingPlayerSink` (приоритет 3 core-пакета).
        // `stop` (торговля закрыта) стирает WALK_TARGET/LOOK_TARGET.
        if v.trading_player.is_none() && v.trading_follow {
            v.trading_follow = false;
            v.move_target = None;
            v.move_speed = 0.0;
            v.look_at = None;
        }
        if let Some(player) = v.trading_player
            && let Some(step) = self.trading_follow_step(v, player)
        {
            return Some(step);
        }
        // `WanderingTrader.WanderToPositionGoal(0.35)`: идёт к `WanderTarget`
        // и стирает его по достижении.
        if v.trader == TraderKind::Wandering
            && v.trading_player.is_none()
            && let Some(target) = v.wander_target
        {
            let center = [
                f64::from(target[0]) + 0.5,
                f64::from(target[1]),
                f64::from(target[2]) + 0.5,
            ];
            if crate::mobs::dist2(v.pos, center) < 2.25 {
                v.wander_target = None;
            } else {
                v.move_target = Some(center);
                v.move_speed = 0.35;
                return self.walk_step(v, center, 0.35);
            }
        }
        // `GoToWantedItem` (work-пакет, приоритет 5).
        if v.activity == Activity::Work
            && v.move_target.is_none()
            && let Some(step) = self.pickup_step(v)
        {
            return Some(step);
        }

        // `MoveToTargetSink` (приоритет 1): пока есть `WALK_TARGET`, житель
        // только идёт к нему — рабочие поведения не запускаются.
        if let Some(target) = v.move_target {
            let cell = [
                target[0].floor() as i32,
                target[1].floor() as i32,
                target[2].floor() as i32,
            ];
            let feet = [
                v.pos[0].floor() as i32,
                v.pos[1].floor() as i32,
                v.pos[2].floor() as i32,
            ];
            // `MoveToTargetSink.reachedTarget`: Манхэттен до блока цели
            // не больше `WalkTarget.closeEnoughDist`.
            if walk_target_reached(block_manhattan(feet, cell), v.move_close) {
                v.cant_reach_since = 0;
                v.cant_reach_target = None;
                v.path_cooldown = 0;
                v.move_target = None;
                v.move_speed = 0.0;
                v.move_close = 1;
                v.walk_deadline = 0;
                v.walk_target_cell = None;
            } else if now < v.path_cooldown {
                // `MoveToTargetSink.remainingCooldown`: цель остаётся, но путь
                // в этом тике не строим.
            } else {
                // `Behavior.endTimestamp`: сессия `MoveToTargetSink` живёт
                // 150..250 тиков, затем `timedOut` останавливает её.
                if v.walk_target_cell.is_none() {
                    v.walk_target_cell = Some(cell);
                    v.walk_deadline = walk_window_end(now, rand::random());
                }
                if walk_target_changed(v.walk_target_cell, cell) {
                    // `canStillUse`: цель сменилась — сессия останавливается,
                    // `WALK_TARGET`/`PATH` стираются (`stop`).
                    v.move_target = None;
                    v.move_speed = 0.0;
                    v.move_close = 1;
                    v.walk_deadline = 0;
                    v.walk_target_cell = None;
                } else if now > v.walk_deadline {
                    let stuck = block_manhattan(feet, cell) > v.move_close.max(0) + 1;
                    v.move_target = None;
                    v.move_speed = 0.0;
                    v.move_close = 1;
                    v.walk_deadline = 0;
                    v.walk_target_cell = None;
                    if stuck {
                        v.path_cooldown = now + stuck_path_cooldown(rand::random());
                    }
                } else {
                    if v.cant_reach_target != Some(cell) {
                        v.cant_reach_target = Some(cell);
                        v.cant_reach_since = 0;
                    }
                    // Скорость из `WalkTarget` (у поведения своя, иначе обычная).
                    if let Some(step) =
                        self.walk_step(v, target, walk_modifier(v.move_speed, v.trader))
                    {
                        return Some(step);
                    }
                    // Путь не построен/житель застрял (`tryComputePath` false).
                    if v.cant_reach_since == 0 {
                        v.cant_reach_since = now;
                    }
                    // `SetWalkTargetFromBlockMemory`: параметры памяти (JOB_SITE
                    // 9/100/1200, HOME 1/150/1200, MEETING 2/150/200); иначе
                    // общие 9 блоков и 1000 тиков.
                    let params =
                        poi_walk_params(v.job_site, v.home, v.meeting_point, cell, v.activity);
                    let manhattan = block_manhattan(feet, cell);
                    let far = match params {
                        Some(p) => manhattan > p.max_distance,
                        None => manhattan > 9,
                    };
                    let max_time = params.map_or(1000, |p| p.max_time);
                    if cant_reach_expired(v.cant_reach_since, now, max_time) {
                        // `SetWalkTargetFromBlockMemory`: по таймауту память
                        // освобождается сразу, без случайного обхода.
                        self.forget_unreachable(id, v, cell);
                    } else if far {
                        // `SetWalkTargetFromBlockMemory` — 15×7, generic
                        // `MoveToTargetSink.tryComputePath` — 10×7.
                        let fallback = if params.is_some() {
                            self.fallback_walk_target(feet, cell)
                        } else {
                            self.sink_fallback_walk_target(feet, cell)
                        };
                        if let Some(step) = fallback {
                            v.move_target = Some(step);
                            v.cant_reach_since = 0;
                            v.cant_reach_target = None;
                        } else {
                            self.forget_unreachable(id, v, cell);
                        }
                    }
                    // `MoveToTargetSink.stop`: застряв, цель стирается и
                    // ставится `remainingCooldown = random.nextInt(40)`;
                    // простое приближение к цели кулдауна не даёт.
                    if v.move_target.is_none() || v.move_target == Some(target) {
                        let stuck = manhattan > v.move_close.max(0) + 1;
                        v.move_target = None;
                        v.move_speed = 0.0;
                        v.move_close = 1;
                        v.walk_deadline = 0;
                        v.walk_target_cell = None;
                        if stuck {
                            v.path_cooldown = now + stuck_path_cooldown(rand::random());
                        }
                    }
                }
            }
        }
        // `RunOne` work-пакета: действия выбираются по весам, а ветка
        // завершается по факту (дошёл/собрал), затем перевыбор.
        // `SetWalkTargetFromBlockMemory(JOB_SITE, 0.5, 9, 100, 1200)`:
        // приоритет 2 — пока до работы больше 9 блоков, житель только идёт
        // (close 9, максимум 100, 1200 тиков до отказа).
        if v.activity == Activity::Work
            && v.move_target.is_none()
            && let Some(site) = v.job_site
        {
            let feet = [
                v.pos[0].floor() as i32,
                v.pos[1].floor() as i32,
                v.pos[2].floor() as i32,
            ];
            let d = block_manhattan(feet, site);
            if d > 9
                && let Some(target) = self.stand_near(site, v.pos)
            {
                v.move_target = Some(target);
                v.move_speed = 0.5;
                // `SetWalkTargetFromBlockMemory(JOB_SITE, …, close 9)`.
                v.move_close = 9;
            }
        }
        if v.activity == Activity::Work {
            match v.work_goal {
                WorkGoal::Harvest | WorkGoal::UseBonemeal => {
                    if let Some(step) = self.farm_step(v) {
                        return Some(step);
                    }
                    v.goal_timer = 0;
                }
                WorkGoal::WorkAtPoi => {
                    // `canStillUse`: `jobSite.pos.closerToCenterThan(position, 1.73)`
                    // (центр блока, строго).
                    let at_site = v
                        .job_site
                        .is_some_and(|site| closer_to_center_than(v.pos, site, 1.73));
                    // `WorkAtPoi.checkExtraStartConditions`: гейт 300 тиков +
                    // 1/2; `lastCheck = gameTime` ставится **до** проверки
                    // дистанции, поэтому далёкий житель тоже тратит попытку.
                    let ready = work_start_ready(now, v.work_cooldown, rand::random());
                    if ready {
                        v.work_cooldown = now;
                    }
                    // `Behavior.DEFAULT_DURATION`: потом `RunOne` выбирает заново.
                    if !at_site || v.work_active && work_shift_over(now, v.work_cooldown) {
                        v.work_active = false;
                        v.goal_timer = 0;
                    } else {
                        if !v.work_active {
                            if ready {
                                v.work_active = true;
                                v.last_worked_at = work_started_at(now);
                                if let Some(sound) = work_sound(&v.profession) {
                                    self.play_sound(
                                        None,
                                        &sound,
                                        crate::sounds::NEUTRAL,
                                        v.pos,
                                        1.0,
                                        villager_voice_pitch(v),
                                    );
                                }
                                self.use_workstation(v);
                                v.restock_due = true;
                            } else {
                                // Старт не состоялся — RunOne перевыбирает.
                                v.goal_timer = 0;
                            }
                        }
                        // `WorkAtPoi.start`: LOOK_TARGET на рабочий блок.
                        if let Some(site) = v.job_site {
                            let target = [
                                site[0] as f64 + 0.5,
                                site[1] as f64 + 0.5,
                                site[2] as f64 + 0.5,
                            ];
                            return Some((v.pos, look_yaw(v.pos, target)));
                        }
                        return Some((v.pos, v.yaw));
                    }
                }
                WorkGoal::StrollAroundPoi => {
                    // `StrollAroundPoi(JOB_SITE, 0.4, 4)`: пауза 180.
                    // `OneShot`-триггер не удерживает ветку: если прогулка
                    // не началась (пауза/рядом нет места), `RunOne` вправе
                    // выбрать другую цель, иначе житель застревает в ней.
                    let site = v.job_site.unwrap_or([
                        v.pos[0].floor() as i32,
                        v.pos[1].floor() as i32,
                        v.pos[2].floor() as i32,
                    ]);
                    let center = Self::poi_center(site);
                    let dist = crate::mobs::dist2(v.pos, center);
                    if dist < 16.0
                        && v.move_target.is_none()
                        && poi_stroll_ready(dist, 16.0, v.stroll_cooldown, now)
                    {
                        // `WalkTarget(pos, 0.4, close 1)`.
                        if let Some(target) = self.land_random_point(v.pos, 8, 6) {
                            v.move_target = Some(target);
                            v.move_speed = 0.4;
                        }
                        v.stroll_cooldown = now + 180;
                    }
                    v.goal_timer = 0;
                }
                WorkGoal::StrollToPoiList => {
                    // `StrollToPoiList(SECONDARY_JOB_SITE, ...)`: у
                    // не-фермеров память пуста → поведение fails. Пустой
                    // список грядок тоже не должен запирать `RunOne`.
                    let site = v.job_site.unwrap_or([
                        v.pos[0].floor() as i32,
                        v.pos[1].floor() as i32,
                        v.pos[2].floor() as i32,
                    ]);
                    let center = Self::poi_center(site);
                    let dist = crate::mobs::dist2(v.pos, center);
                    if v.profession == "minecraft:farmer"
                        && dist < 36.0
                        && v.move_target.is_none()
                        && poi_stroll_ready(dist, 36.0, v.stroll_cooldown, now)
                    {
                        let candidate = self.secondary_job_sites(v.pos);
                        if let Some(f) = (!candidate.is_empty())
                            .then(|| candidate[rand::random::<usize>() % candidate.len()])
                        {
                            // `StrollToPoiList(..., speed, 1, 6, ...)`.
                            if let Some(target) = self.stand_near(f, v.pos) {
                                v.move_target = Some(target);
                                v.move_speed = 0.5;
                            }
                            v.stroll_cooldown = now + 100;
                        }
                    }
                    v.goal_timer = 0;
                }
                WorkGoal::StrollToPoi => {
                    // `StrollToPoi(JOB_SITE, 0.4, 1, 10)`: пауза 80.
                    let site = v.job_site.unwrap_or([
                        v.pos[0].floor() as i32,
                        v.pos[1].floor() as i32,
                        v.pos[2].floor() as i32,
                    ]);
                    let center = Self::poi_center(site);
                    let dist = crate::mobs::dist2(v.pos, center);
                    if dist < 100.0
                        && v.move_target.is_none()
                        && poi_stroll_ready(dist, 100.0, v.stroll_cooldown, now)
                    {
                        // `StrollToPoi(JOB_SITE, 0.4, 1, 10)`.
                        if let Some(target) = self.stand_near(site, v.pos) {
                            v.move_target = Some(target);
                            v.move_speed = 0.4;
                        }
                        v.stroll_cooldown = now + 80;
                    }
                    v.goal_timer = 0;
                }
            }
        }
        // `TriggerGate` встречи: прогулка у колокола или социализация.
        if v.activity == Activity::Meet {
            // `SetWalkTargetFromBlockMemory(MEETING_POINT, 0.5, 6, 100, 200)`
            // (приоритет 2): к колоколу, только если дальше 6 блоков;
            // дальше 100 — случайная точка в его сторону.
            if v.move_target.is_none()
                && let Some(bell) = v.meeting_point
            {
                let feet = [
                    v.pos[0].floor() as i32,
                    v.pos[1].floor() as i32,
                    v.pos[2].floor() as i32,
                ];
                match meet_approach(block_manhattan(feet, bell)) {
                    2 => {
                        if let Some(target) = self.fallback_walk_target(feet, bell) {
                            v.move_target = Some(target);
                            v.move_speed = 0.5;
                            // `SetWalkTargetFromBlockMemory(MEETING_POINT, …, close 6)`.
                            v.move_close = 6;
                        }
                    }
                    1 => {
                        if let Some(target) = self.stand_near(bell, v.pos) {
                            v.move_target = Some(target);
                            v.move_speed = 0.5;
                            v.move_close = 6;
                        }
                    }
                    _ => {}
                }
            }
            match v.meet_goal {
                MeetGoal::Socialize => {
                    if let Some(step) = self.socialize_step(id, v, others, profiles, gossip) {
                        v.branch_timer = 200;
                        return Some(step);
                    }
                    v.branch_timer -= 1;
                    if v.branch_timer <= 0 {
                        v.goal_timer = 0;
                    }
                }
                MeetGoal::Stroll => {
                    // `StrollAroundPoi(MEETING_POINT, 0.4, 40)`: пауза 180.
                    let Some(bell) = v.meeting_point else {
                        v.goal_timer = 0;
                        return None;
                    };
                    let center = Self::poi_center(bell);
                    let dist = crate::mobs::dist2(v.pos, center);
                    if dist < 1600.0
                        && v.move_target.is_none()
                        && poi_stroll_ready(dist, 1600.0, v.stroll_cooldown, now)
                    {
                        // `WalkTarget(pos, 0.4, close 1)`.
                        if let Some(target) = self.land_random_point(v.pos, 8, 6) {
                            v.move_target = Some(target);
                            v.move_speed = 0.4;
                        }
                        v.stroll_cooldown = now + 180;
                    }
                    v.goal_timer = 0;
                }
            }
        }
        // `RunOne` rest-пакета без дома.
        if v.activity == Activity::Rest && v.home.is_none() {
            let now = self.game_time();
            match v.rest_goal {
                RestGoal::ClosestHome => {
                    if v.move_target.is_none() && home_scan_ready(v.last_home_scan, now) {
                        let origin = [
                            v.pos[0].floor() as i32,
                            v.pos[1].floor() as i32,
                            v.pos[2].floor() as i32,
                        ];
                        let homes = self.home_candidates(origin, 48);
                        // `findClosest(HOME, ..., 48, ANY)`: скан только если
                        // ближайший дом дальше 2 блоков (`BlockPos.distSqr > 4`).
                        let closest = homes.first().copied();
                        if closest
                            .is_some_and(|home| home_distance_ok(block_dist_sqr(home, origin)))
                        {
                            // `lastScan = gameTime + random.nextInt(20)`.
                            v.last_home_scan = next_home_scan(now, rand::random());
                            let expiry = v.last_home_scan + 40;
                            let from = origin;
                            let mut inspected = 0;
                            let mut reached = false;
                            // `findAllWithType(HOME, extraPredicate, ..., ANY)`:
                            // до 4 новых домов, каждый кэшируется до `lastScan+40`
                            // ещё до проверки пути.
                            for &home in &homes {
                                if !home_cache_accepts(
                                    v.failed_homes.contains_key(&home),
                                    inspected,
                                ) {
                                    continue;
                                }
                                inspected += 1;
                                v.failed_homes.insert(home, expiry);
                                let target = self.stand_near(home, v.pos);
                                let reachable = target.is_some_and(|t| {
                                    find_path(
                                        from,
                                        [
                                            t[0].floor() as i32,
                                            t[1].floor() as i32,
                                            t[2].floor() as i32,
                                        ],
                                        |p| self.nav_passable(p),
                                    )
                                    .is_some()
                                });
                                if reachable {
                                    v.move_target = target;
                                    reached = true;
                                    break;
                                }
                            }
                            if !reached {
                                // Неудачный скан чистит записи со сроком ниже
                                // нового `lastScan`.
                                v.failed_homes.retain(|_, until| *until >= v.last_home_scan);
                            }
                        }
                    }
                    // `SetClosestHomeAsWalkTarget.create(speed)`.
                    if let Some(target) = v.move_target
                        && let Some(step) = self.walk_step(v, target, 0.5)
                    {
                        return Some(step);
                    }
                    v.goal_timer = 0;
                }
                RestGoal::Brownian => {
                    // `InsideBrownianWalk.create(speed)`.
                    if v.move_target.is_none() {
                        v.move_target = self.inside_brownian_point(v.pos);
                    }
                    if let Some(target) = v.move_target
                        && let Some(step) = self.walk_step(v, target, 0.5)
                    {
                        return Some(step);
                    }
                    v.goal_timer = 0;
                }
                RestGoal::ClosestVillage => {
                    // `GoToClosestVillage.create(speed, 4)`.
                    if v.move_target.is_none() {
                        v.move_target = self.closest_village_point(v.pos);
                    }
                    if let Some(target) = v.move_target
                        && let Some(step) = self.walk_step(v, target, 0.5)
                    {
                        return Some(step);
                    }
                    v.goal_timer = 0;
                }
                RestGoal::DoNothing => {
                    v.branch_timer -= 1;
                    if v.branch_timer <= 0 {
                        v.goal_timer = 0;
                    }
                    return Some((v.pos, v.yaw));
                }
            }
            let _ = now;
        }
        // Навигация продолжается, пока поведение-«однократка» уже
        // завершилось (`MoveToTargetSink`).
        if let Some(target) = v.move_target
            && let Some(step) = self.walk_step(v, target, walk_modifier(0.0, v.trader))
        {
            return Some(step);
        }
        let other_babies = babies.iter().filter(|(bid, ..)| *bid != id).count();
        // `getPlayPackage`: салки (5) при других малышах, иначе RunOne.
        if v.age < 0 && v.activity == Activity::Play {
            if other_babies > 0 {
                if let Some(step) = self.play_tag_step(id, v, babies) {
                    return Some(step);
                }
            } else {
                let branch = weighted_pick(&play_weights(), rand::random::<u32>());
                // `getPlayPackage` RunOne: каждая ветка — OneShot/Behavior,
                // после неудачи/завершения RunOne перевыбирает поведение.
                match branch {
                    Some(IdleGoal::Cat) => {
                        if let Some(step) = self.cat_step(v, cats) {
                            return Some(step);
                        }
                        v.goal_timer = 0;
                    }
                    Some(IdleGoal::JumpBed) => {
                        if let Some(step) = self.jump_on_bed_step(id, v) {
                            return Some(step);
                        }
                        v.goal_timer = 0;
                    }
                    Some(IdleGoal::Stroll) => {
                        if v.move_target.is_none()
                            && let Some(target) = self.village_bound_stroll_point(v.pos, 10, 7)
                        {
                            v.move_target = Some(target);
                            v.move_speed = 0.5;
                        }
                        v.goal_timer = 0;
                    }
                    Some(IdleGoal::Look) => {
                        if let Some(target) = v.look_at
                            && v.move_target.is_none()
                        {
                            v.move_target = stop_point(v.pos, target, 2.0);
                        }
                        v.goal_timer = 0;
                    }
                    Some(IdleGoal::DoNothing) => {
                        v.branch_timer -= 1;
                        if v.branch_timer <= 0 {
                            v.goal_timer = 0;
                        }
                        return Some((v.pos, v.yaw));
                    }
                    _ => v.goal_timer = 0,
                }
            }
        }
        // `VillagerMakeLove` — свой `GateBehavior` рядом с `RunOne`: пока есть
        // `BREED_TARGET`, он тикает при любой ветке. Иначе пауза или беседа
        // съедала единственный тик, в который рождается ребёнок.
        if v.activity == Activity::Idle
            && v.breed_target.is_some()
            && let Some(step) = self.breed_step(id, v, others, breedable, births, later)
        {
            return Some(step);
        }
        // Нас держит рядом чужой `VillagerMakeLove`: ни прогулка, ни беседа не
        // уводят, пока ухаживающий ближе 5 (в квадрате).
        if v.activity == Activity::Idle
            && let Some((suitor, at)) = v.courted
        {
            if self.game_time() - at <= 1 {
                let yaw = look_yaw(v.pos, suitor);
                v.yaw = yaw;
                return match stop_point(v.pos, suitor, COURT_STOP) {
                    Some(step) => self.walk_step(v, step, 0.5),
                    None => Some((v.pos, yaw)),
                };
            }
            v.courted = None;
        }
        // `getIdlePackage` RunOne: кошка/прыжки/размножение по весам.
        if v.activity == Activity::Idle {
            match v.idle_goal {
                IdleGoal::Cat => {
                    if let Some(step) = self.cat_step(v, cats) {
                        return Some(step);
                    }
                    v.goal_timer = 0;
                }
                IdleGoal::JumpBed if v.age < 0 => {
                    if let Some(step) = self.jump_on_bed_step(id, v) {
                        return Some(step);
                    }
                    v.goal_timer = 0;
                }
                IdleGoal::Breed if self.can_breed(v) => {
                    if let Some(step) = self.breed_step(id, v, others, breedable, births, later) {
                        return Some(step);
                    }
                    v.goal_timer = 0;
                }
                IdleGoal::Stroll => {
                    if v.move_target.is_none()
                        && let Some(target) = self.village_bound_stroll_point(v.pos, 10, 7)
                    {
                        v.move_target = Some(target);
                        v.move_speed = 0.5;
                    }
                    v.goal_timer = 0;
                }
                IdleGoal::InteractVillager => {
                    // `TradeWithVillager` (idle-пакет): пока есть цель —
                    // сближение/слухи/еда/взгляд.
                    if let Some(step) = self.trade_with_target(id, v, others, profiles, gossip) {
                        return Some(step);
                    }
                    // Цели нет (или пропала) — `InteractWith(VILLAGER, 8, ..., 2)`.
                    if v.interaction_target.is_none()
                        && let Some((_, uuid, pos)) = others
                            .iter()
                            .filter(|(other, _, pos)| {
                                *other != id
                                    && interact_with_villager_ok(
                                        crate::mobs::dist2(v.pos, *pos),
                                        self.has_line_of_sight(v.pos, *pos),
                                    )
                            })
                            .min_by(|a, b| {
                                crate::mobs::dist2(v.pos, a.2)
                                    .total_cmp(&crate::mobs::dist2(v.pos, b.2))
                            })
                    {
                        v.interaction_target = Some(*uuid);
                        if let Some(step) = stop_point(v.pos, *pos, 2.0) {
                            v.move_target = Some(step);
                        }
                    } else {
                        v.goal_timer = 0;
                    }
                }
                IdleGoal::Look => {
                    // `SetWalkTargetFromLookTarget(speed, 2)`.
                    if let Some(target) = v.look_at
                        && v.move_target.is_none()
                    {
                        v.move_target = stop_point(v.pos, target, 2.0);
                    }
                    v.goal_timer = 0;
                }
                IdleGoal::DoNothing => {
                    v.branch_timer -= 1;
                    if v.branch_timer <= 0 {
                        v.goal_timer = 0;
                    }
                    return Some((v.pos, v.yaw));
                }
                _ => v.goal_timer = 0,
            }
        }
        if v.activity == Activity::Idle
            && (v.breed_target.is_some() || self.can_breed(v))
            && let Some(step) = self.breed_step(id, v, others, breedable, births, later)
        {
            return Some(step);
        }

        let goal = *goals_for(
            v.activity,
            v.home.is_some(),
            v.job_site.is_some(),
            v.meeting_point.is_some(),
        )
        .first()?;
        let target = match goal {
            Goal::Work => v.job_site.and_then(|p| self.stand_near(p, v.pos)),
            Goal::Rest => {
                let home = v.home?;
                // `SleepInBed.checkExtraStartConditions`: кровать ближе 2 от
                // центра, не занята, не раньше 100 тиков после пробуждения.
                let now = self.game_time();
                if closer_to_center_than(v.pos, home, 2.0)
                    && sleep_start_ready(now, v.sleep_cooldown)
                    && sleep_allowed(v.last_woken, now)
                {
                    self.start_villager_sleep(id, v);
                    return None;
                }
                // `SetWalkTargetFromBlockMemory(HOME, speed, 1, 150, 1200)`:
                // ближе 1 блока цель не ставится, дальше 150 — фолбэк.
                let feet = [
                    v.pos[0].floor() as i32,
                    v.pos[1].floor() as i32,
                    v.pos[2].floor() as i32,
                ];
                match home_approach(block_manhattan(feet, home)) {
                    2 => self.fallback_walk_target(feet, home),
                    1 => self.stand_near(home, v.pos),
                    _ => None,
                }
            }
            Goal::Meet => {
                if let Some(step) = self.socialize_step(id, v, others, profiles, gossip) {
                    return Some(step);
                }
                // `SetWalkTargetFromBlockMemory(MEETING_POINT, 0.4, 6, 100, 200)`:
                // ближе 6 блоков цель не ставится, `closeEnoughDist` — 6.
                if v.move_target.is_none()
                    && let Some(bell) = v.meeting_point
                {
                    let center = [bell[0] as f64 + 0.5, v.pos[1], bell[2] as f64 + 0.5];
                    v.move_target = stop_point(v.pos, center, 6.0);
                }
                v.move_target
            }
            Goal::Idle => {
                if v.move_target.is_none() || v.wander_timer <= 0 {
                    let base = v.job_site.or(v.home).unwrap_or([
                        v.pos[0].floor() as i32,
                        v.pos[1].floor() as i32,
                        v.pos[2].floor() as i32,
                    ]);
                    let dx = f64::from(rand::random::<u32>() % 13) - 6.0;
                    let dz = f64::from(rand::random::<u32>() % 13) - 6.0;
                    v.move_target = Some([
                        base[0] as f64 + 0.5 + dx,
                        v.pos[1],
                        base[2] as f64 + 0.5 + dz,
                    ]);
                    v.wander_timer = 100 + (rand::random::<u32>() % 100) as i32;
                }
                v.wander_timer -= 1;
                v.move_target
            }
        }?;
        self.walk_step(v, target, walk_modifier(0.0, v.trader))
    }
}
