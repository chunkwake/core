//! `aiStep` отдельных видов.

use super::*;

/// `Vex`: полёт к цели, удар раз в 20 тиков и срок жизни
/// (`setLimitedLife`, затем `discard` без лута).
/// `Pufferfish`: раздувание при игроке в раздутой на 2 рамке и контактный
/// урон/яд (`playerTouch`, `touch` для мобов не дублируем).
pub(super) fn pufferfish_tick(m: &mut Mob, s: &mut Senses) {
    if !m.alive() || m.no_ai && m.puff_state == 0 {
        return;
    }
    let (w, h) = m.size();
    let near = s.players.iter().any(|p| {
        (p.pos[0] - m.pos[0]).abs() <= w / 2.0 + 2.3
            && (p.pos[2] - m.pos[2]).abs() <= w / 2.0 + 2.3
            && p.pos[1] + 0.9 >= m.pos[1] - 2.0
            && p.pos[1] + 0.9 <= m.pos[1] + h + 2.0
    });
    if near {
        if m.inflate == 0 {
            m.inflate = 1;
        }
        m.deflate = 0;
    } else {
        m.inflate = 0;
    }
    if m.inflate > 0 {
        if m.puff_state == 0 {
            m.out.push(goals::Out::PufferSound { blow_up: true });
            m.puff_state = 1;
        } else if m.inflate > 40 && m.puff_state == 1 {
            m.out.push(goals::Out::PufferSound { blow_up: true });
            m.puff_state = 2;
        }
        m.inflate += 1;
    } else if m.puff_state != 0 {
        if m.deflate > 60 && m.puff_state == 2 {
            m.out.push(goals::Out::PufferSound { blow_up: false });
            m.puff_state = 1;
        } else if m.deflate > 100 && m.puff_state == 1 {
            m.out.push(goals::Out::PufferSound { blow_up: false });
            m.puff_state = 0;
        }
        m.deflate += 1;
    }
    if m.puff_state == 0 {
        return;
    }
    for p in s.players {
        let hit = (p.pos[0] - m.pos[0]).abs() <= w / 2.0 + 0.6
            && (p.pos[2] - m.pos[2]).abs() <= w / 2.0 + 0.6
            && p.pos[1] < m.pos[1] + h + 0.3
            && p.pos[1] + PLAYER_SIZE.1 > m.pos[1] - 0.3;
        if hit {
            m.out.push(goals::Out::PufferSting {
                target: p.uuid,
                damage: 1.0 + f32::from(m.puff_state),
                poison: 60 * i32::from(m.puff_state),
            });
        }
    }
}

/// `Dolphin`: плыть к предмету в воде, пока `ItemGoal` его не подберёт.
/// `Blaze.BlazeAttackGoal`: заряд 60 тиков, затем три залпа по одному
/// `SmallFireball` с шагом 6, после — 100 тиков покоя. Ближний бой
/// (`d² < 4`) ведёт `blaze_ai_step` без `MeleeAttackGoal`.
pub(super) fn blaze_attack_tick(m: &mut Mob, seen: bool, d2: f64) -> bool {
    m.blaze_time -= 1;
    if d2 < 4.0 {
        return false;
    }
    let follow = m.follow_range();
    if d2 < follow * follow && seen && m.blaze_time <= 0 {
        m.blaze_step = m.blaze_step.saturating_add(1);
        if m.blaze_step == 1 {
            m.blaze_time = 60;
            m.blaze_charged = true;
        } else if m.blaze_step <= 4 {
            m.blaze_time = 6;
        } else {
            m.blaze_time = 100;
            m.blaze_step = 0;
            m.blaze_charged = false;
        }
        return (2..=4).contains(&m.blaze_step);
    }
    false
}

pub(super) fn blaze_ai_step(m: &mut Mob, s: &Senses) {
    if !m.alive() {
        return;
    }
    let Some(target) = m.target else {
        m.blaze_time -= 1;
        m.blaze_charged = false;
        m.blaze_last_seen = 0;
        return;
    };
    let Some(p) = s.prey.iter().find(|p| p.uuid == target).copied() else {
        return;
    };
    let seen = (s.sight)(m.eye(), p.eye());
    if seen {
        m.blaze_last_seen = 0;
    } else {
        m.blaze_last_seen += 1;
    }
    let d2 = dist2(m.pos, p.pos);
    if blaze_attack_tick(m, seen, d2) {
        m.out.push(goals::Out::BlazeFireball { target });
    }
    // `BlazeAttackGoal.tick`: в двух блоках (`d² < 4`) бьёт в упор раз в
    // 20 тиков и подлетает к цели; вне этой дистанции не идёт за ней.
    if d2 < 4.0 && seen {
        if m.blaze_time <= 0 {
            m.blaze_time = 20;
            m.strike = Some(target);
        }
        m.move_ctl.set_wanted([p.pos[0], p.pos[1], p.pos[2]], 1.0);
    }
}

