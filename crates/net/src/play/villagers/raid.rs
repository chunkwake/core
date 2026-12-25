//! Рейд, колокол, укрытия.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `Raids.getNearbyRaid` (96 блоков) и фаза `SetRaidStatus`.
    pub(super) fn raid_phase_at(&self, pos: [f64; 3]) -> RaidPhase {
        let dim = self.active_dim();
        let alive: std::collections::HashSet<u128> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .values()
            .filter(|e| e.mob.alive())
            .map(|e| e.mob.uuid)
            .collect();
        let raids = self.raids.lock().unwrap();
        let Some(raid) = raids
            .iter()
            .filter(|r| r.dim == dim && crate::mobs::dist2(r.center, pos) < 96.0 * 96.0)
            .min_by(|a, b| {
                crate::mobs::dist2(a.center, pos).total_cmp(&crate::mobs::dist2(b.center, pos))
            })
        else {
            return RaidPhase::None;
        };
        let alive_count = raid.raiders.iter().filter(|u| alive.contains(u)).count() as i32;
        raid_phase(raid.groups, alive_count, raid.cooldown, raid.celebration)
    }

    /// `Heightmap.Types.MOTION_BLOCKING`: блок с коллизией, жидкость или
    /// waterlogged-блок (`blocksMotion() || !fluid.isEmpty()`).
    pub(super) fn motion_blocking(&self, p: [i32; 3]) -> bool {
        self.block(p).is_some_and(|s| {
            motion_blocking_state(
                chunkwake_world::has_flag(s, chunkwake_world::flags::SOLID),
                self.state_name(s),
                self.survival.placement.prop(s, "waterlogged") == Some("true"),
            )
        })
    }

    /// `Heightmap.MOTION_BLOCKING`: Y первого воздуха над самым высоким
    /// блоком, мешающим движению (или держащим жидкость).
    pub(super) fn heightmap_top(&self, x: i32, z: i32) -> i32 {
        for y in (self.min_y()..(self.min_y() + self.template().height() as i32)).rev() {
            if self.motion_blocking([x, y, z]) {
                return y + 1;
            }
        }
        self.min_y()
    }

    /// `BlockAndLightGetter.canSeeSky`: небесный свет 15 в клетке.
    pub(in crate::play) fn can_see_sky(&self, pos: [f64; 3]) -> bool {
        let cell = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        self.with_world(|w| w.sky_light_at(cell)) == Some(15)
    }

    /// `MoveToSkySeeingSpot.hasNoBlocksAbove`.
    pub(super) fn has_no_blocks_above(&self, pos: [f64; 3]) -> bool {
        sky_spot_ok(
            self.can_see_sky(pos),
            self.heightmap_top(pos[0].floor() as i32, pos[2].floor() as i32),
            pos[1],
        )
    }

    /// `MoveToSkySeeingSpot.getOutdoorPosition`: 10 точек ±10/±3, где
    /// небо видно и рельеф не выше ног.
    pub(super) fn sky_point(&self, pos: [f64; 3]) -> Option<[f64; 3]> {
        let base = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        for _ in 0..10 {
            let dx = i32::try_from(rand::random::<u32>() % 20).ok()? - 10;
            let dy = i32::try_from(rand::random::<u32>() % 6).ok()? - 3;
            let dz = i32::try_from(rand::random::<u32>() % 20).ok()? - 10;
            let cell = [base[0] + dx, base[1] + dy, base[2] + dz];
            let target = [cell[0] as f64 + 0.5, cell[1] as f64, cell[2] as f64 + 0.5];
            if sky_spot_ok(
                self.can_see_sky(target),
                self.heightmap_top(cell[0], cell[2]),
                pos[1],
            ) {
                return Some(target);
            }
        }
        None
    }

    /// `CelebrateVillagersSurvivedRaid`: 1% звук, 0.5% фейерверк за тик.
    pub(super) fn celebrate(&self, v: &mut Villager) {
        if rand::random::<u32>().is_multiple_of(100) {
            self.play_sound(
                None,
                "minecraft:entity.villager.celebrate",
                crate::sounds::NEUTRAL,
                [v.pos[0], v.pos[1] + 1.0, v.pos[2]],
                1.0,
                villager_voice_pitch(v),
            );
        }
        if rand::random::<u32>().is_multiple_of(200) && self.has_no_blocks_above(v.pos) {
            self.spawn_celebration_firework(v.pos);
        }
    }

    /// `FireworkRocketEntity` без всадника: взлетает и взрывается по таймеру.
    pub(super) fn spawn_celebration_firework(&self, pos: [f64; 3]) {
        let eye = [pos[0], pos[1] + 1.62, pos[2]];
        let flight = rand::random::<u32>() % 3;
        let mut rocket = crate::arrows::Arrow::flight(eye, [0.0; 3], false);
        rocket.firework = true;
        rocket.explosions = 1;
        rocket.lifetime =
            crate::arrows::rocket_lifetime(flight as i32, rand::random(), rand::random());
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        self.sim().arrows.lock().unwrap().insert(id, rocket);
        self.mark_work();
        if let Some(packets) = self.arrow_spawn(id) {
            let range = self.tracking_range(self.survival.firework_entity_type);
            self.hub.spawn_tracked(
                Tracked {
                    id,
                    pos: eye,
                    range,
                },
                packets,
            );
        }
    }

    /// `RingBell`: удар в колокол без игрока.
    pub(super) fn ring_villager_bell(&self, bell: [i32; 3]) {
        let Some(state) = self.block(bell) else {
            return;
        };
        if !self.state_name(state).ends_with("bell") {
            return;
        }
        let at = [
            bell[0] as f64 + 0.5,
            bell[1] as f64 + 0.5,
            bell[2] as f64 + 0.5,
        ];
        self.play_sound(
            None,
            "minecraft:block.bell.hit",
            crate::sounds::BLOCKS,
            at,
            2.0,
            1.0,
        );
        self.hub.send(
            None,
            play::block_event(
                self.ids.block_event,
                bell,
                1,
                1,
                self.survival
                    .block_types
                    .get("minecraft:bell")
                    .copied()
                    .unwrap_or(0),
            ),
        );
        self.emit_vibration(at, "minecraft:block_change");
        self.start_bell(bell);
    }

    /// `BellBlockEntity.updateEntities`: `HEARD_BELL_TIME = gameTime` всем живым
    /// жителям в 32 блоках; рейд проверяет уже `ReactToBell` при активации HIDE.
    pub(in crate::play) fn alert_villagers_bell(&self, bell: [i32; 3]) {
        let now = self.game_time();
        let center = [
            f64::from(bell[0]) + 0.5,
            f64::from(bell[1]) + 0.5,
            f64::from(bell[2]) + 0.5,
        ];
        let mut villagers = self.sim().villagers.lock().unwrap();
        for v in villagers.values_mut() {
            if v.trader == TraderKind::Villager && v.health > 0.0 && bell_alert_range(v.pos, center)
            {
                v.bell_hide_until = bell_hide_until(now);
            }
        }
    }

    /// `PoiManager.getRandom`: случайная точка типа в радиусе.
    pub(super) fn random_poi(
        &self,
        types: &std::collections::HashSet<String>,
        origin: [i32; 3],
        radius: i32,
    ) -> Option<[i32; 3]> {
        let (cx, cz) = (origin[0] >> 4, origin[2] >> 4);
        let reach = radius.div_euclid(16) + 1;
        let map = self.dim_state().pois.lock().unwrap();
        let mut all = Vec::new();
        for ((x, z), list) in map.iter() {
            if (x - cx).abs() > reach || (z - cz).abs() > reach {
                continue;
            }
            for (pos, kind) in list {
                if !types.contains(*kind) {
                    continue;
                }
                let dist = (pos[0] as i64 - origin[0] as i64).pow(2)
                    + (pos[1] as i64 - origin[1] as i64).pow(2)
                    + (pos[2] as i64 - origin[2] as i64).pow(2);
                if dist <= (radius as i64).pow(2) {
                    all.push(*pos);
                }
            }
        }
        if all.is_empty() {
            None
        } else {
            Some(all[rand::random::<u32>() as usize % all.len()])
        }
    }

    /// `LocateHidingPlace.create(radius, speed, closeEnough)`: ближайший дом
    /// в `closeEnough + 1` блоке, если он ближе `closeEnough`; иначе
    /// случайный HOME в `radius`; иначе память HOME.
    pub(super) fn locate_hiding_place(
        &self,
        pos: [f64; 3],
        home: Option<[i32; 3]>,
        radius: i32,
        close_enough: f64,
    ) -> Option<[i32; 3]> {
        let types = std::collections::HashSet::from(["minecraft:home".to_owned()]);
        let origin = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        // `find(HOME, …, closeEnough + 1)` + `filter(closerToCenterThan)`.
        let search = hiding_search_radius(close_enough as i32);
        if let Some(place) = self
            .nearest_poi(&types, origin, search)
            .filter(|place| hiding_near_enough(pos, *place, close_enough))
        {
            return Some(place);
        }
        // `.or(getRandom(HOME, …, radius))`.
        if let Some(place) = self.random_poi(&types, origin, radius) {
            return Some(place);
        }
        // `.or(() -> tryGet(HOME))`.
        home
    }

    /// `LocateHidingPlace`/`SetHiddenState`: укрытие — дом рядом
    /// (`closeEnough`), иначе случайный дом в `radius`, иначе память HOME;
    /// подход со скоростью пакета (HIDE 0.625, RAID 0.7).
    pub(super) fn hide_step(
        &self,
        v: &mut Villager,
        radius: i32,
        speed: f64,
        close_enough: f64,
    ) -> Option<([f64; 3], f32)> {
        let hiding = match v.hiding_place {
            Some(h) => h,
            None => {
                let h = self.locate_hiding_place(v.pos, v.home, radius, close_enough)?;
                // `LocateHidingPlace`: стереть WALK_TARGET/PATH/LOOK_TARGET/
                // BREED_TARGET/INTERACTION_TARGET, HIDING_PLACE = место.
                v.move_target = None;
                v.move_speed = 0.0;
                v.nav_path.clear();
                v.nav_goal = None;
                v.look_at = None;
                v.breed_target = None;
                v.interaction_target = None;
                v.hiding_place = Some(h);
                h
            }
        };
        let valid = self.block(hiding).and_then(|s| self.poi_kind(s)) == Some("minecraft:home");
        if !valid {
            v.hiding_place = None;
            return None;
        }
        if hiding_near_enough(v.pos, hiding, close_enough) {
            let center = [
                f64::from(hiding[0]) + 0.5,
                f64::from(hiding[1]),
                f64::from(hiding[2]) + 0.5,
            ];
            let yaw = look_yaw(v.pos, center);
            v.yaw = yaw;
            v.move_target = None;
            v.move_speed = 0.0;
            return Some((v.pos, yaw));
        }
        let target = self.stand_near(hiding, v.pos)?;
        self.walk_step(v, target, speed)
    }

    /// `getPreRaidPackage`/`getRaidPackage`: сбор у колокола или укрытие.
    pub(super) fn raid_step(
        &self,
        id: i32,
        v: &mut Villager,
        later: &mut Vec<Later>,
    ) -> Option<([f64; 3], f32)> {
        match v.raid_phase {
            RaidPhase::None => None,
            RaidPhase::Victory => {
                let now = self.game_time();
                let celebrating = now < v.celebrate_until;
                // `TriggerGate.triggerOneShuffled`: (5) `MoveToSkySeeingSpot`
                // speed 0.5, (2) `VillageBoundRandomStroll` speed 0.55.
                if !self.has_no_blocks_above(v.pos) {
                    let sky_first = victory_first_goal(rand::random());
                    let goals = if sky_first {
                        [true, false]
                    } else {
                        [false, true]
                    };
                    for sky in goals {
                        if sky {
                            if v.move_target.is_none() {
                                v.move_target = self.sky_point(v.pos);
                            }
                            if let Some(target) = v.move_target
                                && let Some(step) = self.walk_step(v, target, 0.5)
                            {
                                return Some(step);
                            }
                        } else {
                            if v.move_target.is_none() {
                                v.move_target = self.village_bound_stroll_point(v.pos, 10, 7);
                            }
                            if let Some(target) = v.move_target
                                && let Some(step) = self.walk_step(v, target, 0.55)
                            {
                                return Some(step);
                            }
                        }
                    }
                }
                v.move_target = None;
                v.move_speed = 0.0;
                if !celebrating {
                    return Some((v.pos, v.yaw));
                }
                // `CelebrateVillagersSurvivedRaid.tick`: 1% звук, 0.5% фейерверк
                // (фейерверк — только под открытым небом).
                v.yaw = look_yaw(v.pos, [v.pos[0], v.pos[1] + 4.0, v.pos[2]]);
                self.celebrate(v);
                Some((v.pos, v.yaw))
            }
            RaidPhase::PreRaid => {
                if v.meeting_point.is_none()
                    && let Some(bell) = self.meeting_point_near(v.pos)
                {
                    v.meeting_point = Some(bell);
                    // `AcquirePoi(MEETING_POINT)`: `PoiManager.take`.
                    self.add_poi_claim(bell, id);
                    // `AcquirePoi(MEETING_POINT, …, Optional.of((byte)14))`.
                    self.hub
                        .send_about(id, inv::entity_event(self.ids.entity_event, id, 14));
                }
                let Some(bell) = v.meeting_point else {
                    // `VillageBoundRandomStroll(speed * 1.5 = 0.75)`.
                    if v.move_target.is_none() {
                        v.move_target = self.village_bound_stroll_point(v.pos, 10, 7);
                        v.move_speed = 0.75;
                    }
                    return match v.move_target {
                        Some(target) => self.walk_step(v, target, 0.75),
                        None => Some((v.pos, v.yaw)),
                    };
                };
                // `RingBell` (приоритет 0): 5% за тик, если блок колокола
                // ближе 3 по координатам блоков.
                let feet = [
                    v.pos[0].floor() as i32,
                    v.pos[1].floor() as i32,
                    v.pos[2].floor() as i32,
                ];
                if ring_bell_roll(rand::random())
                    && block_closer_than(feet, bell, RING_BELL_FROM_DISTANCE)
                {
                    self.ring_villager_bell(bell);
                    // `BellBlockEntity.updateEntities`: слышат все в 32 блоках.
                    later.push(Later::Bell(bell));
                }
                let now = self.game_time();
                // `SetWalkTargetFromBlockMemory(MEETING_POINT, 0.75, 2, 150, 200)`:
                // цель — сам блок колокола, а не соседняя клетка.
                let manhattan = block_manhattan(feet, bell);
                if manhattan <= PRE_RAID_CLOSE {
                    let center = [
                        f64::from(bell[0]) + 0.5,
                        f64::from(bell[1]) + 0.5,
                        f64::from(bell[2]) + 0.5,
                    ];
                    let yaw = look_yaw(v.pos, center);
                    v.yaw = yaw;
                    v.move_target = None;
                    v.move_speed = 0.0;
                    v.cant_reach_since = 0;
                    v.cant_reach_target = None;
                    return Some((v.pos, yaw));
                }
                if v.cant_reach_target != Some(bell) {
                    v.cant_reach_target = Some(bell);
                    v.cant_reach_since = 0;
                }
                // Дальше 200 тиков без пути — `releasePoi(MEETING_POINT)`.
                if cant_reach_expired(v.cant_reach_since, now, PRE_RAID_MAX_TIME) {
                    self.forget_unreachable(id, v, bell);
                    return Some((v.pos, v.yaw));
                }
                let target = if manhattan > PRE_RAID_MAX_DISTANCE {
                    // `getPosTowards(15, 7, …)`; если 1000 попыток пусты —
                    // освободить колокол.
                    match self.fallback_walk_target(feet, bell) {
                        Some(target) => target,
                        None => {
                            self.forget_unreachable(id, v, bell);
                            return Some((v.pos, v.yaw));
                        }
                    }
                } else {
                    [f64::from(bell[0]) + 0.5, v.pos[1], f64::from(bell[2]) + 0.5]
                };
                v.move_target = Some(target);
                v.move_speed = 0.75;
                v.move_close = PRE_RAID_CLOSE;
                let step = self.walk_step(v, target, 0.75);
                // `MoveToTargetSink` не построил путь — включаем таймаут.
                if step.is_none() && v.cant_reach_since == 0 {
                    v.cant_reach_since = now;
                }
                step
            }
            // `getRaidPackage`: `LocateHidingPlace(24, 0.7, 1)`.
            RaidPhase::Raid => self.hide_step(v, 24, 0.7, 1.0),
        }
    }
}
