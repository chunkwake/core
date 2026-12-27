//! Шаги мобов: счётчик пути (`Entity.moveDist`/`nextStep`) и чем звучит шаг
//! вида (`playStepSound`). Где он ступил и какой блок под ним, решает сервер.

use crate::{Mob, Species};

/// Пройденный путь и что с ним связано.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stride {
    /// `Entity.moveDist`.
    pub dist: f32,
    /// `Entity.nextStep`: путь, на котором прозвучит следующий шаг.
    pub next: f32,
    /// `crystalSoundIntensity` и тик последнего звона аметиста.
    chime: f32,
    chimed_at: i64,
    /// `AbstractHorse.gallopSoundCounter`.
    pub gallop: u32,
}

impl Default for Stride {
    fn default() -> Self {
        Self {
            dist: 0.0,
            next: 1.0,
            chime: 0.0,
            chimed_at: i64::MIN / 2,
            gallop: 0,
        }
    }
}

impl Stride {
    /// `applyMovementEmissionAndPlaySound`: добавить сдвиг за тик (лезущему
    /// считается и высота); `true` — пора ступать.
    pub fn walk(&mut self, moved: [f64; 3], climbing: bool) -> bool {
        let up = if climbing { moved[1] } else { 0.0 };
        let len = (moved[0] * moved[0] + up * up + moved[2] * moved[2]).sqrt();
        self.dist += (len * f64::from(0.6f32)) as f32;
        self.dist > self.next
    }

    /// `Entity.nextStep`: `gain` — своя длина шага вида, иначе до целого.
    pub fn stepped(&mut self, gain: Option<f32>) {
        self.next = match gain {
            Some(gain) => self.dist + gain,
            None => (self.dist as i32 + 1) as f32,
        };
    }

    /// `playAmethystStepSound`: громкость и тон звона, не чаще раза в 20 тиков.
    pub fn chime(&mut self, now: i64, roll: f32) -> Option<(f32, f32)> {
        if now < self.chimed_at + 20 {
            return None;
        }
        let quiet = 0.997f64.powi((now - self.chimed_at).min(1 << 20) as i32) as f32;
        self.chime = (self.chime * quiet + 0.07).min(1.0);
        self.chimed_at = now;
        Some((0.1 + self.chime * 1.2, 0.5 + self.chime * roll * 1.2))
    }
}

/// Чем звучит шаг вида.
#[derive(Clone, Debug, PartialEq)]
pub enum StepVoice {
    /// Звук набора блока под ногами.
    Block,
    /// Копыта: дерево, галоп и громкость блока считает сервер.
    Hooves,
    /// Свой звук вида и его громкость.
    Own(String, f32),
    /// Шаг беззвучен (`playStepSound` пустой).
    Silent,
}

impl Mob {
    /// `getMovementEmission`: слышен ли шаг и чувствуют ли его сенсоры.
    pub fn step_emission(&self) -> (bool, bool) {
        use Species::*;
        match self.species {
            Shulker | EndCrystal => (false, false),
            Bat | Squid | GlowSquid | Breeze | Endermite | Silverfish | Guardian
            | ElderGuardian => (false, true),
            _ => (true, true),
        }
    }

    /// `nextStep` вида.
    pub fn step_gain(&self) -> Option<f32> {
        match self.species {
            Species::Turtle => Some(0.15),
            Species::Strider => Some(0.6),
            Species::Warden => Some(0.55),
            _ => None,
        }
    }

    /// `playStepSound`: `sand` — ступил на `#camel_sand_step_sound_blocks`.
    pub fn step_voice(&self, sand: bool, in_lava: bool) -> StepVoice {
        use Species::*;
        let own = |name: &str, volume| StepVoice::Own(format!("minecraft:entity.{name}"), volume);
        match self.species {
            Allay | Bee | HappyGhast | Nautilus | ZombieNautilus | Cod | Salmon | Pufferfish
            | TropicalFish | Tadpole => StepVoice::Silent,
            SulfurCube if self.body_armor.is_some() => StepVoice::Silent,
            Horse | Donkey | Mule | SkeletonHorse | ZombieHorse => StepVoice::Hooves,
            Camel if sand => own("camel.step_sand", 1.0),
            Camel => own("camel.step", 1.0),
            CamelHusk if sand => own("camel_husk.step_sand", 0.4),
            CamelHusk => own("camel_husk.step", 0.4),
            Llama | TraderLlama => own("llama.step", 0.15),
            Mooshroom => own("cow.step", 0.15),
            Spider | CaveSpider => own("spider.step", 0.15),
            Zombie | ZombifiedPiglin => own("zombie.step", 0.15),
            Strider if in_lava => own("strider.step_lava", 1.0),
            Strider => own("strider.step", 1.0),
            IronGolem | CopperGolem => StepVoice::Own(self.sound("step"), 1.0),
            Warden => StepVoice::Own(self.sound("step"), 10.0),
            Goat => own("goat.step", 0.15),
            Armadillo | Chicken | Cow | Pig | Sheep | Wolf | Frog | Panda | Parrot | PolarBear
            | Sniffer | Turtle | Creaking | Endermite | Hoglin | Zoglin | Piglin | PiglinBrute
            | Ravager | Silverfish | Skeleton | Stray | Bogged | Parched | WitherSkeleton
            | Drowned | Frostbite | Husk | ZombieVillager => {
                StepVoice::Own(self.sound("step"), 0.15)
            }
            _ => StepVoice::Block,
        }
    }

