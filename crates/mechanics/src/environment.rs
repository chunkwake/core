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
/// Огонь душ (вместе с [`FIRE`]): `fireDamage` 2.
pub const SOUL_FIRE: u16 = 1024;
/// Столб пузырей: толкает вверх или вниз.
pub const BUBBLES: u16 = 2048;
/// Нить, большой капельник, скалк-сенсор, роза иссушения: заметят вошедшего;
/// хрупкий лёд — наступившего.
pub const TRIGGER: u16 = 4096;
/// Лава в котле: жжёт, но жидкостью не считается.
pub const LAVA_CAULDRON: u16 = 8192;
/// Вода и рыхлый снег в котле: тушат.
pub const WET_CAULDRON: u16 = 16384;
/// Паутина, мёд и другие блоки, которые вязнут или держат.
pub const STICKY: u16 = 32768;
/// Что действует на лежащий предмет.
pub const HARMS_ITEMS: u16 = WATER | LAVA | FIRE | CACTUS | BUBBLES | LAVA_CAULDRON | WET_CAULDRON;

/// `igniteForSeconds(8)` огня и `lavaIgnite` (15 с).
pub const FIRE_TICKS: u32 = 160;
pub const LAVA_TICKS: u32 = 300;
/// `Player.getFireImmuneTicks`: столько тиков в огне игрок не загорается.
pub const PLAYER_IGNITION: u8 = 20;

pub const MAX_AIR: i32 = 300;
pub const MAX_FROZEN: u32 = 140;

