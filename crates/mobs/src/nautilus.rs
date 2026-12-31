//! `AbstractNautilus`/`NautilusAi`: выбор цели, память обиды, `ChargeAttack`.

use super::*;

/// `ChargeAttack.start`: фиксированная скорость рывка и таймаут поведения.
const CHARGE_TICKS: i64 = 60;
const HUNT_COOLDOWN_MIN: i32 = 2400;
const HUNT_COOLDOWN_RANGE: i32 = 1200;
const CHARGE_COOLDOWN: i32 = 80;

fn countdown(mem: &mut Option<i32>) {
    match mem {
        Some(v) if *v > 0 => *v -= 1,
        Some(_) => *mem = None,
        None => {}
    }
}

fn target_eye(t: &NautilusTarget) -> [f64; 3] {
    [t.pos[0], t.pos[1] + t.eye_height, t.pos[2]]
}

fn degrees_difference(a: f32, b: f32) -> f32 {
    (b - a + 180.0).rem_euclid(360.0) - 180.0
}

fn look_at_target(m: &mut Mob, t: &NautilusTarget) {
    // `LookControl.getYRot`/`getXRot` для `lookAt(target, 360, 360)`.
    let eye = target_eye(t);
    let dx = eye[0] - m.pos[0];
    let dy = eye[1] - m.eye()[1];
    let dz = eye[2] - m.pos[2];
    let d = (dx * dx + dz * dz).sqrt();
    let yaw = (path::atan2(dz, dx) * 57.2957763671875) as f32 - 90.0;
    let pitch = -(path::atan2(dy, d) * 57.2957763671875) as f32;
    m.yaw += degrees_difference(m.yaw, yaw);
    m.head_yaw = m.yaw;
    m.pitch += degrees_difference(m.pitch, pitch);
}

fn visible_target(t: &NautilusTarget) -> bool {
    // `LivingEntity.canBeSeenByAnyone`: не наблюдатель и живой.
    !(t.player && t.game_mode == 3)
}

/// `Mob.canAttack` + `LivingEntity.canAttack` + `Entity.isAlliedTo` для
/// боевых `TargetingConditions` наутилуса.
fn base_attackable(m: &Mob, t: &NautilusTarget, difficulty: u8) -> bool {
    if t.uuid == m.uuid || !visible_target(t) {
        return false;
    }
    // `Mob.canAttack`: гасты исключены.
    if t.ghast {
        return false;
    }
    // `LivingEntity.canAttack`: игрок в мирной сложности не цель.
    if t.player && difficulty == 0 {
        return false;
    }
    // `Player.canBeSeenAsEnemy`: творческий и наблюдатель неуязвимы.
    if t.player && matches!(t.game_mode, 1 | 3) {
        return false;
    }
    // `TamableAnimal.considersEntityAsAlly`: владелец — союзник.
    if m.tamed && m.owner == Some(t.uuid) {
        return false;
    }
    true
}

/// Дистанционная проверка `TargetingConditions.test` по `follow_range`.
fn within_follow_range(m: &Mob, t: &NautilusTarget) -> bool {
    let range = m.follow_range().max(2.0);
    dist2(m.pos, t.pos) <= range * range
}

/// `Sensor.isEntityAttackableIgnoringLineOfSight`: боевой фильтр без линии
/// обзора, с дальностью `follow_range`.
fn attackable_ignoring_los(m: &Mob, t: &NautilusTarget, s: &Senses) -> bool {
    base_attackable(m, t, s.difficulty) && within_follow_range(m, t)
}

/// `Sensor.isEntityTargetable` (`TARGET_CONDITIONS`, небоевой): видимость,
/// дальность `follow_range` и линия обзора; без `canAttack`.
fn targetable(m: &Mob, t: &NautilusTarget, s: &Senses) -> bool {
    if t.uuid == m.uuid || !visible_target(t) || !within_follow_range(m, t) {
        return false;
    }
    (s.sight)(m.eye(), target_eye(t))
}

/// `ChargeAttack.ATTACK_TARGET_CONDITIONS`: боевой фильтр без ограничения
/// дальности (у `NautilusAi.ATTACK_TARGET_CONDITIONS` range = -1).
fn contact_attackable(m: &Mob, t: &NautilusTarget, s: &Senses) -> bool {
    base_attackable(m, t, s.difficulty) && (s.sight)(m.eye(), target_eye(t))
}

