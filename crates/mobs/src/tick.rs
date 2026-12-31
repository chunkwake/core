//! Общий тик моба.

use super::*;

pub(super) fn server_ai_step(m: &mut Mob, w: &World, s: &mut Senses) {
    // `Mob.isEffectiveAi`: без целей, навигации и LookControl. У манекена
    // `serverAiStep` пуст: он не `Mob`.
    if m.no_ai || m.steered() || m.species == Species::Mannequin {
        return;
    }
    if m.species == Species::HappyGhast {
        ghast::setup(m);
        if m.is_baby() {
            ghast::ghastling_step(m, w, s);
            return;
        }
    }
    // `Ravager.isImmobile`: во время удара, стана и рёва не двигается и
    // не атакует (скорость 0 в ванильном `aiStep`).
    if m.species == Species::Ravager
        && (m.ravager_attack_tick > 0 || m.ravager_stun_tick > 0 || m.ravager_roar_tick > 0)
    {
        m.nav.stop();
        m.move_ctl.op = path::MoveOp::Wait;
        m.move_ctl.speed = 0.0;
        m.move_ctl.strafe_fwd = 0.0;
        m.move_ctl.strafe_right = 0.0;
        m.zza = 0.0;
        m.xxa = 0.0;
        return;
    }
    // `Warden` в рыке (`Pose.ROARING`) стоит на месте весь `ROAR_DURATION`,
    // как и пока выбирается из земли или закапывается.
    if m.species == Species::Warden && (m.warden_roar_remaining > 0 || m.warden_burrowed()) {
        m.nav.stop();
        m.move_ctl.op = path::MoveOp::Wait;
        m.move_ctl.speed = 0.0;
        m.move_ctl.strafe_fwd = 0.0;
        m.move_ctl.strafe_right = 0.0;
        m.zza = 0.0;
        m.xxa = 0.0;
        return;
    }
    if m.species == Species::Strider {
        // `Strider.tick`: удушье вне лавы/тёплых блоков.
        m.strider_suffocating = strider_suffocating(m, w);
    }
    if m.species == Species::Panda {
        goals::panda_tick(m, w, s);
        panda_sneeze_tick(m);
    }
    if m.species == Species::Armadillo && armadillo_ai_step(m, s) {
        return;
    }
    // `Wolf` в позе сидения (`isOrderedToSit`): цели и навигация стоят.
    if m.sitting {
        m.nav.stop();
        m.move_ctl.op = path::MoveOp::Wait;
        m.move_ctl.speed = 0.0;
        m.move_ctl.strafe_fwd = 0.0;
        m.move_ctl.strafe_right = 0.0;
        m.zza = 0.0;
        m.xxa = 0.0;
        goals::look_tick(m);
        return;
    }
    if m.species == Species::Bat {
        bat_ai_step(m, w, s);
        return;
    }
    if m.species == Species::Bee {
        // Любовь, корм в руке и родитель важнее цветов; злой пчеле не до них.
        if m.target.is_none() && m.anger_time == 0 && peaceful_goals(m, w, s) {
            m.no_gravity = true;
            let walk = walker(m, w, s.difficulty, false);
            if let Some((to, speed)) = m.nav.tick(w, &walk, m.follow_range()) {
                m.move_ctl.set_wanted(to, speed);
            }
        } else {
            bee_ai_step(m, s);
        }
        path::move_control(m, w, in_water(m, w));
        goals::look_tick(m);
        return;
    }
    if m.species == Species::Dolphin && m.item_target.is_some() {
        dolphin_ai_step(m, w, s.difficulty);
        path::move_control(m, w, in_water(m, w));
        goals::look_tick(m);
        return;
    }
    if m.species == Species::EnderDragon {
        dragon_ai_step(m, w, s);
        return;
    }
    // `Ghast.GhastShootFireballGoal`: заряд растёт, пока цель ближе 64
    // блоков и видна; на 10 — звук, на 20 — шар и `chargeTime = -40`.
    if m.species == Species::Ghast {
        let target = m.target.and_then(|t| s.victim(t));
        let visible = target.is_some_and(|p| {
            dist2(p.pos, m.pos) < 64.0 * 64.0
                && (s.sight)([m.pos[0], m.pos[1] + m.size().1 * 0.5, m.pos[2]], p.eye())
        });
        if visible {
            m.ghast_charge += 1;
            if m.ghast_charge == 10 {
                m.out.push(goals::Out::GhastWarn);
            }
            if m.ghast_charge == 20 {
                if let Some(p) = target {
                    m.out.push(goals::Out::GhastFireball { target: p.uuid });
                }
                m.ghast_charge = -40;
            }
        } else if m.ghast_charge > 0 {
            m.ghast_charge -= 1;
        }
        m.ghast_charging = m.ghast_charge > 10;
    }
    // `SpellcasterIllager.customServerAiStep` и перерыв лекаря у ведьмы.
    m.spell_cast = m.spell_cast.saturating_sub(1);
    m.witch_heal_cooldown = m.witch_heal_cooldown.saturating_sub(1);
    let mut goals = std::mem::take(&mut m.goals);
    let mut targets = std::mem::take(&mut m.targets);
    {
        // Полный проход — на первом тике и через тик (со сдвигом на id), иначе
        // только цели с `requiresUpdateEveryTick`.
        let full = m.tick_count <= 1 || (i64::from(m.tick_count) + i64::from(s.entity_id)) % 2 == 0;
        let mut c = goals::Ctx { w, s };
        for (list, rest) in [(&mut targets, REST_TARGETS), (&mut goals, REST_GOALS)] {
            // `updateControlFlags`: под всадником-мобом остаются только цели.
            if m.resting & rest != 0
                || m.led && rest == REST_GOALS
                || rest == REST_TARGETS && m.stays_calm()
            {
                list.stop_all(m, &mut c);
            } else if full {
                list.tick(m, &mut c);
            } else {
                list.tick_running(false, m, &mut c);
            }
        }
    }
    m.goals = goals;
    m.targets = targets;
    if m.species.holds_anger() {
        update_anger(m, s);
    }
    // `Creaking.checkCanMove`: под взглядом игрока замирает и неуязвим.
    if m.species == Species::Creaking && (m.creaking_observed || m.creaking_tearing > 0) {
        m.vel = [0.0; 3];
        m.zza = 0.0;
        m.xxa = 0.0;
        m.nav.stop();
        m.move_ctl.op = path::MoveOp::Wait;
        goals::look_tick(m);
        return;
    }
    if m.species == Species::Blaze {
        blaze_ai_step(m, s);
    }
    if m.species == Species::Wither {
        wither_step(m, s);
    }
    if matches!(m.species, Species::Guardian | Species::ElderGuardian) {
        guardian_ai_step(m, s);
    }
    if m.species == Species::Shulker {
        shulker_ai_step(m, s);
        goals::look_tick(m);
        return;
    }
    let water = in_water(m, w);
    if matches!(m.species, Species::Squid | Species::GlowSquid) {
        squid::think(m, w, s, water);
        return;
    }
    let walk = walker(m, w, s.difficulty, water);
    if let Some((to, speed)) = m.nav.tick(w, &walk, m.follow_range()) {
        m.move_ctl.set_wanted(to, speed);
    }
    if m.steed.is_some() {
        // Приказ исполнит скакун: у всадника свой только взгляд.
        goals::look_tick(m);
        return;
    }
    if m.species == Species::HappyGhast {
        ghast::happy_step(m, w, s);
    } else if m.species.is_cube() {
        // `CubeMobMoveControl` сам ставит голову и тело; `LookControl` не трогает.
        cube::move_control(m, s.rand);
    } else {
        if m.species == Species::Drowned {
            m.dives = goals::wants_to_swim(m, s, w);
            m.rises = m.seeks_land
                || m.target
                    .and_then(|t| s.victim(t))
                    .is_some_and(|p| p.pos[1] > m.pos[1]);
            m.swims = m.dives && m.eye_in_water && !m.passenger;
        }
        if m.species == Species::Ghast {
            ghast::move_control(m, w, s.rand);
        } else if m.species == Species::Vex {
            vex_move_control(m, s);
        } else if m.species != Species::Panda || m.panda_can_act() {
            // `PandaMoveControl`: сидя, лёжа и в кувырке не управляется.
            path::move_control(m, w, water);
        }
        // `PhantomLookControl.tick` — пустой, `PhantomMoveControl` сам
        // поворачивает тело и голову.
        if m.species != Species::Phantom {
            goals::look_tick(m);
        }
        if m.species == Species::Ghast {
            ghast_face_movement_direction(m, s);
        }
    }
}

