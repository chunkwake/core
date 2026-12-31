//! `Goal.canContinueToUse`.

use super::*;

pub(super) fn can_continue(g: &mut Goal, m: &mut Mob, c: &mut Ctx) -> bool {
    match g {
        Goal::Aqua(a) => a.can_continue(m, c),
        Goal::Errand(e) => e.can_continue(m, c),
        Goal::Fox(f) => f.can_continue(m, c),
        Goal::Panda(p) => p.can_continue(m, c),
        Goal::Visit(v) => v.can_continue(m, c),
        Goal::Bee(b) => b.can_continue(m, c),
        Goal::OfferFlower { ticks, .. } => *ticks > 0,
        Goal::Breeze(_) => true,
        Goal::Roam(_) => m.target.is_none(),
        Goal::Muse(g) => g.may(m),
        Goal::Retreat => nether::may_retreat(m, c),
        Goal::Shun { .. } => !m.nav.is_done(),
        Goal::Covet(g) => g.can_continue(m, c),
        Goal::PiglinLife(_) => m.target.is_none(),
        Goal::Spell(s) => s.can_continue(m, c),
        Goal::Lob(l) => l.can_continue(m, c),
        Goal::HeadHome { .. } => !m.nav.is_done(),
        // `closeDoor = false`: дверь отпускают сразу.
        Goal::PushDoor { .. } => false,
        Goal::Spear(g) => g.can_continue(m, c),
        Goal::Lance(g) => g.able(m, c).is_some(),
        Goal::Spellcast => m.spell_cast > 0,
        Goal::FloatAround { .. } => false,
        Goal::GhastTempt { .. } => can_use(g, m, c),
        // `AnimalPanic`: 100–120 тиков, точку за точкой.
        Goal::Panic { .. } if brained(m.species) => m.tick_count <= m.panic_end,
        Goal::Panic { .. } => {
            if m.panda_flag(crate::PANDA_SITTING) {
                m.nav.stop();
            }
            !m.nav.is_done()
        }
        Goal::Stroll { .. } => !m.nav.is_done(),
        Goal::DrownedToWater { .. } => !m.nav.is_done(),
        Goal::DrownedTrident { .. } => {
            let alive = m.target.is_some_and(|t| target_prey(m, c, t).is_some());
            alive && (m.throws || !m.nav.is_done())
        }
        Goal::DrownedToBeach {
            block,
            tries,
            max_stay,
            ..
        } => *tries >= -*max_stay && *tries <= 1200 && beach_ok(c, *block),
        Goal::DrownedSwimUp { stuck } => {
            !*stuck && night_swim(m, c) && m.pos[1] < sea_level(m, c) - 2.0
        }
        Goal::WitherCharge => m.wither_invul > 0,
        Goal::WitherSkulls { .. } => m.target.is_some_and(|t| c.prey(t).is_some()),
        Goal::MoveBackToVillage { .. } | Goal::GolemStroll { .. } | Goal::FlyingStroll { .. } => {
            !m.nav.is_done() && !m.ridden
        }
        Goal::RunCrazy { .. } => !m.tamed && !m.nav.is_done() && m.ridden,
        Goal::MoveTowardsTarget { within, .. } => {
            !m.nav.is_done()
                && m.target
                    .and_then(|t| target_prey(m, c, t))
                    .is_some_and(|p| dist2(p.pos, m.pos) < *within * *within)
        }
        Goal::DefendVillage { tg, .. } => target_continue(tg, false, m, c),
        Goal::AngryPlayer { tg }
            if m.species == Species::Bee && (!stings(m) || m.target.is_none()) =>
        {
            tg.target_mob = None;
            false
        }
        Goal::AngryPlayer { tg } => target_continue(tg, true, m, c),
        Goal::EndermanLook { pending, tg, .. } => {
            if let Some(uuid) = *pending {
                let seen = c.player(uuid).filter(|_| enrages(m, c, uuid));
                if let Some(p) = &seen {
                    look_at(m, p, 10.0, 10.0);
                }
                return seen.is_some();
            }
            // Дальность и стены уже не важны: погоню сбивает только смерть цели.
            tg.target_mob
                .is_some_and(|uuid| target_prey(m, c, uuid).is_some())
                || target_continue(tg, false, m, c)
        }
        Goal::EndermanFreeze | Goal::EndermanHands { .. } => can_use(g, m, c),
        Goal::ResetAnger { .. } => false,
        Goal::SilverfishMerge { pos, .. } => pos.is_none() && !m.nav.is_done(),
        // `LlamaFollowCaravanGoal.canContinueToUse`: голова жива, цепочка
        // заканчивается поводком; дальше 26 блоков лама ускоряется.
        Goal::LlamaCaravan { speed, dist_check } => {
            let Some(head) = m.caravan_head else {
                return false;
            };
            let Some(h) = c.kin(head) else {
                return false;
            };
            if !first_is_leashed(c, c.s.entity_id, 0) {
                return false;
            }
            if dist2(m.pos, h.pos) > 676.0 {
                if *speed <= 3.0 {
                    *speed *= 1.2;
                    *dist_check = reduced(40);
                    return true;
                }
                if *dist_check == 0 {
                    return false;
                }
            }
            if *dist_check > 0 {
                *dist_check -= 1;
            }
            true
        }
        Goal::Breed {
            partner, love_time, ..
        } => partner
            .and_then(|id| c.kin(id))
            .is_some_and(|k| k.in_love && *love_time < 60 && !k.panicking),
        Goal::FollowParent { parent, .. } => {
            m.age < 0
                && parent.and_then(|id| c.kin(id)).is_some_and(|k| {
                    let d = dist2(m.pos, k.pos);
                    // `BabyFollowAdult`: подходит на четыре блока.
                    if brained(m.species) {
                        (16.0..289.0).contains(&d)
                    } else {
                        (9.0..=256.0).contains(&d)
                    }
                })
        }
        Goal::FollowOwner { stop, .. } => {
            m.tamed
                && !m.sitting
                && !m.passenger
                && m.leash.is_none()
                && !m.nav.is_done()
                && m.owner
                    .and_then(|o| c.player(o))
                    .is_some_and(|p| dist2(m.pos, p.pos) > *stop * *stop)
        }
        Goal::LookAtPlayer { range, at, time } => {
            if m.species == Species::CopperGolem && m.transport_active() {
                return false;
            }
            at.and_then(|u| c.player(u))
                .is_some_and(|p| dist2(m.pos, p.pos) <= *range * *range && *time > 0)
        }
        Goal::LookAround { time, .. } => *time >= 0,
        Goal::EatBlock { tick } => *tick > 0,
        Goal::RandomStand { time } => {
            *time > 0 && !m.horse_saddle && !m.ridden && !m.is_baby() && !m.horse_eating
        }
        Goal::FoxEatBerries {
            target,
            try_ticks,
            max_stay,
            ..
        } => {
            target.is_some_and(|p| berry_valid(c, p))
                && *try_ticks >= -*max_stay
                && *try_ticks <= 1200
        }
        Goal::FoxSearchForItems { target } => {
            m.equipment[0].is_none()
                && fox_can_move(m)
                && target.is_some_and(|id| c.s.items.iter().any(|i| i.id == id))
        }
        Goal::RabbitRaidGarden {
            target,
            try_ticks,
            max_stay,
            can_raid,
            ..
        } => {
            *can_raid
                && target.is_some_and(|p| c.info(p).carrot_age == Some(7))
                && *try_ticks >= -*max_stay
                && *try_ticks <= 1200
        }
        Goal::Melee(_) if m.species == Species::Bee && !stings(m) => false,
        Goal::Melee(g) => {
            if g.spider && mob_brightness(m, c) >= 0.5 && c.next_int(100) == 0 {
                m.target = None;
                return false;
            }
            // Творческий и наблюдатель — не добыча. Без `follow` — пока не дошли.
            m.target
                .and_then(|t| target_prey(m, c, t))
                .is_some_and(|p| drowned_ok(m, c, &p))
                && (g.follow || !m.nav.is_done())
        }
        Goal::PandaSneeze => false,
        Goal::FrogTongue {
            target, time, left, ..
        } => target.and_then(|t| c.prey(t)).is_some() && *time <= 10 && *left > 0,
        Goal::SnifferDig { phase, .. } => *phase < 6 && m.target.is_none(),
        Goal::TurtleLayEgg { time, .. } => m.turtle_has_egg && (*time > 0 || !m.turtle_laying),
        Goal::TurtleGoWater { target, tries, .. } => {
            !crate::in_water(m, c.w) && *tries <= 1200 && target.is_some_and(|p| (c.w.water)(p))
        }
        Goal::TurtleGoHome { stuck, tries } => {
            !m.near_home(7.0) && !*stuck && *tries <= reduced(600)
        }
        Goal::TurtleTravel { stuck } => {
            !m.nav.is_done() && !*stuck && !m.turtle_going_home && m.love == 0 && !m.turtle_has_egg
        }
        Goal::NearestPlayer { tg, .. } => target_continue(tg, true, m, c),
        Goal::HurtBy { .. } if panda_calmed(m) => {
            m.target = None;
            false
        }
        // `BeeHurtByOtherGoal`: остыла — цель забыта.
        Goal::HurtBy { .. } if m.species == Species::Bee && m.anger_time == 0 => false,
        Goal::HurtBy { tg, .. } => target_continue(tg, true, m, c),
        Goal::NearestPrey { see, tg, .. } => target_continue(tg, *see, m, c),
        Goal::NearestOfKind { see, tg, .. } => target_continue(tg, *see, m, c),
        Goal::HuntHoglin { tg } => target_continue(tg, true, m, c),
        Goal::DefendTrusted { tg, .. } => target_continue(tg, false, m, c),
        Goal::TraderDefend { tg, .. } => target_continue(tg, false, m, c),
        Goal::AvoidPlayer { .. } => {
            (m.species != Species::Ocelot || !m.ocelot_trusting) && !m.nav.is_done()
        }
        Goal::AvoidKin { .. } => !m.nav.is_done(),
        Goal::OcelotAttack { target, .. } => {
            target
                .and_then(|t| c.prey(t))
                .is_some_and(|p| dist2(m.pos, p.pos) <= 225.0)
                && (!m.nav.is_done() || m.target.is_some())
        }
        Goal::GoatRam {
            target,
            prepare,
            ram,
            ..
        } => {
            target
                .and_then(|t| c.prey(t))
                .is_some_and(|p| dist2(m.pos, p.pos) <= 256.0)
                && (*prepare > 0 || *ram < 60)
        }
        Goal::LongJump(jump) => jump.can_continue(m, c),
        Goal::Croak { left } => *left > 0,
        Goal::Shore(_) => !m.nav.is_done(),
        Goal::StriderLava { target } => {
            let feet = m.pos.map(|v| v.floor() as i32);
            path::cell(c.w, feet).kind != path::PathType::Lava
                && target.is_some_and(|p| path::cell(c.w, p).kind == path::PathType::Lava)
        }
        Goal::AllayPickup { target, .. } => {
            m.equipment[0].is_some_and(|s| s.count < 64)
                && target.is_some_and(|id| c.s.items.iter().any(|g| g.id == id))
        }
        Goal::AllayDeliver { .. } => can_use(g, m, c),
        // `StayCloseToTarget(closeEnough 4)`: летит, пока не подойдёт.
        Goal::AllayFollow { .. } => allay_target(m, c).is_some_and(|to| !allay_close(m, to)),
        Goal::RangedBow(_) => (m.target.is_some() || !m.nav.is_done()) && crate::holds_bow(m),
        Goal::LlamaSpit { .. } => m.target.is_some(),
        Goal::ZombieThrow { .. } => zombie_throws(m, c, true),
        Goal::RangedCrossbow(_) => m.target.is_some() && crate::holds_crossbow(m),
        Goal::Patrol { cooldown_until, .. } => patrol_can_use(m, *cooldown_until),
        Goal::FleeSun { .. } => !m.nav.is_done(),
        Goal::Leap { .. } => !m.on_ground,
        Goal::CubeAttack { tired } => {
            m.vetoed & crate::VETO_ATTACK == 0 && m.target.and_then(|t| c.prey(t)).is_some() && {
                *tired -= 1;
                *tired > 0
            }
        }
        Goal::CubeFloat | Goal::CubeRandomDir { .. } | Goal::CubeKeepJumping => can_use(g, m, c),
        Goal::SulfurTempt { player, .. } => {
            let baby = m.is_baby();
            let nearest =
                c.s.tempters
                    .iter()
                    .filter(|t| {
                        t.kind
                            == if baby {
                                crate::TEMPER_FOOD
                            } else {
                                crate::TEMPER_SWALLOW
                            }
                    })
                    .filter(|t| dist2(t.pos, m.pos) <= 8.0 * 8.0)
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
                    .copied();
            if let Some(p) = nearest {
                *player = Some(p);
                true
            } else {
                false
            }
        }
        Goal::SulfurSearch { target } => target.is_some_and(|id| {
            c.s.items.iter().any(|i| {
                i.id == id
                    && i.swallowable
                    && i.pickup_delay == 0
                    && (i.pos[0] - m.pos[0]).abs() <= 8.0 + m.size().0 / 2.0
                    && (i.pos[1] - m.pos[1]).abs() <= 8.0 + m.size().1 / 2.0
                    && (i.pos[2] - m.pos[2]).abs() <= 8.0 + m.size().0 / 2.0
            })
        }),
        Goal::BreakDoor(g) => {
            let Some(door) = g.door else {
                return false;
            };
            // `BreakDoorGoal.canContinueToUse`: 240 тиков, дверь ещё закрыта,
            // моб рядом, сложность всё ещё подходит, а набег идёт.
            g.break_time <= 240
                && !door_open(c.w, door)
                && door_close(m.pos, door)
                && door_difficulty(m.species, c.s.difficulty)
                && (m.species != Species::Vindicator || m.raider_raid_active)
        }
        // `TemptGoal.canContinueToUse`: при `canScare` игрок в 6 блоках не
        // должен сдвинуться больше 0.1 или повернуть больше 5°; иначе цель
        // останавливается (`stop` ставит `calmDown`). `OcelotTemptGoal`
        // пугается только без доверия.
        Goal::Tempt {
            player,
            can_scare,
            anchor,
            ..
        } => {
            let Some(p) = *player else {
                return false;
            };
            // В ванили `player` — живая ссылка на игрока: перед проверкой
            // `canScare` освежаем снимок позиции и поворота из темптеров.
            if let Some(cur) =
                c.s.tempters
                    .iter()
                    .filter(|t| dist2(t.pos, m.pos) <= 100.0)
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
                    .copied()
            {
                *player = Some(cur);
            }
            let p = *player.as_ref().unwrap_or(&p);
            let scare = *can_scare && !(m.species == Species::Ocelot && m.ocelot_trusting);
            if scare {
                if dist2(m.pos, p.pos) < 36.0 {
                    if let Some(a) = *anchor {
                        let moved = (p.pos[0] - a.pos[0]).powi(2)
                            + (p.pos[1] - a.pos[1]).powi(2)
                            + (p.pos[2] - a.pos[2]).powi(2);
                        if moved > 0.01
                            || (p.pitch - a.pitch).abs() > 5.0
                            || (p.yaw - a.yaw).abs() > 5.0
                        {
                            return false;
                        }
                    }
                } else if let Some(a) = anchor.as_mut() {
                    a.pos = p.pos;
                }
                if let Some(a) = anchor.as_mut() {
                    a.pitch = p.pitch;
                    a.yaw = p.yaw;
                }
            }
            can_use(g, m, c)
        }
        // `CatLieOnBlockGoal.shouldContinue`: остаётся лежать, пока цель жива.
        Goal::CatLieOnBlock => {
            m.species == Species::Cat && m.tamed && !m.sitting && m.cat_lie_target.is_some()
        }
        // `CatSitOnBlockGoal` после посадки держит позу до остановки.
        Goal::CatSitOnBlock => {
            m.species == Species::Cat && m.tamed && m.cat_sit_target.is_some() && !m.sitting
        }
        // `ObtainRaidLeaderBannerGoal.canContinueToUse`: предмет жив, путь не
        // закончен и капитан всё ещё нужен.
        Goal::ObtainBanner { item } => {
            !cannot_pick_up_banner(m)
                && !m.nav.is_done()
                && item.is_some_and(|id| {
                    c.s.items
                        .iter()
                        .any(|i| i.id == id && i.ominous_banner && i.pickup_delay == 0)
                })
        }
        // `PathfindToRaidGoal.shouldContinue`: идти, пока рейд зовёт (даже с целью).
        Goal::RaidPathfind { .. } => m.species.is_raider() && m.raider_raid_calling,
        Goal::RaidMoveVillage { poi, stuck, .. } => {
            !m.nav.is_done()
                && m.target.is_none()
                && !*stuck
                && poi.is_some_and(|p| !closer_to_block(m.pos, p, m.size().0 + 1.0))
        }
        Goal::RaidCelebration => {
            m.species.is_raider() && m.alive() && m.target.is_none() && m.raider_raid_lost
        }
        // `Phantom.PhantomAttackPlayerTargetGoal.canContinueToUse`: цель жива,
        // видна и не союзник (`canAttack(DEFAULT)`); `stop` цель не сбрасывает.
        Goal::PhantomTarget { found, .. } => {
            let Some(t) = m.target.or(*found) else {
                return false;
            };
            c.s.prey
                .iter()
                .find(|p| p.uuid == t)
                .is_some_and(|p| !mob_allied(c, p.uuid) && c.sees(m, p))
        }
        // `Phantom.PhantomSweepAttackGoal.canContinueToUse`: цель жива и не
        // в творческом/наблюдателе, фаза SWOOP; раз в 20 тиков ищет кошек в
        // 16 блоках (`Cat.hiss()`), при кошке пикирование прекращается.
        Goal::PhantomSweepAttack {
            cat_search_tick,
            scared,
        } => {
            if m.target.and_then(|t| c.prey(t)).is_none() {
                return false;
            }
            if !(m.target.is_some() && m.phantom_phase == crate::PHANTOM_SWOOP) {
                return false;
            }
            if m.tick_count > *cat_search_tick {
                *cat_search_tick = m.tick_count.wrapping_add(20);
                let (w, h) = m.size();
                let mut found = false;
                for k in c.s.kin.iter().filter(|k| k.species == Species::Cat) {
                    if (k.pos[0] - m.pos[0]).abs() <= w / 2.0 + 16.0
                        && (k.pos[2] - m.pos[2]).abs() <= w / 2.0 + 16.0
                        && k.pos[1] >= m.pos[1] - 16.0
                        && k.pos[1] <= m.pos[1] + h + 16.0
                    {
                        found = true;
                        m.out.push(Out::CatHiss(k.id));
                    }
                }
                *scared = found;
            }
            !*scared
        }
        // `Phantom.PhantomAttackStrategyGoal` и
        // `PhantomCircleAroundAnchorGoal` не переопределяют
        // `canContinueToUse` — это снова `canUse`.
        Goal::PhantomAttackStrategy { .. } | Goal::PhantomCircleAroundAnchor { .. } => {
            can_use(g, m, c)
        }
        // `Goal.canContinueToUse` по умолчанию — снова `canUse`.
        Goal::Float
        | Goal::Swell { .. }
        | Goal::RestrictSun
        | Goal::HoldGround { .. }
        | Goal::CatRelax => can_use(g, m, c),
    }
}