/// `Ghast.faceMovementDirection` (`GhastLookGoal`): с целью ближе 64 блоков
/// смотрит на неё, иначе — по вектору движения; при цели дальше 64 блоков
/// направление не меняет. Вызывается после `move_control`, чтобы поворот
/// `FlyingMoveControl` не затирал взгляд.
pub(super) fn ghast_face_movement_direction(m: &mut Mob, s: &Senses) {
    let (dx, dz) = if let Some(target) = m.target {
        let Some(p) = s.prey.iter().find(|p| p.uuid == target) else {
            return;
        };
        let dx = p.pos[0] - m.pos[0];
        let dz = p.pos[2] - m.pos[2];
        if dx * dx + dz * dz >= 4096.0 {
            return;
        }
        (dx, dz)
    } else {
        let (dx, dz) = (m.vel[0], m.vel[2]);
        if dx * dx + dz * dz < 1.0e-7 {
            return;
        }
        (dx, dz)
    };
    if dx * dx + dz * dz < 1.0e-7 {
        return;
    }
    let yaw = (path::atan2(dz, dx) * 57.295_776 - 90.0) as f32;
    m.yaw = yaw;
    m.head_yaw = yaw;
}

/// `SnowGolem.aiStep`: четыре позиции снежного следа —
/// `floor(x + (±1)·0.25)`, `floor(y)`, `floor(z + (±1)·0.25)`.
pub fn snow_golem_trail_positions(pos: [f64; 3]) -> [[i32; 3]; 4] {
    let y = pos[1].floor() as i32;
    let mut out = [[0; 3]; 4];
    for (i, slot) in out.iter_mut().enumerate() {
        let dx = ((i % 2 * 2) as i32 - 1) as f64 * 0.25;
        let dz = ((i / 2 % 2 * 2) as i32 - 1) as f64 * 0.25;
        *slot = [
            (pos[0] + dx).floor() as i32,
            y,
            (pos[2] + dz).floor() as i32,
        ];
    }
    out
}

/// `SnowGolem.aiStep`: тает при базовой температуре биома > 1.0 или в воде/дожде.
pub fn snow_golem_melts(temperature: f64, wet: bool) -> bool {
    temperature > 1.0 || wet
}

/// `Evoker.EvokerAttackSpellGoal.conjureFangs`: при цели ближе 3 блоков —
/// 5 клыков внутренним кольцом (r=1.5) и 8 внешним (r=2.5), иначе 5 клыков
/// линией к цели с шагом 1.25. Возвращает позиции и задержки появления.
pub fn evoker_fang_layout(caster: [f64; 3], target: [f64; 3]) -> Vec<([f64; 3], u16)> {
    let dx = target[0] - caster[0];
    let dz = target[2] - caster[2];
    let angle = dz.atan2(dx);
    let y = caster[1].floor();
    let mut out = Vec::new();
    if dx * dx + dz * dz < 9.0 {
        for i in 0..5 {
            let a = angle + i as f64 * std::f64::consts::PI * 0.4;
            out.push((
                [caster[0] + a.cos() * 1.5, y, caster[2] + a.sin() * 1.5],
                20,
            ));
        }
        for i in 0..8 {
            let a = angle + i as f64 * std::f64::consts::PI + std::f64::consts::FRAC_PI_4;
            out.push((
                [caster[0] + a.cos() * 2.5, y, caster[2] + a.sin() * 2.5],
                30,
            ));
        }
    } else {
        for i in 0..5 {
            let d = 1.25 * (i as f64 + 1.0);
            out.push((
                [caster[0] + angle.cos() * d, y, caster[2] + angle.sin() * d],
                20 + i as u16 * 2,
            ));
        }
    }
    out
}

/// `Witch.performRangedAttack`: выбор атакующего splash-зелья.
/// `distance` — горизонтальная дистанция до цели; `roll` — `nextFloat()`.
pub fn witch_attack_potion(
    distance: f64,
    target_health: f32,
    poisoned: bool,
    slowed: bool,
    weakened: bool,
    roll: f64,
) -> &'static str {
    if distance >= 8.0 && !slowed {
        "minecraft:slowness"
    } else if target_health >= 8.0 && !poisoned {
        "minecraft:poison"
    } else if distance <= 3.0 && !weakened && roll < 0.25 {
        "minecraft:weakness"
    } else {
        "minecraft:harming"
    }
}

/// `Ravager.strongKnockback`: импульс от разорвагера к цели
/// `(dx / d · 4, 0.2, dz / d · 4)`, где `d = max(dx² + dz², 0.001)`.
pub fn ravager_strong_knockback(rav_pos: [f64; 3], target_pos: [f64; 3]) -> [f64; 3] {
    let dx = target_pos[0] - rav_pos[0];
    let dz = target_pos[2] - rav_pos[2];
    let d = (dx * dx + dz * dz).max(0.001);
    [dx / d * 4.0, 0.2, dz / d * 4.0]
}

/// `Ravager.roar`: пересечение рамки цели с AABB разорвагера, раздутым на 4.
pub fn ravager_roar_hits(
    rav_pos: [f64; 3],
    rav_size: (f64, f64),
    pos: [f64; 3],
    size: (f64, f64),
) -> bool {
    let (rw, rh) = rav_size;
    let (w, h) = size;
    let min_x = rav_pos[0] - rw / 2.0 - 4.0;
    let max_x = rav_pos[0] + rw / 2.0 + 4.0;
    let min_z = rav_pos[2] - rw / 2.0 - 4.0;
    let max_z = rav_pos[2] + rw / 2.0 + 4.0;
    let min_y = rav_pos[1] - 4.0;
    let max_y = rav_pos[1] + rh + 4.0;
    pos[0] + w / 2.0 >= min_x
        && pos[0] - w / 2.0 <= max_x
        && pos[2] + w / 2.0 >= min_z
        && pos[2] - w / 2.0 <= max_z
        && pos[1] + h >= min_y
        && pos[1] <= max_y
}

