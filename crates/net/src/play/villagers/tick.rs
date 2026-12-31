//! Тик жителей измерения.

use super::*;

/// Сдвинулся или повернулся — сказать клиентам.
/// Раз в `updateInterval`, а подъём с земли — сразу.
fn note_move(moves: &mut Vec<VillagerMove>, id: i32, v: &mut Villager, now: i64) {
    if (now + i64::from(id)) % 3 != 0 && v.body.vel[1] <= 0.2 {
        return;
    }
    let at = play::quantize(v.pos);
    if play::moved(v.sent_pos, at) || play::turned(v.sent_yaw, v.yaw) {
        v.sent_yaw = v.yaw;
        moves.push((id, v.pos, v.yaw, v.sent_pos, !v.airborne));
        v.sent_pos = at;
    }
}

#[own_unit]
impl PlayPlan {
    /// Прочитанные с диска жители входят в мир.
    pub(in crate::play) fn admit_villagers(&self) {
        let loaded = std::mem::take(&mut *self.sim().villagers_loaded.lock().unwrap());
        for v in loaded {
            let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
            let packets = self.villager_packets(id, &v).unwrap_or_default();
            let tracked = Tracked {
                id,
                pos: v.pos,
                range: self.tracking_range(self.type_of(v.trader).unwrap_or(0)),
            };
            let (uuid, named) = (v.uuid, v.custom_name.is_some());
            self.restore_poi_claims(id, &v);
            self.sim().villagers.lock().unwrap().insert(id, v);
            self.hub.spawn_tracked(tracked, packets);
            self.note_spawned(id, uuid, named);
            self.mark_work();
        }
    }

