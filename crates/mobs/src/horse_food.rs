//! Кормление лошадей: `AbstractHorse.handleEating` и его версии у ламы
//! и верблюда.

use super::*;

/// Что даёт один предмет.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Portion {
    heal: f32,
    /// `ageUp`, секунды.
    age_up: i32,
    temper: i32,
    love: bool,
}

fn portion(species: Species, item: &str) -> Option<Portion> {
    let p = |heal, age_up, temper, love| {
        Some(Portion {
            heal,
            age_up,
            temper,
            love,
        })
    };
    let item = item.strip_prefix("minecraft:").unwrap_or(item);
    match species {
        Species::Camel => p(2.0, 10, 0, true).filter(|_| item == "cactus"),
        Species::Llama | Species::TraderLlama => match item {
            "wheat" => p(2.0, 10, 3, false),
            "hay_block" => p(10.0, 90, 6, true),
            _ => None,
        },
        _ => match item {
            "wheat" => p(2.0, 20, 3, false),
            "sugar" => p(1.0, 30, 3, false),
            "hay_block" => p(20.0, 180, 0, false),
            "apple" => p(3.0, 60, 3, false),
            "red_mushroom" => p(3.0, 0, 3, false),
            "carrot" => p(3.0, 60, 3, false),
            "golden_carrot" => p(4.0, 60, 5, true),
            "golden_apple" | "enchanted_golden_apple" => p(10.0, 240, 10, true),
            _ => None,
        },
    }
}

/// Чем кончилось кормление.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meal {
    /// `setInLove`: лошадь готова к размножению.
    pub love: bool,
}

#[chunkwake_units::own_unit]
impl Mob {
    /// `handleEating`: лечит, растит, приучает; `None` — есть незачем.
    pub fn horse_eat(&mut self, item: &str) -> Option<Meal> {
        let portion = portion(self.species, item)?;
        let mut used = false;
        let love = portion.love
            // `Camel.isTamed` — всегда `true`.
            && (self.tamed || self.species == Species::Camel)
            && self.age == 0 && self.love <= 0;
        if love {
            self.love = 600;
            used = true;
        }
        if portion.heal > 0.0 && self.health > 0.0 && self.health < self.max_health() {
            self.health = (self.health + portion.heal).min(self.max_health());
            used = true;
        }
        if self.is_baby() && portion.age_up > 0 && !self.age_locked {
            self.age = (self.age + portion.age_up * 20).min(0);
            used = true;
        }
        let most = horse_max_temper(self.species);
        if portion.temper > 0 && (used || !self.tamed) && self.horse_temper < most {
            self.horse_temper = (self.horse_temper + portion.temper).clamp(0, most);
            used = true;
        }
        if used && !self.species.is_camel() && !self.species.is_llama() {
            // `openMouth`: рот открыт 30 тиков.
            self.horse_mouth = 30;
        }
        used.then_some(Meal { love })
    }

    /// `getEatingSound`, `getAngrySound`.
    pub fn horse_voice(&self, kind: &str) -> String {
        if self.silent {
            return String::new();
        }
        let voice = match self.species {
            Species::Horse if self.is_baby() => "baby_horse",
            Species::Horse => "horse",
            Species::Donkey => "donkey",
            Species::Mule => "mule",
            Species::ZombieHorse => "zombie_horse",
            Species::Camel => "camel",
            Species::Llama | Species::TraderLlama => "llama",
            _ => return String::new(),
        };
        format!("minecraft:entity.{voice}.{kind}")
    }

    /// `standIfPossible`: встать на дыбы на 20 тиков.
    pub fn horse_rear(&mut self) {
        if self.species.is_camel() || self.species.is_llama() {
            return;
        }
        self.horse_eating = false;
        self.horse_rearing = 20;
    }

    /// `AbstractHorse.tick`: счётчики рта и дыбов.
    pub(super) fn horse_poses(&mut self) {
        self.horse_mouth = self.horse_mouth.saturating_sub(1);
        self.horse_rearing = self.horse_rearing.saturating_sub(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn horse(species: Species) -> Mob {
        let mut m = Mob::new(species, [0.5, 64.0, 0.5], 1);
        m.age = 0;
        m.horse_health = 30.0;
        m.health = 30.0;
        m
    }

    /// Числа — `AbstractHorse.handleEating`.
    #[test]
    fn apple_heals_and_calms_a_wild_horse() {
        let mut m = horse(Species::Horse);
        m.health = 20.0;
        assert_eq!(m.horse_eat("minecraft:apple"), Some(Meal { love: false }));
        assert_eq!((m.health, m.horse_temper, m.horse_mouth), (23.0, 3, 30));
    }

    #[test]
    fn full_tamed_horse_refuses_plain_food() {
        let mut m = horse(Species::Horse);
        m.tamed = true;
        assert_eq!(m.horse_eat("minecraft:apple"), None);
        assert_eq!(m.horse_eat("minecraft:hay_block"), None);
        assert_eq!(m.horse_eat("minecraft:stone"), None);
        assert_eq!(m.love, 0);
    }

    #[test]
    fn only_golden_food_brings_love() {
        let mut m = horse(Species::Donkey);
        assert_eq!(
            m.horse_eat("minecraft:golden_carrot"),
            Some(Meal { love: false }),
            "дикий осёл лишь привыкает"
        );
        m.tamed = true;
        assert_eq!(
            m.horse_eat("minecraft:golden_carrot"),
            Some(Meal { love: true })
        );
        assert_eq!(m.love, 600);
    }

    #[test]
    fn foal_grows_from_wheat() {
        let mut m = horse(Species::Horse);
        m.tamed = true;
        m.age = -24_000;
        assert!(m.horse_eat("minecraft:wheat").is_some());
        assert_eq!(m.age, -23_600);
    }

    #[test]
    fn llama_and_camel_have_their_own_menu() {
        let mut llama = horse(Species::Llama);
        assert_eq!(llama.horse_eat("minecraft:apple"), None);
        llama.health = 10.0;
        assert!(llama.horse_eat("minecraft:hay_block").is_some());
        assert_eq!((llama.health, llama.horse_temper), (20.0, 6));
        assert_eq!(llama.horse_mouth, 0);
        let mut camel = horse(Species::Camel);
        camel.tamed = true;
        assert_eq!(
            camel.horse_eat("minecraft:cactus"),
            Some(Meal { love: true })
        );
        assert_eq!(camel.horse_eat("minecraft:wheat"), None);
    }

    #[test]
    fn rearing_lasts_twenty_ticks() {
        let mut m = horse(Species::Horse);
        m.horse_rear();
        for _ in 0..19 {
            m.horse_poses();
        }
        assert_eq!(m.horse_rearing, 1);
        m.horse_poses();
        assert_eq!(m.horse_rearing, 0);
        let mut llama = horse(Species::Llama);
        llama.horse_rear();
        assert_eq!(llama.horse_rearing, 0);
    }
}