/// `#minecraft:illager`: `AbstractIllager` не получает урон от рёва раввагера
/// (нормально отбрасывается). Ведьма — `Raider`, не `AbstractIllager`.
pub fn ravager_is_illager(species: Species) -> bool {
    matches!(
        species,
        Species::Vindicator | Species::Pillager | Species::Evoker | Species::Illusioner
    )
}

/// `Ravager.post_tick`: таймеры `AttackTick`/`StunTick`/`RoarTick`,
/// рёв на 10-м тике `RoarTick` и звук окончания стана.
pub(super) fn ravager_tick(m: &mut Mob) {
    if m.species != Species::Ravager || !m.alive() {
        return;
    }
    if m.ravager_roar_tick > 0 {
        m.ravager_roar_tick -= 1;
        if m.ravager_roar_tick == 10 {
            m.out.push(Out::RavagerRoar);
        }
    }
    if m.ravager_attack_tick > 0 {
        m.ravager_attack_tick -= 1;
    }
    if m.ravager_stun_tick > 0 {
        m.ravager_stun_tick -= 1;
        // `Ravager.stunEffect`: частица `ENTITY_EFFECT` раз в 6 тиков.
        if rand::random::<u32>().is_multiple_of(6) {
            m.out.push(Out::RavagerStunParticle);
        }
        if m.ravager_stun_tick == 0 {
            m.out.push(Out::RavagerRoarStart);
            m.ravager_roar_tick = 20;
        }
    }
}

/// `SnowGolem`: `RangedAttackGoal` — снежок раз в 20 тиков, дистанция 10,
/// скорость 1.25; `seeTime < 5` или дальше 10 блоков — идти к цели.
pub(super) fn snow_golem_ai_step(m: &mut Mob, s: &Senses) {
    let Some(p) = m
        .target
        .and_then(|t| s.prey.iter().find(|p| p.uuid == t).copied())
    else {
        m.snowball_time = -1;
        m.snowball_seen = 0;
        return;
    };
    let see = (s.sight)(m.eye(), p.eye());
    if see {
        m.snowball_seen += 1;
    } else {
        m.snowball_seen = 0;
    }
    let d2 = dist2(m.pos, p.pos);
    m.look_ctl.set(p.eye(), 30.0, 30.0);
    m.snowball_time -= 1;
    if m.snowball_time == 0 {
        if see {
            m.out.push(Out::Snowball { target: p.uuid });
            m.snowball_time = 20;
        }
    } else if m.snowball_time < 0 {
        let f = (d2.sqrt() / 10.0).clamp(0.1, 1.0);
        m.snowball_time = (f * 20.0) as i32;
    }
}

/// `Guardian.GuardianAttackGoal`: луч заряжается 80 тиков, затем 1 урон
/// (3 на сложной) и цель сбрасывается; вне `d² > 9` или без видимости цель
/// теряется. Ближнего боя у стража нет.
/// Возвращает `(включить луч, урон луча, выключить луч)`.
pub(super) fn guardian_attack_tick(
    m: &mut Mob,
    seen: bool,
    d2: f64,
    target: u128,
) -> (bool, bool, bool) {
    if !seen || d2 <= 9.0 && m.species != Species::ElderGuardian {
        let stop = m.guardian_beam;
        m.guardian_beam = false;
        m.guardian_attack_time = -10;
        m.guardian_last_target = None;
        return (false, false, stop);
    }
    if m.guardian_last_target != Some(target) {
        m.guardian_last_target = Some(target);
        m.guardian_attack_time = -10;
    }
    m.guardian_attack_time += 1;
    let start = m.guardian_attack_time == 0;
    if start {
        m.guardian_beam = true;
    }
    // `ElderGuardian.getAttackDuration` — 60, у стража 80.
    let duration = if m.species == Species::ElderGuardian {
        60
    } else {
        80
    };
    let hit = m.guardian_attack_time >= duration;
    if hit {
        m.guardian_beam = false;
        m.guardian_attack_time = -10;
        m.guardian_last_target = None;
    }
    (start, hit, false)
}

pub(super) fn guardian_ai_step(m: &mut Mob, s: &Senses) {
    if !m.alive() {
        return;
    }
    let Some(target) = m.target else {
        if m.guardian_beam {
            m.guardian_beam = false;
            m.out.push(goals::Out::GuardianTarget { target: None });
        }
        m.guardian_attack_time = -10;
        m.guardian_last_target = None;
        return;
    };
    let Some(p) = s.prey.iter().find(|p| p.uuid == target).copied() else {
        return;
    };
    m.nav.stop();
    m.look_ctl.set(p.eye(), 90.0, 90.0);
    let seen = (s.sight)(m.eye(), p.eye());
    let far = m.species == Species::ElderGuardian || dist2(m.pos, p.pos) > 9.0;
    let (start, hit, stop) = guardian_attack_tick(m, seen, dist2(m.pos, p.pos), target);
    if start {
        m.out.push(goals::Out::GuardianTarget {
            target: Some(target),
        });
    }
    if hit {
        m.out.push(goals::Out::GuardianBeam { target });
        m.out.push(goals::Out::GuardianTarget { target: None });
        m.target = None;
    }
    if stop {
        m.out.push(goals::Out::GuardianTarget { target: None });
    }
    if !seen || !far {
        m.target = None;
    }
    // `GuardianAttackGoal.stop`.
    m.stroll_now = m.target.is_none();
}

