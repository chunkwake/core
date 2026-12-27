//! Дракон Края и визер.

use super::*;

/// `Mob.serverAiStep`: селекторы → навигация → `MoveControl` → `LookControl`.
/// `WitherBoss.customServerAiStep`: полёт на высоте ~5 над целью и черепа
/// раз в 40 тиков (раз в 20 во второй половине здоровья).
/// Период стрельбы визера: 40 тиков, 20 во второй половине здоровья.
pub(super) fn wither_period(health: f32, max: f32) -> u32 {
    if health * 2.0 <= max { 20 } else { 40 }
}

/// `EnderDragon.customServerAiStep`: полёт по кругу вокруг портала
/// (`[0.5, 80, 0.5]`, радиус 24) с рывками к ближайшему игроку.
// `EnderDragonPhase` (подмножество, используемое сервером).
pub const DRAGON_HOLDING: u8 = 0;

pub(super) const DRAGON_STRAFE: u8 = 1;

pub(super) const DRAGON_LANDING_APPROACH: u8 = 2;

pub(super) const DRAGON_LANDING: u8 = 3;

pub(super) const DRAGON_TAKEOFF: u8 = 4;

pub(super) const DRAGON_SITTING_FLAMING: u8 = 5;

pub(super) const DRAGON_SITTING_SCANNING: u8 = 6;

pub(super) const DRAGON_SITTING_ATTACKING: u8 = 7;

pub const DRAGON_DYING: u8 = 9;

/// `EnderDragonPhase.HOVERING`: стартовая фаза и состояние дракона без боя
/// (`EnderDragonPhaseManager` в конструкторе): висит на месте.
pub const DRAGON_HOVERING: u8 = 10;

pub(super) fn dragon_begin(m: &mut Mob, phase: u8, target: Option<[f64; 3]>) {
    m.dragon_phase = phase;
    m.dragon_phase_time = 0;
    m.dragon_target = target;
}

/// Точка выстрела у пасти: голова в 6.5 блоках по курсу, шар на блок ближе.
pub fn dragon_mouth(pos: [f64; 3], yaw: f32) -> [f64; 3] {
    let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
    [pos[0] - sin * 5.5, pos[1] + 2.5, pos[2] + cos * 5.5]
}

/// Горизонтальный угол (градусы) между курсом и целью.
pub(super) fn strafe_angle(pos: [f64; 3], yaw: f32, target: [f64; 3]) -> f64 {
    let (dx, dz) = (target[0] - pos[0], target[2] - pos[2]);
    let len = (dx * dx + dz * dz).sqrt().max(1e-9);
    let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
    ((-sin * dx + cos * dz) / len)
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
}