    pub(in crate::play) fn tick_villagers(&self) {
        self.tick_wandering_trader_spawner();
        self.admit_villagers();
        if self.sim().villagers.lock().unwrap().is_empty() {
            return;
        }
        let _loaded_only = LoadedOnly::enter();
        let now = self.game_time();
        // `PoiCompetitorScan` и `YieldJobSite` — OneShot core-пакета, то есть
        // проверяются каждый тик, а не раз в 20.
        self.resolve_poi_competitions();
        self.yield_potential_jobsites();
        let day = self.day_time();
        let mut moves: Vec<VillagerMove> = Vec::new();
        let newborn = self.newborn();
        let simulated = self.simulated_set();
        let ids: Vec<i32> = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter()
            // Появившийся в этой фазе (вылеченный зомби) ждёт следующего тика,
            // а житель вне симуляции — возвращения игрока.
            .filter(|(id, v)| **id < newborn && self.mob_is_simulated(&simulated, v.pos))
            .map(|(&id, _)| id)
            .collect();
        // Сенсор `NEAREST_VISIBLE_LIVING_ENTITIES` (упрощённо — без
        // проверки линии видимости): снимок жителей на этот тик.
        let others: Vec<VillagerRef> = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter()
            .map(|(&id, v)| (id, v.uuid.as_u128(), v.pos))
            .collect();
        let babies: Vec<(i32, u128, [f64; 3], Option<u128>)> = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, v)| v.age < 0)
            .map(|(&id, v)| (id, v.uuid.as_u128(), v.pos, v.tag_target))
            .collect();
        let breedable: Vec<(i32, bool, String)> = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter()
            .map(|(&id, v)| (id, self.can_breed(v), v.kind.clone()))
            .collect();
        let profiles: Vec<VillagerProfile> = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter()
            .map(|(&id, v)| (id, v.profession.clone(), self.wants_more_food(v)))
            .collect();
        // `VillagerHostilesSensor`: только монстры из таблицы типов и со
        // своей дальностью. Позиции живых сущностей нужны ещё и для
        // `HURT_BY_ENTITY` (память живёт, пока обидчик жив).
        let mobs = self.sim().mobs.lock().unwrap();
        let threats: Vec<(crate::mobs::Species, [f64; 3])> = mobs
            .values()
            .filter(|e| e.mob.alive() && e.mob.species.is_monster())
            .map(|e| (e.mob.species, e.mob.pos))
            .collect();
        let mut entity_pos: std::collections::HashMap<u128, [f64; 3]> = mobs
            .values()
            .filter(|e| e.mob.alive())
            .map(|e| (e.mob.uuid, e.mob.pos))
            .collect();
        drop(mobs);
        for (uuid, player) in self.live.lock().unwrap().iter() {
            entity_pos.insert(uuid.as_u128(), player.pos);
        }
        let cats: Vec<[f64; 3]> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .values()
            .filter(|e| e.mob.alive() && e.mob.species == crate::mobs::Species::Cat)
            .map(|e| e.mob.pos)
            .collect();
        let look_targets: Vec<([f64; 3], crate::mobs::Category)> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .values()
            .filter_map(|e| {
                if !e.mob.alive() || e.mob.species == crate::mobs::Species::Cat {
                    return None;
                }
                let category = e.mob.species.category();
                (look_category_weight(category) > 0).then_some((e.mob.pos, category))
            })
            .collect();
        let golems: Vec<[f64; 3]> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .values()
            .filter(|e| e.mob.alive() && e.mob.species == crate::mobs::Species::IronGolem)
            .map(|e| e.mob.pos)
            .collect();
        // Жители видят игроков своего мира, но не зрителей.
        let dim = self.active_dim();
        let visible: std::collections::HashSet<Uuid> = self
            .hub
            .players
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, p)| p.collects && p.dimension == dim)
            .map(|(uuid, _)| *uuid)
            .collect();
        let players: Vec<(Uuid, [f64; 3], Option<Stack>)> = self
            .live
            .lock()
            .unwrap()
            .iter()
            .filter(|(uuid, _)| visible.contains(uuid))
            .map(|(uuid, l)| (*uuid, l.pos, l.slots[36 + l.selected.min(8)]))
            .collect();
        let paths: Vec<VillagerPath> = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(&id, v)| Some((id, v.pos, v.path_from?, v.path_to?)))
            .collect();
        let mut births: Vec<Birth> = Vec::new();
        let mut later: Vec<Later> = Vec::new();
        // `Entity.isNoGravity`: флаг общий для всех сущностей и живёт в реестре.
        let weightless = self.weightless(&ids);
        let mut gossip: Vec<(i32, i32)> = Vec::new();
        let mut gone = Vec::new();
        let mut jobs: Vec<(i32, String, &'static str)> = Vec::new();
        let hero_id = self
            .survival
            .effects
            .get("minecraft:hero_of_the_village")
            .copied();
        let heroes: Vec<Uuid> = match hero_id {
            Some(id) => self
                .live
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, l)| l.effects.iter().any(|e| e.id == id))
                .map(|(uuid, _)| *uuid)
                .collect(),
            None => Vec::new(),
        };
        let mut gifts: Vec<([f64; 3], [f64; 3], String, bool)> = Vec::new();
        let mut golem_checks: Vec<(i32, usize)> = Vec::new();
        let rules = self.body_rules();
        let mut shell = body_shell();
        let mut toll = Toll::default();
        let mut dead: Vec<i32> = Vec::new();
        // `Villager.customServerAiStep`: event 14 после `broadcastEntityEvent`.
        let mut trade_events: Vec<i32> = Vec::new();
        for id in ids {
            let mut villagers = self.sim().villagers.lock().unwrap();
            // `ValidateNearbyPoi.bedIsOccupiedByVillager`: AABB любого жителя
            // против единичного куба блока кровати.
            let villager_pos: Vec<[f64; 3]> = villagers.values().map(|o| o.pos).collect();
            let Some(v) = villagers.get_mut(&id) else {
                continue;
            };
            // `Entity.baseTick`: `tickCount++` (UseBonemeal-гейт `% 10`).
            v.tick_count += 1;
            if self.body_base(id, v, &rules, &mut toll) {
                dead.push(id);
                continue;
            }
            if !v.alive() {
                self.body_move(
                    id,
                    v,
                    &mut shell,
                    weightless.contains(&id),
                    &rules,
                    &mut toll,
                );
                note_move(&mut moves, id, v, now);
                continue;
            }
            // `HurtBySensor`/`VillagerHostilesSensor`: независимые сканы раз
            // в 20 тиков со случайным первым сдвигом 0..19.
            if !v.no_ai {
                if v.hurt_scan_at == 0 {
                    v.hurt_scan_at = now + i64::from(rand::random::<u32>() % 20);
                }
                if now >= v.hurt_scan_at {
                    v.hurt_scan_at = now + 20;
                    v.hurt_by = hurt_by_present(now, v.last_hurt_at);
                    if v.hurt_by
                        && let Some(uuid) = v.last_hurt_entity
                        && entity_pos.contains_key(&uuid)
                    {
                        v.hurt_entity = Some(uuid);
                    }
                    if let Some(uuid) = v.hurt_entity {
                        match entity_pos.get(&uuid) {
                            Some(&pos) => v.hurt_from = Some(pos),
                            None => {
                                v.hurt_entity = None;
                                v.hurt_from = None;
                            }
                        }
                    }
                }
                if v.hostile_scan_at == 0 {
                    v.hostile_scan_at = now + i64::from(rand::random::<u32>() % 20);
                }
                if now >= v.hostile_scan_at {
                    v.hostile_scan_at = now + 20;
                    v.nearest_hostile =
                        nearest_hostile(v.pos, &threats, |p| self.has_line_of_sight(v.pos, p));
                }
            }
            if v.despawn_delay > 0 && v.trading_player.is_none() {
                v.despawn_delay -= 1;
                if v.despawn_delay == 0 {
                    gone.push(id);
                    continue;
                }
            }
            if v.trader == TraderKind::Villager && !v.no_ai {
                if v.potential_job_site.is_some() {
                    // `GoToPotentialJobSite` и `AssignProfessionFromJobSite` — каждый тик.
                    if let Some(change) = self.update_villager_job(id, v) {
                        jobs.push(change);
                    }
                } else if v.last_job_check == 0 {
                    // `AcquirePoi`: первый скан откладывается на 0..19 тиков.
                    v.last_job_check = first_poi_scan(now, rand::random());
                } else if now >= v.last_job_check {
                    v.last_job_check = next_poi_scan(now, rand::random());
                    if let Some(change) = self.update_villager_job(id, v) {
                        jobs.push(change);
                    }
                }
            }
            if v.health > 0.0 && self.rule_flag("mob_griefing") {
                // `Mob.aiStep`: подбор предметов в `ITEM_PICKUP_REACH`.
                self.auto_pickup(v);
            }
            // Часы мира переводит конец тика, ваниль — начало.
            v.maybe_decay_gossip(now + 1);
            // `Villager.customServerAiStep`: `lastTradedPlayer` -> TRADE (+2)
            // и `broadcastEntityEvent(14)`, затем сброс.
            if !v.no_ai
                && let Some(p) = v.last_traded_player.take()
            {
                v.add_gossip(p.as_u128(), GossipType::Trading, 2);
                trade_events.push(id);
            }
            // `Mob.baseTick`: `random(1000) < ambientSoundTime++`;
            // `Villager.getAmbientSound` — ничего во сне,
            // `entity.villager.trade` при торговле, иначе ambient.
            if v.health > 0.0 {
                let roll = i32::try_from(rand::random::<u32>() % 1000).unwrap_or(0);
                if roll < v.ambient_timer {
                    v.ambient_timer = -80;
                    if v.sleeping.is_none() {
                        let sound = if v.trading_player.is_some() {
                            "minecraft:entity.villager.trade"
                        } else {
                            "minecraft:entity.villager.ambient"
                        };
                        self.play_sound(
                            None,
                            sound,
                            crate::sounds::NEUTRAL,
                            v.pos,
                            1.0,
                            villager_voice_pitch(v),
                        );
                    }
                } else {
                    v.ambient_timer += 1;
                }
            }
            // `GolemSensor` (200 тиков): голем рядом ->
            // `GOLEM_DETECTED_RECENTLY` на 599 тиков.
            if now % 200 == 0
                && golems
                    .iter()
                    .any(|g| crate::mobs::dist2(*g, v.pos) <= 48.0 * 48.0)
            {
                v.golem_seen = now + 599;
            }
            // `VillagerPanicTrigger.tick`: раз в 100 тиков —
            // `spawnGolemIfNeeded(..., 3)` (пока жива паника).
            if !v.no_ai && now % 100 == 0 && panic_trigger_active(v.hurt_by, v.nearest_hostile) {
                golem_checks.push((id, 3));
            }
            if v.age < 0 {
                v.age += 1;
            } else if v.age > 0 {
                v.age -= 1;
            }
            if !v.no_ai && v.trader == TraderKind::Villager {
                // `SetRaidStatus`: 5% за тик (`nextInt(20) == 0`).
                if brain_roll_20(rand::random()) {
                    let phase = self.raid_phase_at(v.pos);
                    if phase != v.raid_phase {
                        v.raid_phase = phase;
                        // `SetRaidStatus` меняет только активность: `HIDING_PLACE`
                        // и `HEARD_BELL_TIME` живут до `SetHiddenState`.
                        v.move_target = None;
                        v.move_speed = 0.0;
                        // `CelebrateVillagersSurvivedRaid` стартует на победе и
                        // идёт ровно 600 тиков (`canStillUse` — рейд не остановлен).
                        v.celebrate_until = if phase == RaidPhase::Victory {
                            celebrate_window(now)
                        } else {
                            0
                        };
                    }
                }
                // `ResetRaidStatus`: 1/20 при отсутствии активного рейда —
                // `setDefaultActivity(IDLE)` + `updateActivityFromSchedule`.
                if reset_raid_status(rand::random(), v.raid_phase == RaidPhase::None) {
                    v.move_target = None;
                    v.move_speed = 0.0;
                    v.celebrate_until = 0;
                }
            }
            // `Villager.customServerAiStep`: 1/100 за тик в активном рейде.
            if !v.no_ai
                && v.raid_phase == RaidPhase::Raid
                && rand::random::<u32>().is_multiple_of(100)
            {
                self.hub
                    .send(None, inv::entity_event(self.ids.entity_event, id, 42));
            }
            if v.age < 0 && now % 20 == 0 && now != v.last_bed_check {
                v.last_bed_check = now;
                let types = std::collections::HashSet::from(["minecraft:home".to_owned()]);
                let origin = [
                    v.pos[0].floor() as i32,
                    v.pos[1].floor() as i32,
                    v.pos[2].floor() as i32,
                ];
                v.nearest_bed = self.nearest_poi(&types, origin, 24);
            }
            let activity = if v.age < 0 {
                Activity::at_baby(day)
            } else {
                Activity::at(day)
            };
            if v.activity != activity {
                v.activity = activity;
                v.move_target = None;
                v.move_speed = 0.0;
                v.wander_timer = 0;
                // `MEETING_POINT` — память core-пакета и при смене активности
                // не стирается (`UpdateActivityFromSchedule` её не трогает).
                v.interaction_target = None;
                v.tag_target = None;
                v.goal_timer = 0;
                // `SleepInBed` продолжает тикать и после смены активности:
                // его `stop` будит с `nextOkStartTime = now + 40`.
                if !v.no_ai && v.sleeping.is_some() {
                    self.stop_villager_sleep(id, v, &others);
                }
            }
            if v.trader == TraderKind::Villager && v.goal_timer <= 0 {
                // Конец ветки `RunOne`: `stop` её поведения сбрасывает
                // сессию `HarvestFarmland`/`UseBonemeal`.
                if v.farm_deadline > 0 {
                    self.stop_farm_session(v, now);
                }
                v.work_goal = weighted_pick(&work_weights(&v.profession), rand::random::<u32>())
                    .unwrap_or(WorkGoal::WorkAtPoi);
                v.idle_goal = weighted_pick(&idle_weights(), rand::random::<u32>())
                    .unwrap_or(IdleGoal::Stroll);
                v.meet_goal = weighted_pick(&meet_weights(), rand::random::<u32>())
                    .unwrap_or(MeetGoal::Socialize);
                v.rest_goal = weighted_pick(&rest_weights(), rand::random::<u32>())
                    .unwrap_or(RestGoal::DoNothing);
                v.branch_timer = do_nothing_ticks(v.activity, rand::random());
                v.work_active = false;
                v.goal_timer = 1;
            }
            if v.trader == TraderKind::Villager && !v.no_ai {
                self.validate_meeting_poi(v);
                // `ValidateNearbyPoi(JOB_SITE)` и `ResetProfession` — каждый тик.
                // Нанятый в этом тике получит профессию в его конце: до тех пор
                // место сверять не с чем, и оно сразу бы освободилось.
                if !jobs.iter().any(|(hired, ..)| *hired == id) {
                    self.validate_villager_job(v);
                    if let Some(change) = self.reset_villager_profession(id, v) {
                        jobs.push(change);
                    }
                }
                // `ValidateNearbyPoi(HOME)` — каждый тик.
                self.validate_villager_home(v, &villager_pos);
                // `AcquirePoi(HOME)`: первый скан 0..19, затем 20..39 тиков.
                if v.home.is_none() {
                    if v.last_home_check == 0 {
                        v.last_home_check = first_poi_scan(now, rand::random());
                    } else if now >= v.last_home_check {
                        v.last_home_check = next_poi_scan(now, rand::random());
                        self.acquire_villager_home(id, v);
                    }
                }
                let bed_gone = v.sleeping.is_some_and(|bed| {
                    self.block(bed).and_then(|s| self.poi_kind(s)) != Some("minecraft:home")
                });
                // `SleepInBed.canStillUse`: REST (без паники/рейда/HIDE), дом
                // на месте, `y > bedY + 0.4` и `closerToCenterThan(…, 1.14)`.
                let rest = rest_active(
                    v.activity,
                    v.panicking,
                    v.raid_phase != RaidPhase::None,
                    v.bell_hide_until != 0,
                ) && !panic_trigger_active(v.hurt_by, v.nearest_hostile);
                let keep_sleeping = v
                    .sleeping
                    .is_some_and(|bed| sleep_can_still_use(v.pos, bed, rest, !bed_gone));
                if v.sleeping.is_some() && !keep_sleeping {
                    // Замещающая активность/кровать — `SleepInBed.stop` (+40);
                    // устаревшая поза при уже не-REST — `WakeUp` без кулдауна.
                    if v.activity == Activity::Rest {
                        self.stop_villager_sleep(id, v, &others);
                    } else {
                        let _ = self.wake_villager(id, v, &others);
                    }
                }
                self.close_villager_doors(id, v, &others, &paths);
                if v.sleeping.is_none() {
                    let step = self.villager_ai_step(
                        id,
                        v,
                        &others,
                        &profiles,
                        &cats,
                        &breedable,
                        &babies,
                        &mut births,
                        &mut later,
                        &mut gossip,
                    );
                    if let Some((_, yaw)) = step {
                        v.yaw = yaw;
                    } else if let Some(yaw) = self
                        .look_at_customer(v, &players)
                        .or_else(|| self.look_step(v, &others, &players, &cats, &look_targets))
                    {
                        v.yaw = yaw;
                    }
                }
                if trades_and_gifts_active(v.activity) {
                    self.show_trades_step(id, v, &players);
                    self.notice_player(v, &players);
                } else if v.show_player.is_some() || v.show_sent.is_some() {
                    // Активность без `ShowTradesToPlayer` — `stop`: снять
                    // предмет и стереть `INTERACTION_TARGET`.
                    self.stop_showing(id, v);
                }
                self.sync_bonemeal_hand(id, v);
            }
            if v.trader == TraderKind::Wandering && !v.no_ai {
                self.trader_drinks(id, v, &mut toll);
            }
            if v.trader == TraderKind::Wandering
                && !v.no_ai
                && v.sleeping.is_none()
                && let Some((_, yaw)) = self.trader_ai_step(v)
            {
                v.yaw = yaw;
            }
            self.body_move(
                id,
                v,
                &mut shell,
                weightless.contains(&id),
                &rules,
                &mut toll,
            );
            note_move(&mut moves, id, v, now);
            if v.trader == TraderKind::Villager
                && !trades_and_gifts_active(v.activity)
                && v.gift_wait.is_some()
            {
                // `GiveGiftToHero.stop` при смене активности.
                v.gift_wait = None;
                v.gift_timer = 600 + (rand::random::<u32>() % 6001) as i32;
                v.move_target = None;
                v.move_speed = 0.0;
                v.look_at = None;
            }
            if v.trader == TraderKind::Villager && trades_and_gifts_active(v.activity) {
                // `NEAREST_VISIBLE_PLAYER` (`PlayerSensor`: FOLLOW_RANGE 16,
                // видимость), затем `getNearestTargetableHero` = `filter(isHero)`.
                // Важно: если ближайший видимый игрок не герой — подарка нет,
                // даже когда другой герой виден дальше.
                let hero = players
                    .iter()
                    .filter(|(_, pos, _)| crate::mobs::dist2(v.pos, *pos) <= 16.0 * 16.0)
                    .filter(|(_, pos, _)| self.has_line_of_sight(v.pos, *pos))
                    .min_by(|a, b| {
                        crate::mobs::dist2(v.pos, a.1).total_cmp(&crate::mobs::dist2(v.pos, b.1))
                    })
                    .filter(|(uuid, _, _)| heroes.contains(uuid))
                    .map(|(uuid, pos, _)| (*uuid, *pos));
                // `GiveGiftToHero`: Behavior с таймаутом 100 тиков; пока
                // герой дальше 5 блоков, житель идёт к нему (0.5, close 5),
                // смотрит на него и бросает подарок после 20 тиков.
                match hero {
                    Some((hero_uuid, hero_pos)) => {
                        if let Some(wait) = v.gift_wait {
                            v.yaw = look_yaw(v.pos, hero_pos);
                            // `isWithinThrowingDistance`: блок-расстояние < 5.
                            let feet = [
                                v.pos[0].floor() as i32,
                                v.pos[1].floor() as i32,
                                v.pos[2].floor() as i32,
                            ];
                            let hero_cell = [
                                hero_pos[0].floor() as i32,
                                hero_pos[1].floor() as i32,
                                hero_pos[2].floor() as i32,
                            ];
                            if block_closer_than(feet, hero_cell, 5.0) {
                                v.move_target = None;
                                v.move_speed = 0.0;
                                if wait <= 80 {
                                    gifts.push((v.pos, hero_pos, v.profession.clone(), v.age < 0));
                                    v.gift_timer = 600 + (rand::random::<u32>() % 6001) as i32;
                                    v.gift_wait = None;
                                    // `stop`: стереть `INTERACTION_TARGET` и предмет.
                                    self.stop_showing(id, v);
                                } else {
                                    v.gift_wait = Some(wait - 1);
                                }
                            } else if wait <= 0 {
                                // Таймаут поведения — `stop` пересчитывает паузу.
                                v.gift_wait = None;
                                v.gift_timer = 600 + (rand::random::<u32>() % 6001) as i32;
                                v.move_target = None;
                                v.move_speed = 0.0;
                                self.stop_showing(id, v);
                            } else {
                                v.move_target = Some([hero_pos[0], v.pos[1], hero_pos[2]]);
                                v.move_speed = 0.5;
                                v.gift_wait = Some(wait - 1);
                            }
                        } else if v.gift_timer > 0 {
                            v.gift_timer -= 1;
                        } else {
                            // `start`: `INTERACTION_TARGET = герой` (общая память
                            // с `ShowTradesToPlayer`).
                            v.gift_wait = Some(100);
                            v.player_target = Some(hero_uuid);
                        }
                    }
                    None => {
                        if v.gift_wait.is_some() {
                            // `canStillUse` = герой видим — иначе `stop`.
                            v.gift_wait = None;
                            v.gift_timer = 600 + (rand::random::<u32>() % 6001) as i32;
                            self.stop_showing(id, v);
                        }
                    }
                }
            }
        }
        for id in trade_events {
            self.hub
                .send(None, inv::entity_event(self.ids.entity_event, id, 14));
        }
        for id in toll.flags {
            self.send_shared(id);
        }
        for pos in toll.cracks {
            self.step_brittle(pos, Stepper::Mob);
        }
        for (pos, name, volume, pitch) in &toll.sounds {
            self.play_sound(None, name, crate::sounds::NEUTRAL, *pos, *volume, *pitch);
        }
        self.emit_treads(&toll.treads);
        for harm in toll.harms {
            let blow = Blow {
                amount: harm.amount,
                kind: Some(harm.source),
                early: harm.early,
                ..Blow::default()
            };
            self.strike_villager(harm.id, blow);
        }
        for id in dead {
            // `LivingEntity.tickDeath`: облачко и исчезновение на 20-м тике.
            self.hub
                .send_about(id, inv::entity_event(self.ids.entity_event, id, 60));
            self.remove_entity(id);
            self.mark_work();
        }
        for act in later {
            match act {
                Later::Eat(partner) => {
                    if let Some(p) = self.sim().villagers.lock().unwrap().get_mut(&partner) {
                        self.eat_and_digest_food(p);
                    }
                }
                Later::Come(partner, suitor) => {
                    if let Some(p) = self.sim().villagers.lock().unwrap().get_mut(&partner) {
                        p.courted = Some((suitor, now));
                    }
                }
                Later::Bell(bell) => self.alert_villagers_bell(bell),
            }
        }
        self.process_births(births);
        for (a, b) in gossip {
            self.gossip_villagers(a, b, now);
            // `Villager.gossip` -> `spawnGolemIfNeeded(..., 5)`.
            golem_checks.push((a, 5));
            golem_checks.push((b, 5));
        }
        for (id, needed) in golem_checks {
            self.spawn_golem_if_needed(id, needed, &golems);
        }
        for (id, pos, yaw, sent, on_ground) in moves {
            let q = play::quantize(pos);
            let packet = match play::delta(sent, q) {
                Some(d) => play::move_entity_pos_rot(
                    self.ids.move_entity_pos_rot,
                    id,
                    d,
                    yaw,
                    0.0,
                    on_ground,
                ),
                None => play::entity_position_sync(
                    self.ids.entity_position_sync,
                    id,
                    pos,
                    yaw,
                    0.0,
                    on_ground,
                ),
            };
            self.hub.send(None, packet);
            self.mark_work();
        }
        for (vpos, ppos, profession, baby) in gifts {
            let table = gift_table(&profession, baby);
            let no_prop = |_: &str| None;
            let level = |_: &str| 0;
            let smelt = |_: &str| None;
            let ctx = crate::loot::Ctx {
                prop: &no_prop,
                table: &table,
                block: "",
                tool: None,
                level: &level,
                entity: None,
                killed_by_player: false,
                smelt: &smelt,
                tagged: &|_| false,
                location: &|_| false,
            };
            let mut rng = rand::thread_rng();
            for drop in self.roll_with_modifiers(&ctx, None, None, &mut rng) {
                let origin = vpos.map(|v| v.floor() as i32);
                for stack in self.drop_stacks(&drop, Some(origin)) {
                    self.drop_item(
                        thrown_item_origin(vpos),
                        throw_item_velocity(vpos, ppos),
                        stack,
                        items::BLOCK_DELAY,
                    );
                }
            }
        }
        if !gone.is_empty() {
            let mut villagers = self.sim().villagers.lock().unwrap();
            for id in &gone {
                villagers.remove(id);
            }
            drop(villagers);
            self.hub.remove_tracked(&gone);
            self.mark_work();
        }
        // Точки исчезнувших жителей освобождаем (обычно их снимает
        // `release_poi` при сбросе профессии, здесь — страховка).
        if now % 100 == 0 {
            let alive: std::collections::HashSet<i32> = self
                .sim()
                .villagers
                .lock()
                .unwrap()
                .keys()
                .copied()
                .collect();
            self.dim_state()
                .poi_claims
                .lock()
                .unwrap()
                .retain(|_, ids| {
                    ids.retain(|id| alive.contains(id));
                    !ids.is_empty()
                });
        }
        self.restock_due(now);
        for (id, kind, profession, level) in jobs.into_iter().filter_map(|j| self.change_career(j))
        {
            self.hub.send(
                None,
                play::entity_meta(
                    self.ids.set_entity_data,
                    id,
                    &[(
                        19,
                        play::Meta::VillagerData {
                            kind: self.villager_type_id(&kind),
                            profession: self.profession_id(&profession),
                            level,
                        },
                    )],
                ),
            );
        }
    }

    /// Есть ли рядом (в кубе ±2) блок рабочего места.
    pub(in crate::play) fn track_villagers(&self, out: &mut Vec<Tracked>) {
        for (&id, v) in self.sim().villagers.lock().unwrap().iter() {
            out.push(Tracked {
                id,
                pos: v.pos,
                range: self.tracking_range(self.type_of(v.trader).unwrap_or(0)),
            });
        }
    }

    pub(in crate::play) fn villager_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let mut villagers = self.sim().villagers.lock().unwrap();
        let v = villagers.get_mut(&id)?;
        // См. `mob_spawn`: дельты из очереди зрителя легли бы дважды.
        v.sent_pos = play::UNSENT;
        self.villager_packets(id, v)
    }

    /// Позиция жителя и его UUID (для `@e` и `interact`).
    pub(in crate::play) fn villager_at(&self, id: i32) -> Option<([f64; 3], f32)> {
        self.sim()
            .villagers
            .lock()
            .unwrap()
            .get(&id)
            .map(|v| (v.pos, v.yaw))
    }

    pub(in crate::play) fn is_villager(&self, id: i32) -> bool {
        if id < 0 {
            return self.merchants.lock().unwrap().contains_key(&id);
        }
        self.sim().villagers.lock().unwrap().contains_key(&id)
    }

    /// Заголовок окна торговли: имя профессии (`Villager.getTitle`).
    pub(in crate::play) fn villager_title(&self, id: i32) -> serde_json::Value {
        let villagers = self.sim().villagers.lock().unwrap();
        let Some(v) = villagers.get(&id) else {
            return serde_json::json!({"translate": "entity.minecraft.villager"});
        };
        let title = v
            .custom_name
            .as_ref()
            .map(|n| serde_json::json!({ "text": n }))
            .unwrap_or_else(|| {
                let key = self.villager_named(v.trader, &v.profession);
                serde_json::json!({"translate": key})
            });
        self.hover_title(v.uuid, v.trader.entity_name(), title)
    }
}