/// `Shulker`: стоит на месте, открывает крышку и стреляет снарядами.
/// `ShulkerAttackGoal` — залп при цели ближе 20 блоков, `ShulkerPeekGoal` —
/// случайный подъём крышки без цели.
pub(super) fn shulker_ai_step(m: &mut Mob, s: &mut Senses) {
    m.vel = [0.0; 3];
    m.zza = 0.0;
    m.xxa = 0.0;
    // На мирной сложности ShulkerAttackGoal и ShulkerNearestAttackGoal не
    // работают; остаётся только случайный подъём крышки.
    if s.difficulty == 0 {
        m.target = None;
    }
    let target = m
        .target
        .and_then(|t| s.prey.iter().find(|p| p.uuid == t))
        .copied();
    let Some(p) = target else {
        if m.shulker_peek == 100 {
            m.shulker_peek = 0;
        }
        if m.shulker_peek_time > 0 {
            m.shulker_peek_time -= 1;
            if m.shulker_peek_time == 0 {
                m.shulker_peek = 0;
            }
        } else if (s.rand)() < 1.0 / 40.0 {
            m.shulker_peek = 30;
            m.shulker_peek_time = 20 * (1 + ((s.rand)() * 3.0) as i32);
        }
        // ShulkerAttackGoal.start ставит 20; без цели тика нет, но при
        // следующей цели отсчёт снова начинается с 20.
        m.shulker_attack_time = 20;
        return;
    };
    m.shulker_peek = 100;
    m.shulker_peek_time = 0;
    let dx = p.pos[0] - m.pos[0];
    let dz = p.pos[2] - m.pos[2];
    let dy = p.pos[1] + 0.9 - (m.pos[1] + 0.5);
    let horizontal = (dx * dx + dz * dz).sqrt();
    m.yaw = (path::atan2(dz, dx) * 57.295_776) as f32 - 90.0;
    m.head_yaw = m.yaw;
    m.pitch = -(path::atan2(dy, horizontal.max(1e-4)) * 57.295_776) as f32;
    if m.shulker_attack_time > 0 {
        m.shulker_attack_time -= 1;
    }
    let d2 = dist2(p.pos, m.pos);
    if d2 >= 400.0 {
        // `ShulkerAttackGoal.tick`: цель дальше 20 блоков сбрасывается.
        m.target = None;
        return;
    }
    if m.shulker_attack_time <= 0 {
        m.shulker_attack_time = 20 + ((s.rand)() * 10.0) as i32 * 10;
        m.out.push(goals::Out::ShulkerBullet { target: p.uuid });
    }
}

/// `Dolphin.PlayWithItemsGoal`: плывёт за предметом на 1.2.
pub(super) fn dolphin_ai_step(m: &mut Mob, w: &World, difficulty: u8) {
    let Some(p) = m.item_target else {
        return;
    };
    let walk = walker(m, w, difficulty, in_water(m, w));
    if m.nav.is_done() || m.tick_count.is_multiple_of(10) {
        let found = m.nav.path_to(w, &walk, p, 0, m.follow_range());
        m.nav.move_to(w, &walk, found, f64::from(1.2f32));
    }
    if let Some((to, speed)) = m.nav.tick(w, &walk, m.follow_range()) {
        m.move_ctl.set_wanted(to, speed);
    }
}

pub(super) fn bee_ai_step(m: &mut Mob, s: &mut Senses) {
    m.no_gravity = true;
    m.resolve_anger(s.level.now);
    m.anger_time = m.anger_time.saturating_sub(1);
    m.stamp_anger(s.level.now);
    if m.has_stung {
        m.time_since_sting = m.time_since_sting.saturating_add(1);
        if m.time_since_sting.is_multiple_of(5) {
            let bound = (1200i32 - m.time_since_sting as i32).clamp(1, 1200);
            if ((s.rand)() * f64::from(bound)) as i32 == 0 {
                hurt(m, m.health, Source::default(), 0.0);
            }
        }
    }
    // `BeeHurtByOtherGoal`: удар делает игрока целью и злит.
    if m.target.is_none()
        && let Some((who, at)) = m.last_hurt_by
        && m.tick_count.wrapping_sub(at) <= 100
    {
        m.target = Some(who);
        m.anger_time = 400;
    }
    if m.target.is_none() && m.anger_time > 0 {
        m.target = s
            .players
            .iter()
            .filter(|p| dist2(p.pos, m.pos) <= 32.0 * 32.0)
            .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
            .map(|p| p.uuid);
    }
    if m.anger_time == 0 && m.target.is_some() {
        m.target = None;
    }
    m.hive_wait = m.hive_wait.saturating_sub(1);
    if m.anger_time == 0
        && m.target.is_none()
        && m.hive_wait == 0
        && let Some(h) = m.hive_pos
        && (m.has_nectar || !s.bright_outside)
    {
        let at = [h[0] as f64 + 0.5, h[1] as f64 + 0.5, h[2] as f64 + 0.5];
        if dist2(at, m.pos) < 4.0 {
            m.enter_hive = Some(h);
            m.yya = 0.0;
            m.zza = 0.0;
        } else {
            m.move_ctl.set_wanted(at, 1.0);
        }
        return;
    }
    if m.anger_time == 0
        && m.target.is_none()
        && !m.has_nectar
        && let Some(f) = m.flower_target
    {
        let at = [f[0] as f64 + 0.5, f[1] as f64 + 0.5, f[2] as f64 + 0.5];
        if dist2(at, m.pos) < 4.0 {
            m.has_nectar = true;
            m.crops_grown = 0;
            m.flower_target = None;
            m.yya = 0.0;
            m.zza = 0.0;
        } else {
            m.move_ctl.set_wanted(at, 1.0);
        }
        return;
    }
    let Some(p) = m
        .target
        .and_then(|u| s.players.iter().find(|p| p.uuid == u))
        .copied()
    else {
        m.yya = 0.0;
        m.zza = 0.0;
        return;
    };
    let dx = p.pos[0] - m.pos[0];
    let dy = p.pos[1] + 0.5 - m.pos[1];
    let dz = p.pos[2] - m.pos[2];
    if dx * dx + dy * dy + dz * dz < 4.0 {
        m.yya = 0.0;
        m.zza = 0.0;
        // `Bee.doHurtTarget`: жало, 2 урона (`ATTACK_DAMAGE`); после укуса
        // цель сбрасывается. Жало не восстанавливается, но смерть от него
        // отдельной механикой пока не ведём.
        if m.tick_count.is_multiple_of(20) {
            m.strike = Some(p.uuid);
            m.anger_time = 0;
            m.target = None;
            m.has_stung = true;
            m.time_since_sting = 0;
        }
        return;
    }
    m.move_ctl
        .set_wanted([p.pos[0], p.pos[1] + 1.0, p.pos[2]], 1.0);
}

