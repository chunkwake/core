//! Цели железного голема в деревне.

use super::*;

/// `Vec3.atBottomCenterOf`.
fn bottom(p: [i32; 3]) -> [f64; 3] {
    [
        f64::from(p[0]) + 0.5,
        f64::from(p[1]),
        f64::from(p[2]) + 0.5,
    ]
}

fn section(m: &Mob) -> [i32; 3] {
    m.pos.map(|v| (v.floor() as i32) >> 4)
}

/// `SectionPos.center`.
fn center(s: [i32; 3]) -> [i32; 3] {
    s.map(|v| v * 16 + 8)
}

/// `MoveBackToVillageGoal.canUse`.
pub(super) fn back_to_village(m: &Mob, c: &mut Ctx) -> Option<[f64; 3]> {
    let level = c.s.level;
    let at = section(m);
    // `ServerLevel.isVillage`: не дальше соседней секции.
    if level.sections_to_village(at) <= 1 || c.next_int(reduced(10)) != 0 {
        return None;
    }
    let next = level.section_closer_to_village(at, 2)?;
    pos_towards(
        m,
        c,
        10,
        7,
        bottom(center(next)),
        std::f64::consts::FRAC_PI_2,
    )
}

/// `GolemRandomStrollInVillageGoal.getPosition`.
pub(super) fn golem_stroll(m: &Mob, c: &mut Ctx) -> Option<[f64; 3]> {
    if c.next_float() < 0.3 {
        return land_pos(m, c, 10, 7);
    }
    let found = if c.next_float() < 0.7 {
        toward_villager(m, c).or_else(|| toward_point(m, c))
    } else {
        toward_point(m, c).or_else(|| toward_villager(m, c))
    };
    found.or_else(|| land_pos(m, c, 10, 7))
}

/// `getPositionTowardsVillagerWhoWantsGolem`.
fn toward_villager(m: &Mob, c: &mut Ctx) -> Option<[f64; 3]> {
    let (w, h) = m.size();
    let level = c.s.level;
    let wanting = || {
        level.villagers.iter().filter(|v| {
            v.wants_golem
                && (v.pos[0] - m.pos[0]).abs() < 32.0 + (w + VILLAGER_SIZE.0) / 2.0
                && (v.pos[2] - m.pos[2]).abs() < 32.0 + (w + VILLAGER_SIZE.0) / 2.0
                && v.pos[1] + VILLAGER_SIZE.1 > m.pos[1] - 32.0
                && v.pos[1] < m.pos[1] + h + 32.0
        })
    };
    let n = wanting().count();
    if n == 0 {
        return None;
    }
    let to = wanting().nth(c.next_int(n as i32) as usize)?.pos;
    land_towards(m, c, 10, 7, to)
}

/// `getPositionTowardsPoi`: случайная занятая точка случайной секции деревни.
fn toward_point(m: &Mob, c: &mut Ctx) -> Option<[f64; 3]> {
    let level = c.s.level;
    let sections: Vec<[i32; 3]> = crate::cube(section(m), 2)
        .filter(|&s| level.sections_to_village(s) == 0)
        .collect();
    if sections.is_empty() {
        return None;
    }
    let mid = center(sections[c.next_int(sections.len() as i32) as usize]);
    let near: Vec<[i32; 3]> = level
        .village_points
        .iter()
        .copied()
        .filter(|p| (0..3).map(|i| (p[i] - mid[i]).pow(2)).sum::<i32>() <= 64)
        .collect();
    if near.is_empty() {
        return None;
    }
    let p = near[c.next_int(near.len() as i32) as usize];
    land_towards(m, c, 10, 7, bottom(p))
}

const VILLAGER_SIZE: (f64, f64) = (0.6, 1.95);

/// `DefendVillageTargetGoal.canUse`: видимый житель, у которого видимый игрок
/// в той же коробке заслужил репутацию не выше -100.
pub(super) fn village_foe(m: &Mob, c: &Ctx) -> Option<u128> {
    let (w, h) = m.size();
    let near = |p: [f64; 3], size: (f64, f64)| {
        (p[0] - m.pos[0]).abs() < 10.0 + (w + size.0) / 2.0
            && (p[2] - m.pos[2]).abs() < 10.0 + (w + size.0) / 2.0
            && p[1] + size.1 > m.pos[1] - 8.0
            && p[1] < m.pos[1] + h + 8.0
    };
    let mut found = None;
    for v in c.s.level.villagers.iter().filter(|v| !v.foes.is_empty()) {
        let eye = [v.pos[0], v.pos[1] + crate::PLAYER_EYE, v.pos[2]];
        if !near(v.pos, VILLAGER_SIZE) || !(c.s.sight)(m.eye(), eye) {
            continue;
        }
        for p in c.s.players.iter().filter(|p| v.foes.contains(&p.uuid)) {
            if near(p.pos, crate::PLAYER_SIZE)
                && target_prey(m, c, p.uuid).is_some()
                && c.sees(m, p)
            {
                found = Some(p.uuid);
            }
        }
    }
    found
}

/// `OfferFlowerGoal.getGolemBoundingBox`: рамка голема шире на 6 и выше на 2
/// задевает того, кому цветок.
pub(super) fn gift_reaches(m: &Mob, p: &Prey) -> bool {
    let (w, h) = m.size();
    let side = (w + p.body.width) / 2.0 + 6.0;
    (p.pos[0] - m.pos[0]).abs() < side
        && (p.pos[2] - m.pos[2]).abs() < side
        && p.pos[1] < m.pos[1] + h + 2.0
        && p.pos[1] + p.body.height > m.pos[1] - 2.0
}

/// Ближайший из `#candidate_for_iron_golem_gift` в шести блоках на виду.
pub(super) fn gift_taker(m: &Mob, c: &Ctx) -> Option<u128> {
    c.s.crowd
        .iter()
        .filter(|p| match p.species {
            None => p.kind == PreyKind::Villager,
            Some(s) => s == Species::CopperGolem,
        })
        .filter(|p| dist2(p.pos, m.pos) <= 36.0 && gift_reaches(m, p) && c.sees(m, p))
        .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
        .map(|p| p.uuid)
}

/// `NeutralMob.isAngryAt` для игрока, которого можно бить.
pub(super) fn angry_at(m: &Mob, c: &Ctx, uuid: u128) -> bool {
    let all = c.s.level.universal_anger
        && m.anger_time > 0
        && m.angry_at.is_none()
        && c.s.difficulty != 0;
    all || m.angry_at == Some(uuid)
}
