//! Выбор жертвы и условия боя.

use super::*;

/// `PanicGoal.shouldPanic`: урон из `panic_causes` за последние 40 тиков.
pub(crate) fn should_panic(m: &Mob) -> bool {
    // Этих пугают только огонь, кактус и прочая среда.
    let brave = match m.species {
        Species::Wolf | Species::Panda | Species::Armadillo => true,
        Species::PolarBear => !m.is_baby(),
        _ => false,
    };
    m.last_damage_source.is_some_and(|(stamp, struck)| {
        m.tick_count.wrapping_sub(stamp) <= 40
            && if m.last_damage_kind.is_empty() {
                struck && !brave
            } else {
                crate::damage::scares(m.last_damage_kind, !brave)
            }
    })
}

/// Куда бежать в панике: горящий — к воде в пяти блоках, черепаха — к воде
/// в семи, остальные куда глаза глядят.
pub(super) fn panic_pos(m: &Mob, c: &mut Ctx) -> Option<[f64; 3]> {
    let reach = match m.species {
        Species::Turtle => 7,
        _ if m.on_fire => 5,
        _ => 0,
    };
    (reach > 0)
        .then(|| near_water(m, c.w, reach))
        .flatten()
        .or_else(|| match m.species {
            Species::Allay => crate::ghast::air_pos(m, c, 5, 4, 0),
            s if brained(s) && !crate::in_water(m, c.w) => land_pos(m, c, 5, 4),
            _ => default_pos(m, c, 5, 4),
        })
}

/// `TargetingConditions.forCombat` к цели: в дальности (от ног моба) и
/// виден.
pub(super) fn combat_ok(m: &Mob, c: &Ctx, p: &Prey, range: f64) -> bool {
    dist2(p.pos, m.pos) <= range.max(2.0) * range.max(2.0) && c.sees(m, p)
}

/// `OwnerHurtByTargetGoal`/`OwnerHurtTargetGoal.canUse`: новая ссора хозяина,
/// в которую вступит волк.
pub(super) fn owner_quarrel(
    m: &Mob,
    c: &Ctx,
    dealt: bool,
    seen: i64,
) -> Option<crate::TrustedHurt> {
    let owner = m.owner.filter(|_| m.tamed && !m.sitting)?;
    // `getOwner`: хозяин в этом же мире.
    c.player(owner)?;
    let range = m.follow_range();
    c.s.trusted_hurts
        .iter()
        .find(|h| h.trusted == owner && h.dealt == dealt)
        .filter(|h| {
            h.at != seen
                && h.attacker.uuid != owner
                && h.attacker.uuid != m.uuid
                && !c.s.untouchable.contains(&h.attacker.uuid)
                && m.within_home(h.attacker.pos)
                && wolf_wants(h, owner)
                && combat_ok(m, c, &h.attacker, range)
        })
        .copied()
}

/// `Wolf.wantsToAttack`: криперов, гастов и чужих питомцев не трогает,
/// чужого волка — трогает.
fn wolf_wants(h: &crate::TrustedHurt, owner: u128) -> bool {
    match h.attacker.species {
        Some(Species::Creeper | Species::Ghast) => false,
        Some(Species::Wolf) => !h.tame || h.owner != Some(owner),
        _ => !h.tame,
    }
}

/// `EndermanLookForPlayerGoal.isAngerInducing`: игрок смотрит в глаза или на
/// него уже злятся.
pub(super) fn enrages(m: &Mob, c: &Ctx, uuid: u128) -> bool {
    m.enderman_watched.contains(&uuid) || angry_at(m, c, uuid)
}

/// `EndermanFreezeWhenLookedAt.canUse`: цель ближе 16 блоков смотрит в глаза.
pub(super) fn frozen_by(m: &Mob, c: &Ctx) -> Option<Prey> {
    let p = c.player(m.target?)?;
    (dist2(p.pos, m.pos) <= 256.0 && m.enderman_watched.contains(&p.uuid)).then_some(p)
}

/// `EndermanLookForPlayerGoal.tick` с целью: от взгляда вплотную моб
/// отскакивает, далёкую цель догоняет телепортом.
pub(super) fn enderman_chase(m: &mut Mob, p: &Prey) {
    if m.passenger {
        return;
    }
    let far = dist2(p.pos, m.pos);
    if m.enderman_watched.contains(&p.uuid) {
        if far < 16.0 {
            m.enderman_flee(1, "STARE");
        }
        m.enderman_chase = 0;
    } else if far > 256.0 {
        m.enderman_chase += 1;
        if m.enderman_chase > reduced(30) {
            let eye = p.eye();
            let from = [m.pos[0], m.pos[1] + m.size().1 / 2.0, m.pos[2]];
            let d: [f64; 3] = std::array::from_fn(|i| from[i] - eye[i]);
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            m.enderman_flee(1, "");
            m.enderman_toward = Some(d.map(|v| v / len));
        }
    }
}