    /// Наследник `Monster` (а не просто категория «монстры»).
    fn is_monster_class(&self) -> bool {
        use Species::*;
        self.species.is_monster()
            && !self.species.is_cube()
            && !matches!(
                self.species,
                Ghast | Phantom | EnderDragon | Hoglin | Shulker
            )
    }

    /// `getFallSounds`: звук падения с уроном `damage`.
    pub fn fall_sound(&self, damage: i32) -> &'static str {
        match (self.is_monster_class(), damage > 4) {
            (true, true) => "minecraft:entity.hostile.big_fall",
            (true, false) => "minecraft:entity.hostile.small_fall",
            (false, true) => "minecraft:entity.generic.big_fall",
            (false, false) => "minecraft:entity.generic.small_fall",
        }
    }

    /// `getSwimSound`.
    fn swim_sound(&self) -> &'static str {
        use Species::*;
        match self.species {
            Axolotl => "minecraft:entity.axolotl.swim",
            Dolphin => "minecraft:entity.dolphin.swim",
            Cod | Salmon | Pufferfish | TropicalFish | Tadpole => "minecraft:entity.fish.swim",
            Nautilus if self.is_baby() => "minecraft:entity.baby_nautilus.swim",
            Nautilus => "minecraft:entity.nautilus.swim",
            ZombieNautilus => "minecraft:entity.zombie_nautilus.swim",
            Turtle => "minecraft:entity.turtle.swim",
            Drowned => "minecraft:entity.drowned.swim",
            SkeletonHorse => "minecraft:entity.skeleton_horse.swim",
            Hoglin => "minecraft:entity.hostile.swim",
            _ if self.is_monster_class() => "minecraft:entity.hostile.swim",
            _ => "minecraft:entity.generic.swim",
        }
    }

    /// `waterSwimSound`: звук плавания и громкость по скорости. Лошадь-скелет
    /// по дну идёт, а не плывёт (`SkeletonHorse.getSwimSound`).
    pub fn swim_voice(&self, grounded: bool, ridden: bool, s: &mut Stride) -> (&'static str, f32) {
        let v = self.vel;
        let flat = f64::from(0.2f32);
        let speed = (v[0] * v[0] * flat + v[1] * v[1] + v[2] * v[2] * flat).sqrt() as f32;
        let volume = (speed * 0.35).min(1.0);
        match self.species {
            Species::Turtle => (self.swim_sound(), volume * 1.5),
            Species::SkeletonHorse if grounded => {
                s.gallop += u32::from(ridden);
                let name = if !ridden || s.gallop <= 5 {
                    "minecraft:entity.skeleton_horse.step_water"
                } else if s.gallop.is_multiple_of(3) {
                    "minecraft:entity.skeleton_horse.gallop_water"
                } else {
                    self.swim_sound()
                };
                (name, 0.3)
            }
            Species::SkeletonHorse => (self.swim_sound(), (volume * 25.0).min(0.1)),
            _ => (self.swim_sound(), volume),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_come_every_unit_of_path() {
        // Шаг 0.2 блока: путь растёт на 0.12, первый звук — за единицей.
        let mut s = Stride::default();
        let mut at = Vec::new();
        for tick in 1..=30 {
            if s.walk([0.2, 0.0, 0.0], false) {
                at.push(tick);
                s.stepped(None);
            }
        }
        assert_eq!(at, [9, 17, 26]);
        // Высота считается только лезущему.
        let mut s = Stride::default();
        assert!(!s.walk([0.0, 5.0, 0.0], false));
        assert!(s.walk([0.0, 5.0, 0.0], true));
    }

    #[test]
    fn warden_and_turtle_have_their_own_pace() {
        let mut s = Stride::default();
        s.walk([2.0, 0.0, 0.0], false);
        let warden = Mob::new(Species::Warden, [0.0; 3], 1);
        s.stepped(warden.step_gain());
        assert!((s.next - (s.dist + 0.55)).abs() < 1e-6);
        assert_eq!(
            warden.step_voice(false, false),
            StepVoice::Own("minecraft:entity.warden.step".into(), 10.0)
        );
        let cow = Mob::new(Species::Mooshroom, [0.0; 3], 1);
        assert_eq!(
            cow.step_voice(false, false),
            StepVoice::Own("minecraft:entity.cow.step".into(), 0.15)
        );
        let creeper = Mob::new(Species::Creeper, [0.0; 3], 1);
        assert_eq!(creeper.step_voice(false, false), StepVoice::Block);
        assert_eq!(creeper.fall_sound(5), "minecraft:entity.hostile.big_fall");
    }

    #[test]
    fn amethyst_chimes_once_a_second() {
        let mut s = Stride::default();
        let (volume, pitch) = s.chime(100, 0.5).unwrap();
        assert!((volume - 0.184).abs() < 1e-5 && (pitch - 0.542).abs() < 1e-5);
        assert_eq!(s.chime(119, 0.5), None);
        assert!(s.chime(120, 0.5).unwrap().0 > volume);
    }
}