/// Пересечение рамок с `AABB.inflate(follow_range)` сенсора ближайших сущностей.
fn in_nearest_range(m: &Mob, t: &NautilusTarget, range: f64) -> bool {
    let (w, h) = m.size();
    let (hw, tw) = (w / 2.0, t.width / 2.0);
    let x0 = m.pos[0] - hw - range;
    let x1 = m.pos[0] + hw + range;
    let y0 = m.pos[1] - range;
    let y1 = m.pos[1] + h + range;
    let z0 = m.pos[2] - hw - range;
    let z1 = m.pos[2] + hw + range;
    let tx0 = t.pos[0] - tw;
    let tx1 = t.pos[0] + tw;
    let ty0 = t.pos[1];
    let ty1 = t.pos[1] + t.height;
    let tz0 = t.pos[2] - tw;
    let tz1 = t.pos[2] + tw;
    tx0 < x1 && tx1 > x0 && ty0 < y1 && ty1 > y0 && tz0 < z1 && tz1 > z0
}

fn target_of(m: &Mob, s: &Senses) -> Option<NautilusTarget> {
    let uuid = m.target?;
    s.nautilus_targets.iter().find(|t| t.uuid == uuid).copied()
}

fn box_intersects(m: &Mob, t: &NautilusTarget) -> bool {
    let (w, h) = m.size();
    let (hw, hh) = (w / 2.0, h);
    let (tw, th) = (t.width / 2.0, t.height);
    (m.pos[0] - t.pos[0]).abs() < hw + tw
        && (m.pos[2] - t.pos[2]).abs() < hw + tw
        && m.pos[1] < t.pos[1] + th
        && t.pos[1] < m.pos[1] + hh
}

fn can_continue(m: &Mob, charge: &NautilusCharge, target: &NautilusTarget, s: &Senses) -> bool {
    !m.tamed
        && m.nautilus_charge_cooldown.is_none()
        && dist2(m.pos, charge.start) < 144.0
        && dist2(m.pos, target.pos) < 121.0
        && i64::from(m.tick_count) <= charge.end_tick
        && (s.sight)(m.eye(), target_eye(target))
}

fn charge_power(m: &Mob) -> f32 {
    let speed = match m.species {
        Species::Nautilus => 0.6,
        Species::ZombieNautilus => 0.5,
        _ => return 0.0,
    };
    let amp = |id: i32| -> i32 {
        if id < 0 {
            return 0;
        }
        effect_amplifier(m, id).map_or(0, |a| i32::from(a) + 1)
    };
    let f = 0.25 * (amp(speed_effect_id()) - amp(slowness_effect_id())) as f32;
    let movement_speed = m.speed() as f32;
    let f1 = (speed * movement_speed).clamp(0.2, 2.0) + f;
    f1 * 2.0
}

fn stop_charge(m: &mut Mob) {
    m.nautilus_charge = None;
    m.target = None;
    m.nautilus_charge_cooldown = Some(CHARGE_COOLDOWN);
    m.nautilus_fight = false;
}

