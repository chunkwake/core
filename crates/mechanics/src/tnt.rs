//! PrimedTnt и 16³ лучей ванильного взрыва.

use std::collections::HashSet;

pub const FUSE: i32 = 80;
pub const POWER: f32 = 4.0;
/// `EntityType.TNT`: ширина коробки столкновения.
pub const WIDTH: f64 = 0.98;
/// `Entity.getDefaultGravity` динамита.
pub const GRAVITY: f64 = 0.04;

#[derive(Clone, Copy, Debug)]
pub struct Primed {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub fuse: i32,
    /// `Entity.isNoGravity`.
    pub no_gravity: bool,
    /// `PrimedTnt.explosionPower` и `Explosive.isIncendiary`.
    pub power: f32,
    pub incendiary: bool,
    /// `PrimedTnt.owner`: кто поджёг.
    pub source: Option<u128>,
}

#[chunkwake_units::own_unit]
impl Primed {
    pub fn new(pos: [f64; 3], angle: f64, fuse: i32) -> Self {
        Self {
            pos,
            vel: [-angle.sin() * 0.02, f64::from(0.2f32), -angle.cos() * 0.02],
            fuse,
            no_gravity: false,
            power: POWER,
            incendiary: false,
            source: None,
        }
    }

    /// Обратный отсчёт. `true` — фитиль истёк.
    pub fn burn(&mut self) -> bool {
        self.fuse -= 1;
        self.fuse <= 0
    }
}

/// `Explosion.explode`: по 16 точек на каждой грани куба, шаг луча 0.3.
/// `resistance` возвращает `None` для воздуха и `Some(INFINITY)` для щита.
pub fn affected(
    center: [f64; 3],
    power: f32,
    mut resistance: impl FnMut([i32; 3]) -> Option<f32>,
    mut random: impl FnMut() -> f32,
) -> HashSet<[i32; 3]> {
    let mut out = HashSet::new();
    for x in 0..16 {
        for y in 0..16 {
            for z in 0..16 {
                if x != 0 && x != 15 && y != 0 && y != 15 && z != 0 && z != 15 {
                    continue;
                }
                let mut dir = [
                    x as f64 / 15.0 * 2.0 - 1.0,
                    y as f64 / 15.0 * 2.0 - 1.0,
                    z as f64 / 15.0 * 2.0 - 1.0,
                ];
                let len = dir.iter().map(|v| v * v).sum::<f64>().sqrt();
                for d in &mut dir {
                    *d = *d / len * 0.3;
                }
                let mut pos = center;
                let mut strength = power * (0.7 + random() * 0.6);
                while strength > 0.0 {
                    let block = pos.map(|v| v.floor() as i32);
                    // Воздух без сопротивления тоже попадает в список: по нему
                    // `ServerExplosion.createFire` ставит огонь.
                    if let Some(r) = resistance(block) {
                        strength -= (r + 0.3) * 0.3;
                    }
                    if strength > 0.0 {
                        out.insert(block);
                    }
                    strength -= 0.225;
                    for i in 0..3 {
                        pos[i] += dir[i];
                    }
                }
            }
        }
    }
    out
}

/// `ExplosionDamageCalculator.getEntityDamageAmount`: внутри радиуса единица
/// урона проходит и через стену. Радиус и множитель — удвоенная сила.
pub fn damage(distance: f64, exposure: f64, power: f32) -> f32 {
    let r = f64::from(power * 2.0);
    if power <= 0.0 || distance / r > 1.0 {
        return 0.0;
    }
    let impact = (1.0 - distance / r) * exposure.clamp(0.0, 1.0);
    ((impact * impact + impact) / 2.0 * 7.0 * r + 1.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuse_burns_down() {
        let mut t = Primed::new([0.5, 2.0, 0.5], 0.0, FUSE);
        for _ in 1..FUSE {
            assert!(!t.burn());
        }
        assert!(t.burn());
    }

    #[test]
    fn damage_follows_the_vanilla_formula() {
        // Вплотную и на виду: 1 * 7 * 8 + 1; за стеной — единица.
        assert_eq!(damage(0.0, 1.0, 4.0), 57.0);
        assert_eq!(damage(4.0, 1.0, 4.0), 22.0);
        assert_eq!(damage(4.0, 0.0, 4.0), 1.0);
        assert_eq!(damage(8.1, 1.0, 4.0), 0.0);
    }

    #[test]
    fn rays_stop_at_resistant_blocks() {
        let open = affected([0.5; 3], POWER, |_| Some(0.0), || 0.5);
        assert!(open.contains(&[2, 0, 0]));
        let protected = affected(
            [0.5; 3],
            POWER,
            |p| Some(if p[0] == 1 { f32::INFINITY } else { 0.0 }),
            || 0.5,
        );
        assert!(!protected.iter().any(|p| p[0] >= 2));
    }

    #[test]
    fn blast_damage_falls_with_distance() {
        assert!(damage(0.0, 1.0, POWER) > damage(4.0, 1.0, POWER));
        assert_eq!(damage(0.0, 0.0, POWER), 1.0);
        assert_eq!(damage(8.1, 1.0, POWER), 0.0);
    }
}