/// Проход одного `goalSelector`; `true` — какая-то цель сейчас ведёт моба.
fn peaceful_goals(m: &mut Mob, w: &World, s: &mut Senses) -> bool {
    let mut goals = std::mem::take(&mut m.goals);
    goals.tick(m, &mut goals::Ctx { w, s });
    let busy = goals.running(|_| true);
    m.goals = goals;
    busy
}

/// `Mob.aiStep`: рамка моба, раздутая на 1 блок по XZ, задевает предмет.
fn in_pickup_reach(m: &Mob, i: &GroundItem) -> bool {
    let (w, h) = m.size();
    let range = 1.0 + w / 2.0 + 0.125;
    i.pickup_delay == 0
        && (i.pos[0] - m.pos[0]).abs() < range
        && (i.pos[2] - m.pos[2]).abs() < range
        && i.pos[1] + 0.25 > m.pos[1]
        && i.pos[1] < m.pos[1] + h
}

/// `Mob.aiStep`: ближайший предмет в рамке, раздутой на 1 блок по XZ.
pub(super) fn pickup_near(m: &Mob, items: &[GroundItem]) -> Option<GroundItem> {
    items
        .iter()
        .filter(|i| in_pickup_reach(m, i))
        .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
        .copied()
}

pub fn tick(m: &mut Mob, w: &World, s: &mut Senses) -> bool {
    if m.death_time > 0 {
        // Убитый до своего тика начинает отсчёт с этого же тика.
        if m.just_died > 0 {
            m.just_died -= 1;
        } else {
            m.death_time += 1;
        }
        // `Endermite.aiStep` считает срок и у мёртвого.
        if m.species == Species::Endermite && !m.persistent {
            m.endermite_life = m.endermite_life.saturating_add(1);
        }
        m.xxa = 0.0;
        if m.species == Species::EnderDragon {
            // `EnderDragon.tickDeath`: 200 тиков медленно поднимается.
            m.pos[1] += f64::from(0.1f32);
            return m.death_time >= DRAGON_DEATH_TICKS;
        }
        // `Tadpole.aiStep` растит и мёртвого.
        if m.species == Species::Tadpole && !m.age_locked {
            m.age += 1;
        }
        if !m.no_ai && !m.passenger {
            let _ = travel(m, 0.0, w);
        }
        if matches!(m.species, Species::Squid | Species::GlowSquid) {
            squid::after_move(m, w);
        }
        return m.death_time >= DEATH_TICKS;
    }
    copper_golem_weathering(m);
    m.out.clear();
    if m.species == Species::SulfurCube {
        sulfur::tick_fuse(m);
        if m.discard {
            return false;
        }
    }
    if m.species == Species::Creeper && creeper_tick(m) {
        return true;
    }
    m.tick_count = m.tick_count.wrapping_add(1);
    m.level_now = s.level.now;
    // `Endermite.aiStep`: `Lifetime` растёт, на 2400 моб исчезает.
    if m.species == Species::Endermite {
        if !m.persistent {
            m.endermite_life = m.endermite_life.saturating_add(1);
        }
        if m.endermite_life >= 2400 {
            m.discard = true;
        }
    }
    if m.species == Species::Silverfish && m.silverfish_wake > 0 {
        m.silverfish_wake -= 1;
        if m.silverfish_wake == 0 {
            m.silverfish_wake_ready = true;
        }
    }
    // `PiglinAi`: `ADMIRING_ITEM` истекает через 119 тиков — бартер;
    // `ADMIRING_DISABLED` от удара держится 400 тиков.
    if m.species == Species::Piglin {
        m.piglin_hunted_recently = m.piglin_hunted_recently.saturating_sub(1);
        if m.piglin_admiring_disabled > 0 {
            m.piglin_admiring_disabled -= 1;
        }
        if m.piglin_admiring > 0 {
            m.piglin_admiring -= 1;
        }
        // `StopHoldingItemIfNoLongerAdmiring`.
        if m.piglin_admiring == 0 && !m.no_ai && m.item(1).is_some() {
            m.out.push(Out::PiglinBarter);
        }
    }
    // `Shulker.updatePeekAmount`: 0.05 за тик к raw/100.
    if m.species == Species::Shulker {
        let target = f32::from(m.shulker_peek) * 0.01;
        if m.shulker_peek_amount < target {
            m.shulker_peek_amount = (m.shulker_peek_amount + 0.05).min(target);
        } else if m.shulker_peek_amount > target {
            m.shulker_peek_amount = (m.shulker_peek_amount - 0.05).max(target);
        }
    }
    m.strike = None;
    m.touch_strikes.clear();
    // `LivingEntity.baseTick`: обидчик забывается через 100 тиков.
    if m.last_hurt_by
        .is_some_and(|(_, t)| m.tick_count.wrapping_sub(t) > 100)
    {
        m.last_hurt_by = None;
    }
    // `Mob.serverAiStep`: `++noActionTime`; сбрасывают удар и игрок рядом.
    m.no_action = m.no_action.saturating_add(1);
    if m.species.is_animal() || m.species == Species::SulfurCube {
        // `SkeletonHorse`/`ZombieHorse.canAgeUp` = false; `AgeLocked`
        // (золотой одуванчик) замораживает возраст совсем.
        if !matches!(m.species, Species::SkeletonHorse | Species::ZombieHorse) && !m.age_locked {
            let old_age = m.age;
            // Головастик растёт от нуля вверх (`Tadpole.age`).
            if m.age < 0 || m.species == Species::Tadpole {
                m.age += 1;
            } else if m.age > 0 {
                m.age -= 1;
            }
            if m.species == Species::SulfurCube && old_age < 0 && m.age == 0 {
                m.set_size(2, true);
            }
            if Species::age_crossed_adult(m.species, old_age, m.age) {
                m.out.push(goals::Out::TurtleGrow);
            }
        }
        if m.species == Species::Tadpole && !m.age_locked && m.age >= 24000 {
            m.out.push(goals::Out::TadpoleGrow);
        }
        m.love = (m.love - 1).max(0);
    }
    if m.horse_mouth | m.horse_rearing != 0 {
        m.horse_poses();
    }
    if m.fed_timer > 0 {
        if m.fed_timer % 4 == 0 {
            let (width, height) = m.size();
            let side = || (rand::random::<f64>() * 2.0 - 1.0) * width;
            let (dx, dz) = (side(), side());
            let dy = height * rand::random::<f64>() + 0.5;
            let pos = [m.pos[0] + dx, m.pos[1] + dy, m.pos[2] + dz];
            m.out.push(goals::Out::GrowSparkle(pos));
        }
        m.fed_timer -= 1;
    }
    // `AgeableMob.aiStep`/`Tadpole.aiStep`: `makeAgeLockedParticle` каждый тик,
    // пока идёт 40-тиковая анимация; частица на чётных значениях таймера.
    if m.species.can_age_lock() && m.age_lock_particle_timer > 0 {
        if m.age_lock_particle_timer % 2 == 0 {
            let (width, height) = m.size();
            let rx = (rand::random::<f64>() * 2.0 - 1.0) * width;
            let ry = (rand::random::<f64>() * 2.0 - 1.0) * 0.2 * height
                + height
                + if m.age_locked { 0.2 } else { 0.0 };
            let rz = (rand::random::<f64>() * 2.0 - 1.0) * width;
            m.out.push(goals::Out::AgeLockParticle {
                locked: m.age_locked,
                pos: [m.pos[0] + rx, m.pos[1] + ry, m.pos[2] + rz],
            });
        }
        m.age_lock_particle_timer -= 1;
    }
    if m.species == Species::Fox && !m.no_ai {
        fox_tick(m, s, in_water(m, w));
    }
    // `TraderLlama.maybeDespawn`: неприрученная без поводка исчезает.
    if m.species == Species::TraderLlama && !m.tamed && !m.persistent && m.leash.is_none() {
        m.trader_despawn_delay = m.trader_despawn_delay.saturating_sub(1);
        if m.trader_despawn_delay <= 0 {
            m.discard = true;
        }
    }
    // `SkeletonHorse.aiStep`: `trapTime++ >= 18000`, без имени и поводка.
    if m.species == Species::SkeletonHorse && m.skeleton_trap && !m.persistent {
        if m.skeleton_trap_time >= 18000 {
            m.discard = true;
        }
        m.skeleton_trap_time = m.skeleton_trap_time.saturating_add(1);
    }
    // `SkeletonTrapGoal.canUse`: игрок в 10 блоках снимает ловушку.
    if m.species == Species::SkeletonHorse
        && m.skeleton_trap
        && s.players.iter().any(|p| dist2(p.pos, m.pos) <= 100.0)
    {
        m.skeleton_trap = false;
        m.tamed = true;
        m.persistent = true;
        m.skeleton_trap_time = 0;
        m.out.push(Out::SkeletonTrap);
    }
    // `Camel` DASH: флаг горит 10 тиков, кулдаун 55 тиков.
    if m.species.is_camel() {
        if m.camel_dash_cooldown > 0 {
            m.camel_dash_cooldown -= 1;
        }
        if m.camel_dash_ticks > 0 {
            m.camel_dash_ticks -= 1;
            if m.camel_dash_ticks == 0 {
                m.camel_dash = false;
            }
        }
    }
    if m.species.is_camel() {
        camel::tick(m, w);
    }
    m.bear_growl = m.bear_growl.saturating_sub(1);
    // `ElderGuardian.customServerAiStep`: дом — там, где впервые проснулся.
    if m.species == Species::ElderGuardian && m.home.is_none() && !m.no_ai {
        m.home = Some((m.pos.map(|v| v.floor() as i32), 16));
    }
    // `LivingEntity.updateUsingItem`: лук натягивается.
    if let Some(t) = &mut m.using_item {
        *t += 1;
        let used = *t;
        if kinetic_use(m).is_some() {
            m.out.push(Out::Stab { used });
        }
    } else {
        m.stab_from = None;
    }
    // `LivingEntity.aiStep`: задержка прыжка тает до ИИ.
    m.no_jump_delay = m.no_jump_delay.saturating_sub(1);
    // `applyInput`: ход затухает до ИИ (`WAIT` гасит только `zza`).
    m.xxa = f64::from(m.xxa as f32 * 0.98);
    m.zza = f64::from(m.zza as f32 * 0.98);
    if m.species == Species::Wither && !m.no_ai {
        wither_pull(m, s);
    }
    if m.species == Species::Axolotl {
        axolotl_tick(m, w);
    }
    let nautilus_charging = m.species.is_nautilus() && nautilus::tick(m, w, s);
    // `LivingEntity.aiStep`: малая скорость гаснет до нуля — раньше, чем ИИ
    // толкнёт моба. У дракона `aiStep` свой.
    if m.species != Species::EnderDragon {
        for v in &mut m.vel {
            if v.abs() < 0.003 {
                *v = 0.0;
            }
        }
    }
    if matches!(m.species, Species::Piglin | Species::Hoglin) && !m.no_ai {
        goals::feel(m, s);
    }
    if nautilus_charging {
        // `ChargeAttack` — активность FIGHT: обычные цели и навигация не тикают.
    } else if m.sulfur_filled() {
        m.sulfur_stop();
    } else if m.species == Species::Axolotl && m.axolotl_play_dead > 0 {
        // `PlayDead`: не двигается, пока идёт память `PLAY_DEAD_TICKS`.
        m.zza = 0.0;
        m.xxa = 0.0;
        m.vel = [0.0; 3];
    } else if m.species == Species::Piglin && m.piglin_admiring > 0 {
        // `ADMIRING_ITEM`: пиглин стоит с золотом в левой руке и не воюет.
        m.zza = 0.0;
        m.xxa = 0.0;
        m.nav.stop();
    } else {
        server_ai_step(m, w, s);
    }
    if m.species == Species::Ravager {
        ravager_tick(m);
    }
    // `Rabbit.aiStep`: `moreCarrotTicks -= nextInt(3)` до нуля.
    if m.species == Species::Rabbit && m.alive() && m.more_carrot_ticks > 0 {
        m.more_carrot_ticks = (m.more_carrot_ticks - (rand::random::<u32>() % 3) as i32).max(0);
    }
    // `Rabbit.aiStep`: прыжки во время движения, в панике чаще.
    if m.species == Species::Rabbit && m.alive() && m.on_ground {
        m.rabbit_jump_delay = m.rabbit_jump_delay.saturating_sub(1);
        if m.rabbit_jump_delay == 0 && (m.zza.abs() > 0.01 || m.xxa.abs() > 0.01) {
            m.jump = true;
            m.rabbit_jump_delay = if m.panicking() { 2 } else { 10 };
        }
    }
    if m.species == Species::Pufferfish {
        pufferfish_tick(m, s);
    }
    if m.alive() && !m.no_ai {
        out_of_water(m, w, s);
    }
    // Прыжок: в воде — всплытие (`jumpInLiquid`, +0.04), с земли — не чаще
    // раза в 10 тиков подряд.
    let water = in_water(m, w);
    if m.jump {
        let liquid = water || m.wet.is_some_and(|(_, lava)| lava);
        if liquid && (!m.on_ground || goals::deep_water(m, w)) {
            m.vel[1] += 0.04;
        } else if m.on_ground && m.no_jump_delay == 0 {
            m.vel[1] = m.vel[1].max(jump_power(s.jump_boost));
            m.no_jump_delay = 10;
        }
    } else {
        m.no_jump_delay = 0;
    }
    // `LivingEntity.aiStep`: без `isEffectiveAi` нет и `travel` — моба не
    // двигают ни гравитация, ни удар, а набранная скорость не гаснет.
    let old_y = m.pos[1];
    let blocked = if m.passenger {
        // `Entity.rideTick`: место седоку задаёт транспорт.
        m.vel = [0.0; 3];
        false
    } else if m.no_ai || m.species == Species::EnderDragon {
        // Дракона уже передвинул `dragon_ai_step`.
        m.horizontal_collision
    } else {
        travel(m, m.zza, w)
    };
    m.horizontal_collision = blocked;
    if m.species == Species::Strider {
        strider_float(m, w, old_y);
    }
    // `Squid.aiStep`: и без ИИ тоже.
    if matches!(m.species, Species::Squid | Species::GlowSquid) {
        squid::after_move(m, w);
    }
    m.jump = false;
    // `Spider.tick`: лезет, пока упёрся.
    if matches!(m.species, Species::Spider | Species::CaveSpider) {
        m.climbing = blocked;
    }
    // `Mob.aiStep` → `maybePickUpLoot`: зомби подбирает снаряжение,
    // задевающее его рамку, раздутую на 1 блок.
    if m.species == Species::SulfurCube && !m.no_ai && m.alive() {
        m.sulfur.pickup_timer = m.sulfur.pickup_timer.saturating_sub(1).max(0);
        m.sulfur.push_cooldown = m.sulfur.push_cooldown.saturating_sub(1);
        if m.sulfur_can_pick_up()
            && m.sulfur.pickup_timer <= 0
            && s.mob_griefing
            && let Some(i) = pickup_near(m, s.items)
            && i.swallowable
        {
            m.out.push(Out::Pickup { item: i.id });
        }
    } else if m.species != Species::SulfurCube && m.can_pick_up_loot && m.alive() {
        // Все предметы вокруг и каждый тик: годность решает `wantsToPickUp`.
        if s.mob_griefing {
            for item in s.items {
                if in_pickup_reach(m, item) {
                    m.out.push(Out::Pickup { item: item.id });
                }
            }
        }
    }
    // `playerTouch` идёт со стороны игрока, а не из целей куба: NoAI не глушит ожог.
    if m.species == Species::SulfurCube && m.alive() {
        sulfur::touch_players(m, s.players);
    }
    if m.species.is_cube() {
        cube::after_tick(m);
        // `Player.aiStep` → `Slime.playerTouch`: игрок, чья рамка (раздутая
        // на 1, 0.5, 1) задевает слизня, получает удар, если тот в досягаемости
        // и на виду (`dealDamage`).
        if cube::deals_damage(m) {
            let (wd, h) = m.size();
            let touched: Vec<u128> = s
                .prey
                .iter()
                .filter(|p| matches!(p.kind, PreyKind::Player | PreyKind::IronGolem))
                .filter(|p| {
                    let pw = PLAYER_SIZE.0 / 2.0 + 1.0;
                    (p.pos[0] - m.pos[0]).abs() < pw + wd / 2.0
                        && (p.pos[2] - m.pos[2]).abs() < pw + wd / 2.0
                        && p.pos[1] - 0.5 < m.pos[1] + h
                        && p.pos[1] + PLAYER_SIZE.1 + 0.5 > m.pos[1]
                        && in_reach(m, p)
                        && (s.sight)(m.eye(), p.eye())
                })
                .map(|p| p.uuid)
                .collect();
            m.touch_strikes.extend(touched);
        }
    }
    false
}

