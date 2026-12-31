//! `Goal.stop`.

use super::*;

pub(super) fn stop(g: &mut Goal, m: &mut Mob, c: &mut Ctx) {
    match g {
        Goal::Aqua(a) => a.stop(m),
        Goal::Errand(e) => e.stop(m),
        Goal::Fox(f) => f.stop(m, c),
        Goal::Panda(p) => p.stop(m, c),
        Goal::Visit(v) => v.stop(m),
        Goal::Bee(b) => b.stop(m),
        Goal::OfferFlower { ticks, target } => {
            m.out.push(Out::OfferFlower(false));
            let taker = target.take().and_then(|t| c.anyone(t));
            if *ticks == 0
                && let Some(p) = taker
                && p.species == Some(Species::CopperGolem)
                && gift_reaches(m, &p)
            {
                m.out.push(Out::GiveFlower(p.uuid));
            }
        }
        Goal::Breeze(g) => g.stop(m),
        Goal::Roam(_) | Goal::Retreat | Goal::Shun { .. } => m.nav.stop(),
        Goal::Covet(_) => {
            m.nav.stop();
            m.mood.covets = false;
        }
        Goal::PiglinLife(g) => g.stop(m),
        Goal::Muse(g) => g.stop(m),
        Goal::Spell(s) => s.stop(),
        Goal::Lob(l) => l.stop(),
        Goal::HeadHome { .. } => {}
        Goal::PushDoor { door } => m.out.push(Out::SwingDoor {
            at: *door,
            open: false,
        }),
        Goal::Spear(g) => g.stop(m),
        Goal::Lance(g) => g.stop(m),
        Goal::Spellcast => m.evoker_spell = 0,
        // `LlamaFollowCaravanGoal.stop`: покинуть караван.
        Goal::LlamaCaravan { speed, .. } => {
            if let Some(head) = m.caravan_head.take() {
                m.out.push(Out::LlamaLeaveCaravan { head });
            }
            m.nav.stop();
            *speed = 2.1;
        }
        Goal::Breed {
            partner, love_time, ..
        } => {
            *partner = None;
            *love_time = 0;
        }
        Goal::Tempt {
            calm_down,
            player,
            anchor,
            ..
        } => {
            *player = None;
            *anchor = None;
            m.nav.stop();
            *calm_down = reduced(100);
        }
        Goal::FollowParent { parent, .. } => *parent = None,
        Goal::FollowOwner { .. } => m.nav.stop(),
        Goal::Stroll { .. }
        | Goal::MoveBackToVillage { .. }
        | Goal::GolemStroll { .. }
        | Goal::FlyingStroll { .. }
        | Goal::SilverfishMerge { .. } => m.nav.stop(),
        Goal::RunCrazy { .. } | Goal::MoveTowardsTarget { .. } | Goal::ResetAnger { .. } => {}
        Goal::LookAtPlayer { at, .. } => *at = None,
        Goal::EatBlock { tick } => {
            *tick = 0;
            m.horse_eating = false;
        }
        Goal::RandomStand { time } => {
            *time = 0;
            m.horse_standing = false;
        }
        Goal::Melee(_) => {
            m.bear_standing = false;
            // Творческий или наблюдатель — цель сбрасывается.
            if m.target.is_some_and(|t| target_prey(m, c, t).is_none()) {
                m.target = None;
            }
            m.aggressive = false;
            m.nav.stop();
        }
        Goal::NearestPlayer { tg, .. }
        | Goal::HurtBy { tg, .. }
        | Goal::DefendVillage { tg, .. }
        | Goal::AngryPlayer { tg }
        | Goal::NearestPrey { tg, .. }
        | Goal::NearestOfKind { tg, .. }
        | Goal::HuntHoglin { tg } => {
            m.target = None;
            tg.target_mob = None;
        }
        Goal::EndermanLook { pending, tg, .. } => {
            *pending = None;
            m.target = None;
            m.enderman_stared = false;
            tg.target_mob = None;
        }
        Goal::EndermanFreeze | Goal::EndermanHands { .. } => {}
        Goal::DefendTrusted { tg, .. } => {
            m.target = None;
            tg.target_mob = None;
            m.set_fox_flag(crate::FOX_DEFENDING, false);
        }
        Goal::TraderDefend { tg, .. } => {
            m.target = None;
            tg.target_mob = None;
        }
        Goal::OcelotAttack { target, .. } => {
            *target = None;
            m.nav.stop();
        }
        Goal::FrogTongue { target, .. } => {
            if target.is_some() {
                m.out.push(Out::FrogTongue(None));
            }
            m.pose = crate::POSE_STANDING;
            *target = None;
        }
        Goal::SnifferDig {
            cooldown, target, ..
        } => {
            m.sniffer_state = crate::SNIFFER_IDLING;
            m.sniffer_seed_tick = 0;
            *target = None;
            if *cooldown <= 0 {
                *cooldown = crate::SNIFFER_DIG_COOLDOWN;
            }
        }
        Goal::TurtleLayEgg { cooldown, .. } => {
            m.turtle_laying = false;
            m.nav.stop();
            if *cooldown <= 0 {
                *cooldown = 600;
            }
        }
        Goal::TurtleGoWater { target, .. } => *target = None,
        Goal::TurtleGoHome { .. } => m.turtle_going_home = false,
        Goal::TurtleTravel { .. } => m.turtle_travel = None,
        Goal::GoatRam {
            cooldown, target, ..
        } => {
            *target = None;
            if *cooldown <= 0 {
                *cooldown = goat_ram_cooldown(m, c);
            }
            m.nav.stop();
        }
        Goal::LongJump(jump) => jump.stop(m, c),
        Goal::Croak { .. } => m.pose = crate::POSE_STANDING,
        Goal::Shore(_) => m.nav.stop(),
        Goal::Swell { target } => *target = None,
        Goal::RangedBow(g) => {
            m.aggressive = false;
            g.see_time = 0;
            g.attack_time = -1;
            m.using_item = None;
        }
        Goal::WitherCharge | Goal::DrownedToWater { .. } | Goal::DrownedToBeach { .. } => {}
        Goal::DrownedSwimUp { .. } => m.seeks_land = false,
        Goal::DrownedTrident {
            attack_time,
            see_time,
        } => {
            *attack_time = -1;
            *see_time = 0;
            m.using_item = None;
            m.aggressive = false;
        }
        Goal::WitherSkulls {
            attack_time,
            see_time,
        } => {
            *attack_time = -1;
            *see_time = 0;
        }
        Goal::LlamaSpit {
            attack_time,
            see_time,
        } => {
            *attack_time = -1;
            *see_time = 0;
            m.aggressive = false;
        }
        Goal::ZombieThrow { attack_time } => {
            *attack_time = -1;
            m.aggressive = false;
        }
        // `RangedCrossbowAttackGoal.stop`: цель сбрасывается, заряд — нет.
        Goal::RangedCrossbow(g) => {
            m.aggressive = false;
            m.target = None;
            g.see_time = 0;
            m.using_item = None;
            m.crossbow_charging = false;
        }
        // `HoldGroundAttackGoal.stop`: снова крик союзникам, те и сам
        // разбойник переходят в агрессивное состояние.
        Goal::HoldGround { .. } => {
            m.nav.stop();
            if let Some(target) = m.target {
                m.out.push(Out::RaiderShout {
                    target,
                    attacking: true,
                });
                m.aggressive = true;
            }
        }
        // `CatRelaxOnOwnerGoal.stop`: сбросить позу и таймер; если владелец
        // проспал 100 тиков — утренний подарок.
        Goal::CatRelax => {
            m.cat_lying = false;
            m.cat_relaxed = false;
            m.cat_relax_ticks = 0;
            let gift = m.cat_relax_owner_slept;
            m.cat_relax_owner_slept = false;
            if gift {
                m.out.push(Out::CatMorningGift);
            }
            m.nav.stop();
        }
        Goal::CatSitOnBlock => {
            m.nav.stop();
            m.sitting = false;
            if m.cat_sit_target.take().is_some() {
                m.cat_sit_next = m.tick_count.saturating_add(40);
            }
        }
        Goal::CatLieOnBlock => {
            m.nav.stop();
            m.cat_lying = false;
            if m.cat_lie_target.take().is_some() {
                m.cat_lie_next = m.tick_count.saturating_add(40);
            }
        }
        Goal::RestrictSun => m.nav.avoid_sun = false,
        Goal::BreakDoor(g) => {
            // `BreakDoorGoal.stop`: убрать сетку ломания.
            if let Some(door) = g.door {
                m.out.push(Out::DoorBreakProgress {
                    pos: door,
                    progress: -1,
                });
            }
            g.door = None;
        }
        Goal::StriderLava { target } => {
            *target = None;
            m.nav.stop();
        }
        Goal::AllayPickup { target, .. } => {
            *target = None;
            m.nav.stop();
        }
        Goal::AllayDeliver { .. } | Goal::AllayFollow { .. } => m.nav.stop(),
        Goal::RaidPathfind { .. } => {}
        Goal::ObtainBanner { item } => *item = None,
        Goal::RaidMoveVillage { poi, visited, .. } => {
            if let Some(p) = *poi
                && closer_to_block(m.pos, p, 1.0)
            {
                visited.push(p);
            }
            *poi = None;
        }
        Goal::RaidCelebration => m.raider_celebrating = false,
        Goal::Float
        | Goal::Panic { .. }
        | Goal::LookAround { .. }
        | Goal::AvoidPlayer { .. }
        | Goal::AvoidKin { .. }
        | Goal::FoxEatBerries { .. }
        | Goal::FoxSearchForItems { .. }
        | Goal::RabbitRaidGarden { .. }
        | Goal::FleeSun { .. }
        | Goal::Leap { .. }
        | Goal::CubeFloat
        | Goal::CubeAttack { .. }
        | Goal::CubeRandomDir { .. }
        | Goal::CubeKeepJumping
        | Goal::PandaSneeze
        | Goal::Patrol { .. } => {}
        Goal::SulfurSearch { .. } => {}
        Goal::FloatAround { .. } => {}
        Goal::GhastTempt { calm_down, player } => {
            *player = None;
            m.move_ctl.op = path::MoveOp::Wait;
            *calm_down = reduced(100);
        }
        Goal::SulfurTempt {
            calm_down, player, ..
        } => {
            *player = None;
            *calm_down = reduced(100);
            m.cube.set_wanted_movement(0.0);
            m.cube.move_to = true;
        }
        Goal::PhantomTarget { found, .. } => *found = None,
        // `PhantomAttackStrategyGoal.stop`: якорь — на высотной карте над
        // прежней колонкой плюс 10..29 блоков.
        Goal::PhantomAttackStrategy { .. } => {
            if let Some(anchor) = m.phantom_anchor {
                let h = phantom_heightmap_pos(c, anchor);
                m.phantom_anchor = Some([h[0], h[1] + 10 + c.next_int(20), h[2]]);
            }
        }
        // `PhantomSweepAttackGoal.stop`: цель сбрасывается, фаза CIRCLE.
        Goal::PhantomSweepAttack { .. } => {
            m.target = None;
            m.phantom_phase = crate::PHANTOM_CIRCLE;
        }
        // `PhantomCircleAroundAnchorGoal` своего `stop` не имеет.
        Goal::PhantomCircleAroundAnchor { .. } => {}
    }
}
