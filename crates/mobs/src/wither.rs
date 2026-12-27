//! Визер (`WitherBoss`): тяга к цели, боковые головы и фаза появления.
//!
//! Средней головой правят обычные цели моба (`RangedAttackGoal`), боковые
//! выбирают добычу сами и от скуки плюются синими черепами.

use super::*;

/// Что помнят головы визера.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WitherHeads {
    /// `DATA_TARGET_A..C`: средняя, правая и левая.
    pub targets: [Option<u128>; 3],
    /// `nextHeadUpdate` боковых голов.
    next: [u32; 2],
    /// `idleHeadUpdates`: сколько проверок подряд голова скучает.
    idle: [i32; 2],
}

/// `BossEvent`: после этого числа пустых проверок летит синий череп.
const BORED: i32 = 15;

#[chunkwake_units::own_unit]
impl Mob {
    /// `WitherBoss.isPowered`.
    pub fn wither_powered(&self) -> bool {
        self.health <= self.max_health() / 2.0
    }

    /// Начало каждой из голов (`getHeadX/Y/Z`).
    pub fn wither_head(&self, head: usize) -> [f64; 3] {
        let [x, y, z] = self.pos;
        let scale = self.scale();
        if head == 0 {
            return [x, y + 3.0 * scale, z];
        }
        let turn = f64::from((self.yaw + 180.0 * (head as f32 - 1.0)).to_radians());
        let (sin, cos) = (
            f64::from(chunkwake_worldgen::carver::sin(turn)),
            f64::from(chunkwake_worldgen::carver::cos(turn)),
        );
        [
            x + cos * 1.3 * scale,
            y + f64::from(2.2f32) * scale,
            z + sin * 1.3 * scale,
        ]
    }
}

/// `WitherBoss.hurtServer`: удар злит головы и через секунду ломает блоки.
pub(super) fn wither_hurt(m: &mut Mob) {
    if m.wither_break <= 0 {
        m.wither_break = 20;
    }
    for idle in &mut m.wither_heads.get_or_insert_default().idle {
        *idle += 3;
    }
}

/// Добыча визера: всё живое, кроме `#wither_friends`.
pub fn wither_target(species: Species) -> bool {
    !species.is_undead() && species != Species::EndCrystal
}

/// `WitherBoss.aiStep` до ИИ: визер держится над целью и тянется к ней.
pub(super) fn wither_pull(m: &mut Mob, s: &Senses) {
    m.vel[1] *= 0.6;
    let target = m.wither_heads.as_ref().and_then(|h| h.targets[0]);
    if let Some(p) = target.and_then(|t| find(s, t)) {
        let low = m.pos[1] < p.pos[1] || !m.wither_powered() && m.pos[1] < p.pos[1] + 5.0;
        if low {
            let up = m.vel[1].max(0.0);
            m.vel[1] = up + 0.3 - up * f64::from(0.6f32);
        }
        let (dx, dz) = (p.pos[0] - m.pos[0], p.pos[2] - m.pos[2]);
        let far = dx * dx + dz * dz;
        if far > 9.0 {
            let len = far.sqrt();
            m.vel[0] += dx / len * 0.3 - m.vel[0] * 0.6;
            m.vel[2] += dz / len * 0.3 - m.vel[2] * 0.6;
        }
    }
    if m.vel[0] * m.vel[0] + m.vel[2] * m.vel[2] > 0.05 {
        m.yaw = (path::atan2(m.vel[2], m.vel[0]) * 57.295_776) as f32 - 90.0;
    }
}

/// `WitherBoss.customServerAiStep` (взрыв и ломка блоков — у сервера).
pub(super) fn wither_step(m: &mut Mob, s: &mut Senses) {
    if m.wither_invul > 0 {
        m.wither_invul -= 1;
        m.wither_burst = m.wither_invul == 0;
        if m.tick_count.is_multiple_of(10) {
            m.health = (m.health + 10.0).min(m.max_health());
        }
        return;
    }
    let mut heads = m.wither_heads.take().unwrap_or_default();
    for i in 0..2 {
        if m.tick_count >= heads.next[i] {
            side_head(m, &mut heads, i, s);
        }
    }
    heads.targets[0] = m.target;
    m.wither_heads = Some(heads);
    if m.tick_count.is_multiple_of(20) {
        m.health = (m.health + 1.0).min(m.max_health());
    }
}

fn find(s: &Senses, uuid: u128) -> Option<Prey> {
    s.prey.iter().find(|p| p.uuid == uuid).copied()
}

fn side_head(m: &mut Mob, heads: &mut WitherHeads, i: usize, s: &mut Senses) {
    let mut roll = |n: u32| ((s.rand)() * f64::from(n)) as u32;
    heads.next[i] = m.tick_count + 10 + roll(10);
    if s.difficulty >= 2 {
        let idle = heads.idle[i];
        heads.idle[i] += 1;
        if idle > BORED {
            let spread = |v: f64, by: f64, r: f64| v - by + r * 2.0 * by;
            let to = [
                spread(m.pos[0], 10.0, (s.rand)()),
                spread(m.pos[1], 5.0, (s.rand)()),
                spread(m.pos[2], 10.0, (s.rand)()),
            ];
            m.out.push(Out::WitherSpit {
                head: i as u8 + 1,
                to,
            });
            heads.idle[i] = 0;
        }
    }
    let eye = m.eye();
    if let Some(t) = heads.targets[i + 1] {
        let seen = find(s, t).filter(|p| dist2(p.pos, m.pos) <= 900.0 && (s.sight)(eye, p.eye()));
        if seen.is_some() {
            m.out.push(Out::ShootSkull {
                head: i as u8 + 1,
                target: t,
            });
            heads.next[i] = m.tick_count + 40 + ((s.rand)() * 20.0) as u32;
            heads.idle[i] = 0;
        } else {
            heads.targets[i + 1] = None;
        }
        return;
    }
    // Рамка визера, раздутая на 20/8/20, и не дальше 20 блоков.
    let (w, h) = m.size();
    let (ww, hh) = (20.0 + (w + PLAYER_SIZE.0) / 2.0, 8.0);
    let near: Vec<u128> = s
        .prey
        .iter()
        .filter(|p| {
            (p.pos[0] - m.pos[0]).abs() < ww
                && (p.pos[2] - m.pos[2]).abs() < ww
                && p.pos[1] + PLAYER_SIZE.1 > m.pos[1] - hh
                && p.pos[1] < m.pos[1] + h + hh
                && dist2(p.pos, m.pos) <= 400.0
                && (s.sight)(eye, p.eye())
        })
        .map(|p| p.uuid)
        .collect();
    if !near.is_empty() {
        let pick = ((s.rand)() * near.len() as f64) as usize;
        heads.targets[i + 1] = Some(near[pick.min(near.len() - 1)]);
    }
}