/// `Shulker.ShulkerNearestAttackGoal.getTargetSearchArea` и
/// `ShulkerDefenseAttackGoal.getTargetSearchArea`: коробка поиска вытянута
/// вдоль оси крепления, а поперёк неё — не дальше 4 блоков.
pub(super) fn shulker_axis_area(m: &Mob, p: &Prey) -> bool {
    let (w, h) = m.size();
    let half_w = w / 2.0 + 0.3;
    let half_h = h / 2.0 + 0.9;
    let dx = (p.pos[0] - m.pos[0]).abs();
    let dy = ((p.pos[1] + 0.9) - (m.pos[1] + h / 2.0)).abs();
    let dz = (p.pos[2] - m.pos[2]).abs();
    let range = m.follow_range();
    // `DATA_ATTACH_FACE_ID`: 2/3 — север/юг (ось Z), 4/5 — запад/восток (X),
    // 0/1 — низ/верх (Y).
    let (ix, iy, iz) = match m.shulker_attach {
        4 | 5 => (4.0, range, range),
        2 | 3 => (range, range, 4.0),
        _ => (range, 4.0, range),
    };
    dx <= ix + half_w && dz <= iz + half_w && dy <= iy + half_h
}

pub(super) fn mob_has_team(c: &Ctx) -> bool {
    c.s.team.is_some_and(|t| t.has_team())
}

pub(super) fn mob_allied(c: &Ctx, uuid: u128) -> bool {
    c.s.team.is_some_and(|t| t.allied(uuid))
}

/// `LlamaFollowCaravanGoal.firstIsLeashed`: голова каравана или её голова
/// (до восьми звеньев) держит поводок.
pub(super) fn first_is_leashed(c: &Ctx, llama: i32, depth: i32) -> bool {
    if depth > 8 {
        return false;
    }
    let Some(k) = c.kin(llama) else {
        return false;
    };
    let Some(head) = k.caravan_head else {
        return false;
    };
    let Some(h) = c.kin(head) else {
        return false;
    };
    h.leashed || first_is_leashed(c, head, depth + 1)
}

/// `Level.getEntities(this, getBoundingBox().inflate(9, 4, 9))` для ламы.
pub(super) fn caravan_near(m: &Mob, k: &Kin) -> bool {
    let (w, h) = m.size();
    let (kw, kh) = k.species.size();
    let (kw, kh) = if k.age < 0 {
        (kw * 0.5, kh * 0.5)
    } else {
        (kw, kh)
    };
    (k.pos[0] - m.pos[0]).abs() <= 9.0 + (w + kw) / 2.0
        && (k.pos[2] - m.pos[2]).abs() <= 9.0 + (w + kw) / 2.0
        && k.pos[1] + kh >= m.pos[1] - 4.0
        && k.pos[1] <= m.pos[1] + h + 4.0
}

/// `GoatAi.TIME_BETWEEN_RAMS` / `TIME_BETWEEN_RAMS_SCREAMER`.
pub(super) fn goat_ram_cooldown(m: &Mob, c: &mut Ctx) -> i32 {
    if m.goat_screaming {
        100 + c.next_int(201)
    } else {
        600 + c.next_int(5401)
    }
}

/// `TargetGoal.canContinueToUse`.
pub(super) fn target_prey(m: &Mob, c: &Ctx, uuid: u128) -> Option<Prey> {
    c.prey(uuid).or_else(|| {
        let player_ok = match m.species {
            Species::Llama | Species::TraderLlama | Species::Bee => true,
            Species::IronGolem => !m.player_created,
            // `TamableAnimal.canAttack`: хозяина не трогает.
            Species::Wolf => m.owner != Some(uuid),
            _ => false,
        };
        player_ok.then(|| c.player_target(uuid)).flatten()
    })
}

pub(super) fn target_continue(
    tg: &mut TargetState,
    must_see: bool,
    m: &mut Mob,
    c: &mut Ctx,
) -> bool {
    // Срок `ATTACK_TARGET` вышел (`nether::feel`).
    if m.mood.forgot == Some(m.tick_count) {
        return false;
    }
    let Some(uuid) = m.target.or(tg.target_mob) else {
        return false;
    };
    // `canAttack`: игрок жив и не в творческом.
    let Some(p) = target_prey(m, c, uuid) else {
        return false;
    };
    let range = m.follow_range();
    if dist2(m.pos, p.pos) > range * range {
        return false;
    }
    if m.species == Species::Ghast && (p.pos[1] - m.pos[1]).abs() > 4.0 {
        return false;
    }
    if matches!(m.species, Species::Guardian | Species::ElderGuardian) && dist2(m.pos, p.pos) <= 9.0
    {
        return false;
    }
    if m.species == Species::Shulker && dist2(m.pos, p.pos) >= 400.0 {
        return false;
    }
    // `ShulkerDefenseAttackGoal`: цель только из чужой команды и только
    // пока у шалкера есть команда (`TargetGoal.canContinueToUse`).
    if m.species == Species::Shulker
        && p.kind == PreyKind::Enemy
        && (!mob_has_team(c) || mob_allied(c, p.uuid))
    {
        return false;
    }
    if must_see {
        if c.sees(m, &p) {
            tg.unseen = 0;
        } else {
            tg.unseen += 1;
            if tg.unseen > reduced(tg.unseen_memory) {
                return false;
            }
        }
    }
    m.target = Some(uuid);
    true
}

