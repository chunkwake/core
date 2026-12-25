//! Контакт с опасными блоками, воздух под водой и замерзание.

pub const WATER: u16 = 1;
pub const LAVA: u16 = 2;
pub const FIRE: u16 = 4;
pub const CACTUS: u16 = 8;
pub const BERRIES: u16 = 16;
pub const POWDER_SNOW: u16 = 32;
pub const MAGMA: u16 = 64;
/// Горящий костёр: `CampfireBlock.entityInside`, `fireDamage` 1.
pub const CAMPFIRE: u16 = 128;
/// Горящий костёр душ: `fireDamage` 2.
pub const SOUL_CAMPFIRE: u16 = 256;
/// `BlockState.isSuffocating`: голова внутри такого блока задыхается.
pub const WALL: u16 = 512;

pub const MAX_AIR: i32 = 300;
pub const MAX_FROZEN: u32 = 140;

pub fn block_kind(name: &str, waterlogged: bool) -> u16 {
    let mut kind = if waterlogged { WATER } else { 0 };
    kind |= match name {
        "minecraft:water" | "minecraft:bubble_column" => WATER,
        "minecraft:lava" => LAVA,
        "minecraft:fire" | "minecraft:soul_fire" => FIRE,
        "minecraft:cactus" => CACTUS,
        "minecraft:sweet_berry_bush" => BERRIES,
        "minecraft:powder_snow" => POWDER_SNOW,
        "minecraft:magma_block" => MAGMA,
        _ => 0,
    };
    kind
}

#[derive(Clone, Copy, Debug, Default)]
pub struct View {
    pub water: bool,
    pub submerged: bool,
    /// `Breath of the Nautilus` останавливает расход воздуха, но не пополняет его.
    pub hold_air: bool,
    /// Атрибут `oxygen_bonus` (Подводное дыхание).
    pub oxygen: f64,
    pub lava: bool,
    pub fire: bool,
    pub cactus: bool,
    pub berries: bool,
    pub powder_snow: bool,
    pub magma: bool,
    pub campfire: bool,
    pub soul_campfire: bool,
    /// Рамку задевает душащий блок: стоит спросить [`in_wall`].
    pub walls: bool,
}

/// Сканирует AABB сущности; `eye` — высота глаз от ног.
pub fn probe(
    pos: [f64; 3],
    width: f64,
    height: f64,
    eye: f64,
    mut at: impl FnMut([i32; 3]) -> u16,
) -> View {
    let half = width / 2.0;
    let min = [
        (pos[0] - half).floor() as i32,
        pos[1].floor() as i32,
        (pos[2] - half).floor() as i32,
    ];
    let max = [
        (pos[0] + half - 1e-6).floor() as i32,
        (pos[1] + height - 1e-6).floor() as i32,
        (pos[2] + half - 1e-6).floor() as i32,
    ];
    let mut bits = 0;
    for x in min[0]..=max[0] {
        for y in min[1]..=max[1] {
            for z in min[2]..=max[2] {
                bits |= at([x, y, z]);
            }
        }
    }
    let eye_cell = [
        pos[0].floor() as i32,
        (pos[1] + eye).floor() as i32,
        pos[2].floor() as i32,
    ];
    let below = [
        pos[0].floor() as i32,
        (pos[1] - 0.05).floor() as i32,
        pos[2].floor() as i32,
    ];
    View {
        oxygen: 0.0,
        water: bits & WATER != 0,
        submerged: at(eye_cell) & WATER != 0,
        hold_air: false,
        lava: bits & LAVA != 0,
        fire: bits & FIRE != 0,
        cactus: bits & CACTUS != 0,
        berries: bits & BERRIES != 0,
        powder_snow: bits & POWDER_SNOW != 0,
        magma: at(below) & MAGMA != 0,
        campfire: bits & CAMPFIRE != 0,
        soul_campfire: bits & SOUL_CAMPFIRE != 0,
        walls: bits & WALL != 0,
    }
}

