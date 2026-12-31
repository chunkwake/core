//! `NeutralMob`: долгая злость нейтральных мобов.

use super::*;

/// `PERSISTENT_ANGER_TIME`: `TimeUtil.rangeOfSeconds(20, 39)`.
const ANGER_TICKS: (u32, u32) = (400, 780);

/// Отметка [`Mob::anger_time`]: срок лежит в `anger_end` и ещё не пересчитан
/// в остаток, потому что при чтении NBT время мира неизвестно.
pub const ANGER_UNRESOLVED: u32 = u32::MAX;

/// То, что мобу нужно знать об уровне целиком: время, правила и деревня.
#[derive(Clone, Debug, Default)]
pub struct LevelView {
    /// `Level.getGameTime`.
    pub now: i64,
    /// `GameRules.UNIVERSAL_ANGER`.
    pub universal_anger: bool,
    /// `Level.isThundering`.
    pub thunder: bool,
    /// `Level.isRaining`.
    pub raining: bool,
    /// Атрибут `gameplay/bees_stay_in_hive`: ночь или непогода.
    pub bees_stay_in: bool,
    /// Секции с занятыми точками деревни (`PoiManager.isVillageCenter`).
    pub village_sections: Vec<[i32; 3]>,
    /// Занятые точки интереса.
    pub village_points: Vec<[i32; 3]>,
    pub villagers: Vec<VillagerView>,
}

/// Житель глазами железного голема.
#[derive(Clone, Debug)]
pub struct VillagerView {
    pub pos: [f64; 3],
    /// `Villager.wantsToSpawnGolem`.
    pub wants_golem: bool,
    /// Игроки с репутацией не выше -100.
    pub foes: Vec<u128>,
}

/// Уровень без деревни и особых правил.
pub static PLAIN_LEVEL: LevelView = LevelView {
    now: 0,
    universal_anger: false,
    thunder: false,
    raining: false,
    bees_stay_in: false,
    village_sections: Vec::new(),
    village_points: Vec::new(),
    villagers: Vec::new(),
};

#[chunkwake_units::own_unit]
impl LevelView {
    /// `ServerLevel.sectionsToVillage`: 0 — сама деревня, 7 — её нет рядом.
    pub fn sections_to_village(&self, at: [i32; 3]) -> i32 {
        self.village_sections
            .iter()
            .map(|s| (0..3).map(|i| (s[i] - at[i]).abs()).max().unwrap_or(7))
            .min()
            .map_or(7, |d| d.min(7))
    }

    /// `BehaviorUtils.findSectionClosestToVillage`: `None` — лучше не стало.
    pub fn section_closer_to_village(&self, from: [i32; 3], radius: i32) -> Option<[i32; 3]> {
        let here = self.sections_to_village(from);
        cube(from, radius)
            .map(|s| (self.sections_to_village(s), s))
            .filter(|(d, _)| *d < here)
            .min_by_key(|(d, _)| *d)
            .map(|(_, s)| s)
    }
}

/// `SectionPos.cube`: X меняется быстрее всего, Z — медленнее.
pub(crate) fn cube(c: [i32; 3], r: i32) -> impl Iterator<Item = [i32; 3]> {
    (-r..=r).flat_map(move |z| {
        (-r..=r).flat_map(move |y| (-r..=r).map(move |x| [c[0] + x, c[1] + y, c[2] + z]))
    })
}

#[chunkwake_units::own_unit]
impl Species {
    /// Чья злость живёт по общим правилам `NeutralMob`.
    pub fn holds_anger(self) -> bool {
        matches!(
            self,
            Species::IronGolem
                | Species::Wolf
                | Species::PolarBear
                | Species::ZombifiedPiglin
                | Species::Enderman
                | Species::Bee
        )
    }
}

#[chunkwake_units::own_unit]
impl Mob {
    /// `NeutralMob.stopBeingAngry`.
    pub fn stop_being_angry(&mut self) {
        self.last_hurt_by = None;
        self.angry_at = None;
        self.target = None;
        self.anger_time = 0;
        self.anger_end = -1;
    }

