//! `Goal.start`.

use super::*;

pub(super) fn start(g: &mut Goal, m: &mut Mob, c: &mut Ctx) {
    match g {
        Goal::Aqua(a) => a.start(m, c),
        Goal::Errand(e) => e.start(m, c),
        Goal::Fox(f) => f.start(m, c),
        Goal::Panda(p) => p.start(m, c),
        Goal::Visit(v) => v.start(m, c),
        Goal::Bee(b) => b.start(m, c),
        Goal::OfferFlower { ticks, .. } => {
            *ticks = reduced(400);
            m.out.push(Out::OfferFlower(true));
        }
        Goal::Breeze(_) | Goal::Roam(_) | Goal::Muse(_) | Goal::PiglinLife(_) => {}
        Goal::Retreat => m.nav.stop(),
        Goal::Shun { to, speed } => {
            let (to, speed) = (*to, *speed);
            move_to(m, c, to, 0, speed);
        }
        Goal::Covet(_) => {
            m.nav.stop();
            m.mood.covets = true;
        }
        Goal::Spell(s) => s.start(m),
        Goal::Lob(_) => {}
        Goal::HeadHome { to } => {
            let to = *to;
            move_to(m, c, to, 1, 1.0);
        }
        Goal::PushDoor { door } => m.out.push(Out::SwingDoor {
            at: *door,
            open: true,
        }),
        Goal::Spear(g) => g.start(m),
        Goal::Lance(_) => m.aggressive = true,
        Goal::Spellcast => m.nav.stop(),
        Goal::Panic { speed, to } => {
            let (speed, to) = (*speed, *to);
            m.panic_end = m.tick_count + 100 + c.next_int(21) as u32;
            move_to(m, c, to, 1, speed);
        }
        // `LlamaFollowCaravanGoal.joinCaravan` уже случился в `canUse`.
        Goal::LlamaCaravan { dist_check, .. } => *dist_check = 0,
        Goal::FollowParent { recalc, .. } => {
            if m.species == Species::Fox {
                fox::fox_clear(m);
            }
            *recalc = 0;
        }
        // Путь прокладывает `tick`, а до него цель не должна отпасть.
        Goal::FollowOwner { recalc, .. } => *recalc = 0,
        Goal::DefendVillage { foe, tg } => {
            m.target = *foe;
            tg.unseen = 0;
        }
        Goal::AngryPlayer { tg } => {
            m.target = tg.target_mob;
            tg.unseen = 0;
        }
        Goal::EndermanLook { aggro, tg, .. } => {
            *aggro = reduced(5);
            tg.unseen = 0;
            m.enderman_chase = 0;
            m.enderman_stared = true;
        }
        Goal::EndermanFreeze => m.nav.stop(),
        Goal::EndermanHands { .. } => {}
        Goal::ResetAnger { alert, timestamp } => {
            *timestamp = m.last_hurt_by.map_or(0, |(_, at)| at);
            m.forget_and_stay_angry(c.next_double());
            if *alert {
                m.out.push(Out::ResetAnger);
            }
        }
        Goal::Stroll { speed, to, .. }
        | Goal::MoveTowardsTarget { speed, to, .. }
        | Goal::RunCrazy { speed, to }
        | Goal::MoveBackToVillage { speed, to }
        | Goal::GolemStroll { speed, to }
        | Goal::FlyingStroll { speed, to } => {
            let (mut speed, to) = (*speed, *to);
            // `FrogAi`: плавает на 0.75.
            match m.species {
                Species::Frog if crate::in_water(m, c.w) => speed = 0.75,
                _ => {}
            }
            move_to(m, c, to, 1, speed);
        }
        Goal::SilverfishMerge { pos, to } => {
            if let Some(pos) = *pos {
                m.discard = true;
                m.nav.stop();
                m.out.push(Out::SilverfishMerge { pos });
            } else {
                let to = *to;
                move_to(m, c, to, 1, 1.0);
            }
        }
        Goal::LookAtPlayer { time, .. } => {
            let t = 40 + c.next_int(40);
            *time = reduced(t);
        }
        Goal::LookAround { rel, time } => {
            let d = std::f64::consts::TAU * c.next_double();
            *rel = [d.cos(), d.sin()];
            *time = 20 + c.next_int(20);
        }
        Goal::EatBlock { tick } => {
            *tick = reduced(40);
            // `AbstractHorse` держит анимацию еды в `DATA_ID_FLAGS` (бит 16),
            // а не в entity event 10, как овца.
            if matches!(
                m.species,
                Species::Horse
                    | Species::Mule
                    | Species::Donkey
                    | Species::Llama
                    | Species::TraderLlama
            ) {
                m.horse_eating = true;
            } else {
                m.out.push(Out::EatStart);
            }
            m.nav.stop();
        }
        Goal::RandomStand { .. } => {
            m.horse_standing = true;
            m.out.push(Out::HorseStand);
            m.nav.stop();
        }
        // `Fox.FoxEatBerriesGoal.start`: встать и пойти к блоку.
        Goal::FoxEatBerries {
            target,
            wait,
            try_ticks,
            max_stay,
            ..
        } => {
            *wait = 0;
            *try_ticks = 0;
            *max_stay = 1200 + c.next_int(1200) + c.next_int(1200);
            m.set_fox_flag(crate::FOX_SITTING, false);
            if let Some(p) = *target {
                move_to(
                    m,
                    c,
                    [
                        f64::from(p[0]) + 0.5,
                        f64::from(p[1]) + 1.0,
                        f64::from(p[2]) + 0.5,
                    ],
                    0,
                    1.2,
                );
            }
        }
        // `Fox.FoxSearchForItemsGoal.start`: идти к предмету (1.2).
        Goal::FoxSearchForItems { target } => {
            if let Some(pos) = target.and_then(|id| c.s.items.iter().find(|i| i.id == id)) {
                let to = pos.pos;
                move_to(m, c, to, 1, 1.2);
            }
        }
        // `Rabbit.RaidGardenGoal.start`: идти к грядке (0.7).
        Goal::RabbitRaidGarden {
            target,
            try_ticks,
            max_stay,
            ..
        } => {
            *try_ticks = 0;
            *max_stay = 1200 + c.next_int(1200) + c.next_int(1200);
            if let Some(p) = *target {
                move_to(
                    m,
                    c,
                    [
                        f64::from(p[0]) + 0.5,
                        f64::from(p[1]),
                        f64::from(p[2]) + 0.5,
                    ],
                    0,
                    0.7,
                );
            }
        }
        Goal::Melee(g) => {
            m.set_fox_flag(crate::FOX_INTERESTED, false);
            let path = g.path.take();
            let water = crate::in_water(m, c.w);
            let walk = crate::walker(m, c.w, c.s.difficulty, water);
            let speed = ashore_speed(m, water, g.speed);
            m.nav.move_to(c.w, &walk, path, speed);
            m.aggressive = true;
            g.recalc = 0;
            g.next_attack = 0;
            g.raise_arm = 0;
        }
        Goal::NearestPlayer { found, tg, .. } => {
            m.target = *found;
            tg.unseen = 0;
        }
        Goal::NearestPrey { tg, .. } => {
            m.target = tg.target_mob;
            tg.unseen = 0;
        }
        Goal::NearestOfKind { tg, .. } => {
            m.target = tg.target_mob;
            m.mood.grudge = None;
            tg.unseen = 0;
        }
        Goal::HuntHoglin { tg } => {
            tg.unseen = 0;
            m.piglin_hunted_recently = 600 + c.next_int(1801) as u32;
            if let Some(target) = tg.target_mob {
                m.hold_grudge(target);
                m.out.push(Out::PiglinHunt { target });
            }
        }
        // `Fox.DefendTrustedTargetGoal.start`: рычит, встаёт и защищает.
        Goal::DefendTrusted { target, tg, .. } => {
            m.target = *target;
            tg.unseen = 0;
            if m.species == Species::Fox {
                m.set_fox_flag(crate::FOX_DEFENDING, true);
                m.set_fox_flag(crate::FOX_SLEEPING, false);
                m.out.push(Out::FoxAggro);
            }
        }
        Goal::TraderDefend { target, tg, .. } => {
            m.target = *target;
            tg.unseen = 0;
        }
        Goal::AvoidPlayer { walk, to, .. } => {
            let (walk, to) = (*walk, *to);
            move_to(m, c, to, 0, walk);
        }
        Goal::AvoidKin { walk, to, .. } => {
            let (walk, to) = (*walk, *to);
            move_to(m, c, to, 0, walk);
        }
        Goal::OcelotAttack { target, .. } => {
            *target = m.target;
        }
        Goal::SulfurTempt { .. } | Goal::GhastTempt { .. } => {}
        Goal::FloatAround { blocks } => {
            let to = crate::ghast::float_target(m, c, *blocks);
            m.move_ctl.set_wanted(to, 1.0);
        }
        Goal::SulfurSearch { target } => *target = None,
        Goal::FrogTongue {
            target,
            time,
            wait,
            left,
            ..
        } => {
            (*time, *wait, *left) = (-1, 10, 100);
            if let Some(p) = target.and_then(|t| c.prey(t)) {
                m.out.push(Out::FrogTongue(Some(p.uuid)));
                move_to(m, c, p.pos, 0, 2.0);
            }
        }
        Goal::SnifferDig { target, .. } => {
            m.sniffer_state = crate::SNIFFER_SCENTING;
            if let Some(p) = *target {
                let to = [
                    f64::from(p[0]) + 0.5,
                    f64::from(p[1]) + 1.0,
                    f64::from(p[2]) + 0.5,
                ];
                move_to(m, c, to, 1, 1.0);
            }
        }
        Goal::TurtleLayEgg { time, .. } => *time = 0,
        Goal::TurtleGoWater { target, tries, .. } => {
            *tries = 0;
            turtle_to_water(m, c, *target);
        }
        Goal::TurtleGoHome { stuck, tries } => {
            *stuck = false;
            *tries = 0;
            m.turtle_going_home = true;
        }
        Goal::TurtleTravel { stuck } => {
            *stuck = false;
            let mut dy = c.next_int(9) - 4;
            let at = m.pos.map(|v| v.floor() as i32);
            if f64::from(dy) + m.pos[1] > f64::from(c.info(at).sea_level - 1) {
                dy = 0;
            }
            let d = [c.next_int(1025) - 512, dy, c.next_int(1025) - 512];
            m.turtle_travel = Some(std::array::from_fn(|i| at[i] + d[i]));
        }
        // `Panda.sneeze(true)`: флаг и сброс счётчика.
        Goal::PandaSneeze => {
            m.set_panda_flag(crate::PANDA_SNEEZING, true);
            m.panda_sneeze = 0;
        }
        Goal::GoatRam { .. } => {
            m.nav.stop();
            let sound = if m.goat_screaming {
                "minecraft:entity.goat.screaming.prepare_ram"
            } else {
                "minecraft:entity.goat.prepare_ram"
            };
            m.out.push(Out::Sound(sound, 1.0));
        }
        Goal::LongJump(jump) => {
            m.nav.stop();
            jump.start(m, c);
        }
        Goal::Croak { left } => {
            m.pose = crate::POSE_CROAKING;
            *left = 60;
        }
        Goal::Shore(shore) => shore.start(m, c),
        Goal::StriderLava { target } => {
            if let Some(p) = *target {
                let to = [
                    f64::from(p[0]) + 0.5,
                    f64::from(p[1]),
                    f64::from(p[2]) + 0.5,
                ];
                move_to(m, c, to, 1, 1.0);
            }
        }
        Goal::AllayPickup { to, .. } => {
            let to = *to;
            move_to(m, c, to, 1, ALLAY_RETRIEVE);
        }
        Goal::HurtBy {
            alert,
            timestamp,
            tg,
        } => {
            let (attacker, stamp) = m.last_hurt_by.expect("canUse проверил");
            m.target = Some(attacker);
            tg.target_mob = Some(attacker);
            *timestamp = stamp;
            // `ANGRY_AT` держится и за стеной, пока не выйдет срок.
            tg.unseen_memory = match m.species {
                Species::Piglin | Species::PiglinBrute => 1200,
                _ => 300,
            };
            // `BeeHurtByOtherGoal.alertOther`: рой зовёт та, что видит обидчика.
            let calls = m.species != Species::Bee
                || target_prey(m, c, attacker).is_some_and(|p| c.sees(m, &p));
            if *alert && calls {
                m.out.push(Out::Alert(attacker));
            }
            tg.unseen = 0;
        }
        Goal::Swell { target } => {
            m.nav.stop();
            *target = m.target;
        }
        Goal::RangedBow(_) | Goal::RangedCrossbow(_) => m.aggressive = true,
        Goal::WitherCharge | Goal::WitherSkulls { .. } => {}
        Goal::DrownedToWater { to } => {
            let to = *to;
            move_to(m, c, to, 1, 1.0);
        }
        Goal::DrownedTrident { .. } => {
            m.aggressive = true;
            m.using_item = Some(0);
        }
        Goal::DrownedToBeach {
            block,
            tries,
            max_stay,
            ..
        } => {
            m.seeks_land = false;
            beach_walk(m, c, *block);
            *tries = 0;
            let bound = c.next_int(1200) + 1200;
            *max_stay = c.next_int(bound) + 1200;
        }
        Goal::DrownedSwimUp { stuck } => {
            m.seeks_land = true;
            *stuck = false;
        }
        Goal::LlamaSpit {
            attack_time,
            see_time,
        } => {
            *attack_time = -1;
            *see_time = 0;
            m.aggressive = true;
        }
        Goal::ZombieThrow { attack_time } => {
            *attack_time = -1;
            m.aggressive = true;
        }
        Goal::RestrictSun => m.nav.avoid_sun = true,
        Goal::FleeSun { speed, to } => {
            let (speed, to) = (*speed, *to);
            move_to(m, c, to, 1, speed);
        }
        Goal::Leap { y, target } => {
            let Some(p) = target.and_then(|t| c.prey(t).or_else(|| c.player(t))) else {
                return;
            };
            let d = [p.pos[0] - m.pos[0], 0.0, p.pos[2] - m.pos[2]];
            let l2 = d[0] * d[0] + d[2] * d[2];
            let mut v = d;
            if l2 > 1.0e-7 {
                let l = l2.sqrt();
                v = [
                    d[0] / l * 0.4 + m.vel[0] * 0.2,
                    0.0,
                    d[2] / l * 0.4 + m.vel[2] * 0.2,
                ];
            }
            m.vel = [v[0], *y, v[2]];
        }
        Goal::CubeAttack { tired } => *tired = reduced(300),
        Goal::BreakDoor(g) => {
            g.break_time = 0;
            g.last_progress = -1;
        }
        Goal::Float
        | Goal::Breed { .. }
        | Goal::CubeFloat
        | Goal::CubeRandomDir { .. }
        | Goal::CubeKeepJumping
        | Goal::AllayDeliver { .. }
        | Goal::AllayFollow { .. }
        | Goal::Patrol { .. }
        | Goal::RaidPathfind { .. } => {}
        // `HoldGroundAttackGoal.start`: `setNoActionTime(0)`, стоп
        // навигации и крик союзникам в 8 блоках.
        Goal::HoldGround { .. } => {
            m.no_action = 0;
            m.nav.stop();
            if let Some(target) = m.target {
                m.out.push(Out::RaiderShout {
                    target,
                    attacking: false,
                });
            }
        }
        // `CatRelaxOnOwnerGoal.start`: кошка перестаёт сидеть и идёт к цели.
        Goal::CatRelax => {
            m.sitting = false;
            if let Some(target) = m.cat_relax_target {
                let goal = [
                    f64::from(target[0]) + 0.5,
                    f64::from(target[1]),
                    f64::from(target[2]) + 0.5,
                ];
                move_to(m, c, goal, 0, 1.1);
            }
        }
        Goal::CatSitOnBlock => {
            m.sitting = false;
            if let Some(target) = m.cat_sit_target {
                cat_move_to_block(m, c, target, 0.8);
            }
        }
        Goal::CatLieOnBlock => {
            m.sitting = false;
            if let Some(target) = m.cat_lie_target {
                cat_move_to_block(m, c, target, 1.1);
            }
        }
        // `ObtainRaidLeaderBannerGoal.start`: идти к знамени со скоростью 1.15.
        Goal::ObtainBanner { item } => {
            if let Some(pos) = item.and_then(|id| c.s.items.iter().find(|i| i.id == id)) {
                let to = pos.pos;
                move_to(m, c, to, 1, 1.15);
            }
        }
        Goal::RaidMoveVillage {
            speed, poi, stuck, ..
        } => {
            *stuck = false;
            m.no_action = 0;
            if let Some(p) = *poi {
                move_to(
                    m,
                    c,
                    [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])],
                    1,
                    *speed,
                );
            }
        }
        Goal::RaidCelebration => m.raider_celebrating = true,
        Goal::Tempt { player, anchor, .. } => *anchor = *player,
        Goal::PhantomTarget { found, .. } => m.target = *found,
        Goal::PhantomAttackStrategy { next_sweep } => {
            *next_sweep = reduced(10);
            m.phantom_phase = crate::PHANTOM_CIRCLE;
            phantom_set_anchor_above_target(m, c);
        }
        Goal::PhantomSweepAttack { .. } => {}
        Goal::PhantomCircleAroundAnchor {
            angle,
            distance,
            height,
            clockwise,
        } => {
            *distance = 5.0 + c.next_float() * 10.0;
            *height = -4.0 + c.next_float() * 9.0;
            *clockwise = if c.next_float() < 0.5 { 1.0 } else { -1.0 };
            let (d, h, cw) = (*distance, *height, *clockwise);
            phantom_circle_select_next(m, angle, d, h, cw);
        }
    }
}
