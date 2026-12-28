//! PrimedTnt и 16³ лучей ванильного взрыва.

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

/// `Mth.floor`. Без SSE4.1 `f64::floor` — вызов библиотеки, а лучи округляют
/// десятки тысяч координат на взрыв.
#[inline]
pub fn floor(v: f64) -> i32 {
    let whole = v as i32;
    whole - i32::from(v < f64::from(whole))
}

/// Лучи взрыва: по 16 точек на каждой грани куба, длина шага 0.3.
fn rays() -> &'static [[f64; 3]] {
    static RAYS: std::sync::OnceLock<Vec<[f64; 3]>> = std::sync::OnceLock::new();
    RAYS.get_or_init(|| {
        let edge = |v: i32| v == 0 || v == 15;
        let mut out = Vec::with_capacity(1352);
        for x in 0..16 {
            for y in 0..16 {
                for z in 0..16 {
                    if !edge(x) && !edge(y) && !edge(z) {
                        continue;
                    }
                    let dir = [x, y, z].map(|v| f64::from(v) / 15.0 * 2.0 - 1.0);
                    let len = dir.iter().map(|v| v * v).sum::<f64>().sqrt();
                    out.push(dir.map(|v| v / len * 0.3));
                }
            }
        }
        out
    })
}

/// Клетки вокруг взрыва: сопротивление спрашивается один раз на клетку.
struct Cells {
    low: [i32; 3],
    side: i32,
    /// `NAN` — ещё не спрашивали, `AIR_CELL` — воздух.
    strength: Vec<f32>,
    hit: Vec<bool>,
}

const AIR_CELL: f32 = -1.0;

#[chunkwake_units::own_unit]
impl Cells {
    fn around(center: [f64; 3], reach: i32) -> Self {
        let side = reach * 2 + 1;
        let size = (side as usize).pow(3);
        Self {
            low: center.map(|v| v.floor() as i32 - reach),
            side,
            strength: vec![f32::NAN; size],
            hit: vec![false; size],
        }
    }

    fn at(&self, cell: [i32; 3]) -> usize {
        let [x, y, z] = std::array::from_fn(|i| cell[i] - self.low[i]);
        ((x * self.side + y) * self.side + z) as usize
    }

    fn cell(&self, index: usize) -> [i32; 3] {
        let (i, side) = (index as i32, self.side);
        let at = [i / (side * side), i / side % side, i % side];
        std::array::from_fn(|a| self.low[a] + at[a])
    }
}

/// `Explosion.explode`. `resistance` возвращает `None` для воздуха и
/// `Some(INFINITY)` для щита; каждую клетку спрашивают один раз.
pub fn affected(
    center: [f64; 3],
    power: f32,
    mut resistance: impl FnMut([i32; 3]) -> Option<f32>,
    mut random: impl FnMut() -> f32,
) -> Vec<[i32; 3]> {
    if !power.is_finite() || power <= 0.0 {
        return Vec::new();
    }
    // Луч в пустоте теряет 0.225 за шаг в 0.3 блока при силе до 1.3 мощности.
    let reach = (f64::from(power) * 1.3 / 0.225 * 0.3).ceil() + 2.0;
    let mut cells = Cells::around(center, reach.min(200.0) as i32);
    for dir in rays() {
        let mut pos = center;
        let mut strength = power * (0.7 + random() * 0.6);
        while strength > 0.0 {
            let block = pos.map(floor);
            if (0..3).any(|i| block[i] < cells.low[i] || block[i] >= cells.low[i] + cells.side) {
                break;
            }
            let at = cells.at(block);
            if cells.strength[at].is_nan() {
                cells.strength[at] = resistance(block).unwrap_or(AIR_CELL);
            }
            // Воздух без сопротивления тоже попадает в список: по нему
            // `ServerExplosion.createFire` ставит огонь.
            let r = cells.strength[at];
            if r >= 0.0 {
                strength -= (r + 0.3) * 0.3;
            }
            if strength > 0.0 {
                cells.hit[at] = true;
            }
            strength -= 0.225;
            for i in 0..3 {
                pos[i] += dir[i];
            }
        }
    }
    let hits = cells.hit.iter().enumerate().filter(|(_, hit)| **hit);
    hits.map(|(i, _)| cells.cell(i)).collect()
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
    fn floor_matches_the_library() {
        for v in [
            0.0, -0.0, 0.5, -0.5, 1.0, -1.0, 63.999, -64.001, 3.0e7, -3.0e7,
        ] {
            assert_eq!(floor(v), v.floor() as i32, "{v}");
        }
    }

    /// Прежний расчёт: множества вместо таблицы, направления на лету.
    fn affected_by_the_book(
        center: [f64; 3],
        power: f32,
        resistance: impl Fn([i32; 3]) -> Option<f32>,
        mut random: impl FnMut() -> f32,
    ) -> Vec<[i32; 3]> {
        let mut hit = std::collections::BTreeSet::new();
        for x in 0..16 {
            for y in 0..16 {
                for z in 0..16 {
                    if ![x, y, z].iter().any(|v| *v == 0 || *v == 15) {
                        continue;
                    }
                    let d = [x, y, z].map(|v| f64::from(v) / 15.0 * 2.0 - 1.0);
                    let len = d.iter().map(|v| v * v).sum::<f64>().sqrt();
                    let mut pos = center;
                    let mut strength = power * (0.7 + random() * 0.6);
                    while strength > 0.0 {
                        let block = pos.map(|v| v.floor() as i32);
                        if let Some(r) = resistance(block) {
                            strength -= (r + 0.3) * 0.3;
                        }
                        if strength > 0.0 {
                            hit.insert(block);
                        }
                        strength -= 0.225;
                        for i in 0..3 {
                            pos[i] += d[i] / len * 0.3;
                        }
                    }
                }
            }
        }
        hit.into_iter().collect()
    }

    #[test]
    fn table_gives_the_same_blocks_as_the_book() {
        let resistance = |p: [i32; 3]| match (p[0] * 7 + p[1] * 13 + p[2] * 29).rem_euclid(11) {
            0..=4 => None,
            5 => Some(f32::INFINITY),
            v => Some(v as f32 * 0.4 - 2.4),
        };
        for (i, power) in [0.5f32, 1.0, 3.0, 4.0, 6.0, 11.5].into_iter().enumerate() {
            let center = [i as f64 * 7.3 - 20.0, 0.06125 - i as f64, -3.0 * i as f64];
            let dice = || {
                let mut n = 7u32;
                move || {
                    n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    (n >> 16 & 1023) as f32 / 1024.0
                }
            };
            let mut found = affected(center, power, resistance, dice());
            found.sort_unstable();
            assert!(!found.is_empty());
            assert_eq!(
                found,
                affected_by_the_book(center, power, resistance, dice())
            );
        }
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