/// `Allay.getLikedPlayer` + услышанный блок нот: ближайшая цель доставки.
/// Блок нот важнее игрока и живёт `ALLAY_NOTE_TICKS` тиков.
pub(super) fn allay_liked_target(m: &Mob, c: &Ctx) -> Option<[f64; 3]> {
    let liked = m.allay_liked?;
    c.s.players
        .iter()
        .find(|p| p.uuid == liked && dist2(p.pos, m.pos) <= 64.0 * 64.0)
        .map(|p| p.pos)
}

/// `AllayAi`: подобрать предмет — 1.75, отдать и держаться рядом — 2.25.
pub(super) const ALLAY_RETRIEVE: f64 = 1.75;
pub(super) const ALLAY_DEPOSIT: f64 = 2.25;

/// `MoveToTargetSink.reachedTarget` для `closeEnough = 4`.
pub(super) fn allay_close(m: &Mob, to: [f64; 3]) -> bool {
    (0..3)
        .map(|i| (to[i].floor() - m.pos[i].floor()).abs())
        .sum::<f64>()
        <= 4.0
}

pub(super) fn allay_target(m: &Mob, c: &Ctx) -> Option<[f64; 3]> {
    if let Some(pos) = m.allay_note_block
        && i64::from(m.tick_count) < i64::from(m.allay_note_block_until)
    {
        // `BlockPosTracker(noteBlock.above())`: центр пространства над блоком.
        let target = [
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]) + 1.0,
            f64::from(pos[2]) + 0.5,
        ];
        if dist2(target, m.pos) <= crate::ALLAY_NOTE_DISTANCE_SQ {
            return Some(target);
        }
    }
    allay_liked_target(m, c)
}

/// `Level.isEmptyBlock`: в клетке воздух (или пустая форма без `info`).
pub(super) fn phantom_empty_block(c: &Ctx, p: [i32; 3]) -> bool {
    if c.w.info.is_some() {
        c.info(p).air
    } else {
        (c.w.shape)(p).is_empty()
    }
}

/// `Level.getHeightmapPos(MOTION_BLOCKING, p)`: верхний блок/вода и позиция
/// над ним. Без `info` (тесты без рельефа) возвращает исходную точку.
pub(super) fn phantom_heightmap_pos(c: &Ctx, p: [i32; 3]) -> [i32; 3] {
    if let Some(info) = c.w.info {
        let mut y = c.w.min_y + 383;
        while y >= c.w.min_y {
            let cell = info([p[0], y, p[2]]);
            if !cell.sky || cell.water {
                return [p[0], y + 1, p[2]];
            }
            y -= 1;
        }
    }
    p
}

/// `Phantom.PhantomAttackStrategyGoal.setAnchorAboveTarget`.
pub(super) fn phantom_set_anchor_above_target(m: &mut Mob, c: &mut Ctx) {
    if m.phantom_anchor.is_none() {
        return;
    }
    let Some(p) = m.target.and_then(|t| target_prey(m, c, t)) else {
        return;
    };
    let base = p.pos.map(|v| v.floor() as i32);
    let sea = c.info(base).sea_level;
    let mut y = base[1] + 20 + c.next_int(20);
    if y < sea {
        y = sea + 1;
    }
    m.phantom_anchor = Some([base[0], y, base[2]]);
}

/// `Phantom.PhantomCircleAroundAnchorGoal.selectNext`.
pub(super) fn phantom_circle_select_next(
    m: &mut Mob,
    angle: &mut f32,
    distance: f32,
    height: f32,
    clockwise: f32,
) {
    if m.phantom_anchor.is_none() {
        m.phantom_anchor = Some(m.pos.map(|v| v.floor() as i32));
    }
    // 15° = `Math.PI / 12`.
    *angle += clockwise * 0.261_799_4;
    if let Some(a) = m.phantom_anchor {
        let cos = chunkwake_worldgen::carver::cos(f64::from(*angle));
        let sin = chunkwake_worldgen::carver::sin(f64::from(*angle));
        m.phantom_move_target = [
            f64::from(a[0]) + f64::from(distance * cos),
            f64::from(a[1]) + f64::from(-4.0 + height),
            f64::from(a[2]) + f64::from(distance * sin),
        ];
    }
}

/// `Phantom.PhantomMoveTargetGoal.touchingTarget`: точка ближе 2 блоков.
pub(super) fn phantom_touching_target(m: &Mob) -> bool {
    dist2(m.phantom_move_target, m.pos) < 4.0
}

/// `LivingEntity.wasHurtRecently`: `hurtTime > 0` (10 тиков после урона).
pub fn was_hurt_recently(m: &Mob) -> bool {
    m.last_damage_source
        .is_some_and(|(stamp, _)| m.tick_count.wrapping_sub(stamp) <= 10)
}