/// `Vex`: летит к цели, машет мечом раз в 20 тиков.
pub(super) fn vex_ai_step(m: &mut Mob, s: &mut Senses) {
    m.no_gravity = true;
    let target = m
        .target
        .and_then(|t| s.players.iter().find(|p| p.uuid == t).copied())
        .or_else(|| {
            s.players
                .iter()
                .copied()
                .filter(|p| dist2(p.pos, m.pos) <= 16.0 * 16.0)
                .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
        });
    let Some(p) = target else {
        m.zza = 0.0;
        m.xxa = 0.0;
        m.vel[1] *= 0.9;
        return;
    };
    m.target = Some(p.uuid);
    let dx = p.pos[0] - m.pos[0];
    let dz = p.pos[2] - m.pos[2];
    let dy = p.pos[1] + 1.0 - m.pos[1];
    let horizontal = (dx * dx + dz * dz).sqrt();
    m.yaw = (path::atan2(dz, dx) * 57.295_776) as f32 - 90.0;
    m.head_yaw = m.yaw;
    m.pitch = -(path::atan2(dy, horizontal.max(1e-4)) * 57.295_776) as f32;
    if horizontal > 0.4 {
        m.vel[0] = dx / horizontal * 0.45;
        m.vel[2] = dz / horizontal * 0.45;
    } else {
        m.vel[0] = 0.0;
        m.vel[2] = 0.0;
    }
    m.vel[1] = (dy * 0.15).clamp(-0.3, 0.3);
    m.zza = 0.0;
    m.xxa = 0.0;
    let distance = (dx * dx + dy * dy + dz * dz).sqrt();
    if distance <= 1.5 && m.tick_count.is_multiple_of(20) {
        m.strike = Some(p.uuid);
    }
}

