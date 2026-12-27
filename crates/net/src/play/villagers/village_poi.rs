//! Точки интереса: работа, кровать, встреча.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `PoiManager.take`: занять точку (у кроватей/работы один владелец).
    pub(super) fn claim_poi(&self, pos: [i32; 3], id: i32) {
        self.dim_state()
            .poi_claims
            .lock()
            .unwrap()
            .insert(pos, vec![id]);
    }

    /// `PoiManager.take` для POI с несколькими тикетами (колокол — 32):
    /// добавить владельца, не заменяя остальных.
    pub(super) fn add_poi_claim(&self, pos: [i32; 3], id: i32) {
        let mut claims = self.dim_state().poi_claims.lock().unwrap();
        let owners = claims.entry(pos).or_default();
        if !owners.contains(&id) {
            owners.push(id);
        }
    }

    /// Житель прочитан с диска: его точки снова заняты. Ваниль хранит
    /// тикеты в `poi/*.mca`, у нас владелец — номер сущности, а он новый.
    pub(super) fn restore_poi_claims(&self, id: i32, v: &Villager) {
        for pos in [v.home, v.job_site, v.potential_job_site]
            .into_iter()
            .flatten()
        {
            self.claim_poi(pos, id);
        }
        let Some(bell) = v.meeting_point else { return };
        let loaded: Vec<i32> = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .keys()
            .copied()
            .collect();
        if let Some(owners) = self.dim_state().poi_claims.lock().unwrap().get_mut(&bell) {
            owners.retain(|owner| loaded.contains(owner));
        }
        self.add_poi_claim(bell, id);
    }

    /// `PoiManager.release`: освободить точку.
    pub(crate) fn release_poi(&self, pos: [i32; 3]) {
        self.dim_state().poi_claims.lock().unwrap().remove(&pos);
    }

    /// `PoiManager.release` для одного владельца (колокол с 32 тикетами).
    pub(super) fn release_poi_owner(&self, pos: [i32; 3], id: i32) {
        let mut claims = self.dim_state().poi_claims.lock().unwrap();
        if let Some(ids) = claims.get_mut(&pos) {
            ids.retain(|owner| *owner != id);
            if ids.is_empty() {
                claims.remove(&pos);
            }
        }
    }

    pub(super) fn poi_has_claim(&self, pos: [i32; 3], id: i32) -> bool {
        self.dim_state()
            .poi_claims
            .lock()
            .unwrap()
            .get(&pos)
            .is_some_and(|ids| ids.contains(&id))
    }

    /// `YieldJobSite`: безработный взрослый с `POTENTIAL_JOB_SITE` уступает
    /// точку ближайшему подходящему соседу (по `NEAREST_LIVING_ENTITIES`) и
    /// передаёт ему цель ходьбы/взгляда; если у соседа уже есть `JOB_SITE`
    /// на этой точке — только освобождает свою память. Жители обрабатываются
    /// по одному, поэтому следующий дающий видит уже переданную точку.
    pub(super) fn yield_potential_jobsites(&self) {
        let now = self.game_time();
        let mut villagers = self.sim().villagers.lock().unwrap();
        let ids: Vec<i32> = villagers.keys().copied().collect();
        for id in ids {
            let Some(giver) = villagers.get(&id) else {
                continue;
            };
            if giver.age < 0
                || giver.trader != TraderKind::Villager
                || giver.profession != "minecraft:none"
                || giver.job_site.is_some()
            {
                continue;
            }
            let Some(site) = giver.potential_job_site else {
                continue;
            };
            let Some(kind) = self.block(site).and_then(|s| self.poi_kind(s)) else {
                continue;
            };
            let giver_pos = giver.pos;
            // `NEAREST_LIVING_ENTITIES` отсортирован по дистанции — берём
            // первого (ближайшего) подходящего.
            let mut candidates: Vec<(i32, f64)> = villagers
                .iter()
                .filter(|(oid, other)| {
                    **oid != id
                        && other.age >= 0
                        && other.trader == TraderKind::Villager
                        && sensor_near(giver_pos, other.pos)
                })
                .map(|(oid, other)| (*oid, crate::mobs::dist2(giver_pos, other.pos)))
                .collect();
            candidates.sort_by(|a, b| a.1.total_cmp(&b.1));
            let mut chosen: Option<(i32, Option<[f64; 3]>)> = None;
            for (oid, _) in candidates {
                let Some(other) = villagers.get(&oid) else {
                    continue;
                };
                let accepts = poi::query(&self.poi_tags, &other.profession)
                    .is_some_and(|types| types.contains(kind));
                if other.potential_job_site.is_some() || !accepts {
                    continue;
                }
                // `canReachPos` вычисляется только когда у получателя нет
                // `JOB_SITE`; при совпадающем `JOB_SITE` путь не нужен.
                let target = if other.job_site.is_none() {
                    let origin = [
                        other.pos[0].floor() as i32,
                        other.pos[1].floor() as i32,
                        other.pos[2].floor() as i32,
                    ];
                    let Some(t) = self.stand_near(site, other.pos) else {
                        continue;
                    };
                    let reachable = find_path(
                        origin,
                        [
                            t[0].floor() as i32,
                            t[1].floor() as i32,
                            t[2].floor() as i32,
                        ],
                        |p| self.nav_passable(p),
                    )
                    .is_some();
                    if !reachable {
                        continue;
                    }
                    Some(t)
                } else {
                    None
                };
                if receiver_wants_jobsite(
                    accepts,
                    other.potential_job_site.is_some(),
                    other.job_site,
                    site,
                    target.is_some(),
                ) {
                    chosen = Some((oid, target));
                    break;
                }
            }
            let Some((receiver, target)) = chosen else {
                continue;
            };
            // `start`: `eraseMemory(WALK_TARGET/LOOK_TARGET/POTENTIAL_JOB_SITE)`.
            if let Some(v) = villagers.get_mut(&id) {
                v.potential_job_site = None;
                v.potential_job_since = 0;
                v.move_target = None;
                v.move_speed = 0.0;
                v.look_at = None;
            }
            self.claim_poi(site, receiver);
            if let Some(target) = target
                && let Some(v) = villagers.get_mut(&receiver)
            {
                v.potential_job_site = Some(site);
                v.potential_job_since = now;
                // `setWalkAndLookTargetMemories(other, pos, 0.5, 1)`.
                v.move_target = Some(target);
                v.move_speed = 0.5;
                v.look_at = Some(Self::poi_center(site));
                v.look_timer = 1200;
            }
        }
    }

    /// `PoiCompetitorScan`: жители с одной рабочей точкой и подходящей
    /// профессией (`heldJobSite`) из `NEAREST_LIVING_ENTITIES` сравниваются
    /// по `Xp`; при равенстве побеждает конкурент. Проигравшие теряют
    /// `JOB_SITE`, claim переходит победителю. Сканы идут по одному жителю,
    /// поэтому более поздний видит уже освобождённые точки.
    pub(super) fn resolve_poi_competitions(&self) {
        let mut villagers = self.sim().villagers.lock().unwrap();
        let ids: Vec<i32> = villagers.keys().copied().collect();
        for id in ids {
            let Some(current) = villagers.get(&id) else {
                continue;
            };
            if current.health <= 0.0 {
                continue;
            }
            let Some(site) = current.job_site else {
                continue;
            };
            // `PoiManager.getType(pos)`: без POI скан ничего не делает.
            let Some(kind) = self.block(site).and_then(|s| self.poi_kind(s)) else {
                continue;
            };
            let pos = current.pos;
            let xp = current.xp;
            // `NEAREST_LIVING_ENTITIES` отсортирован по дистанции.
            let mut competitors: Vec<(i32, f64)> = villagers
                .iter()
                .filter(|(oid, other)| {
                    **oid != id && other.health > 0.0 && sensor_near(pos, other.pos)
                })
                .map(|(oid, other)| (*oid, crate::mobs::dist2(pos, other.pos)))
                .collect();
            competitors.sort_by(|a, b| a.1.total_cmp(&b.1));
            let participants: Vec<(i32, i32)> = competitors
                .into_iter()
                .filter(|(oid, _)| {
                    villagers.get(oid).is_some_and(|other| {
                        other.health > 0.0
                            && other.job_site == Some(site)
                            && poi::query(&self.poi_tags, &other.profession)
                                .is_some_and(|types| types.contains(kind))
                    })
                })
                .map(|(oid, _)| (oid, villagers.get(&oid).map_or(0, |v| v.xp)))
                .collect();
            if participants.is_empty() {
                continue;
            }
            let winner = poi_competitor_winner(id, xp, &participants);
            for (loser, _) in &participants {
                if *loser != winner
                    && let Some(v) = villagers.get_mut(loser)
                {
                    v.job_site = None;
                }
            }
            if winner != id
                && let Some(v) = villagers.get_mut(&id)
            {
                v.job_site = None;
            }
            if villagers
                .get(&winner)
                .is_some_and(|v| v.job_site == Some(site))
                && !self.poi_has_claim(site, winner)
            {
                self.claim_poi(site, winner);
            }
        }
    }

    /// Случайная точка в направлении цели для `SetWalkTargetFromBlockMemory`
    /// (`getPosTowards(15, 7, …)`).
    pub(super) fn fallback_walk_target(&self, pos: [i32; 3], target: [i32; 3]) -> Option<[f64; 3]> {
        let (xz, y) = fallback_radius(true);
        fallback_towards(pos, target, |p| self.nav_passable(p), rand::random, xz, y)
    }

    /// `MoveToTargetSink.tryComputePath`: при отсутствии пути — точка
    /// `getPosTowards(10, 7, …)` (радиус меньше, чем у POI-поведений).
    pub(super) fn sink_fallback_walk_target(
        &self,
        pos: [i32; 3],
        target: [i32; 3],
    ) -> Option<[f64; 3]> {
        let (xz, y) = fallback_radius(false);
        fallback_towards(pos, target, |p| self.nav_passable(p), rand::random, xz, y)
    }

    /// `SetWalkTargetFromBlockMemory`: по таймауту освобождаются рабочая
    /// точка, дом и колокол (`Villager.releasePoi(memory)`), чтобы `AcquirePoi`
    /// выбрал другую.
    pub(super) fn forget_unreachable(&self, id: i32, v: &mut Villager, cell: [i32; 3]) {
        let near = |p: [i32; 3]| {
            (p[0] - cell[0]).abs() <= 3
                && (p[1] - cell[1]).abs() <= 2
                && (p[2] - cell[2]).abs() <= 3
        };
        if let Some(site) = v.job_site.filter(|p| near(*p)) {
            self.release_poi(site);
            v.job_site = None;
        }
        if let Some(home) = v.home.filter(|p| near(*p)) {
            self.release_poi(home);
            v.home = None;
        }
        if let Some(bell) = v.meeting_point.filter(|p| near(*p)) {
            // Колокол допускает 32 владельца — снимаем только свой тикет.
            self.release_poi_owner(bell, id);
            v.meeting_point = None;
        }
        v.move_target = None;
        v.move_speed = 0.0;
        v.nav_path.clear();
        v.nav_goal = None;
        // `CANT_REACH_WALK_TARGET_SINCE = gameTime` после отказа.
        v.cant_reach_since = self.game_time();
    }

    /// `VillagerMakeLove.takeVacantBed`: `PoiManager.take(HOME, canReach,
    /// blockPosition, 48)`. Перебирает свободные дома от ближайшего и берёт
    /// первый, до которого реально доходит путь (`Path.canReach`).
    pub(super) fn take_vacant_bed(&self, v: &Villager) -> Option<[i32; 3]> {
        let origin = [
            v.pos[0].floor() as i32,
            v.pos[1].floor() as i32,
            v.pos[2].floor() as i32,
        ];
        let (cx, cz) = (origin[0] >> 4, origin[2] >> 4);
        let reach = 48 / 16 + 1;
        let map = self.dim_state().pois.lock().unwrap();
        let claims = self.dim_state().poi_claims.lock().unwrap();
        let mut homes: Vec<([i32; 3], i64)> = Vec::new();
        for ((x, z), list) in map.iter() {
            if (x - cx).abs() > reach || (z - cz).abs() > reach {
                continue;
            }
            for (pos, kind) in list {
                if *kind != "minecraft:home"
                    || claims
                        .get(pos)
                        .is_some_and(|ids| ids.len() >= poi_max_tickets(kind))
                {
                    continue;
                }
                let dist = (pos[0] as i64 - origin[0] as i64).pow(2)
                    + (pos[1] as i64 - origin[1] as i64).pow(2)
                    + (pos[2] as i64 - origin[2] as i64).pow(2);
                if dist <= 48_i64.pow(2) {
                    homes.push((*pos, dist));
                }
            }
        }
        homes.sort_by_key(|(p, d)| (*d, *p));
        drop(claims);
        drop(map);
        homes
            .into_iter()
            .map(|(p, _)| p)
            .find(|p| self.can_reach(origin, *p, 1))
    }

    /// `PathNavigation.createPath(pos, validRange)` + `Path.canReach()`:
    /// путь до любой проходимой клетки в радиусе `range` от цели.
    pub(super) fn can_reach(&self, from: [i32; 3], want: [i32; 3], range: i32) -> bool {
        if from == want {
            return true;
        }
        for dy in -range..=range {
            for dx in -range..=range {
                for dz in -range..=range {
                    let cell = [want[0] + dx, want[1] + dy, want[2] + dz];
                    if !self.nav_passable(cell) {
                        continue;
                    }
                    if cell == from {
                        return true;
                    }
                    if let Some(path) = find_path(from, cell, |p| self.nav_passable(p))
                        && !path.is_empty()
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// `findAllWithType(HOME, ..., Occupancy.ANY)`: все дома в радиусе,
    /// ближайшие первыми.
    pub(super) fn home_candidates(&self, origin: [i32; 3], radius: i32) -> Vec<[i32; 3]> {
        let (cx, cz) = (origin[0] >> 4, origin[2] >> 4);
        let reach = radius.div_euclid(16) + 1;
        let map = self.dim_state().pois.lock().unwrap();
        let mut homes: Vec<([i32; 3], i64)> = Vec::new();
        for ((x, z), list) in map.iter() {
            if (x - cx).abs() > reach || (z - cz).abs() > reach {
                continue;
            }
            for (pos, kind) in list {
                if *kind != "minecraft:home" {
                    continue;
                }
                let dist = (pos[0] as i64 - origin[0] as i64).pow(2)
                    + (pos[1] as i64 - origin[1] as i64).pow(2)
                    + (pos[2] as i64 - origin[2] as i64).pow(2);
                if dist <= (radius as i64).pow(2) {
                    homes.push((*pos, dist));
                }
            }
        }
        homes.sort_by_key(|(_, d)| *d);
        homes.into_iter().map(|(p, _)| p).collect()
    }

    /// `findNearestPoiPositions`: до 5 ближайших свободных точек.
    pub(super) fn free_poi_candidates(
        &self,
        types: &std::collections::HashSet<String>,
        origin: [i32; 3],
        radius: i32,
        exclude: impl Fn([i32; 3]) -> bool,
    ) -> Vec<[i32; 3]> {
        let (cx, cz) = (origin[0] >> 4, origin[2] >> 4);
        let reach = radius.div_euclid(16) + 1;
        let map = self.dim_state().pois.lock().unwrap();
        let claims = self.dim_state().poi_claims.lock().unwrap();
        let mut all: Vec<([i32; 3], i64)> = Vec::new();
        for ((x, z), list) in map.iter() {
            if (x - cx).abs() > reach || (z - cz).abs() > reach {
                continue;
            }
            for (pos, kind) in list {
                if !types.contains(*kind)
                    || claims
                        .get(pos)
                        .is_some_and(|ids| ids.len() >= poi_max_tickets(kind))
                    || exclude(*pos)
                {
                    continue;
                }
                let dist = (pos[0] as i64 - origin[0] as i64).pow(2)
                    + (pos[1] as i64 - origin[1] as i64).pow(2)
                    + (pos[2] as i64 - origin[2] as i64).pow(2);
                if dist <= (radius as i64).pow(2) {
                    all.push((*pos, dist));
                }
            }
        }
        all.sort_by_key(|(_, d)| *d);
        all.into_iter().take(5).map(|(p, _)| p).collect()
    }

    /// `PoiManager.getInRange` с учётом лимита тикетов (`PoiType.maxTickets`).
    pub(super) fn nearest_poi(
        &self,
        types: &std::collections::HashSet<String>,
        origin: [i32; 3],
        radius: i32,
    ) -> Option<[i32; 3]> {
        let (cx, cz) = (origin[0] >> 4, origin[2] >> 4);
        let reach = radius.div_euclid(16) + 1;
        let map = self.dim_state().pois.lock().unwrap();
        let claims = self.dim_state().poi_claims.lock().unwrap();
        let mut best: Option<([i32; 3], i64)> = None;
        for ((x, z), list) in map.iter() {
            if (x - cx).abs() > reach || (z - cz).abs() > reach {
                continue;
            }
            for (pos, kind) in list {
                if !types.contains(*kind)
                    || claims
                        .get(pos)
                        .is_some_and(|ids| ids.len() >= poi_max_tickets(kind))
                {
                    continue;
                }
                let dist = (pos[0] as i64 - origin[0] as i64).pow(2)
                    + (pos[1] as i64 - origin[1] as i64).pow(2)
                    + (pos[2] as i64 - origin[2] as i64).pow(2);
                if dist <= (radius as i64).pow(2) && best.is_none_or(|(_, d)| dist < d) {
                    best = Some((*pos, dist));
                }
            }
        }
        best.map(|(pos, _)| pos)
    }

    /// `AcquirePoi(MEETING_POINT)`: ближайший колокол в 48 блоках.
    pub(super) fn meeting_point_near(&self, pos: [f64; 3]) -> Option<[i32; 3]> {
        let types = std::collections::HashSet::from(["minecraft:meeting".to_owned()]);
        let origin = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        self.nearest_poi(&types, origin, 48)
    }

    /// `ValidateNearbyPoi(MEETING)` для колокола.
    pub(super) fn validate_meeting_poi(&self, v: &mut Villager) {
        let Some(bell) = v.meeting_point else {
            return;
        };
        let dist = crate::mobs::dist2(v.pos, Self::poi_center(bell));
        // Чанк точки ещё не загружен: `PoiManager` помнил бы её с диска.
        let Some(state) = self.block(bell) else {
            return;
        };
        let exists = self.poi_kind(state) == Some("minecraft:meeting");
        if validate_poi(dist, exists, false, false, false) != PoiValidation::Keep {
            v.meeting_point = None;
        }
    }

    /// `ValidateNearbyPoi(HOME)` (core-пакет, каждый тик): дальше 16 — не
    /// трогаем; POI исчез — стираем (без `release`); занятая кровать без
    /// спящего жителя — стираем и освобождаем.
    pub(super) fn validate_villager_home(&self, v: &mut Villager, villagers_pos: &[[f64; 3]]) {
        let Some(home) = v.home else {
            return;
        };
        let dist = crate::mobs::dist2(v.pos, Self::poi_center(home));
        // `closerToCenterThan(position, 16.0)` — строго меньше.
        if dist >= 16.0 * 16.0 {
            return;
        }
        let Some(state) = self.block(home) else {
            return;
        };
        let exists = self.poi_kind(state) == Some("minecraft:home");
        let occupied = self.survival.placement.prop(state, "occupied") == Some("true");
        // `bedIsOccupiedByVillager` нужен только для занятой кровати, когда
        // сам житель не спит; позиции собраны под уже взятым lock.
        let sleeper = occupied
            && v.sleeping.is_none()
            && villagers_pos
                .iter()
                .any(|pos| villager_touches_block(*pos, home));
        let action = validate_poi(dist, exists, occupied, v.sleeping.is_some(), sleeper);
        if action == PoiValidation::Keep {
            return;
        }
        if action == PoiValidation::EraseAndRelease {
            self.release_poi(home);
        }
        v.home = None;
    }

    /// `ValidateNearbyPoi(JOB_SITE)` (core-пакет, каждый тик): дальше 16 —
    /// не трогаем; POI исчез/сменил тип — стираем память. Профессию/сделки
    /// здесь не трогаем: это делает `ResetProfession` (только `Xp=0`,
    /// уровень 1), поэтому торговавший житель остаётся при профессии.
    pub(super) fn validate_villager_job(&self, v: &mut Villager) {
        let Some(site) = v.job_site else {
            return;
        };
        let dist = crate::mobs::dist2(v.pos, Self::poi_center(site));
        if dist >= 16.0 * 16.0 {
            return;
        }
        let Some(state) = self.block(site) else {
            return;
        };
        let exists = self.poi_kind(state) == Some(v.profession.as_str());
        if validate_poi(dist, exists, false, false, false) != PoiValidation::Keep {
            v.job_site = None;
        }
    }

    /// `GoToPotentialJobSite.tick`: цель ставится каждый тик, поэтому прогулка
    /// её не перебивает. Место у блока не меняем, пока житель к нему идёт.
    pub(super) fn walk_to_potential_job(&self, v: &mut Villager, site: [i32; 3]) {
        if !v.move_target.is_some_and(|t| beside_job(t, site)) {
            let Some(target) = self.stand_near(site, v.pos) else {
                return;
            };
            v.move_target = Some(target);
        }
        v.move_speed = 0.5;
        // `closeEnoughDist = 1` ваниль считает до самого блока, а здесь цель —
        // клетка рядом с ним.
        v.move_close = 0;
        v.look_at = Some(Self::poi_center(site));
        v.look_timer = 40;
    }

    /// `ResetProfession` (основной набор, каждый тик и в любой час): без
    /// `JOB_SITE` при `Xp=0` и уровне 1 профессия сбрасывается в `none`
    /// (`RefreshBrain`, очистка `offers`).
    pub(super) fn reset_villager_profession(
        &self,
        id: i32,
        v: &mut Villager,
    ) -> Option<(i32, String, &'static str)> {
        if v.job_site.is_some() || !should_reset_profession(&v.profession, v.xp, v.level) {
            return None;
        }
        v.work_active = false;
        v.goal_timer = 0;
        Some((id, "minecraft:none".into(), "LOSING_JOB"))
    }

    /// `AcquirePoi(HOME, …, requiresFreeTicket = false)`: свободная кровать в
    /// 48 блоках, до 5 кандидатов, `Optional.of((byte)14)` при занятии.
    pub(super) fn acquire_villager_home(&self, id: i32, v: &mut Villager) {
        let types = std::collections::HashSet::from(["minecraft:home".to_owned()]);
        let origin = [
            v.pos[0].floor() as i32,
            v.pos[1].floor() as i32,
            v.pos[2].floor() as i32,
        ];
        let now = self.game_time();
        v.failed_homes.retain(|_, until| *until > now);
        let mut checked = 0;
        for bed in
            self.free_poi_candidates(&types, origin, 48, |bed| v.failed_homes.contains_key(&bed))
        {
            let reachable = self.stand_near(bed, v.pos).is_some_and(|target| {
                find_path(
                    origin,
                    [
                        target[0].floor() as i32,
                        target[1].floor() as i32,
                        target[2].floor() as i32,
                    ],
                    |p| self.nav_passable(p),
                )
                .is_some()
            });
            if !reachable {
                v.failed_homes.insert(bed, now + 40);
                checked += 1;
                if checked >= 5 {
                    break;
                }
                continue;
            }
            self.claim_poi(bed, id);
            v.home = Some(bed);
            // `AcquirePoi(HOME, …, Optional.of((byte)14))`: HAPPY_VILLAGER.
            self.hub
                .send_about(id, inv::entity_event(self.ids.entity_event, id, 14));
            break;
        }
    }

    /// Свободное место рядом с точкой интереса: сосед с твёрдым полом.
    pub(super) fn stand_near(&self, block: [i32; 3], from: [f64; 3]) -> Option<[f64; 3]> {
        let solid = |p: [i32; 3]| self.walk_blocked(p);
        let mut best: Option<([f64; 3], f64)> = None;
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let feet = [block[0] + dx, block[1], block[2] + dz];
            if solid(feet) || solid([feet[0], feet[1] + 1, feet[2]]) {
                continue;
            }
            if !solid([feet[0], feet[1] - 1, feet[2]]) {
                continue;
            }
            if self.dangerous_block(feet) || self.dangerous_block([feet[0], feet[1] - 1, feet[2]]) {
                continue;
            }
            let pos = [feet[0] as f64 + 0.5, feet[1] as f64, feet[2] as f64 + 0.5];
            let dist = crate::mobs::dist2(pos, from);
            if best.is_none_or(|(_, d)| dist < d) {
                best = Some((pos, dist));
            }
        }
        best.map(|(pos, _)| pos).or_else(|| {
            Some([
                block[0] as f64 + 0.5,
                block[1] as f64 + 1.0,
                block[2] as f64 + 0.5,
            ])
        })
    }
}
