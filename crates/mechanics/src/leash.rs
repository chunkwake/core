//! Поводок (`Leashable.LeashData`): к кому привязана сущность и NBT.
//!
//! В `leash` лежит либо `UUID` держателя-сущности (игрок/моб/лодка), либо
//! `X/Y/Z` блока забора (`LeashFenceKnotEntity`, узел на заборе).

use chunkwake_world::nbt::{Compound, Tag};
use uuid::Uuid;

/// `Leashable.LEASH_TOO_FAR_DIST`: дальше — поводок рвётся.
pub const TOO_FAR: f64 = 12.0;
/// `Leashable.LEASH_ELASTIC_DIST`: с этой дистанции тянет.
pub const ELASTIC: f64 = 6.0;
/// Сколько тиков держать привязь к пропавшему держателю
/// (`Leashable.restoreLeashFromSave`: после 100 — предмет в дроп).
pub const LOST_TICKS: u32 = 100;
/// `Leashable.AXIS_SPECIFIC_ELASTICITY`.
const ELASTICITY: [f64; 3] = [0.8, 0.2, 0.8];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeashHolder {
    /// Держатель — сущность (игрок, моб или лодка) по UUID.
    Entity(Uuid),
    /// Узел на заборе (`LeashFenceKnotEntity`).
    Knot([i32; 3]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leash {
    pub holder: LeashHolder,
    /// Тики без держателя; после [`LOST_TICKS`] поводок падает.
    pub lost: u32,
    /// `LeashData.angularMomentum`: как быстро поводок крутит сущность.
    pub spin: f64,
}

#[chunkwake_units::own_unit]
impl Leash {
    pub fn to(holder: LeashHolder) -> Self {
        Self {
            holder,
            lost: 0,
            spin: 0.0,
        }
    }
}

/// `leash`: `{UUID:[4 int]}` для сущности или `{X,Y,Z}` для узла.
pub fn to_nbt(leash: &Leash) -> Tag {
    let mut c = Compound::new();
    match leash.holder {
        LeashHolder::Entity(uuid) => {
            let u = uuid.as_u128();
            c.insert(
                "UUID".into(),
                Tag::IntArray(
                    (0..4)
                        .rev()
                        .map(|i| (u >> (32 * i)) as u32 as i32)
                        .collect(),
                ),
            );
        }
        LeashHolder::Knot([x, y, z]) => {
            c.insert("X".into(), Tag::Int(x));
            c.insert("Y".into(), Tag::Int(y));
            c.insert("Z".into(), Tag::Int(z));
        }
    }
    Tag::Compound(c)
}

pub fn from_nbt(c: &Compound) -> Option<Leash> {
    if let Some(Tag::IntArray(u)) = c.get("UUID")
        && u.len() == 4
    {
        let u = u.iter().fold(0u128, |acc, &w| acc << 32 | w as u32 as u128);
        return Some(Leash::to(LeashHolder::Entity(Uuid::from_u128(u))));
    }
    let x = c.get("X").and_then(Tag::as_i64)?;
    let y = c.get("Y").and_then(Tag::as_i64)?;
    let z = c.get("Z").and_then(Tag::as_i64)?;
    Some(Leash::to(LeashHolder::Knot([x as i32, y as i32, z as i32])))
}

/// Центр коробки сущности по её ногам и высоте (`leashDistanceTo`).
pub fn center(pos: [f64; 3], height: f64) -> [f64; 3] {
    [pos[0], pos[1] + height / 2.0, pos[2]]
}

/// Конец поводка: сущность или её держатель.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct End {
    pub pos: [f64; 3],
    pub yaw: f32,
    pub width: f64,
    pub height: f64,
    /// `Entity.getKnownMovement`.
    pub motion: [f64; 3],
    /// `supportQuadLeash` привязанного, `supportQuadLeashAsHolder` держателя.
    pub quad: bool,
}

#[chunkwake_units::own_unit]
impl End {
    pub fn center(&self) -> [f64; 3] {
        center(self.pos, self.height)
    }

    /// Точка крепления (доли размеров) со сдвигом от ног, повёрнутая с телом.
    fn lever(&self, at: [f64; 3]) -> [f64; 3] {
        let (sin, cos) = f64::from(self.yaw.to_radians()).sin_cos();
        let (x, z) = (at[0] * self.width, at[2] * self.width);
        [x * cos - z * sin, at[1] * self.height, z * cos + x * sin]
    }
}

/// `Leashable.checkElasticInteractions`: толчок и добавка к вращению. Между
/// двумя «четвёрными» поводок держит за углы, иначе — за перед и середину.
pub fn spring(entity: &End, holder: &End, elastic: f64) -> Option<([f64; 3], f64)> {
    const CORNERS: [[f64; 3]; 4] = [
        [-0.5, 0.5, 0.5],
        [-0.5, 0.5, -0.5],
        [0.5, 0.5, -0.5],
        [0.5, 0.5, 0.5],
    ];
    let quad = entity.quad && holder.quad;
    let points: &[_] = if quad {
        &CORNERS.map(|c| (c, c))
    } else {
        &[([0.0, 0.5, 0.5], [0.0, 0.5, 0.0])]
    };
    let mut force = [0.0; 3];
    let mut torque = 0.0;
    let mut taut = false;
    for &(mine, theirs) in points {
        let lever = entity.lever(mine);
        let pivot = holder.lever(theirs);
        let d: [f64; 3] =
            std::array::from_fn(|i| holder.pos[i] + pivot[i] - entity.pos[i] - lever[i]);
        let far = d.iter().map(|v| v * v).sum::<f64>().sqrt();
        if far < elastic {
            continue;
        }
        taut = true;
        let stretch = if far < f64::from(1.0e-5f32) {
            0.0
        } else {
            (far - elastic) / far
        };
        let pull = d.map(|v| v * stretch);
        torque += lever[2] * pull[0] - lever[0] * pull[2];
        // Уже летит к держателю — тянет слабее.
        let along: f64 = (0..3).map(|i| entity.motion[i] * pull[i]).sum();
        let soft = if along >= 0.0 { f64::from(0.3f32) } else { 1.0 };
        for (f, p) in force.iter_mut().zip(pull) {
            *f += p * soft;
        }
    }
    taut.then(|| {
        let share = if quad { 0.25 } else { 1.0 };
        let push = std::array::from_fn(|i| {
            force[i] * share * ELASTICITY[i] + (holder.motion[i] - entity.motion[i]) * 0.11
        });
        (push, 10.0 * torque * share)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_leash_nbt_round_trips() {
        let uuid = Uuid::from_u128(0x1122_3344_5566_7788_99aa_bbcc_ddee_ff00);
        let tag = to_nbt(&Leash::to(LeashHolder::Entity(uuid)));
        let Tag::Compound(c) = tag else {
            panic!("не compound");
        };
        assert_eq!(from_nbt(&c), Some(Leash::to(LeashHolder::Entity(uuid))));
    }

    fn end(pos: [f64; 3], quad: bool) -> End {
        End {
            pos,
            yaw: 0.0,
            width: 1.0,
            height: 1.0,
            motion: [0.0; 3],
            quad,
        }
    }

    #[test]
    fn spring_pulls_only_past_the_slack() {
        let holder = end([0.0, 0.0, 10.0], false);
        assert_eq!(spring(&end([0.0, 0.0, 4.0], false), &holder, 6.0), None);
        // Крепление впереди на полширины: до держателя 9.5, лишних 3.5.
        let (push, spin) = spring(&end([0.0; 3], false), &holder, 6.0).unwrap();
        assert!((push[2] - 3.5 * f64::from(0.3f32) * 0.8).abs() < 1e-9);
        assert_eq!((push[0], push[1], spin), (0.0, 0.0, 0.0));
        // Уносит прочь — тянет в полную силу, плюс гашение 0.11.
        let mut away = end([0.0; 3], false);
        away.motion[2] = -1.0;
        let (push, _) = spring(&away, &holder, 6.0).unwrap();
        assert!((push[2] - (3.5 * 0.8 + 0.11)).abs() < 1e-9);
    }

    #[test]
    fn quad_leash_holds_by_corners_and_turns_the_load() {
        let holder = end([0.0, 0.0, 10.0], true);
        let (push, spin) = spring(&end([0.0; 3], true), &holder, 6.0).unwrap();
        assert!((push[2] - 4.0 * f64::from(0.3f32) * 0.8).abs() < 1e-9);
        assert!(spin.abs() < 1e-9);
        // Повёрнутый боком груз крутит к держателю.
        let mut side = end([0.0; 3], true);
        side.yaw = 45.0;
        assert!(spring(&side, &holder, 6.0).unwrap().1.abs() > 0.1);
    }

    #[test]
    fn knot_leash_nbt_round_trips() {
        let leash = Leash::to(LeashHolder::Knot([10, 64, -3]));
        let Tag::Compound(c) = to_nbt(&leash) else {
            panic!("не compound");
        };
        assert_eq!(from_nbt(&c), Some(leash));
    }
}