/// `Armadillo`: сброс scute по таймеру и состояния
/// `IDLE`/`ROLLING`/`SCARED`/`UNROLLING`. Возвращает `true`, когда движение
/// и обычные цели в этот тик запрещены.
pub(super) fn armadillo_ai_step(m: &mut Mob, s: &Senses) -> bool {
    if m.armadillo_scute_time > 0 {
        m.armadillo_scute_time -= 1;
    }
    if m.armadillo_scute_time == 0 {
        m.armadillo_scute_time = 6000 + (rand::random::<u32>() % 6000) as i32;
        if !m.no_ai {
            m.out.push(goals::Out::ArmadilloScute);
        }
    }
    if m.armadillo_state != ARMADILLO_IDLE {
        m.armadillo_state_time = m.armadillo_state_time.saturating_add(1);
    }
    // `Armadillo.isScaredBy`: игрок в рамке +7/±2, спринт или недавний
    // обидчик; бегущий игрок пугает и без урона.
    let hurt_recent = m
        .last_hurt_by
        .is_some_and(|(_, t)| m.tick_count.wrapping_sub(t) <= 80);
    // `Armadillo.isScaredBy`: нежить в раздутой на 7/2/7 рамке пугает даже
    // без спринта и урона.
    let undead = s.kin.iter().any(|k| {
        k.species.is_undead()
            && (k.pos[0] - m.pos[0]).abs() <= 7.7
            && (k.pos[1] - m.pos[1]).abs() <= 2.7
            && (k.pos[2] - m.pos[2]).abs() <= 7.7
    });
    let threat = hurt_recent
        || undead
        || s.prey.iter().any(|p| {
            let dx = (p.pos[0] - m.pos[0]).abs();
            let dy = (p.pos[1] - m.pos[1]).abs();
            let dz = (p.pos[2] - m.pos[2]).abs();
            dx <= 7.7
                && dy <= 2.7
                && dz <= 7.7
                && (p.sprinting
                    || m.last_hurt_by
                        .is_some_and(|(attacker, _)| attacker == p.uuid))
        });
    // `ArmadilloBallUp.tick`: таймер выглядывания сбрасывается при смене
    // состояния угрозы; сам пик — событие 64 раз в 50 + 100..=400 тиков.
    let danger_recent = threat;
    if danger_recent != m.armadillo_danger_was_around {
        m.armadillo_next_peek = 50 + (100 + rand::random::<u32>() % 301) as i32;
    }
    m.armadillo_danger_was_around = danger_recent;
    if m.armadillo_next_peek > 0 {
        m.armadillo_next_peek -= 1;
    }
    let can_stay = !m.panicking() && !m.in_water && !m.no_ai;
    match m.armadillo_state {
        ARMADILLO_IDLE if threat && can_stay => {
            // `rollUp`: остановиться, сбросить любовь, звук и ROLLING.
            m.love = 0;
            m.armadillo_state = ARMADILLO_ROLLING;
            m.armadillo_state_time = 0;
            m.out.push(goals::Out::ArmadilloSound(
                "minecraft:entity.armadillo.roll",
            ));
        }
        ARMADILLO_ROLLING if m.armadillo_state_time > 10 => {
            m.armadillo_state = ARMADILLO_SCARED;
            m.armadillo_state_time = 0;
            if m.on_ground {
                m.out.push(goals::Out::ArmadilloSound(
                    "minecraft:entity.armadillo.land",
                ));
            }
        }
        ARMADILLO_SCARED if !threat => {
            m.armadillo_state = ARMADILLO_UNROLLING;
            m.armadillo_state_time = 0;
            m.out.push(goals::Out::ArmadilloSound(
                "minecraft:entity.armadillo.unroll_start",
            ));
        }
        ARMADILLO_UNROLLING if threat => {
            m.armadillo_state = ARMADILLO_SCARED;
            m.armadillo_state_time = 0;
        }
        ARMADILLO_UNROLLING if m.armadillo_state_time > 30 => {
            m.armadillo_state = ARMADILLO_IDLE;
            m.armadillo_state_time = 0;
            m.out.push(goals::Out::ArmadilloSound(
                "minecraft:entity.armadillo.unroll_finish",
            ));
        }
        _ => {}
    }
    // `ArmadilloBallUp.tick`: в SCARED на земле при живой угрозе раз в
    // 50 + 100..=400 тиков выглядывает (клиентское событие 64).
    if m.armadillo_state == ARMADILLO_SCARED
        && m.on_ground
        && danger_recent
        && m.armadillo_next_peek == 0
    {
        m.out.push(goals::Out::ArmadilloPeek);
        m.armadillo_next_peek = 50 + (100 + rand::random::<u32>() % 301) as i32;
    }
    if m.armadillo_state != ARMADILLO_IDLE {
        // `stopInPlace`: пока свёрнут, не идёт и не прыгает.
        m.nav.stop();
        m.move_ctl.op = path::MoveOp::Wait;
        m.zza = 0.0;
        m.xxa = 0.0;
        m.jump = false;
        true
    } else {
        false
    }
}

/// `Panda.aiStep`: счётчик чихания 1..=20, затем `afterSneeze`.
pub(super) fn panda_sneeze_tick(m: &mut Mob) {
    if !m.panda_flag(PANDA_SNEEZING) {
        return;
    }
    m.panda_sneeze += 1;
    if m.panda_sneeze > 20 {
        m.set_panda_flag(PANDA_SNEEZING, false);
        m.panda_sneeze = 0;
        m.out.push(goals::Out::PandaSneeze);
    } else if m.panda_sneeze == 1 {
        m.out.push(goals::Out::PandaPreSneeze);
    }
}

/// `Strider.tick`: `#minecraft:strider_warm_blocks` или лава под ногами.
pub(super) fn strider_suffocating(m: &Mob, w: &World) -> bool {
    let feet = m.pos.map(|v| v.floor() as i32);
    let warm = |p: [i32; 3]| {
        path::cell(w, p).kind == path::PathType::Lava || w.info.is_some_and(|f| f(p).warm)
    };
    !(warm(feet) || warm([feet[0], feet[1] - 1, feet[2]]))
}

/// `Allay.MAX_NOTEBLOCK_DISTANCE`: квадрат радиуса слышимости блока нот.
pub const ALLAY_NOTE_DISTANCE_SQ: f64 = 1024.0;

/// `Allay.VibrationUser`: сколько тиков аллей помнит услышанный блок нот.
pub const ALLAY_NOTE_TICKS: u32 = 600;

/// `Allay.THROW_SOUND_PITCHES`: питчи звука броска.
pub const ALLAY_THROW_PITCHES: [f32; 11] = [
    0.375, 0.5625, 0.625, 0.75, 1.0, 1.125, 1.25, 1.5, 1.875, 2.0, 2.25,
];

/// `ItemBasedSteering`: рывок длится 140..700 тиков (`DATA_BOOST_TIME`).
pub const STRIDER_BOOST_MIN: i32 = 140;

pub const STRIDER_BOOST_MAX: i32 = 700;