fn find_target(m: &mut Mob, w: &World, s: &mut Senses) -> Option<u128> {
    // `findNearestValidAttackTarget`: `isBreeding` → `BREED_TARGET` present.
    if m.love > 0 || !in_water(m, w) || m.is_baby() || m.tamed {
        return None;
    }
    // `angryAt`: UUID-память `ANGRY_AT`, только цель в воде и
    // `Sensor.isEntityAttackableIgnoringLineOfSight`.
    if let Some(angry) = m.nautilus_angry_at
        && let Some(t) = s.nautilus_targets.iter().find(|t| t.uuid == angry)
        && t.water
        && attackable_ignoring_los(m, t, s)
    {
        return Some(angry);
    }
    if m.nautilus_hunt_cooldown.is_some() {
        return None;
    }
    let roll = (s.rand)();
    let cooldown = HUNT_COOLDOWN_MIN
        + ((roll * f64::from(HUNT_COOLDOWN_RANGE + 1)).floor() as i32)
            .clamp(0, HUNT_COOLDOWN_RANGE);
    m.nautilus_hunt_cooldown = Some(cooldown);
    if (s.rand)() < 0.5 {
        return None;
    }
    // `NEAREST_VISIBLE_LIVING_ENTITIES.findClosest(NautilusAi::isHostileTarget)`:
    // живые сущности в рамке, раздутой на `follow_range`, по возрастанию
    // расстояния; затем `Sensor.isEntityTargetable` (небоевые условия).
    let range = m.follow_range();
    let mut best: Option<&NautilusTarget> = None;
    let mut best_d2 = f64::INFINITY;
    for t in s.nautilus_targets {
        if !in_nearest_range(m, t, range) || !t.water || !t.hostile {
            continue;
        }
        if !targetable(m, t, s) {
            continue;
        }
        let d2 = dist2(m.pos, t.pos);
        if d2 < best_d2 {
            best_d2 = d2;
            best = Some(t);
        }
    }
    let target = best?;
    // `StartAttacking`: цель принимается только при `mob.canAttack(target)`.
    base_attackable(m, target, s.difficulty).then_some(target.uuid)
}

fn start_charge(m: &mut Mob, s: &Senses) -> bool {
    let Some(target) = target_of(m, s) else {
        stop_charge(m);
        return false;
    };
    let speed = match m.species {
        Species::Nautilus => 0.6,
        Species::ZombieNautilus => 0.5,
        _ => return false,
    };
    let dx = target.pos[0] - m.pos[0];
    let dy = target.pos[1] - m.pos[1];
    let dz = target.pos[2] - m.pos[2];
    let len = (dx * dx + dy * dy + dz * dz).sqrt();
    let velocity = if len > 1e-7 {
        [dx / len * speed, dy / len * speed, dz / len * speed]
    } else {
        [0.0; 3]
    };
    let charge = NautilusCharge {
        start: m.pos,
        velocity,
        end_tick: i64::from(m.tick_count) + CHARGE_TICKS,
    };
    if !can_continue(m, &charge, &target, s) {
        stop_charge(m);
        return false;
    }
    m.nautilus_charge = Some(charge);
    m.nav.stop();
    m.xxa = 0.0;
    m.yya = 0.0;
    m.zza = 0.0;
    m.move_speed = 0.0;
    m.out.push(Out::NautilusChargeSound { species: m.species });
    true
}

fn tick_charge(m: &mut Mob, s: &Senses) -> bool {
    let Some(charge) = m.nautilus_charge else {
        return false;
    };
    let timed_out = i64::from(m.tick_count) > charge.end_tick;
    let can_still_use =
        !timed_out && target_of(m, s).is_some_and(|t| can_continue(m, &charge, &t, s));
    if !can_still_use {
        stop_charge(m);
        return false;
    }
    let target = target_of(m, s).expect("can_continue checked target");
    look_at_target(m, &target);
    m.vel = charge.velocity;
    m.xxa = 0.0;
    m.yya = 0.0;
    m.zza = 0.0;
    m.move_speed = 0.0;
    m.nav.stop();
    m.move_ctl.op = path::MoveOp::Wait;
    m.move_ctl.speed = 0.0;
    // `ChargeAttack.tick`: пересечение текущим AABB с живой жертвой.
    let hit = s
        .nautilus_targets
        .iter()
        .filter(|t| contact_attackable(m, t, s) && box_intersects(m, t))
        .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
        .copied();
    if let Some(victim) = hit {
        // `if (this.hasPassenger(victim)) return;` — пассажир отменяет удар в тик.
        if victim.vehicle == Some(m.uuid) {
            return true;
        }
        let power = charge_power(m);
        m.out.push(Out::NautilusChargeHit {
            attacker: m.uuid,
            victim: victim.uuid,
            player: victim.player,
            from: m.pos,
            yaw: m.yaw,
            damage: m.attack_damage(),
            power,
        });
        // `LivingEntity.causeExtraKnockback`: при `power > 0` атакующий теряет
        // 40% горизонтальной скорости (до `travel` в этом же тике).
        if power > 0.0 {
            m.vel[0] *= 0.6;
            m.vel[2] *= 0.6;
        }
        stop_charge(m);
    }
    true
}