pub fn block_kind(name: &str, waterlogged: bool) -> u16 {
    let mut kind = if waterlogged { WATER } else { 0 };
    kind |= match name {
        "minecraft:water" => WATER,
        "minecraft:bubble_column" => WATER | BUBBLES,
        "minecraft:lava" => LAVA,
        "minecraft:fire" => FIRE,
        "minecraft:soul_fire" => FIRE | SOUL_FIRE,
        "minecraft:lava_cauldron" => LAVA_CAULDRON,
        "minecraft:water_cauldron" | "minecraft:powder_snow_cauldron" => WET_CAULDRON,
        "minecraft:tripwire"
        | "minecraft:brittle_ice"
        | "minecraft:big_dripleaf"
        | "minecraft:wither_rose"
        | "minecraft:sculk_sensor"
        | "minecraft:calibrated_sculk_sensor" => TRIGGER,
        "minecraft:cobweb" | "minecraft:honey_block" => STICKY,
        "minecraft:cactus" => CACTUS,
        "minecraft:sweet_berry_bush" => BERRIES | STICKY,
        "minecraft:powder_snow" => POWDER_SNOW | STICKY,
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
    pub soul_fire: bool,
    pub bubbles: bool,
    /// Рамку задевает нить, капельник или сенсор.
    pub trigger: bool,
    /// Такой же блок под ногами.
    pub underfoot: bool,
    pub hot_cauldron: bool,
    pub cauldron: bool,
    /// Паутина, куст, рыхлый снег или мёд.
    pub sticky: bool,
    /// Под дождём (`isInRain`): ставит вызывающий, если сущность горит.
    pub rain: bool,
    /// Эффект `freezing`: мёрзнет и вне снега; ставит вызывающий.
    pub freezing: bool,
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
        soul_fire: bits & SOUL_FIRE != 0,
        bubbles: bits & BUBBLES != 0,
        trigger: bits & TRIGGER != 0,
        underfoot: at(below) & TRIGGER != 0,
        hot_cauldron: bits & LAVA_CAULDRON != 0,
        cauldron: bits & WET_CAULDRON != 0,
        sticky: bits & STICKY != 0,
        rain: false,
        freezing: false,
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
    /// Сколько тиков в огне сущность ещё не загорится и с чего счёт
    /// начинается заново: у игрока [`PLAYER_IGNITION`], у остальных 0.
    pub ignition: u8,
    pub ignition_delay: u8,
}

impl Default for State {
    fn default() -> Self {
        Self {
            air: MAX_AIR,
            frozen: 0,
            burning: 0,
            max_air: MAX_AIR,
            freeze_locked: false,
            ignition: 0,
            ignition_delay: 0,
        }
    }
}

/// `LivingEntity.updateFrozenEffectMovementSpeedPenalty`: чем сильнее
/// замёрз, тем медленнее идёт.
pub fn frost_modifier(frozen: u32) -> Option<(String, f64, i32)> {
    let part = frozen.min(MAX_FROZEN) as f32 / MAX_FROZEN as f32;
    let slow = f64::from(-0.05f32 * part);
    (frozen > 0).then(|| ("minecraft:powder_snow".into(), slow, 0))
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Pulse {
    pub drown: bool,
    /// Урон мороза в этот тик: 0 — нет, 1, под эффектом 1.5.
    pub freeze: f32,
    pub burn: bool,
    /// Сам огонь (`in_fire`): 0 — нет, 1 или 2 (огонь душ).
    pub fire: f32,
    pub lava: bool,
    pub cactus: bool,
    pub berries: bool,
    pub magma: bool,
    /// Урон костра в этот тик: 0 — нет, иначе 1 или 2 (костёр душ).
    pub campfire: f32,
}

#[chunkwake_units::own_unit]
impl State {
    /// `Entity.baseTick` и `LivingEntity.baseTick`: до движения. `inert` —
    /// огонь не берёт (`fireImmune`).
    pub fn base(&mut self, view: View, inert: bool) -> Pulse {
        let mut pulse = Pulse::default();
        if inert {
            self.burning = 0;
        } else if self.burning > 0 {
            pulse.burn = self.burning.is_multiple_of(20) && !view.lava;
            self.burning -= 1;
        }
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
        pulse
    }

    /// `applyEffectsFromBlocks` и мороз в `LivingEntity.aiStep`: после
    /// движения. Урон идёт каждый тик, паузу даёт неуязвимость после удара.
    /// `warm` — не мёрзнет (`canFreeze`), `tick` — возраст сущности.
    pub fn contact(&mut self, view: View, tick: u64, warm: bool, inert: bool) -> Pulse {
        let mut pulse = Pulse::default();
        let hot = view.fire || view.lava || view.hot_cauldron;
        // `Entity.canFreeze`: горящий не мёрзнет.
        let warm = warm || self.burning > 0;
        let snow = view.powder_snow && !warm;
        let chill = view.freezing && !warm;
        if !self.freeze_locked {
            let gain = u32::from(snow) + u32::from(chill);
            self.frozen = (self.frozen + gain).min(MAX_FROZEN);
            if hot {
                self.frozen = 0;
            }
            if gain == 0 {
                self.frozen = self.frozen.saturating_sub(2);
            }
        }
        if !inert {
            if view.fire {
                if self.burning == 0 && self.ignition > 0 {
                    self.ignition -= 1;
                } else {
                    self.burning = self.burning.max(FIRE_TICKS);
                }
            } else {
                self.ignition = self.ignition_delay;
            }
            if view.lava || view.hot_cauldron {
                self.burning = self.burning.max(LAVA_TICKS);
            }
        }
        if view.water || view.cauldron || view.rain {
            self.burning = 0;
        }
        if !warm && self.frozen >= MAX_FROZEN && tick.is_multiple_of(40) {
            pulse.freeze = if view.freezing { 1.5 } else { 1.0 };
        }
        pulse.fire = match (view.fire, view.soul_fire) {
            (_, true) => 2.0,
            (true, _) => 1.0,
            _ => 0.0,
        };
        pulse.lava = view.lava || view.hot_cauldron;
        pulse.cactus = view.cactus;
        pulse.berries = view.berries;
        pulse.magma = view.magma;
        pulse.campfire = match (view.campfire, view.soul_campfire) {
            (_, true) => 2.0,
            (true, _) => 1.0,
            _ => 0.0,
        };
        pulse
    }

    /// Обе части подряд — для игрока, которого двигает клиент.
    pub fn step(&mut self, view: View, tick: u64, leather_boots: bool) -> Pulse {
        let base = self.base(view, false);
        Pulse {
            drown: base.drown,
            burn: base.burn,
            ..self.contact(view, tick, leather_boots, false)
        }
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
    fn freezing_effect_chills_without_snow() {
        let cold = View {
            freezing: true,
            ..Default::default()
        };
        let mut s = State::default();
        for t in 1..140 {
            s.step(cold, t, false);
        }
        assert_eq!(s.frozen, 139);
        assert_eq!(s.step(cold, 160, false).freeze, 1.5);
        // В рыхлом снегу холод копится вдвое быстрее.
        let both = View {
            powder_snow: true,
            ..cold
        };
        let mut s = State::default();
        s.step(both, 1, false);
        assert_eq!(s.frozen, 2);
        // Кожа и огонь спасают.
        s.step(both, 2, true);
        assert_eq!(s.frozen, 0);
        s.burning = 100;
        s.step(both, 3, false);
        assert_eq!(s.frozen, 0);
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
        assert_eq!(s.step(snow, 160, false).freeze, 1.0);
        assert_eq!(s.step(snow, 161, true).freeze, 0.0);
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
    fn contact_damage_comes_every_tick() {
        let mut s = State::default();
        let danger = View {
            lava: true,
            cactus: true,
            berries: true,
            magma: true,
            ..Default::default()
        };
        for t in 10..60 {
            let p = s.step(danger, t, false);
            assert!(p.lava && p.cactus && p.magma && p.berries);
            // `baseTick`: в лаве урона горения нет.
            assert!(!p.burn);
            assert_eq!(s.burning, 300);
        }
        // Вышел из лавы: горит ровно по секундам.
        let burns = (0..300)
            .filter(|&t| s.step(View::default(), t, false).burn)
            .count();
        assert_eq!((burns, s.burning), (15, 0));
    }

    #[test]
    fn fire_ignites_mobs_at_once_and_players_after_a_second() {
        let fire = View {
            fire: true,
            ..Default::default()
        };
        let mut mob = State::default();
        assert_eq!(mob.step(fire, 0, false).fire, 1.0);
        assert_eq!(mob.burning, FIRE_TICKS);
        let mut player = State {
            ignition: PLAYER_IGNITION,
            ignition_delay: PLAYER_IGNITION,
            ..Default::default()
        };
        for t in 0..20 {
            assert_eq!(player.step(fire, t, false).fire, 1.0);
            assert_eq!(player.burning, 0);
        }
        player.step(fire, 20, false);
        assert_eq!(player.burning, FIRE_TICKS);
        let soul = View {
            soul_fire: true,
            ..fire
        };
        assert_eq!(mob.contact(soul, 1, false, true).fire, 2.0);
        // Огнеупорная не загорается, а горящая — гаснет.
        assert!(!mob.base(View::default(), true).burn);
        assert_eq!(mob.burning, 0);
    }

    #[test]
    fn campfire_hurts_soul_harder_without_burning() {
        let mut s = State::default();
        let camp = probe([0.5, 0.4375, 0.5], 0.6, 1.8, 1.62, |p| {
            if p == [0, 0, 0] { CAMPFIRE } else { 0 }
        });
        assert!(camp.campfire && !camp.soul_campfire);
        assert_eq!(s.step(camp, 10, false).campfire, 1.0);
        assert_eq!(s.step(View::default(), 11, false).campfire, 0.0);
        assert_eq!(s.burning, 0);
        let soul = View {
            campfire: true,
            soul_campfire: true,
            ..Default::default()
        };
        assert_eq!(s.step(soul, 20, false).campfire, 2.0);
    }
}
