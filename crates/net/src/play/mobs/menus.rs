//! Кого видят целями мобы разных видов: списки добычи на один тик.

use super::*;
use crate::mobs::{Prey, PreyKind};

/// Чей это список добычи. Виды с одинаковыми целями делят один список.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Hunter {
    /// Только игроки: прочие монстры, броненосец, дельфин.
    Plain,
    Axolotl,
    Bear,
    Breeze,
    Brute,
    Cat,
    Enderman,
    Fox,
    Frog,
    Goat,
    Golem,
    Guardian,
    HappyGhast,
    /// Разбойники, пауки и слизни.
    Hostile,
    Johnny,
    KillerRabbit,
    Llama,
    Ocelot,
    Panda,
    Piglin,
    Shulker,
    Skeleton,
    SnowGolem,
    TraderLlama,
    Wither,
    WitherSkeleton,
    Wolf,
    Zoglin,
    Zombie,
}

const HUNTERS: usize = Hunter::Zombie as usize + 1;

/// Жители для списков: UUID, место, детёныш ли.
pub(super) type VillagerPoint = (u128, [f64; 3], bool);

#[own_unit]
impl Hunter {
    fn of(m: &Mob) -> Option<Self> {
        Some(match m.species {
            Species::Axolotl => Self::Axolotl,
            Species::PolarBear => Self::Bear,
            Species::Breeze => Self::Breeze,
            Species::PiglinBrute => Self::Brute,
            Species::Cat => Self::Cat,
            Species::Enderman => Self::Enderman,
            Species::Fox => Self::Fox,
            Species::Frog => Self::Frog,
            Species::Goat => Self::Goat,
            Species::IronGolem => Self::Golem,
            Species::Guardian | Species::ElderGuardian => Self::Guardian,
            Species::HappyGhast => Self::HappyGhast,
            Species::Vindicator if m.vindicator_johnny => Self::Johnny,
            Species::Pillager
            | Species::Vindicator
            | Species::Evoker
            | Species::Illusioner
            | Species::Ravager
            | Species::Spider
            | Species::CaveSpider
            | Species::Slime
            | Species::MagmaCube => Self::Hostile,
            Species::Rabbit if m.rabbit_variant == mb::RABBIT_EVIL => Self::KillerRabbit,
            Species::Llama => Self::Llama,
            Species::Ocelot => Self::Ocelot,
            Species::Panda => Self::Panda,
            Species::Piglin => Self::Piglin,
            Species::Shulker => Self::Shulker,
            Species::SnowGolem => Self::SnowGolem,
            Species::TraderLlama => Self::TraderLlama,
            Species::Wither => Self::Wither,
            Species::WitherSkeleton => Self::WitherSkeleton,
            Species::Wolf => Self::Wolf,
            Species::Zoglin => Self::Zoglin,
            Species::Zombie
            | Species::Husk
            | Species::Drowned
            | Species::Frostbite
            | Species::ZombieVillager => Self::Zombie,
            s if s.is_bow_skeleton() => Self::Skeleton,
            Species::Armadillo | Species::Dolphin => Self::Plain,
            s if s.is_monster() => Self::Plain,
            _ => return None,
        })
    }

    /// Игроки в списке: прочие берут их из `Senses::players`.
    fn players(self) -> bool {
        !matches!(
            self,
            Self::Axolotl
                | Self::Cat
                | Self::Fox
                | Self::Frog
                | Self::Golem
                | Self::HappyGhast
                | Self::Llama
                | Self::Ocelot
                | Self::SnowGolem
                | Self::TraderLlama
                | Self::Wolf
        )
    }

    /// Вид, под которым в список попадает житель. Детёнышей не трогают
    /// `AbstractIllager.canAttack` и цель разорителя.
    fn villager(self, baby: bool) -> Option<PreyKind> {
        match self {
            Self::Hostile | Self::Johnny => (!baby).then_some(PreyKind::Villager),
            Self::Zombie | Self::HappyGhast => Some(PreyKind::Villager),
            Self::Zoglin | Self::Wither => Some(PreyKind::Other),
            _ => None,
        }
    }