pub(super) fn init_memories(m: &mut Mob) {
    let roll = rand::random::<f32>();
    m.nautilus_hunt_cooldown = Some(
        HUNT_COOLDOWN_MIN
            + ((f64::from(roll) * f64::from(HUNT_COOLDOWN_RANGE + 1)).floor() as i32)
                .clamp(0, HUNT_COOLDOWN_RANGE),
    );
}

pub(super) fn tick(m: &mut Mob, w: &World, s: &mut Senses) -> bool {
    // `Brain.forgetOutdatedMemories`: `MemorySlot.tick` сначала очищает
    // просроченную память (TTL <= 0), иначе уменьшает TTL на 1.
    if m.nautilus_angry_at.is_some() {
        if m.nautilus_anger_ttl == 0 {
            m.nautilus_angry_at = None;
        } else {
            m.nautilus_anger_ttl -= 1;
        }
    }
    let hunt_present = m.nautilus_hunt_cooldown.is_some();
    let charge_cd_present = m.nautilus_charge_cooldown.is_some();
    let fighting = m.nautilus_fight;
    let dead_or_ridden = !m.alive() || m.no_ai || m.ridden;
    if dead_or_ridden {
        m.nautilus_charge = None;
        m.nautilus_fight = false;
    } else if fighting {
        // Активность FIGHT активна с начала тика: работает `ChargeAttack`.
        if m.nautilus_charge.is_some() {
            let _ = tick_charge(m, s);
        } else if m.nautilus_charge_cooldown.is_none()
            && m.target.is_some()
            && target_of(m, s).is_some()
        {
            // `ChargeAttack.tryStart` → `start` → `tickOrStop` в этом же тике.
            if start_charge(m, s) {
                let _ = tick_charge(m, s);
            }
        }
    } else {
        // Активность IDLE: `StartAttacking` (`OneShot`) при отсутствии цели.
        if m.target.is_some() && target_of(m, s).is_none() {
            m.target = None;
        }
        if m.target.is_none()
            && let Some(target) = find_target(m, w, s)
        {
            m.target = Some(target);
        }
    }
    // `CountDownCooldownTicks` в CORE: память, существовавшая в начале тика,
    // уменьшается в фазе тика поведения (новая память этого тика не трогается).
    if hunt_present {
        countdown(&mut m.nautilus_hunt_cooldown);
    }
    if charge_cd_present {
        countdown(&mut m.nautilus_charge_cooldown);
    }
    if !dead_or_ridden {
        let tempting = s
            .tempters
            .iter()
            .any(|t| dist2(t.pos, m.pos) <= 10.0 * 10.0);
        // `NautilusAi.updateActivity`: FIGHT требует ATTACK_TARGET present,
        // TEMPTING_PLAYER absent, BREED_TARGET absent, CHARGE_COOLDOWN absent.
        m.nautilus_fight =
            m.target.is_some() && !tempting && m.love == 0 && m.nautilus_charge_cooldown.is_none();
    }
    // Пока активна FIGHT на начало тика, обычные IDLE-цели не запускаются.
    fighting
}

#[cfg(test)]
mod tests {
    use super::*;

