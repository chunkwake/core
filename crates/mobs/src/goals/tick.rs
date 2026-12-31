//! `Goal.tick`.

use super::*;

pub(super) fn tick(g: &mut Goal, m: &mut Mob, c: &mut Ctx) {
    match g {
        Goal::Aqua(a) => a.tick(m, c),
        Goal::Errand(e) => e.tick(m, c),
        Goal::Fox(f) => f.tick(m, c),
        Goal::Panda(p) => p.tick(m, c),
        Goal::Visit(v) => v.tick(m, c),
        Goal::Bee(b) => b.tick(m, c),
        Goal::OfferFlower { ticks, target } => {
            if let Some(p) = target.and_then(|t| c.anyone(t)) {
                m.look_ctl.set(p.eye(), 30.0, 30.0);
            }
            *ticks -= 1;
        }
        Goal::Breeze(g) => g.tick(m, c),
        Goal::Roam(g) => g.tick(m, c),
        Goal::Muse(g) => g.tick(m, c),
        Goal::Retreat => nether::retreat(m, c),
        Goal::Shun { .. } => {}
        Goal::Covet(g) => g.tick(m, c),
        Goal::PiglinLife(g) => g.tick(m, c),
        Goal::Spell(s) => s.tick(m, c),
        Goal::Lob(l) => l.tick(m, c),
        Goal::HeadHome { .. } | Goal::PushDoor { .. } => {}
        Goal::Spear(g) => g.tick(m, c),
        Goal::Lance(g) => g.tick(m, c),
        Goal::Spellcast => {
            if let Some(p) = m.target.and_then(|t| c.anyone(t)) {
                m.look_ctl.set(p.eye(), 30.0, 30.0);
            }
        }
        Goal::FloatAround { .. } => {}
        Goal::GhastTempt { player, .. } => {
            let Some(p) = *player else {
                return;
            };
            let eye = [p.pos[0], p.pos[1] + crate::PLAYER_EYE, p.pos[2]];
            m.look_ctl.set(eye, MAX_HEAD_Y + 20.0, MAX_HEAD_X);
            if dist2(m.pos, p.pos) < 49.0 {
                m.move_ctl.op = path::MoveOp::Wait;
            } else {
                let part = c.next_double();
                let to = std::array::from_fn(|i| m.pos[i] + (eye[i] - m.pos[i]) * part);
                m.move_ctl.set_wanted(to, 1.0);
            }
        }
        Goal::Float => {
            if c.next_float() < 0.8 {
                m.jump = true;
            }
        }
        // `LlamaFollowCaravanGoal.tick`: цель — на два блока позади головы,
        // по прямой из текущей позиции ламы.
        Goal::LlamaCaravan { speed, .. } => {
            let Some(head) = m.caravan_head else {
                return;
            };
            let Some(h) = c.kin(head) else {
                return;
            };
            let dx = h.pos[0] - m.pos[0];
            let dy = h.pos[1] - m.pos[1];
            let dz = h.pos[2] - m.pos[2];
            let len = (dx * dx + dy * dy + dz * dz).sqrt();
            if len <= 1e-6 {
                return;
            }
            let scale = (len - 2.0).max(0.0);
            let to = [
                m.pos[0] + dx / len * scale,
                m.pos[1] + dy / len * scale,
                m.pos[2] + dz / len * scale,
            ];
            move_to(m, c, to, 0, *speed);
        }
        // `StriderGoToLavaGoal`: идёт к лаве, пока не окажется в ней.
        Goal::StriderLava { target } => {
            let Some(p) = *target else {
                return;
            };
            if path::cell(c.w, m.pos.map(|v| v.floor() as i32)).kind == path::PathType::Lava {
                *target = None;
                m.nav.stop();
                return;
            }
            let to = [
                f64::from(p[0]) + 0.5,
                f64::from(p[1]),
                f64::from(p[2]) + 0.5,
            ];
            move_to(m, c, to, 1, 1.0);
        }
        // `GoToWantedItem`: летит к предмету; подбор — в `Mob.aiStep`
        // (`ITEM_PICKUP_REACH` = (1,1,1) вокруг хитбокса).
        // `AllayAi.GoAndGiveItemsToTarget`: у цели ближе 3 блоков бросаем
        // собранное (в руке остаётся исходный предмет), затем 3 секунды
        // не подбираем новые предметы.
        Goal::AllayDeliver { to } => {
            if m.allay_throw_cooldown > 0 {
                m.nav.stop();
                return;
            }
            let Some(target) = allay_target(m, c) else {
                m.nav.stop();
                return;
            };
            *to = target;
            if dist2(target, m.pos) <= 9.0 {
                if m.equipment[0].is_some_and(|s| s.count > 1) {
                    m.allay_throw_cooldown = 60;
                    m.out.push(Out::AllayThrow(target));
                }
                m.nav.stop();
            } else {
                move_to(m, c, target, 1, ALLAY_DEPOSIT);
            }
        }
        Goal::AllayFollow { to } => {
            let Some(target) = allay_target(m, c) else {
                m.nav.stop();
                return;
            };
            *to = target;
            if !allay_close(m, target) {
                move_to(m, c, target, 1, ALLAY_DEPOSIT);
            } else {
                m.nav.stop();
            }
        }
        Goal::AllayPickup { target, to } => {
            let Some(gid) = *target else {
                return;
            };
            let Some(g) = c.s.items.iter().find(|g| g.id == gid) else {
                *target = None;
                m.nav.stop();
                return;
            };
            let dx = (g.pos[0] - m.pos[0]).abs();
            let dz = (g.pos[2] - m.pos[2]).abs();
            let dy = g.pos[1] - m.pos[1];
            if dx <= 1.175 && dz <= 1.175 && (-1.0..=1.6).contains(&dy) {
                m.out.push(Out::AllayPickup(gid));
                *target = None;
                m.nav.stop();
                return;
            }
            *to = g.pos;
            move_to(m, c, g.pos, 1, ALLAY_RETRIEVE);
        }
        Goal::Breed {
            speed,
            partner,
            love_time,
        } => {
            let Some(k) = partner.and_then(|id| c.kin(id)) else {
                return;
            };
            let eye = [k.pos[0], k.pos[1] + k.species.eye_height(), k.pos[2]];
            m.look_ctl.set(eye, 10.0, MAX_HEAD_X);
            move_to(m, c, k.pos, 1, *speed);
            *love_time += 1;
            if *love_time >= reduced(60) && dist2(m.pos, k.pos) < 9.0 {
                m.out.push(Out::Breed(k.id));
            }
        }
        Goal::Tempt { speed, player, .. } => {
            let Some(p) = *player else {
                return;
            };
            m.look_ctl.set(
                [p.pos[0], p.pos[1] + crate::PLAYER_EYE, p.pos[2]],
                MAX_HEAD_Y + 20.0,
                MAX_HEAD_X,
            );
            // `FollowTemptation`: насколько близко подходит.
            let stop = match m.species {
                Species::Armadillo if m.is_baby() => 1.0,
                Species::Armadillo => 2.0,
                Species::Camel | Species::CamelHusk | Species::Sniffer if !m.is_baby() => 3.5,
                s if s.is_nautilus() && !m.is_baby() => 3.5,
                _ => 2.5,
            };
            if dist2(m.pos, p.pos) < stop * stop {
                m.nav.stop();
            } else {
                move_to(m, c, p.pos, 1, *speed);
            }
        }
        Goal::FollowParent {
            speed,
            parent,
            recalc,
        } => {
            *recalc -= 1;
            if *recalc <= 0 {
                *recalc = reduced(10);
                if let Some(k) = parent.and_then(|id| c.kin(id)) {
                    move_to(m, c, k.pos, 1, *speed);
                }
            }
        }
        Goal::FollowOwner { speed, recalc, .. } => {
            let Some(owner) = m.owner.and_then(|o| c.player(o)) else {
                return;
            };
            // `shouldTryTeleportToOwner`: дальше 12 блоков.
            let far = dist2(m.pos, owner.pos) >= 144.0;
            if !far {
                m.look_ctl.set(owner.eye(), 10.0, MAX_HEAD_X);
            }
            *recalc -= 1;
            if *recalc <= 0 {
                *recalc = reduced(10);
                if far {
                    m.wolf_teleport_to = Some(owner.uuid);
                } else {
                    move_to(m, c, owner.pos, 1, *speed);
                }
            }
        }
        Goal::LookAtPlayer { at, time, .. } => {
            if let Some(p) = at.and_then(|u| c.player(u)) {
                let e = p.eye();
                m.look_ctl.look([p.pos[0], e[1], p.pos[2]]);
                *time -= 1;
            }
        }
        Goal::LookAround { rel, time } => {
            *time -= 1;
            let eye = m.eye();
            m.look_ctl
                .look([m.pos[0] + rel[0], eye[1], m.pos[2] + rel[1]]);
        }
        Goal::RandomStand { time } => {
            *time = (*time - 1).max(0);
        }
        Goal::EatBlock { tick } => {
            *tick = (*tick - 1).max(0);
            if *tick == reduced(4) {
                let p = m.pos.map(|v| v.floor() as i32);
                let below = [p[0], p[1] - 1, p[2]];
                if c.info(p).short_grass {
                    m.out.push(Out::Eat(p, true));
                } else if c.info(below).grass_block {
                    m.out.push(Out::Eat(below, false));
                }
            }
        }
        // `Fox.FoxEatBerriesGoal.tick`: у куста ждёт 40 тиков, иначе изредка
        // принюхивается; путь пересчитывается каждые 100 тиков.
        Goal::FoxEatBerries {
            target,
            wait,
            try_ticks,
            ..
        } => {
            let Some(p) = *target else { return };
            let reached = closer_to_above(m.pos, p, 2.0);
            if reached {
                if *wait >= 40 {
                    eat_berries(m, c, p);
                } else {
                    *wait += 1;
                }
            } else if c.next_float() < 0.05 {
                m.out.push(Out::FoxSniff);
            }
            if reached {
                *try_ticks -= 1;
            } else {
                *try_ticks += 1;
                // `Fox.FoxEatBerriesGoal.shouldRecalculatePath`: `tryTicks % 100`.
                if (*try_ticks).rem_euclid(100) == 0 {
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
        }
        // `Fox.FoxSearchForItemsGoal.tick`: каждый тик держит путь к предмету.
        Goal::FoxSearchForItems { target } => {
            if m.equipment[0].is_some() {
                return;
            }
            if let Some(pos) = target.and_then(|id| c.s.items.iter().find(|i| i.id == id)) {
                let to = pos.pos;
                move_to(m, c, to, 1, 1.2);
            }
        }
        // `Rabbit.RaidGardenGoal.tick`: дойти и откусить одну стадию моркови.
        Goal::RabbitRaidGarden {
            target,
            next_start,
            try_ticks,
            can_raid,
            ..
        } => {
            let Some(p) = *target else { return };
            m.look_ctl.look([
                f64::from(p[0]) + 0.5,
                f64::from(p[1]) + 0.5,
                f64::from(p[2]) + 0.5,
            ]);
            let reached = closer_to_block(m.pos, p, 1.0);
            if reached {
                if *can_raid {
                    let age = c.info(p).carrot_age;
                    if let Some(age) = age {
                        m.out.push(Out::RabbitRaid {
                            pos: p,
                            age: age.checked_sub(1),
                        });
                        m.more_carrot_ticks = 40;
                    }
                }
                *can_raid = false;
                *next_start = 10;
            } else {
                *try_ticks += 1;
                if (*try_ticks).rem_euclid(40) == 0 {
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
        }
        Goal::BreakDoor(g) => {
            let Some(door) = g.door else { return };
            // `BreakDoorGoal.tick`: раз в 20 тиков звук удара и взмах.
            if c.next_int(20) == 0 {
                m.out.push(Out::DoorHit(door));
            }
            g.break_time += 1;
            let progress = (g.break_time * 10 / 240).min(10);
            if progress != g.last_progress {
                g.last_progress = progress;
                m.out.push(Out::DoorBreakProgress {
                    pos: door,
                    progress,
                });
            }
            if g.break_time == 240 {
                m.out.push(Out::DoorBroken(door));
            }
        }
        Goal::AvoidPlayer {
            walk, sprint, from, ..
        }
        | Goal::AvoidKin {
            walk, sprint, from, ..
        } => {
            m.nav.speed = if dist2(m.pos, *from) < 49.0 {
                *sprint
            } else {
                *walk
            };
        }
        Goal::OcelotAttack {
            target,
            attack_time,
        } => {
            let Some(p) = target.and_then(|t| c.prey(t)) else {
                return;
            };
            m.look_ctl.set(p.eye(), 30.0, 30.0);
            let radius = m.size().0 * 2.0;
            let radius = radius * radius;
            let d = dist2(m.pos, p.pos);
            let speed = if d > radius && d < 16.0 {
                1.33
            } else if d < 225.0 {
                0.6
            } else {
                0.8
            };
            move_to(m, c, p.pos, 1, speed);
            *attack_time = (*attack_time - 1).max(0);
            if d > radius || *attack_time > 0 {
                return;
            }
            *attack_time = 20;
            m.strike = Some(p.uuid);
        }
        Goal::TurtleGoWater { target, tries, .. } => {
            *tries += 1;
            if *tries % 160 == 0 {
                turtle_to_water(m, c, *target);
            }
        }
        Goal::TurtleGoHome { stuck, tries } => {
            let near = m.near_home(16.0);
            if near {
                *tries += 1;
            }
            if let (true, Some(home)) = (m.nav.is_done(), m.turtle_home) {
                *stuck = !turtle_leg(m, c, home, !near);
            }
        }
        Goal::TurtleTravel { stuck } => {
            if let (true, Some(to)) = (m.nav.is_done(), m.turtle_travel) {
                *stuck = !turtle_leg(m, c, to, false);
            }
        }
        Goal::TurtleLayEgg { time, cooldown } => {
            let Some(home) = m.turtle_home else {
                return;
            };
            let to = [
                f64::from(home[0]) + 0.5,
                f64::from(home[1]),
                f64::from(home[2]) + 0.5,
            ];
            if !m.turtle_laying {
                if dist2(m.pos, to) > 4.0 {
                    move_to(m, c, to, 1, 1.0);
                    return;
                }
                m.turtle_laying = true;
                m.nav.stop();
                *time = 100;
                return;
            }
            m.nav.stop();
            *time -= 1;
            if *time <= 0 {
                m.out.push(Out::TurtleEgg(home));
                m.turtle_has_egg = false;
                m.turtle_laying = false;
                *cooldown = 600;
            }
        }
        Goal::SnifferDig {
            phase,
            time,
            target,
            ..
        } => {
            if *time > 0 {
                *time -= 1;
                return;
            }
            if *phase == 0 {
                let Some(p) = *target else {
                    return;
                };
                let to = [
                    f64::from(p[0]) + 0.5,
                    f64::from(p[1]) + 1.0,
                    f64::from(p[2]) + 0.5,
                ];
                if dist2(m.pos, to) > 4.0 {
                    move_to(m, c, to, 1, 1.0);
                    return;
                }
                *phase = 1;
                m.sniffer_state = crate::SNIFFER_SNIFFING;
                *time = 20;
                return;
            }
            match *phase {
                1 => {
                    *phase = 2;
                    m.sniffer_state = crate::SNIFFER_SEARCHING;
                    *time = 20;
                }
                2 => {
                    *phase = 3;
                    m.sniffer_state = crate::SNIFFER_DIGGING;
                    m.sniffer_seed_tick = m.tick_count as i32 + 120;
                    *time = 120;
                }
                3 => {
                    m.out.push(Out::SnifferDig);
                    *phase = 4;
                    m.sniffer_state = crate::SNIFFER_RISING;
                    m.sniffer_seed_tick = 0;
                    *time = 20;
                }
                // `SnifferAi.FeelingHappy`: после подъёма снюффер 2–5 секунд
                // радуется, играет `entity.sniffer.happy` и только потом замирает.
                4 => {
                    *phase = 5;
                    m.sniffer_state = crate::SNIFFER_FEELING_HAPPY;
                    m.out.push(Out::SnifferHappy);
                    *time = 40 + c.next_int(61);
                }
                _ => {
                    *phase = 6;
                    m.sniffer_state = crate::SNIFFER_IDLING;
                }
            }
        }
        Goal::FrogTongue {
            target,
            time,
            wait,
            left,
            ..
        } => {
            *left -= 1;
            let Some(p) = target.and_then(|t| c.prey(t)) else {
                return;
            };
            m.look_ctl.set(p.eye(), 30.0, 30.0);
            if *time < 0 {
                if dist2(p.pos, m.pos) < 1.75 * 1.75 {
                    m.pose = crate::POSE_USING_TONGUE;
                    m.out.push(Out::FrogCatch(p.uuid));
                    *time = 0;
                } else if *wait <= 0 {
                    move_to(m, c, p.pos, 0, 2.0);
                    *wait = 10;
                } else {
                    *wait -= 1;
                }
                return;
            }
            if *time == 6 {
                m.out.push(Out::FrogEat);
                m.strike = Some(p.uuid);
            }
            *time += 1;
        }
        Goal::LongJump(jump) => jump.tick(m, c),
        Goal::Croak { left } => *left -= 1,
        Goal::GoatRam {
            cooldown,
            target,
            prepare,
            ram,
        } => {
            let Some(p) = target.and_then(|t| c.prey(t)) else {
                *target = None;
                return;
            };
            m.look_ctl.set(p.eye(), 30.0, 30.0);
            if *prepare > 0 {
                *prepare -= 1;
                return;
            }
            *ram += 1;
            if crate::in_reach(m, &p) {
                m.strike = Some(p.uuid);
                let sound = if m.goat_screaming {
                    "minecraft:entity.goat.screaming.ram_impact"
                } else {
                    "minecraft:entity.goat.ram_impact"
                };
                m.out.push(Out::Sound(sound, 1.0));
                // `RamTarget.hasRammedHornBreakingBlock` + `Goat.dropHorn`.
                m.out.push(Out::GoatHornBreak);
                *cooldown = goat_ram_cooldown(m, c);
                *target = None;
                m.nav.stop();
                return;
            }
            if *ram >= 60 {
                *cooldown = goat_ram_cooldown(m, c);
                *target = None;
                m.nav.stop();
                return;
            }
            let speed = if m.is_baby() { 1.0 } else { 2.5 };
            move_to(m, c, p.pos, 1, speed);
        }
        Goal::Melee(g) => melee_tick(g, m, c),
        Goal::Swell { target } => {
            // `SwellGoal.tick`: цель далеко (> 7) или не видна — сдуваться.
            m.swell_dir = match target.and_then(|t| c.player(t)) {
                Some(p) if dist2(m.pos, p.pos) <= 49.0 && c.sees(m, &p) => 1,
                _ => -1,
            };
        }
        Goal::RangedBow(g) => bow_tick(g, m, c),
        Goal::LlamaSpit {
            attack_time,
            see_time,
        } => llama_spit_tick(attack_time, see_time, m, c),
        Goal::DrownedTrident {
            attack_time,
            see_time,
        } => trident_tick(attack_time, see_time, m, c),
        Goal::DrownedToBeach { block, tries, .. } => {
            if closer_to_above(m.pos, *block, 1.0) {
                *tries -= 1;
            } else {
                *tries += 1;
                if *tries % 40 == 0 {
                    beach_walk(m, c, *block);
                }
            }
        }
        Goal::DrownedSwimUp { stuck } => *stuck |= swim_up(m, c),
        Goal::WitherSkulls {
            attack_time,
            see_time,
        } => wither_skulls_tick(attack_time, see_time, m, c),
        Goal::ZombieThrow { attack_time } => zombie_throw_tick(attack_time, m, c),
        Goal::RangedCrossbow(g) => crossbow_tick(g, m, c),
        Goal::Patrol {
            speed,
            leader_speed,
            cooldown_until,
        } => patrol_tick(*speed, *leader_speed, cooldown_until, m, c),
        Goal::HoldGround { radius_sqr } => hold_ground_tick(*radius_sqr, m, c),
        Goal::ObtainBanner { item } => obtain_banner_tick(*item, m, c),
        Goal::RaidPathfind {
            speed,
            next_recruit,
        } => raid_pathfind_tick(*speed, next_recruit, m, c),
        Goal::RaidMoveVillage {
            speed, poi, stuck, ..
        } => raid_move_village_tick(*speed, *poi, stuck, m, c),
        Goal::RaidCelebration => {
            if c.next_int(50) == 0 {
                m.out.push(Out::RaiderCelebrate);
            }
            if !m.passenger && c.next_int(25) == 0 {
                m.jump = true;
            }
        }
        Goal::EndermanLook { pending, aggro, tg } => {
            if m.target.is_none() {
                tg.target_mob = None;
            }
            if pending.is_some() {
                *aggro -= 1;
                if *aggro <= 0 {
                    tg.target_mob = pending.take();
                    tg.unseen = 0;
                    m.target = tg.target_mob;
                    m.enderman_stare = m.target;
                }
            } else if let Some(p) = tg.target_mob.and_then(|t| c.player(t)) {
                enderman_chase(m, &p);
            }
        }
        Goal::EndermanFreeze => {
            if let Some(p) = m.target.and_then(|t| c.player(t)) {
                m.look_ctl.look([p.pos[0], p.eye()[1], p.pos[2]]);
            }
        }
        Goal::EndermanHands { .. } => m.enderman_hands = true,
        Goal::CatRelax => cat_relax_tick(m, c),
        Goal::CatSitOnBlock => cat_sit_tick(m, c),
        Goal::CatLieOnBlock => cat_lie_tick(m, c),
        Goal::CubeFloat => {
            if c.next_float() < 0.8 {
                m.jump = true;
            }
            m.cube.set_wanted_movement(1.2);
        }
        Goal::CubeAttack { .. } => {
            if let Some(p) = m.target.and_then(|t| c.prey(t)) {
                look_at(m, &p, 10.0, 10.0);
            }
            let deals = crate::cube::deals_damage(m);
            m.cube.set_direction(m.yaw, deals);
        }
        Goal::CubeRandomDir { chosen, next } => {
            *next -= 1;
            if *next <= 0 {
                *next = reduced(40 + c.next_int(60));
                *chosen = c.next_int(360) as f32;
            }
            m.cube.set_direction(*chosen, false);
        }
        Goal::CubeKeepJumping => m.cube.set_wanted_movement(1.0),
        Goal::SulfurTempt { player, .. } => {
            let baby = m.is_baby();
            if let Some(cur) =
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
                    .filter(|t| dist2(t.pos, m.pos) <= 64.0)
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
            {
                *player = Some(*cur);
            }
            if let Some(p) = *player {
                let eye = [p.pos[0], p.pos[1] + crate::PLAYER_EYE, p.pos[2]];
                let dx = eye[0] - m.pos[0];
                let dz = eye[2] - m.pos[2];
                let dy = eye[1] - m.eye()[1];
                let d = (dx * dx + dz * dz).sqrt();
                let yaw = (path::atan2(dz, dx) * 57.2957763671875) as f32 - 90.0;
                let pitch = -(path::atan2(dy, d) * 57.2957763671875) as f32;
                let dd = |a: f32, b: f32| (b - a + 180.0).rem_euclid(360.0) - 180.0;
                m.yaw += dd(m.yaw, yaw).clamp(-10.0, 10.0);
                m.head_yaw = m.yaw;
                m.pitch += dd(m.pitch, pitch).clamp(-10.0, 10.0);
                m.cube.set_direction(m.yaw, true);
            }
        }
        Goal::SulfurSearch { target } => {
            if let Some(i) = target.and_then(|id| c.s.items.iter().find(|i| i.id == id)) {
                let eye = i.pos;
                let dx = eye[0] - m.pos[0];
                let dz = eye[2] - m.pos[2];
                let dy = eye[1] - m.eye()[1];
                let d = (dx * dx + dz * dz).sqrt();
                let yaw = (path::atan2(dz, dx) * 57.2957763671875) as f32 - 90.0;
                let pitch = -(path::atan2(dy, d) * 57.2957763671875) as f32;
                let dd = |a: f32, b: f32| (b - a + 180.0).rem_euclid(360.0) - 180.0;
                m.yaw += dd(m.yaw, yaw).clamp(-10.0, 10.0);
                m.head_yaw = m.yaw;
                m.pitch += dd(m.pitch, pitch).clamp(-10.0, 10.0);
                m.cube.set_direction(m.yaw, true);
            }
        }
        Goal::PhantomTarget { .. } => {}
        // `PhantomAttackStrategyGoal.tick`: через `nextSweepTick` полных
        // проходов — пикирование (`SWOOP`), новый якорь над целью,
        // задержка `(8..11) × 20` (reduced) и звук `entity.phantom.swoop`.
        Goal::PhantomAttackStrategy { next_sweep } => {
            if m.phantom_phase == crate::PHANTOM_CIRCLE {
                *next_sweep -= 1;
                if *next_sweep <= 0 {
                    m.phantom_phase = crate::PHANTOM_SWOOP;
                    phantom_set_anchor_above_target(m, c);
                    *next_sweep = reduced((8 + c.next_int(4)) * 20);
                    m.out.push(Out::PhantomSwoop);
                }
            }
        }
        // `PhantomSweepAttackGoal.tick`: цель — точка `getY(0.5)` цели;
        // пересечение рамок с запасом 0.2 — укус и возврат в CIRCLE.
        Goal::PhantomSweepAttack { .. } => {
            if let Some(p) = m.target.and_then(|t| c.prey(t)) {
                m.phantom_move_target = [p.pos[0], p.pos[1] + 0.9, p.pos[2]];
                let (w, h) = m.size();
                let half = w / 2.0 + 0.2 + crate::PLAYER_SIZE.0 / 2.0;
                let hit = (m.pos[0] - p.pos[0]).abs() < half
                    && (m.pos[2] - p.pos[2]).abs() < half
                    && m.pos[1] - 0.2 < p.pos[1] + crate::PLAYER_SIZE.1
                    && m.pos[1] + h + 0.2 > p.pos[1];
                if hit {
                    m.strike = Some(p.uuid);
                    m.phantom_phase = crate::PHANTOM_CIRCLE;
                    m.out.push(Out::PhantomBite);
                } else if m.horizontal_collision || was_hurt_recently(m) {
                    m.phantom_phase = crate::PHANTOM_CIRCLE;
                }
            }
        }
        // `PhantomCircleAroundAnchorGoal.tick`.
        Goal::PhantomCircleAroundAnchor {
            angle,
            distance,
            height,
            clockwise,
        } => {
            if c.next_int(reduced(350)) == 0 {
                *height = -4.0 + c.next_float() * 9.0;
            }
            if c.next_int(reduced(250)) == 0 {
                *distance += 1.0;
                if *distance > 15.0 {
                    *distance = 5.0;
                    *clockwise = -*clockwise;
                }
            }
            if c.next_int(reduced(450)) == 0 {
                *angle = c.next_float() * 2.0 * std::f32::consts::PI;
                let (d, h, cw) = (*distance, *height, *clockwise);
                phantom_circle_select_next(m, angle, d, h, cw);
            }
            if phantom_touching_target(m) {
                let (d, h, cw) = (*distance, *height, *clockwise);
                phantom_circle_select_next(m, angle, d, h, cw);
            }
            let block = m.pos.map(|v| v.floor() as i32);
            let below = [block[0], block[1] - 1, block[2]];
            if m.phantom_move_target[1] < m.pos[1] && !phantom_empty_block(c, below) {
                *height = (*height).max(1.0);
                let (d, h, cw) = (*distance, *height, *clockwise);
                phantom_circle_select_next(m, angle, d, h, cw);
            }
            let above = [block[0], block[1] + 1, block[2]];
            if m.phantom_move_target[1] > m.pos[1] && !phantom_empty_block(c, above) {
                *height = (*height).min(-1.0);
                let (d, h, cw) = (*distance, *height, *clockwise);
                phantom_circle_select_next(m, angle, d, h, cw);
            }
        }
        Goal::Panic { speed, .. } => {
            if brained(m.species)
                && m.nav.is_done()
                && let Some(p) = panic_pos(m, c)
            {
                move_to(m, c, p, 1, *speed);
            }
        }
        Goal::Stroll { .. }
        | Goal::SilverfishMerge { .. }
        | Goal::NearestPlayer { .. }
        | Goal::HurtBy { .. }
        | Goal::MoveTowardsTarget { .. }
        | Goal::MoveBackToVillage { .. }
        | Goal::RunCrazy { .. }
        | Goal::GolemStroll { .. }
        | Goal::FlyingStroll { .. }
        | Goal::WitherCharge
        | Goal::DrownedToWater { .. }
        | Goal::DefendVillage { .. }
        | Goal::AngryPlayer { .. }
        | Goal::ResetAnger { .. }
        | Goal::NearestPrey { .. }
        | Goal::NearestOfKind { .. }
        | Goal::HuntHoglin { .. }
        | Goal::DefendTrusted { .. }
        | Goal::TraderDefend { .. }
        | Goal::RestrictSun
        | Goal::FleeSun { .. }
        | Goal::PandaSneeze
        | Goal::Shore(_)
        | Goal::Leap { .. } => {}
    }
}