/// На суше водный моб бьётся: `AbstractFish.aiStep`, `Dolphin.tick` и
/// `Guardian.aiStep`. Здесь же случайный распад стаи.
fn out_of_water(m: &mut Mob, w: &World, s: &mut Senses) {
    if m.school_size > 1 && ((s.rand)() * 200.0) as i32 == 1 {
        let (wd, h) = m.size();
        let near = s
            .kin
            .iter()
            .filter(|k| {
                k.species == m.species
                    && (k.pos[0] - m.pos[0]).abs() < 8.0 + wd
                    && (k.pos[1] - m.pos[1]).abs() < 8.0 + h
                    && (k.pos[2] - m.pos[2]).abs() < 8.0 + wd
            })
            .count();
        if near <= 1 {
            m.school_size = 1;
        }
    }
    let (side, up, turns) = match m.species {
        Species::Dolphin if m.moistness < 2400 => (0.2, 0.5, true),
        Species::Guardian | Species::ElderGuardian => (0.4, 0.5, true),
        Species::Tadpole => (0.05, f64::from(0.4f32), false),
        s if s.is_schooling_fish() => (0.05, f64::from(0.4f32), false),
        _ => return,
    };
    if !m.on_ground || in_water(m, w) {
        return;
    }
    m.vel[0] += ((s.rand)() * 2.0 - 1.0) * side;
    m.vel[1] += up;
    m.vel[2] += ((s.rand)() * 2.0 - 1.0) * side;
    m.on_ground = false;
    if turns {
        m.yaw = ((s.rand)() * 360.0) as f32;
    }
    let flop = match m.species {
        Species::Cod => "minecraft:entity.cod.flop",
        Species::Salmon => "minecraft:entity.salmon.flop",
        Species::TropicalFish => "minecraft:entity.tropical_fish.flop",
        Species::Pufferfish => "minecraft:entity.puffer_fish.flop",
        Species::Tadpole => "minecraft:entity.tadpole.flop",
        Species::Guardian => "minecraft:entity.guardian.flop",
        Species::ElderGuardian => "minecraft:entity.elder_guardian.flop",
        _ => return,
    };
    m.out.push(Out::Sound(flop, 1.0));
}

/// `Fox.tick` и часть `aiStep`: когда поза сбрасывается сама.
fn fox_tick(m: &mut Mob, s: &mut Senses, water: bool) {
    if water || m.target.is_some() || s.level.thunder {
        m.set_fox_flag(crate::FOX_SLEEPING, false);
    }
    if water || m.fox_flag(crate::FOX_SLEEPING) {
        m.set_fox_flag(crate::FOX_SITTING, false);
    }
    if m.target.is_none() {
        m.set_fox_flag(crate::FOX_CROUCHING | crate::FOX_INTERESTED, false);
    }
    m.fox_crouch = if m.fox_flag(crate::FOX_CROUCHING) {
        (m.fox_crouch + 1).min(goals::FOX_CROUCHED)
    } else {
        0
    };
    if m.fox_flag(crate::FOX_SLEEPING) {
        m.jump = false;
        m.xxa = 0.0;
        m.zza = 0.0;
    }
}
