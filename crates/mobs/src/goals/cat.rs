//! Кошка: кровать, сундук, хозяин.

use super::*;

/// `MoveToTargetPosGoal` для кошки: блок считается достигнутым в пределах
/// одной клетки от его центра.
pub(super) fn cat_move_to_block(m: &mut Mob, c: &mut Ctx, target: [i32; 3], speed: f64) -> bool {
    let center = [
        f64::from(target[0]) + 0.5,
        f64::from(target[1]),
        f64::from(target[2]) + 0.5,
    ];
    let reached = dist2(m.pos, center) <= 1.5;
    if !reached {
        move_to(m, c, center, 0, speed);
    } else {
        m.nav.stop();
    }
    reached
}

/// `CatRelaxOnOwnerGoal.tick`: идти к кровати/блоку владельца; в 2.5
/// (квадрат расстояния) 16 тиков лежать, до этого — relaxed и смотреть на
/// владельца; вдали снова встать.
pub(super) fn cat_relax_tick(m: &mut Mob, c: &mut Ctx) {
    let Some(target) = m.cat_relax_target else {
        return;
    };
    let goal = [
        f64::from(target[0]) + 0.5,
        f64::from(target[1]),
        f64::from(target[2]) + 0.5,
    ];
    move_to(m, c, goal, 0, 1.1);
    let Some(owner) = m.cat_relax_owner_pos else {
        return;
    };
    if dist2(m.pos, owner) < 2.5 {
        m.cat_relax_ticks += 1;
        if m.cat_relax_ticks > 16 {
            m.cat_lying = true;
            m.cat_relaxed = false;
        } else {
            m.look_ctl
                .set([owner[0], owner[1] + 1.6, owner[2]], 45.0, 45.0);
            m.cat_relaxed = true;
        }
    } else {
        m.cat_lying = false;
    }
}

/// `CatSitOnBlockGoal.tick`: дойти до блока и сесть на него.
pub(super) fn cat_sit_tick(m: &mut Mob, c: &mut Ctx) {
    let Some(target) = m.cat_sit_target else {
        return;
    };
    m.sitting = false;
    if cat_move_to_block(m, c, target, 0.8) {
        m.sitting = true;
        m.cat_sit_target = None;
        m.cat_sit_next = m.tick_count.saturating_add(120);
    }
}

/// `CatLieOnBlockGoal.tick`: дойти до блока и лечь; в пути не лежать.
pub(super) fn cat_lie_tick(m: &mut Mob, c: &mut Ctx) {
    let Some(target) = m.cat_lie_target else {
        return;
    };
    m.sitting = false;
    m.cat_lying = cat_move_to_block(m, c, target, 1.1);
}