    fn senses<'a>(
        targets: &'a [NautilusTarget],
        tempters: &'a [Temper],
        roll: &'a mut dyn FnMut() -> f64,
        sight: &'a dyn Fn([f64; 3], [f64; 3]) -> bool,
    ) -> Senses<'a> {
        Senses {
            players: &[],
            untouchable: &[],
            grudges: &[],
            crowd: &[],
            rand: roll,
            prey: &[],
            tempters,
            kin: &[],
            items: &[],
            trusted_hurts: &[],
            sight,
            difficulty: 2,
            entity_id: 1,
            bright_outside: true,
            mob_griefing: true,
            jump_boost: None,
            nautilus_targets: targets,
            level: &crate::PLAIN_LEVEL,
            team: None,
        }
    }

    fn world<'a, 's, 'r>(
        water: &'a dyn Fn([i32; 3]) -> bool,
        shape: &'s dyn Fn([i32; 3]) -> &'r [[f64; 6]],
    ) -> World<'a, 's, 'r> {
        World {
            shape,
            water,
            cell: None,
            info: None,
            surface: None,
            min_y: -64,
        }
    }

    fn puffer(uuid: u128, pos: [f64; 3], water: bool) -> NautilusTarget {
        NautilusTarget {
            uuid,
            pos,
            width: 0.7,
            height: 0.7,
            eye_height: 0.4,
            water,
            hostile: true,
            ghast: false,
            player: false,
            game_mode: 0,
            tamed: false,
            owner: None,
            vehicle: None,
        }
    }

    #[test]
    fn charge_speed_thresholds_and_cooldown() {
        let target = puffer(7, [5.0, 64.0, 0.0], true);
        let targets = [target];
        let far = [puffer(7, [23.0, 64.0, 0.0], true)];
        let mut roll = || 0.0;
        let mut s = senses(&targets, &[], &mut roll, &|_, _| true);
        for (species, expect) in [(Species::Nautilus, 0.6), (Species::ZombieNautilus, 0.5)] {
            let mut m = Mob::new(species, [0.0, 64.0, 0.0], 1);
            m.target = Some(7);
            assert!(start_charge(&mut m, &s));
            let v = m.nautilus_charge.unwrap().velocity;
            assert!((v[0] - expect).abs() < 1e-9 && v[1] == 0.0 && v[2] == 0.0);
            assert!(
                m.out
                    .iter()
                    .any(|o| matches!(o, Out::NautilusChargeSound { .. }))
            );
            assert!(tick_charge(&mut m, &s));
            // Смещение ровно 12 блоков и дистанция ровно 11 — конец рывка.
            m.pos = [12.0, 64.0, 0.0];
            s.nautilus_targets = &far;
            assert!(!tick_charge(&mut m, &s));
            assert_eq!(m.nautilus_charge_cooldown, Some(80));
            assert_eq!(m.target, None);
            s.nautilus_targets = &targets;
        }
    }

    #[test]
    fn hunt_roll_sets_long_cooldown_even_on_failure() {
        let water = |_: [i32; 3]| true;
        let shape = |_: [i32; 3]| -> &'static [[f64; 6]] { &[] };
        let w = world(&water, &shape);
        let target = puffer(7, [5.0, 64.0, 0.0], true);
        let targets = [target];
        // 0.0 → cooldown 2400; 0.0 < 0.5 → цель не выбирается.
        let mut rolls = [0.0, 0.0].into_iter();
        let mut roll = || rolls.next().unwrap();
        let mut s = senses(&targets, &[], &mut roll, &|_, _| true);
        let mut m = Mob::new(Species::Nautilus, [0.0, 64.0, 0.0], 1);
        assert_eq!(find_target(&mut m, &w, &mut s), None);
        assert_eq!(m.nautilus_hunt_cooldown, Some(2400));
        // Пока память присутствует, поиск не начинается и не тратит бросок.
        m.nautilus_hunt_cooldown = Some(1);
        let mut panic_roll = || panic!("cooldown must skip random");
        let mut s2 = senses(&targets, &[], &mut panic_roll, &|_, _| true);
        assert_eq!(find_target(&mut m, &w, &mut s2), None);
        // 1.0 → cooldown 3600; 0.0 < 0.5 → снова пусто.
        m.nautilus_hunt_cooldown = None;
        let mut rolls = [1.0, 0.0].into_iter();
        let mut roll = || rolls.next().unwrap();
        let mut s = senses(&targets, &[], &mut roll, &|_, _| true);
        assert_eq!(find_target(&mut m, &w, &mut s), None);
        assert_eq!(m.nautilus_hunt_cooldown, Some(3600));
        // 0.5 не меньше 0.5 — поиск идёт и выбирает ближайшую цель.
        m.nautilus_hunt_cooldown = None;
        let mut rolls = [0.0, 0.5].into_iter();
        let mut roll = || rolls.next().unwrap();
        let mut s = senses(&targets, &[], &mut roll, &|_, _| true);
        assert_eq!(find_target(&mut m, &w, &mut s), Some(7));
        assert_eq!(m.nautilus_hunt_cooldown, Some(2400));
        // Партнёр по размножению, детёныш, приручённый и не в воде не ищут цель.
        let mut panic_roll = || panic!("guard must skip random");
        let mut s = senses(&targets, &[], &mut panic_roll, &|_, _| true);
        m.nautilus_hunt_cooldown = None;
        m.love = 1;
        assert_eq!(find_target(&mut m, &w, &mut s), None);
        m.love = 0;
        m.age = BABY_AGE;
        assert_eq!(find_target(&mut m, &w, &mut s), None);
        m.age = 0;
        m.tamed = true;
        assert_eq!(find_target(&mut m, &w, &mut s), None);
        m.tamed = false;
        let dry = |_: [i32; 3]| false;
        let dry_w = world(&dry, &shape);
        assert_eq!(find_target(&mut m, &dry_w, &mut s), None);
    }

    #[test]
    fn angry_attacker_in_water_beats_cooldown_and_ignores_los() {
        let water = |_: [i32; 3]| true;
        let shape = |_: [i32; 3]| -> &'static [[f64; 6]] { &[] };
        let w = world(&water, &shape);
        let mut attacker = puffer(9, [4.0, 64.0, 0.0], true);
        attacker.hostile = false;
        let attackers = [attacker];
        let mut roll = || panic!("angry target must skip random");
        let mut s = senses(&attackers, &[], &mut roll, &|_, _| false);
        let mut m = Mob::new(Species::Nautilus, [0.0, 64.0, 0.0], 1);
        m.nautilus_angry_at = Some(9);
        m.nautilus_anger_ttl = 400;
        m.nautilus_hunt_cooldown = Some(100);
        assert_eq!(find_target(&mut m, &w, &mut s), Some(9));
        // Цель `ANGRY_AT` обязана быть в воде: на суше фильтр её отбрасывает.
        let mut land = puffer(9, [4.0, 64.0, 0.0], false);
        land.hostile = false;
        let lands = [land];
        let mut roll = || panic!("cooldown must skip random");
        let mut s = senses(&lands, &[], &mut roll, &|_, _| false);
        m.nautilus_hunt_cooldown = Some(100);
        assert_eq!(find_target(&mut m, &w, &mut s), None);
    }

    #[test]
    fn hostile_ghast_and_creative_player_are_not_attack_targets() {
        let water = |_: [i32; 3]| true;
        let shape = |_: [i32; 3]| -> &'static [[f64; 6]] { &[] };
        let w = world(&water, &shape);
        let mut ghast = puffer(7, [5.0, 64.0, 0.0], true);
        ghast.ghast = true;
        let ghasts = [ghast];
        let mut m = Mob::new(Species::Nautilus, [0.0, 64.0, 0.0], 1);
        // `findClosest` выбирает гаста, но `StartAttacking` -> `Mob.canAttack`
        // отвергает его; более дальняя цель не подставляется.
        let mut near = puffer(8, [6.0, 64.0, 0.0], true);
        near.ghast = false;
        let mut both = Vec::from([ghasts[0]]);
        both.push(near);
        m.nautilus_hunt_cooldown = None;
        let mut rolls = [0.0, 0.5].into_iter();
        let mut roll = || rolls.next().unwrap();
        let mut s_both = senses(&both, &[], &mut roll, &|_, _| true);
        assert_eq!(find_target(&mut m, &w, &mut s_both), None);
        assert_eq!(m.nautilus_hunt_cooldown, Some(2400));
        // Игрок в творческом/наблюдательном режиме не цель боевых условий.
        for mode in [1, 3] {
            let mut p = puffer(9, [5.0, 64.0, 0.0], true);
            p.hostile = true;
            p.player = true;
            p.game_mode = mode;
            let players = [p];
            m.nautilus_hunt_cooldown = Some(100);
            m.nautilus_angry_at = Some(9);
            m.nautilus_anger_ttl = 400;
            let mut roll = || panic!("guarded target must skip random");
            let mut sp = senses(&players, &[], &mut roll, &|_, _| true);
            assert_eq!(find_target(&mut m, &w, &mut sp), None);
        }
        // Мирная сложность: игрок тоже не цель.
        let mut p = puffer(9, [5.0, 64.0, 0.0], true);
        p.player = true;
        let players = [p];
        m.nautilus_hunt_cooldown = Some(100);
        let mut roll = || panic!("peaceful must skip random");
        let mut sp = senses(&players, &[], &mut roll, &|_, _| true);
        sp.difficulty = 0;
        assert_eq!(find_target(&mut m, &w, &mut sp), None);
    }

    #[test]
    fn contact_hits_other_targets_and_ignores_own_passenger() {
        let water = |_: [i32; 3]| true;
        let shape = |_: [i32; 3]| -> &'static [[f64; 6]] { &[] };
        let w = world(&water, &shape);
        let target = puffer(7, [0.4, 64.0, 0.0], true);
        let far_target = puffer(7, [5.0, 64.0, 0.0], true);
        let mut passenger = puffer(8, [0.4, 64.0, 0.0], true);
        passenger.vehicle = Some(1);
        let passengers = [passenger];
        let hit_target = [target];
        let far_targets = [far_target];
        let mut roll = || 0.0;
        let mut s = senses(&passengers, &[], &mut roll, &|_, _| true);
        let mut m = Mob::new(Species::Nautilus, [0.0, 64.0, 0.0], 1);
        m.target = Some(8);
        assert!(start_charge(&mut m, &s));
        assert!(tick_charge(&mut m, &s));
        assert!(
            !m.out
                .iter()
                .any(|o| matches!(o, Out::NautilusChargeHit { .. }))
        );
        assert!(m.nautilus_charge.is_some());
        m.out.clear();
        s.nautilus_targets = &hit_target;
        m.target = Some(7);
        m.nautilus_charge = None;
        assert!(start_charge(&mut m, &s));
        assert!(tick_charge(&mut m, &s));
        assert!(matches!(
            m.out.last(),
            Some(Out::NautilusChargeHit {
                victim: 7,
                player: false,
                power,
                ..
            }) if (*power - 1.2).abs() < 1e-6
        ));
        assert_eq!(m.nautilus_charge, None);
        assert_eq!(m.nautilus_charge_cooldown, Some(80));
        assert_eq!(m.target, None);
        // `causeExtraKnockback`: атакующий теряет 40% горизонтальной скорости.
        assert!((m.vel[0] - 0.36).abs() < 1e-6 && m.vel[1] == 0.0);
        // `tick` держит FIGHT выбранным и запускает ChargeAttack на следующем шаге.
        m.nautilus_charge_cooldown = None;
        m.target = Some(7);
        m.nautilus_fight = false;
        m.vel = [0.0; 3];
        s.nautilus_targets = &far_targets;
        let tempters = [Temper {
            pos: [0.5, 64.0, 0.5],
            yaw: 0.0,
            pitch: 0.0,
            kind: 0,
        }];
        s.tempters = &tempters;
        assert!(!tick(&mut m, &w, &mut s));
        assert!(!m.nautilus_fight, "приманка блокирует FIGHT");
        s.tempters = &[];
        assert!(!tick(&mut m, &w, &mut s));
        assert!(m.nautilus_fight);
        assert!(!m.nautilus_charge.is_some());
        assert!(tick(&mut m, &w, &mut s));
        assert!(m.nautilus_charge.is_some());
    }

    #[test]
    fn anger_ttl_uses_memory_slot_tick_order() {
        let mut m = Mob::new(Species::Nautilus, [0.0, 64.0, 0.0], 1);
        m.nautilus_angry_at = Some(9);
        m.nautilus_anger_ttl = 400;
        let water = |_: [i32; 3]| true;
        let shape = |_: [i32; 3]| -> &'static [[f64; 6]] { &[] };
        let w = world(&water, &shape);
        let mut roll = || 0.0;
        let mut s = senses(&[], &[], &mut roll, &|_, _| true);
        // 400 тиков: TTL 400→...→0, память ещё видна на 400-м тике.
        for _ in 0..399 {
            tick(&mut m, &w, &mut s);
            assert_eq!(m.nautilus_angry_at, Some(9));
        }
        tick(&mut m, &w, &mut s);
        assert_eq!(m.nautilus_anger_ttl, 0);
        assert_eq!(m.nautilus_angry_at, Some(9));
        tick(&mut m, &w, &mut s);
        assert_eq!(m.nautilus_angry_at, None);
    }
}