/// `Entity.isInWall`: плоская рамка в 0.8 ширины на уровне глаз внутри
/// душащего блока. `at` — душит ли клетка и до какой высоты её коробка.
pub fn in_wall(
    pos: [f64; 3],
    width: f64,
    eye: f64,
    mut at: impl FnMut([i32; 3]) -> Option<f64>,
) -> bool {
    let half = width * 0.4;
    let y = pos[1] + eye;
    let cell = |v: f64| v.floor() as i32;
    (cell(pos[0] - half)..=cell(pos[0] + half)).any(|x| {
        (cell(pos[2] - half)..=cell(pos[2] + half))
            .any(|z| at([x, cell(y), z]).is_some_and(|top| y - y.floor() < top))
    })
}

/// Блоки со своим `isSuffocating`: `Some(true)` — душит и неполный куб,
/// `Some(false)` — не душит никогда, `None` — по метке и форме.
pub fn suffocates(name: &str) -> Option<bool> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    match name {
        "farmland" | "soul_sand" | "dirt_path" | "mud" => Some(true),
        "mangrove_roots" | "moving_piston" | "glass" => Some(false),
        _ if name.ends_with("_leaves")
            || name.ends_with("_stained_glass")
            || name == "tinted_glass"
            || name.ends_with("copper_grate") =>
        {
            Some(false)
        }
        _ => None,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct State {
    pub air: i32,
    pub frozen: u32,
    pub burning: u32,
    /// `Entity.maxAirTicks` (`setMaximumAir` плагина).
    pub max_air: i32,
    /// `Entity.freezeLocked` (`lockFreezeTicks`): мороз не растёт и не тает.
    pub freeze_locked: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            air: MAX_AIR,
            frozen: 0,
            burning: 0,
            max_air: MAX_AIR,
            freeze_locked: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Pulse {
    pub drown: bool,
    pub freeze: bool,
    pub burn: bool,
    pub lava: bool,
    pub cactus: bool,
    pub berries: bool,
    pub magma: bool,
    /// Урон костра в этот тик: 0 — нет, иначе 1 или 2 (костёр душ).
    pub campfire: f32,
}

#[chunkwake_units::own_unit]
impl State {
    pub fn step(&mut self, view: View, tick: u64, leather_boots: bool) -> Pulse {
        let mut pulse = Pulse::default();
        if !view.submerged {
            self.air = (self.air + 4).min(self.max_air);
        } else if !view.hold_air {
            // `decreaseAirSupply`: Подводное дыхание — шанс не тратить воздух.
            if view.oxygen <= 0.0 || rand::random::<f64>() < 1.0 / (view.oxygen + 1.0) {
                self.air -= 1;
            }
            if self.air <= -20 {
                self.air = 0;
                pulse.drown = true;
            }
        }
        if self.freeze_locked {
        } else if view.powder_snow && !leather_boots && !view.fire && !view.lava {
            self.frozen = (self.frozen + 1).min(MAX_FROZEN);
        } else {
            self.frozen = self.frozen.saturating_sub(2);
        }
        if view.water {
            self.burning = 0;
        } else if view.lava {
            self.burning = self.burning.max(300);
        } else if view.fire {
            self.burning = self.burning.max(160);
        } else {
            self.burning = self.burning.saturating_sub(1);
        }
        pulse.freeze = self.frozen >= MAX_FROZEN && tick.is_multiple_of(40);
        pulse.burn = self.burning > 0 && tick.is_multiple_of(20);
        pulse.lava = view.lava && tick.is_multiple_of(10);
        pulse.cactus = view.cactus && tick.is_multiple_of(10);
        pulse.berries = view.berries && tick.is_multiple_of(20);
        pulse.magma = view.magma && tick.is_multiple_of(10);
        // `entityInside` бьёт каждый тик, но после удара 10 тиков неуязвимости.
        if tick.is_multiple_of(10) {
            pulse.campfire = if view.soul_campfire {
                2.0
            } else if view.campfire {
                1.0
            } else {
                0.0
            };
        }
        pulse
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_inside_a_block_suffocates() {
        let stone = |c: [i32; 3]| (c == [0, 1, 0]).then_some(1.0);
        assert!(super::in_wall([0.5, 0.0, 0.5], 0.6, 1.62, stone));
        // Рядом со стеной: рамка глаз уже тела и блока не касается.
        assert!(!super::in_wall([1.3, 0.0, 0.5], 0.6, 1.62, stone));
        assert!(super::in_wall([1.2, 0.0, 0.5], 0.6, 1.62, stone));
        // Ползком под блоком голова ниже.
        assert!(!super::in_wall([0.5, 0.0, 0.5], 0.6, 0.4, stone));
        // Песок душ ниже полного куба.
        assert!(!super::in_wall([0.5, 0.3, 0.5], 0.6, 1.62, |_| Some(0.875)));
        assert_eq!(super::suffocates("minecraft:oak_leaves"), Some(false));
        assert_eq!(super::suffocates("minecraft:mud"), Some(true));
        assert_eq!(super::suffocates("minecraft:stone"), None);
    }

    #[test]
    fn nautilus_breath_pauses_air_until_dismount_effect_expires() {
        let mut s = State {
            air: -19,
            ..Default::default()
        };
        let mut wet = View {
            submerged: true,
            water: true,
            hold_air: true,
            ..Default::default()
        };
        for t in 0..60 {
            assert!(!s.step(wet, t, false).drown);
        }
        assert_eq!(s.air, -19);
        wet.hold_air = false;
        assert!(s.step(wet, 60, false).drown);
    }

    #[test]
    fn underwater_air_damage_and_recovery() {
        let mut s = State::default();
        let wet = View {
            submerged: true,
            water: true,
            ..Default::default()
        };
        for t in 0..319 {
            assert!(!s.step(wet, t, false).drown);
        }
        assert!(s.step(wet, 319, false).drown);
        assert_eq!(s.air, 0);
        assert!(!s.step(View::default(), 320, false).drown);
        assert_eq!(s.air, 4);
    }

    #[test]
    fn snow_leather_and_water_extinguish() {
        let snow = View {
            powder_snow: true,
            ..Default::default()
        };
        let mut s = State::default();
        for t in 0..140 {
            s.step(snow, t, false);
        }
        assert!(s.step(snow, 160, false).freeze);
        s.step(snow, 161, true);
        assert_eq!(s.frozen, 138);
        s.step(
            View {
                fire: true,
                ..Default::default()
            },
            162,
            false,
        );
        assert!(s.burning > 0);
        s.step(
            View {
                water: true,
                ..Default::default()
            },
            163,
            false,
        );
        assert_eq!(s.burning, 0);
    }

    #[test]
    fn probe_checks_body_eyes_and_floor() {
        let view = probe([0.5, 1.0, 0.5], 0.6, 1.8, 1.62, |p| match p[1] {
            0 => MAGMA,
            1 => CACTUS,
            2 => WATER,
            _ => 0,
        });
        assert!(view.magma && view.cactus && view.submerged);
    }

    #[test]
    fn contact_damage_uses_independent_intervals() {
        let mut s = State::default();
        let danger = View {
            lava: true,
            cactus: true,
            berries: true,
            magma: true,
            ..Default::default()
        };
        let first = s.step(danger, 10, false);
        assert!(first.lava && first.cactus && first.magma);
        assert!(!first.berries && !first.burn);
        let second = s.step(danger, 20, false);
        assert!(second.lava && second.cactus && second.berries && second.burn);
        assert_eq!(s.burning, 300);
    }

    #[test]
    fn campfire_hurts_every_ten_ticks_soul_harder_without_burning() {
        let mut s = State::default();
        let camp = probe([0.5, 0.4375, 0.5], 0.6, 1.8, 1.62, |p| {
            if p == [0, 0, 0] { CAMPFIRE } else { 0 }
        });
        assert!(camp.campfire && !camp.soul_campfire);
        assert_eq!(s.step(camp, 10, false).campfire, 1.0);
        assert_eq!(s.step(camp, 11, false).campfire, 0.0);
        assert_eq!(s.burning, 0);
        let soul = View {
            campfire: true,
            soul_campfire: true,
            ..Default::default()
        };
        assert_eq!(s.step(soul, 20, false).campfire, 2.0);
    }
}
