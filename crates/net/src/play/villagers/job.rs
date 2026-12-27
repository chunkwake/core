//! Профессия и рабочее место.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `Villager` + `AcquirePoi`/`WorkAtPoi`: профессия по рабочему блоку.
    ///
    /// Безработный занимает ближайшую свободную точку в 48 блоках и
    /// получает её профессию; если блок исчез или сменился, профессия
    /// сбрасывается в `none`, а место освобождается. Возвращает данные для
    /// `DATA_VILLAGER_DATA`, если профессия/уровень изменились.
    pub(super) fn update_villager_job(
        &self,
        id: i32,
        v: &mut Villager,
    ) -> Option<(i32, String, &'static str)> {
        if v.trader != TraderKind::Villager {
            return None;
        }
        // `AcquirePoi(..., requiresFreeTicket = true)`: младенец работу не берёт.
        if !acquire_poi_allowed(true, v.age < 0) {
            return None;
        }
        if v.job_site.is_some() {
            // `ValidateNearbyPoi(JOB_SITE)` выполняется каждый тик в тике
            // жителя; здесь только «уже трудоустроен — не ищем».
            return None;
        }
        let now = self.game_time();
        // `GoToPotentialJobSite`: 1200 тиков на дорогу, `stop` освобождает POI.
        if let Some(site) = v.potential_job_site {
            let dist = crate::mobs::dist2(v.pos, Self::poi_center(site));
            let state = self.block(site);
            let kind = state.and_then(|s| self.poi_kind(s));
            // `ValidateNearbyPoi(POTENTIAL_JOB_SITE)`: только ближе 16; при
            // исчезновении POI память стирается без `release` (claim снимает
            // `note_poi` при изменении блока).
            if dist < 16.0 * 16.0 && state.is_some() && kind.is_none() {
                v.potential_job_site = None;
                v.potential_job_since = 0;
                return None;
            }
            // `GoToPotentialJobSite.stop` по таймауту: `PoiManager.release` +
            // `eraseMemory`.
            if potential_job_expired(v.potential_job_since, now) {
                self.release_poi(site);
                v.potential_job_site = None;
                v.potential_job_since = 0;
                return None;
            }
            // `AssignProfessionFromJobSite`: `closerToCenterThan(position, 2.0)`
            // (core-пакет, без привязки к активности).
            if let Some(kind) = kind
                && closer_to_center_than(v.pos, site, 2.0)
            {
                self.claim_poi(site, id);
                v.job_site = Some(site);
                v.potential_job_site = None;
                v.potential_job_since = 0;
                v.failed_job_pois.clear();
                // `AssignProfessionFromJobSite`: entity event 14.
                self.hub
                    .send_about(id, inv::entity_event(self.ids.entity_event, id, 14));
                if should_assign_profession(&v.profession) {
                    return Some((id, kind.to_owned(), "EMPLOYED"));
                }
                return None;
            }
            // `GoToPotentialJobSite.checkExtraStartConditions`: старт только
            // в IDLE/WORK/PLAY (`since = 0` — поведение ещё не стартовало).
            if v.potential_job_since == 0 {
                if !potential_job_walk_allowed(v.activity) {
                    return None;
                }
                v.potential_job_since = now;
            }
            // `tick`: `setWalkAndLookTargetMemories(villager, pos, 0.5, 1)`.
            self.walk_to_potential_job(v, site);
            return None;
        }
        let types = if v.profession == "minecraft:none" {
            poi::job_types()
        } else {
            poi::query(&self.poi_tags, &v.profession)?
        };
        let origin = [
            v.pos[0].floor() as i32,
            v.pos[1].floor() as i32,
            v.pos[2].floor() as i32,
        ];
        v.failed_job_pois.retain(|_, retry| retry.still_valid(now));
        let mut checked = 0;
        // `findNearestPoiPositions` принимает posPredicate: точки с активным
        // `JitteredLinearRetry` не попадают в пятёрку кандидатов.
        for site in self.free_poi_candidates(&types, origin, 48, |site| {
            v.failed_job_pois
                .get(&site)
                .is_some_and(|retry| !retry.should_retry(now))
        }) {
            // `JitteredLinearRetry.shouldRetry` + `markAttempt`.
            if let Some(retry) = v.failed_job_pois.get_mut(&site) {
                if !retry.should_retry(now) {
                    continue;
                }
                retry.mark_attempt(now);
            }
            let Some(kind) = self.block(site).and_then(|s| self.poi_kind(s)) else {
                continue;
            };
            if v.profession != "minecraft:none" && kind != v.profession {
                continue;
            }
            // `findPathToPois` + `Path.canReach`: точка должна быть
            // достижима, иначе кэшируем её и пробуем следующую.
            let target = self.stand_near(site, v.pos);
            let reachable = target.is_some_and(|t| {
                find_path(
                    origin,
                    [
                        t[0].floor() as i32,
                        t[1].floor() as i32,
                        t[2].floor() as i32,
                    ],
                    |p| self.nav_passable(p),
                )
                .is_some()
            });
            if !reachable {
                // `computeIfAbsent`: задержка прежней записи продолжает расти.
                v.failed_job_pois
                    .entry(site)
                    .or_insert_with(|| JobRetry::new(now));
                checked += 1;
                if checked >= 5 {
                    break;
                }
                continue;
            }
            self.claim_poi(site, id);
            v.potential_job_site = Some(site);
            // `AcquirePoi`: после удачного `take` карта retry очищается.
            v.failed_job_pois.clear();
            // `AcquirePoi` только запоминает точку; `GoToPotentialJobSite`
            // стартует в IDLE/WORK/PLAY (`since = 0` — ещё не стартовало).
            v.potential_job_since = 0;
            if potential_job_walk_allowed(v.activity) {
                v.potential_job_since = now;
                self.walk_to_potential_job(v, site);
            }
            return None;
        }
        None
    }
}