    /// Вид, под которым в список попадает моб.
    fn mob(self, m: &Mob) -> Option<PreyKind> {
        use Species as S;
        let s = m.species;
        let other = |yes: bool| yes.then_some(PreyKind::Other);
        let land_turtle = || turtle_baby_on_land(m);
        match self {
            Self::Plain | Self::HappyGhast => None,
            Self::Axolotl => other(mb::axolotl_hunt_target(s)),
            Self::Bear => other(s == S::Fox),
            Self::Breeze => (s == S::IronGolem).then_some(PreyKind::IronGolem),
            Self::Brute => other(mb::piglin_brute_target(s)),
            Self::Cat => other(s == S::Rabbit || land_turtle()),
            Self::Enderman => (s == S::Endermite).then_some(PreyKind::Endermite),
            Self::Fox => other(mb::fox_prey(s) || land_turtle()),
            Self::Frog => other(mb::frog_can_eat(m)),
            Self::Goat => other(mb::goat_ram_target(s)),
            Self::Golem => other(s.is_monster() && s != S::Creeper),
            Self::Guardian => other(matches!(s, S::Squid | S::GlowSquid | S::Axolotl)),
            Self::Hostile => (s == S::IronGolem).then_some(PreyKind::IronGolem),
            Self::Johnny => Some(if s == S::IronGolem {
                PreyKind::IronGolem
            } else {
                PreyKind::Other
            }),
            Self::KillerRabbit => (s == S::Wolf).then_some(PreyKind::Wolf),
            Self::Llama => other(s == S::Wolf && !m.tamed),
            Self::Ocelot => other(s == S::Chicken || land_turtle()),
            Self::Panda => other(s != S::Panda),
            Self::Piglin if s == S::Hoglin => {
                (!m.is_baby() && !m.hoglin_cannot_be_hunted).then_some(PreyKind::Hoglin)
            }
            Self::Piglin => other(matches!(s, S::WitherSkeleton | S::Wither)),
            Self::Shulker => (s.is_monster() && s != S::Ghast).then_some(PreyKind::Enemy),
            Self::Skeleton | Self::WitherSkeleton => match s {
                S::IronGolem => Some(PreyKind::IronGolem),
                S::Piglin | S::PiglinBrute if self == Self::WitherSkeleton => {
                    Some(PreyKind::Piglin)
                }
                _ => land_turtle().then_some(PreyKind::Turtle),
            },
            Self::SnowGolem => other(s.is_monster()),
            Self::TraderLlama => other(
                s == S::Wolf && !m.tamed
                    || matches!(
                        s,
                        S::Zombie
                            | S::ZombieVillager
                            | S::Husk
                            | S::Drowned
                            | S::Frostbite
                            | S::Pillager
                            | S::Vindicator
                            | S::Evoker
                            | S::Illusioner
                    ),
            ),
            Self::Wither => other(mb::wither_target(s)),
            Self::Wolf if s.is_skeleton_like() => Some(PreyKind::Skeleton),
            Self::Wolf => other(matches!(s, S::Sheep | S::Rabbit | S::Fox) || land_turtle()),
            Self::Zoglin => other(mb::zoglin_target(s)),
            Self::Zombie => match s {
                S::IronGolem => Some(PreyKind::IronGolem),
                S::Axolotl => Some(PreyKind::Axolotl),
                _ => other(land_turtle()),
            },
        }
    }
}

/// Кому нужны все живые рядом (`Senses::crowd`): попугай летит за соседом,
/// разбойники и стражи на них смотрят, кролик и панда бегут от чудовищ.
fn needs_crowd(s: Species) -> bool {
    s.is_raider()
        || matches!(
            s,
            Species::Parrot
                | Species::IronGolem
                | Species::Fox
                | Species::Strider
                | Species::Hoglin
                | Species::Zoglin
                | Species::Piglin
                | Species::PiglinBrute
                | Species::Creaking
                | Species::Guardian
                | Species::ElderGuardian
                | Species::Vex
                | Species::Rabbit
                | Species::Panda
        )
}

/// Списки добычи на тик: строятся только для тех видов, что есть в мире.
pub(super) struct Menus {
    lists: [Vec<Prey>; HUNTERS],
    /// Мобы и жители, которых кто-то уже преследует или кому мстит.
    pub(super) grudges: Vec<Prey>,
    /// Все живые мобы и жители; пусто, если смотреть на них некому.
    pub(super) crowd: Vec<Prey>,
}

#[own_unit]
impl Menus {
    pub(super) fn build(
        mobs: &FastMap<i32, MobEntry>,
        players: &[Prey],
        villagers: &[VillagerPoint],
    ) -> Self {
        let mut present = [None; HUNTERS];
        let mut wanted: FastSet<u128> = FastSet::default();
        let mut crowded = false;
        for e in mobs.values().filter(|e| e.mob.alive()) {
            let m = &e.mob;
            if let Some(h) = Hunter::of(m) {
                present[h as usize] = Some(h);
            }
            crowded |= needs_crowd(m.species);
            wanted.extend(m.target);
            wanted.extend(m.last_hurt_by.map(|(by, _)| by));
        }
        let mut menus = Self {
            lists: std::array::from_fn(|_| Vec::new()),
            grudges: Vec::new(),
            crowd: Vec::new(),
        };
        let villager =
            |&(uuid, pos, baby): &VillagerPoint, kind| Prey::villager(uuid, pos, baby, kind);
        for hunter in present.into_iter().flatten() {
            let list = &mut menus.lists[hunter as usize];
            if hunter.players() {
                list.extend_from_slice(players);
            }
            list.extend(
                villagers
                    .iter()
                    .filter_map(|v| Some(villager(v, hunter.villager(v.2)?))),
            );
            if hunter != Hunter::Plain {
                list.extend(
                    mobs.values()
                        .filter(|e| e.mob.alive())
                        .filter_map(|e| Some(Prey::of(&e.mob, hunter.mob(&e.mob)?))),
                );
            }
        }
        if !wanted.is_empty() {
            menus.grudges.extend(
                mobs.values()
                    .filter(|e| e.mob.alive() && wanted.contains(&e.mob.uuid))
                    .map(|e| Prey::of(&e.mob, PreyKind::Enemy)),
            );
            menus.grudges.extend(
                villagers
                    .iter()
                    .filter(|v| wanted.contains(&v.0))
                    .map(|v| villager(v, PreyKind::Villager)),
            );
        }
        if crowded {
            menus
                .crowd
                .extend(mobs.values().filter(|e| e.mob.alive()).map(|e| {
                    let blue = e.mob.species == Species::Sheep && e.mob.color == 11;
                    let kind = if blue {
                        PreyKind::BlueSheep
                    } else {
                        PreyKind::Other
                    };
                    Prey::of(&e.mob, kind)
                }));
            menus
                .crowd
                .extend(villagers.iter().map(|v| villager(v, PreyKind::Villager)));
        }
        menus
    }

    /// Кого может выбрать целью моб `m`.
    pub(super) fn of(&self, m: &Mob) -> &[Prey] {
        Hunter::of(m).map_or(&[], |h| &self.lists[h as usize])
    }
}
