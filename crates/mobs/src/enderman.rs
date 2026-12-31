//! `Enderman`: взгляд игрока, погоня и телепорты.

use super::*;

/// `Enderman.SPEED_MODIFIER_ATTACKING`: прибавка к скорости, пока есть цель.
const ATTACK_SPEED: f64 = 0.15f32 as f64;

/// Мир глазами `LivingEntity.randomTeleport`.
pub struct TeleportWorld<'a> {
    pub min_y: i32,
    /// `#entities_can_teleport_to`; `None` — чанк не загружен.
    pub ground: &'a dyn Fn([i32; 3]) -> Option<bool>,
    /// `#enderman_does_not_teleport_to`.
    pub forbidden: &'a dyn Fn([i32; 3]) -> bool,
    pub liquid: &'a dyn Fn([i32; 3]) -> bool,
    /// Вода в самом блоке опоры (`canRandomlyTeleportTo`).
    pub wet: &'a dyn Fn([i32; 3]) -> bool,
    pub boxes: Shape<'a>,
}

/// Коробки столкновения клетки.
type Shape<'a> = &'a dyn Fn([i32; 3]) -> &'a [[f64; 6]];

#[chunkwake_units::own_unit]
impl Mob {
    /// Прибавка к скорости от `setTarget`.
    pub(super) fn attack_rush(&self) -> f64 {
        if self.species == Species::Enderman && self.target.is_some() {
            ATTACK_SPEED
        } else {
            0.0
        }
    }

    /// Заказать телепорт на начало следующего тика: до него плагины отвечают
    /// на `EndermanEscapeEvent`.
    pub fn enderman_flee(&mut self, attempts: u8, reason: &'static str) {
        if !self.passenger {
            self.enderman_teleport = true;
            self.enderman_teleport_attempts = attempts;
            self.enderman_escape = reason;
            self.enderman_toward = None;
        }
    }

    /// Место для `teleport` или `teleportTowards`; `roll` — 0..1.
    pub fn enderman_goal(&self, roll: &mut dyn FnMut() -> f64) -> [f64; 3] {
        let p = self.pos;
        let (near, int) = (
            |v: f64, span: f64, r: f64| v + (r - 0.5) * span,
            |n: f64, r: f64| (r * n).floor(),
        );
        let (rx, ry, rz) = (roll(), roll(), roll());
        match self.enderman_toward {
            // Рывок на 16 блоков к цели с разбросом.
            Some(d) => [
                near(p[0], 8.0, rx) - d[0] * 16.0,
                p[1] + int(16.0, ry) - 8.0 - d[1] * 16.0,
                near(p[2], 8.0, rz) - d[2] * 16.0,
            ],
            None => [
                near(p[0], 64.0, rx),
                p[1] + int(64.0, ry) - 32.0,
                near(p[2], 64.0, rz),
            ],
        }
    }

    /// `randomTeleport`: спуск до опоры и проверка места. Дробная часть высоты
    /// остаётся, поэтому моб появляется чуть над землёй.
    pub fn landing_spot(&self, to: [f64; 3], w: &TeleportWorld) -> Option<[f64; 3]> {
        let [x, mut y, z] = to;
        let mut below = to.map(|v| v.floor() as i32);
        loop {
            if below[1] <= w.min_y {
                return None;
            }
            below[1] -= 1;
            if (w.ground)(below)? {
                break;
            }
            y -= 1.0;
        }
        let (width, height) = self.size();
        let half = width / 2.0;
        let lo = [x - half, y, z - half];
        let hi = [x + half, y + height, z + half];
        let cells = |i: usize| lo[i].floor() as i32..=(hi[i] - 1.0e-7).floor() as i32;
        let hits = |q: [i32; 3]| {
            (w.boxes)(q).iter().any(|b| {
                (0..3).all(|i| {
                    let c = f64::from(q[i]);
                    c + b[i] < hi[i] && c + b[i + 3] > lo[i]
                })
            })
        };
        let bad = |q| (w.liquid)(q) || (w.forbidden)(q) || hits(q);
        let blocked = (w.forbidden)(below)
            || (w.wet)(below)
            || cells(0).any(|cx| cells(1).any(|cy| cells(2).any(|cz| bad([cx, cy, cz]))));
        (!blocked).then_some([x, y, z])
    }