    /// `startPersistentAngerTimer`; `roll` — 0..1.
    pub fn start_anger_timer(&mut self, roll: f64) {
        let (lo, hi) = ANGER_TICKS;
        self.anger_time = lo + (roll * f64::from(hi - lo + 1)) as u32;
    }

    /// `forgetCurrentTargetAndRefreshUniversalAnger`.
    pub fn forget_and_stay_angry(&mut self, roll: f64) {
        self.stop_being_angry();
        self.start_anger_timer(roll);
    }

    /// Срок злости из NBT в остаток тиков.
    pub(crate) fn resolve_anger(&mut self, now: i64) {
        if self.anger_time == ANGER_UNRESOLVED {
            self.anger_time = (self.anger_end - now).clamp(0, i64::from(u32::MAX - 1)) as u32;
        }
    }

    /// `anger_end_time` на сейчас.
    pub(crate) fn stamp_anger(&mut self, now: i64) {
        // Истёкший срок стирает только `stopBeingAngry`.
        if self.anger_time > 0 {
            self.anger_end = now + i64::from(self.anger_time);
        }
    }
}

/// `NeutralMob.updatePersistentAnger`. Пчела (`false`) остывает и с целью на
/// виду, остальных (`true`) цель злит заново каждый тик.
pub(crate) fn update_anger(m: &mut Mob, s: &mut Senses) {
    m.resolve_anger(s.level.now);
    m.anger_time = m.anger_time.saturating_sub(1);
    let player = |u: u128| s.players.iter().any(|p| p.uuid == u);
    let safe = |u: u128| s.untouchable.contains(&u) || (player(u) && s.difficulty == 0);
    let before = m.angry_at;
    let alive = |u: u128| s.victim(u).is_some() || player(u);
    let target = m.target.filter(|&t| alive(t) && !safe(t));
    let stay = m.species != Species::Bee;
    if let Some(t) = target {
        m.angry_at = Some(t);
        if stay || before != target {
            m.start_anger_timer((s.rand)());
        }
    }
    let forget =
        before.is_some() && m.anger_time == 0 && target.is_none_or(|t| !player(t) || !stay);
    if forget || before.is_some_and(safe) {
        m.stop_being_angry();
    }
    m.stamp_anger(s.level.now);
}

/// `HurtByTargetGoal.alertOthers`: слышит ли `other` зов обиженного вида
/// `caller` с хозяином `owner`.
pub fn heeds_alert(caller: Species, owner: Option<u128>, other: &Mob) -> bool {
    // `getEntitiesOfClass(Zombie.class)` берёт и наследников, кроме
    // зомбифицированного пиглина.
    let kin = other.species == caller
        || caller == Species::Zombie
            && matches!(
                other.species,
                Species::Husk | Species::Drowned | Species::Frostbite | Species::ZombieVillager
            );
    kin && match caller {
        Species::PolarBear | Species::Piglin => !other.is_baby(),
        Species::Panda => other.panda_variant() == crate::PANDA_AGGRESSIVE,
        Species::Wolf => other.owner == owner,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn village() -> LevelView {
        LevelView {
            village_sections: vec![[0, 4, 0]],
            ..LevelView::default()
        }
    }

    #[test]
    fn distance_to_village_counts_sections_and_stops_at_seven() {
        let v = village();
        assert_eq!(v.sections_to_village([0, 4, 0]), 0);
        assert_eq!(v.sections_to_village([3, 5, -2]), 3);
        assert_eq!(v.sections_to_village([40, 4, 0]), 7);
        assert_eq!(LevelView::default().sections_to_village([0; 3]), 7);
    }

    #[test]
    fn closer_section_is_two_steps_toward_the_village() {
        let v = village();
        let next = v.section_closer_to_village([5, 4, 0], 2).unwrap();
        assert_eq!(next[0], 3);
        assert_eq!(v.section_closer_to_village([0, 4, 0], 2), None);
        // Дальше семи секций все расстояния равны — идти некуда.
        assert_eq!(v.section_closer_to_village([40, 4, 0], 2), None);
    }
}