/// Износ удочки за рывок (`FoodOnAStickItem.consumeItemDamage`) и кого она
/// погоняет.
pub fn food_on_a_stick(item: &str) -> Option<(Species, i32)> {
    match item.strip_prefix("minecraft:").unwrap_or(item) {
        "carrot_on_a_stick" => Some((Species::Pig, 7)),
        "warped_fungus_on_a_stick" => Some((Species::Strider, 1)),
        _ => None,
    }
}

/// `ItemBasedSteering.boost`: `nextIntBetweenInclusive(140, 700)`.
pub fn strider_boost_total(roll: u32) -> i32 {
    STRIDER_BOOST_MIN + (roll % (STRIDER_BOOST_MAX - STRIDER_BOOST_MIN + 1) as u32) as i32
}

#[chunkwake_units::own_unit]
impl Mob {
    /// `ItemBasedSteering.tickBoost`: длительность сбрасывается вместе с рывком.
    pub fn tick_boost(&mut self) {
        if !self.strider_boosting {
            return;
        }
        let over = self.strider_boost_time > self.strider_boost;
        self.strider_boost_time += 1;
        if over {
            self.strider_boosting = false;
            self.strider_boost = 0;
        }
    }

    /// `Pig.tickRidden` / `Strider.tickRidden`: взгляд седока — взгляд скакуна.
    pub fn tick_steered(&mut self, yaw: f32, pitch: f32) {
        self.yaw = yaw % 360.0;
        self.head_yaw = self.yaw;
        self.pitch = pitch * 0.5;
        self.tick_boost();
    }
}

/// `Strider`: 1 HP раз в 10 тиков под водой или дождём.
pub const STRIDER_WET_DAMAGE_TICKS: i32 = 10;

/// `Vex.tick`: срок вышел — голод бьёт раз в 20 тиков.
pub fn vex_starves(m: &mut Mob) -> bool {
    if m.limited_life <= 0 {
        return false;
    }
    m.limited_life -= 1;
    if m.limited_life > 0 {
        return false;
    }
    m.limited_life = 20;
    true
}

/// `Sniffer.storeExploredPosition`: до 20 последних точек, новые в начале.
pub fn remember_sniff(m: &mut Mob, pos: [i32; 3]) {
    if m.sniffer_explored.contains(&pos) {
        return;
    }
    m.sniffer_explored.insert(0, pos);
    m.sniffer_explored.truncate(20);
}

/// `Strider.floatStrider`: лава держит страйдера на поверхности
/// (`getLiquidCollisionShape` — столб 16×8 пикселей, верх на 0.5 блока).
pub(super) fn strider_float(m: &mut Mob, w: &World, old_y: f64) {
    let feet = [
        m.pos[0].floor() as i32,
        m.pos[1].floor() as i32,
        m.pos[2].floor() as i32,
    ];
    let lava = |p: [i32; 3]| path::cell(w, p).kind == path::PathType::Lava;
    if !lava(feet) {
        return;
    }
    let open = !lava([feet[0], feet[1] + 1, feet[2]]);
    let crust = f64::from(feet[1]) + 0.5;
    // `Strider.canStandOnFluid`: стоящему выше половины блока лава — опора.
    if open && old_y > crust - 1.0e-5 && m.pos[1] < crust {
        m.pos[1] = crust;
        m.vel[1] = 0.0;
    }
    // `floatStrider`: на корке стоит, глубже — всплывает по 0.05.
    if open && m.pos[1] > crust - 1.0e-5 {
        m.on_ground = true;
    } else {
        m.vel = [m.vel[0] * 0.5, m.vel[1] * 0.5 + 0.05, m.vel[2] * 0.5];
    }
}

/// `Bat.customServerAiStep`: висит под проводящим блоком, пока не подойдёт
/// игрок, иначе летает к случайной точке. Целей у летучей мыши нет.
pub(super) fn bat_ai_step(m: &mut Mob, w: &World, s: &mut Senses) {
    let disturbed = std::mem::take(&mut m.bat_disturbed);
    let at = m.pos.map(|c| c.floor() as i32);
    let above = [at[0], at[1] + 1, at[2]];
    let info = |p: [i32; 3]| w.info.map_or_else(goals::CellInfo::default, |f| f(p));
    let ceiling = info(above).conductor;
    let next = |s: &mut Senses, n: i32| ((s.rand)() * f64::from(n)) as i32;
    m.zza = 0.0;
    m.xxa = 0.0;
    if m.bat_resting {
        if disturbed {
            m.bat_resting = false;
        } else if ceiling {
            if next(s, 200) == 0 {
                m.head_yaw = next(s, 360) as f32;
            }
            // `BAT_RESTING_TARGETING`: без боя, 4 блока, по линии взгляда.
            let near = s
                .players
                .iter()
                .any(|p| dist2(p.pos, m.pos) <= 16.0 && (s.sight)(m.eye(), p.eye()));
            if near {
                m.bat_resting = false;
                m.out.push(goals::Out::BatTakeoff);
            }
        } else {
            m.bat_resting = false;
            m.out.push(goals::Out::BatTakeoff);
        }
        return;
    }
    if m.bat_target
        .is_some_and(|t| !info(t).air || t[1] <= w.min_y)
    {
        m.bat_target = None;
    }
    let close = |t: [i32; 3], p: [f64; 3]| dist2([0, 1, 2].map(|i| f64::from(t[i]) + 0.5), p) < 4.0;
    let target = match m.bat_target {
        Some(t) if next(s, 30) != 0 && !close(t, m.pos) => t,
        _ => {
            let x = m.pos[0] + f64::from(next(s, 7) - next(s, 7));
            let y = m.pos[1] + f64::from(next(s, 6)) - 2.0;
            let z = m.pos[2] + f64::from(next(s, 7) - next(s, 7));
            let t = [x, y, z].map(|c| c.floor() as i32);
            m.bat_target = Some(t);
            t
        }
    };
    let dx = f64::from(target[0]) + 0.5 - m.pos[0];
    let dy = f64::from(target[1]) + 0.1 - m.pos[1];
    let dz = f64::from(target[2]) + 0.5 - m.pos[2];
    let sign = |v: f64| if v == 0.0 { 0.0 } else { v.signum() };
    m.vel[0] += (sign(dx) * 0.5 - m.vel[0]) * f64::from(0.1f32);
    m.vel[1] += (sign(dy) * f64::from(0.7f32) - m.vel[1]) * f64::from(0.1f32);
    m.vel[2] += (sign(dz) * 0.5 - m.vel[2]) * f64::from(0.1f32);
    let yaw = (m.vel[2].atan2(m.vel[0]) * 57.295_776) as f32 - 90.0;
    m.yaw += wrap(yaw - m.yaw);
    m.zza = 0.5;
    if next(s, 100) == 0 && ceiling {
        m.bat_resting = true;
    }
}