/// `EnderDragon.customServerAiStep`: фазы holding/strafe/charge/landing и
/// дыхание только в `SITTING_FLAMING` (`DragonSittingFlamingPhase`).
pub(super) fn dragon_ai_step(m: &mut Mob, s: &mut Senses) {
    m.no_gravity = true;
    // `EnderDragon` пролетает сквозь блоки (и ломает их, `checkWalls`).
    m.no_physics = true;
    if m.dragon_cooldown > 0 {
        m.dragon_cooldown -= 1;
    }
    m.dragon_phase_time += 1;
    const CENTER: [f64; 3] = [0.5, 80.0, 0.5];
    const LAND: [f64; 3] = [0.5, 70.0, 0.5];
    const RADIUS: f64 = 24.0;

    let target = m
        .target
        .and_then(|t| s.players.iter().find(|p| p.uuid == t).copied())
        .or_else(|| {
            s.players
                .iter()
                .copied()
                .filter(|p| dist2(p.pos, m.pos) <= 150.0 * 150.0)
                .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
        });
    if let Some(p) = target {
        m.target = Some(p.uuid);
    }

    let mut goal: Option<[f64; 3]> = None;
    let mut speed = 0.3f64;
    match m.dragon_phase {
        DRAGON_HOLDING => {
            // `DragonHoldingPatternPhase.doServerTick`: новая цель, когда
            // долетели (100), ушли слишком далеко (22500) или цели нет.
            let arrived = m
                .dragon_target
                .is_none_or(|t| !(100.0..=22500.0).contains(&dist2(t, m.pos)));
            if arrived {
                // `findNewTarget`: посадка с шансом `1/(кристаллы + 3)`.
                let crystals = m.dragon_crystals.max(0);
                if ((s.rand)() * f64::from(crystals + 3)) as i32 == 0 {
                    dragon_begin(m, DRAGON_LANDING_APPROACH, Some(LAND));
                    return dragon_ai_step(m, s);
                }
                if let Some(p) = target {
                    // `podium.distToCenterSqr(player) / 512`, затем атака с
                    // шансом `1/(i + 2)` или `1/(кристаллы + 2)`.
                    let i = (dist2(CENTER, p.pos) / 512.0) as i32;
                    if ((s.rand)() * f64::from(i + 2)) as i32 == 0
                        || ((s.rand)() * f64::from(crystals + 2)) as i32 == 0
                    {
                        dragon_begin(m, DRAGON_STRAFE, Some(p.pos));
                        return dragon_ai_step(m, s);
                    }
                }
                // Соседний узел кольца; раз в 8 — разворот и +6 узлов.
                if ((s.rand)() * 8.0) as i32 == 0 {
                    m.dragon_clockwise = !m.dragon_clockwise;
                    m.dragon_node += 6;
                }
                m.dragon_node += if m.dragon_clockwise { 1 } else { -1 };
                m.dragon_node = m.dragon_node.rem_euclid(12);
                m.dragon_cycle = m.dragon_cycle.wrapping_add(1);
                let angle = f64::from(m.dragon_node) * std::f64::consts::TAU / 12.0;
                m.dragon_target = Some([
                    CENTER[0] + angle.cos() * RADIUS,
                    CENTER[1],
                    CENTER[2] + angle.sin() * RADIUS,
                ]);
            }
            goal = m.dragon_target;
        }
        DRAGON_STRAFE => {
            if let Some(p) = target {
                m.dragon_target = Some(p.pos);
                goal = Some([p.pos[0], p.pos[1] + 5.0, p.pos[2]]);
                speed = 0.4;
            }
            // `DragonStrafePlayerPhase.doServerTick`: 5 тиков на виду в 64
            // блоках и угол меньше 10° — выстрел и обратно в `HOLDING`.
            let shot = target.filter(|p| {
                let mouth = dragon_mouth(m.pos, m.yaw);
                if dist2(p.pos, m.pos) >= 4096.0 || !(s.sight)(mouth, p.eye()) {
                    m.dragon_charge = m.dragon_charge.saturating_sub(1);
                    return false;
                }
                m.dragon_charge = m.dragon_charge.saturating_add(1);
                m.dragon_charge >= 5 && strafe_angle(m.pos, m.yaw, p.pos) < 10.0
            });
            if let Some(p) = shot {
                m.out.push(Out::DragonFireball { target: p.uuid });
                m.dragon_charge = 0;
                dragon_begin(m, DRAGON_HOLDING, None);
            } else if m.dragon_phase_time >= 80 {
                dragon_begin(m, DRAGON_HOLDING, None);
            }
        }
        DRAGON_LANDING_APPROACH => {
            goal = Some([LAND[0], LAND[1] + 4.0, LAND[2]]);
            speed = 0.35;
            if m.dragon_phase_time >= 100 {
                dragon_begin(m, DRAGON_LANDING, Some(LAND));
            }
        }
        DRAGON_LANDING => {
            goal = m.dragon_target;
            speed = 0.35;
            let close = m.dragon_target.is_some_and(|g| dist2(g, m.pos) < 4.0);
            if close || m.dragon_phase_time > 100 {
                m.dragon_flame_count = 0;
                dragon_begin(m, DRAGON_SITTING_SCANNING, None);
            }
        }
        DRAGON_SITTING_SCANNING => {
            if m.dragon_phase_time >= 100 {
                let near = s.players.iter().any(|p| {
                    dist2(p.pos, m.pos) <= 20.0 * 20.0 && (p.pos[1] - m.pos[1]).abs() <= 10.0
                });
                if near {
                    dragon_begin(m, DRAGON_SITTING_ATTACKING, None);
                } else {
                    dragon_begin(m, DRAGON_TAKEOFF, None);
                }
            }
        }
        DRAGON_SITTING_ATTACKING => {
            if m.dragon_phase_time >= 40 {
                dragon_begin(m, DRAGON_SITTING_FLAMING, None);
            }
        }
        DRAGON_SITTING_FLAMING => {
            if m.dragon_phase_time == 10 {
                let at = target.map_or_else(
                    || {
                        let angle = f64::from(m.yaw + 90.0).to_radians();
                        [
                            m.pos[0] + angle.cos() * 2.5,
                            m.pos[1],
                            m.pos[2] + angle.sin() * 2.5,
                        ]
                    },
                    |p| {
                        let dx = p.pos[0] - m.pos[0];
                        let dz = p.pos[2] - m.pos[2];
                        let len = (dx * dx + dz * dz).sqrt().max(1e-4);
                        [
                            m.pos[0] + dx / len * 2.5,
                            m.pos[1],
                            m.pos[2] + dz / len * 2.5,
                        ]
                    },
                );
                m.out.push(Out::DragonBreathAt(at));
            }
            if m.dragon_phase_time >= 200 {
                m.dragon_flame_count += 1;
                if m.dragon_flame_count >= 4 {
                    dragon_begin(m, DRAGON_TAKEOFF, None);
                } else {
                    dragon_begin(m, DRAGON_SITTING_SCANNING, None);
                }
            }
        }
        DRAGON_TAKEOFF => {
            goal = Some([CENTER[0], 90.0, CENTER[2]]);
            speed = 0.4;
            if m.dragon_phase_time >= 60 || m.pos[1] > 85.0 {
                dragon_begin(m, DRAGON_HOLDING, None);
            }
        }
        // `DragonHoverPhase`: дракон без боя висит на месте.
        DRAGON_HOVERING => {
            goal = None;
        }
        // `DragonDeathPhase`: летит к высоте подиума (0, 0), пока не погибнет.
        DRAGON_DYING => {
            goal = m.dragon_target;
        }
        _ => dragon_begin(m, DRAGON_HOLDING, None),
    }

    if let Some(goal) = goal {
        let dx = goal[0] - m.pos[0];
        let dy = goal[1] - m.pos[1];
        let dz = goal[2] - m.pos[2];
        let horizontal = (dx * dx + dz * dz).sqrt();
        m.yaw = (path::atan2(dz, dx) * 57.295_776) as f32 - 90.0;
        m.head_yaw = m.yaw;
        m.pitch = -(path::atan2(dy, horizontal.max(1e-4)) * 57.295_776) as f32;
        if horizontal > 1.0 {
            // `inWall`: сквозь несокрушимое дракон идёт медленнее.
            let speed = if m.dragon_in_wall { speed * 0.8 } else { speed };
            m.vel[0] = dx / horizontal * speed;
            m.vel[2] = dz / horizontal * speed;
        } else {
            m.vel[0] = 0.0;
            m.vel[2] = 0.0;
        }
        m.vel[1] = (dy * 0.1).clamp(-0.3, 0.3);
    } else {
        m.vel = [0.0; 3];
    }
    m.zza = 0.0;
    m.xxa = 0.0;
}

/// `DragonDeathPhase.doServerTick`: цель — верх блоков на подиуме `(0, 0)`;
/// в 10..150 блоках от неё дракон держит 1 HP, иначе погибает.
pub(super) fn dragon_death_tick(m: &mut Mob, w: &World) {
    let target = match m.dragon_target {
        Some(t) => t,
        None => {
            // `getHeightmapPos(MOTION_BLOCKING, podium)`: первый воздух над
            // верхним блоком колонны.
            let mut y = 319;
            while y > w.min_y && (w.shape)([0, y, 0]).is_empty() {
                y -= 1;
            }
            let t = [0.5, f64::from(y + 1), 0.5];
            m.dragon_target = Some(t);
            t
        }
    };
    if (100.0..=22500.0).contains(&dist2(target, m.pos)) {
        m.health = 1.0;
    } else {
        m.health = 0.0;
        m.death_time = 1;
    }
}