    /// Смотрит ли игрок в глаза (`isLookingAtMe` с допуском 0.025, без
    /// проверки стен). `eye` и `look` — глаз и направление взгляда игрока.
    pub fn meets_gaze(&self, eye: [f64; 3], look: [f64; 3]) -> bool {
        let at = self.eye();
        let to: [f64; 3] = std::array::from_fn(|i| at[i] - eye[i]);
        let dist = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
        let dot = (look[0] * to[0] + look[1] * to[1] + look[2] * to[2]) / dist;
        dist > 1.0e-6 && dot > 1.0 - 0.025 / dist
    }
}

/// `BlockUtil.clampedPackDifferenceInPosition(from, to, 127, 127, 127)`.
pub fn pack_difference(from: [i32; 3], to: [i32; 3]) -> i32 {
    (0..3).fold(0, |packed, i| {
        (packed << 8) | (((to[i] - from[i]).clamp(-127, 127) + 127) & 0xFF)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor_at_64(m: &Mob, to: [f64; 3], odd: Option<[i32; 3]>) -> Option<[f64; 3]> {
        m.landing_spot(
            to,
            &TeleportWorld {
                min_y: -64,
                ground: &|q| Some(q[1] < 64),
                forbidden: &|_| false,
                liquid: &|q| odd == Some(q),
                wet: &|q| odd == Some(q),
                boxes: &|q| if q[1] < 64 { FULL } else { &[] },
            },
        )
    }

    #[test]
    fn landing_goes_down_to_the_ground_and_avoids_water() {
        let m = Mob::new(Species::Enderman, [0.5, 64.0, 0.5], 1);
        assert_eq!(
            floor_at_64(&m, [10.5, 70.25, 3.5], None),
            Some([10.5, 64.25, 3.5])
        );
        assert_eq!(floor_at_64(&m, [10.5, 70.0, 3.5], Some([10, 65, 3])), None);
        assert_eq!(floor_at_64(&m, [10.5, 70.0, 3.5], Some([10, 63, 3])), None);
        // Из толщи камня вверх не выбирается.
        assert_eq!(floor_at_64(&m, [10.5, 50.0, 3.5], None), None);
        // Чанк не загружен.
        let mut far = TeleportWorld {
            min_y: -64,
            ground: &|_| None,
            forbidden: &|_| false,
            liquid: &|_| false,
            wet: &|_| false,
            boxes: &|_| &[],
        };
        assert_eq!(m.landing_spot([0.5, 70.0, 0.5], &far), None);
        // Пустота.
        far.ground = &|_| Some(false);
        assert_eq!(m.landing_spot([0.5, 70.0, 0.5], &far), None);
    }

    #[test]
    fn a_far_target_pulls_sixteen_blocks() {
        let mut m = Mob::new(Species::Enderman, [100.0, 64.0, 0.0], 1);
        m.enderman_toward = Some([1.0, 0.0, 0.0]);
        assert_eq!(m.enderman_goal(&mut || 0.5), [84.0, 64.0, 0.0]);
        m.enderman_toward = None;
        assert_eq!(m.enderman_goal(&mut || 0.0), [68.0, 32.0, -32.0]);
    }

    #[test]
    fn gaze_must_hit_the_eyes() {
        let m = Mob::new(Species::Enderman, [0.0, 64.0, 10.0], 1);
        let eye = [0.0, 64.0 + 2.55, 0.0];
        assert!(m.meets_gaze(eye, [0.0, 0.0, 1.0]));
        let a = 0.1f64;
        assert!(!m.meets_gaze(eye, [a.sin(), 0.0, a.cos()]));
    }

    #[test]
    fn a_target_speeds_the_enderman_up() {
        let mut m = Mob::new(Species::Enderman, [0.0; 3], 1);
        let calm = m.speed();
        m.target = Some(7);
        assert!((m.speed() - calm - 0.15).abs() < 1.0e-6);
    }

    #[test]
    fn teleport_offset_is_packed_like_vanilla() {
        assert_eq!(pack_difference([0; 3], [0; 3]), 0x7F7F7F);
        assert_eq!(pack_difference([0; 3], [1, -2, 300]), 0x807DFE);
    }
}