/// `Axolotl.handleAirSupply` + `ValidatePlayDead`: высыхание вне воды и
/// тик памяти `PLAY_DEAD_TICKS`.
pub(super) fn axolotl_tick(m: &mut Mob, w: &World) {
    if !m.alive() {
        return;
    }
    m.in_water = in_water(m, w);
    if m.in_water {
        m.axolotl_air = 6000;
    } else {
        m.axolotl_air -= 1;
        // `shouldTakeDrowningDamage`: ниже -20 — сброс в 0 и 2 урона
        // `minecraft:dry_out` (повторяется раз в 20 тиков).
        if m.axolotl_air <= -20 {
            m.axolotl_air = 0;
            let _ = hurt(m, 2.0, Source::of("minecraft:dry_out"), 0.0);
        }
    }
    m.axolotl_play_dead = m.axolotl_play_dead.saturating_sub(1);
}

/// Цели охоты аксолотля (`#minecraft:axolotl_hunt_targets`).
pub fn zoglin_target(species: Species) -> bool {
    !matches!(species, Species::Zoglin | Species::Creeper)
}

pub fn piglin_brute_target(species: Species) -> bool {
    matches!(
        species,
        Species::IronGolem | Species::SnowGolem | Species::CopperGolem | Species::WitherSkeleton
    )
}

/// `GoatAi.RAM_TARGET_CONDITIONS`: всё живое, кроме коз.
pub fn goat_ram_target(species: Species) -> bool {
    species != Species::Goat
}

/// `Frog.canEat`: мелкие слизни и магмовые кубы.
pub fn frog_can_eat(m: &Mob) -> bool {
    matches!(m.species, Species::Slime | Species::MagmaCube) && m.cube_size <= 1
}

/// `Fox.STALKABLE_PREY` + `fishTargetGoal`.
pub fn fox_prey(species: Species) -> bool {
    matches!(
        species,
        Species::Chicken
            | Species::Rabbit
            | Species::Cod
            | Species::Salmon
            | Species::TropicalFish
            | Species::Pufferfish
    )
}

pub fn axolotl_hunt_target(species: Species) -> bool {
    matches!(
        species,
        Species::Drowned
            | Species::Cod
            | Species::Salmon
            | Species::TropicalFish
            | Species::Pufferfish
            | Species::Squid
            | Species::GlowSquid
    )
}

/// `Creeper.causeFallDamage`: падение набухает крипера на `(int)(fall * 1.5)`
/// тиков, но не выше `maxSwell - 5`.
pub fn creeper_fall_swell(m: &mut Mob, fall: f64) {
    if m.species != Species::Creeper || fall <= 0.0 {
        return;
    }
    m.swell = (m.swell + (fall * 1.5) as i32).min(m.max_swell - 5);
}

/// `charged_creeper/*` loot table: голова, которую выбивает заряженный
/// крипер из убитой сущности (только первый труп на взрыв).
pub fn charged_creeper_head(species: Species) -> Option<&'static str> {
    match species {
        Species::Creeper => Some("minecraft:creeper_head"),
        Species::Zombie => Some("minecraft:zombie_head"),
        Species::Skeleton => Some("minecraft:skeleton_skull"),
        Species::WitherSkeleton => Some("minecraft:wither_skeleton_skull"),
        Species::Piglin => Some("minecraft:piglin_head"),
        _ => None,
    }
}

/// `Creeper.tick` до `super.tick`: набухание и взрыв. `true` — взорвался.
pub(super) fn creeper_tick(m: &mut Mob) -> bool {
    if m.ignited {
        m.swell_dir = 1;
    }
    if m.swell_dir > 0 && m.swell == 0 {
        m.out.push(Out::Primed);
    }
    m.swell = (m.swell + m.swell_dir).max(0);
    if m.swell >= m.max_swell {
        m.swell = m.max_swell;
        let k = if m.powered { 2.0 } else { 1.0 };
        m.out.push(Out::Explode(m.explosion_radius as f32 * k));
        return true;
    }
    false
}
