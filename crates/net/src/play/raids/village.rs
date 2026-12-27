//! Деревня глазами рейда: секции с занятыми точками интереса.

use super::*;

/// Секции деревни (`PoiManager.isVillageCenter`): в каждой есть занятая
/// кровать, рабочее место или колокол.
#[derive(Default, Clone, Debug)]
pub(in crate::play) struct Village(pub(super) FastSet<[i32; 3]>);

pub(super) fn section(pos: [i32; 3]) -> [i32; 3] {
    pos.map(|v| v >> 4)
}

#[chunkwake_units::own_unit]
impl Village {
    /// `ServerLevel.isCloseToVillage`: не дальше `reach` секций.
    pub(in crate::play) fn close(&self, pos: [i32; 3], reach: i32) -> bool {
        let at = section(pos);
        self.0
            .iter()
            .any(|s| (0..3).all(|i| (s[i] - at[i]).abs() <= reach))
    }

    /// `ServerLevel.isVillage`.
    pub(in crate::play) fn has(&self, pos: [i32; 3]) -> bool {
        self.close(pos, 1)
    }

    /// `Raid.moveRaidCenterToNearbyVillageSection`: середина ближайшей к
    /// центру секции деревни в двух секциях вокруг.
    pub(super) fn nearest_center(&self, center: [i32; 3]) -> Option<[i32; 3]> {
        let at = section(center);
        let mut best: Option<(i64, [i32; 3])> = None;
        for dz in -2..=2 {
            for dy in -2..=2 {
                for dx in -2..=2 {
                    let middle = [at[0] + dx, at[1] + dy, at[2] + dz].map(|v| v * 16 + 8);
                    let d = dist_sqr(middle, center);
                    if self.has(middle) && best.is_none_or(|(b, _)| d < b) {
                        best = Some((d, middle));
                    }
                }
            }
        }
        best.map(|(_, pos)| pos)
    }
}

/// `Vec3i.distSqr`.
pub(super) fn dist_sqr(a: [i32; 3], b: [i32; 3]) -> i64 {
    (0..3).map(|i| i64::from(a[i] - b[i]).pow(2)).sum()
}

#[own_unit]
impl PlayPlan {
    /// Занятые точки деревни (`PoiTypeTags.VILLAGE`, `IS_OCCUPIED`). Память
    /// жителя нужна после перезапуска: билеты точек на диск не пишутся.
    pub(in crate::play) fn village_points(&self) -> Vec<[i32; 3]> {
        let mut all: FastSet<[i32; 3]> = self
            .dim_state()
            .poi_claims
            .lock()
            .unwrap()
            .keys()
            .copied()
            .collect();
        for v in self.sim().villagers.lock().unwrap().values() {
            all.extend(
                [v.home, v.job_site, v.potential_job_site, v.meeting_point]
                    .into_iter()
                    .flatten(),
            );
        }
        let mut out: Vec<[i32; 3]> = all
            .into_iter()
            .filter(|&p| self.block(p).is_none_or(|s| self.poi_kind(s).is_some()))
            .collect();
        out.sort_unstable();
        out
    }

    /// Рядом с центром рейда есть точки деревни, хотя бы и ничьи.
    pub(super) fn village_unclaimed(&self, center: [i32; 3]) -> bool {
        let Some(kinds) = poi::query(&self.poi_tags, "#minecraft:village") else {
            return false;
        };
        let village = Village(
            self.dim_state()
                .pois
                .lock()
                .unwrap()
                .values()
                .flatten()
                .filter(|(_, kind)| kinds.contains(*kind))
                .map(|(pos, _)| section(*pos))
                .collect(),
        );
        village.close(center, 3)
    }

    pub(in crate::play) fn village(&self) -> Village {
        Village(self.village_points().into_iter().map(section).collect())
    }
}
