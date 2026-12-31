//! Исполнение намерений ИИ (`goals::Out`).

use super::*;

#[own_unit]
impl PlayPlan {
    /// События целей за тик ([`mb::goals::Out`]): пары, еда овцы, зов на обидчика.
    pub(super) fn apply_mob_outs(&self, outs: Vec<(i32, mb::goals::Out)>) {
        use mb::goals::Out;
        let mut births = Vec::new();
        for (id, out) in outs {
            // `TurtleLayEggEvent` — раньше `EntityChangeBlockEvent`.
            let mut laid = None;
            if let Out::TurtleEgg(at) = &out {
                match self.turtle_lay(id, *at) {
                    Some(n) => laid = n,
                    None => continue,
                }
            }
            if !self.mob_out_allowed(id, &out) {
                continue;
            }
            let _dropper = entity_events::Dropper::of(id, &out);
            match out {
                // `Animal.spawnChildFromBreeding`: оба на 5 минут без любви,
                // детёныш на месте того, у кого сработала цель.
                Out::Breed(partner) => {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let ready =
                        |e: Option<&MobEntry>| e.is_some_and(|e| e.mob.alive() && e.mob.love > 0);
                    if !ready(mobs.get(&id)) || !ready(mobs.get(&partner)) {
                        continue;
                    }
                    let cause = {
                        let mut causes = self.love_cause.lock().unwrap();
                        let cause = causes.remove(&id).or_else(|| causes.get(&partner).copied());
                        causes.remove(&partner);
                        cause
                    };
                    let mut at = None;
                    for k in [id, partner] {
                        if let Some(e) = mobs.get_mut(&k) {
                            e.mob.love = 0;
                            e.mob.age = 6000;
                            // `Frog.spawnChildFromBreeding`: ребёнок не спавнится,
                            // лягушка получает `IS_PREGNANT` и позже мечет икру.
                            if k == id && e.mob.species == Species::Frog {
                                e.mob.frog_pregnant = true;
                            }
                            at.get_or_insert((e.mob.species, e.mob.pos));
                        }
                    }
                    if let Some((species, pos)) = at
                        && species != Species::Frog
                    {
                        births.push((species, pos, id, partner, cause));
                    }
                    drop(mobs);
                    // Лягушка: отмена `EntityFertilizeEggEvent` — икры не будет.
                    if at.is_some_and(|(s, _)| s == Species::Frog)
                        && !self.egg_fertilized(id, partner, cause)
                        && let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id)
                    {
                        e.mob.frog_pregnant = false;
                    }
                }
                // `Creeper.tick`: шипение и игровое событие `prime_fuse`.
                Out::Primed => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(
                            None,
                            "minecraft:entity.creeper.primed",
                            crate::sounds::HOSTILE,
                            pos,
                            1.0,
                            0.5,
                        );
                        self.emit_vibration(pos, "minecraft:prime_fuse");
                    }
                }
                // Взрыв разобран в тике: моб уже убран.
                Out::Explode(_) => {}
                // `CubeMobMoveControl.tick` и `Slime.tick`: прыжок (`getSoundPitch`:
                // ×1.4 у маленького, ×0.8 у большого) и шлепок при приземлении.
                Out::CubeSound { jump } => {
                    let mob = self.sim().mobs.lock().unwrap().get(&id).map(|e| {
                        let kind = if jump { "jump" } else { "squish" };
                        (
                            e.mob.pos,
                            e.mob.cube_size,
                            e.mob.volume(),
                            e.mob.sound(kind),
                            e.mob.species == Species::SulfurCube,
                        )
                    });
                    let Some((pos, size, volume, name, neutral)) = mob else {
                        continue;
                    };
                    let source = if neutral {
                        crate::sounds::NEUTRAL
                    } else {
                        crate::sounds::HOSTILE
                    };
                    let r = (rand::random::<f32>() - rand::random::<f32>()) * 0.2 + 1.0;
                    let pitch = mb::cube::sound_pitch(jump, size, r);
                    self.play_sound(None, &name, source, pos, volume, pitch);
                    if !jump {
                        self.emit_vibration(pos, "minecraft:bounce");
                    }
                }
                Out::Shoot { target, power } => {
                    self.mob_shoot(id, Uuid::from_u128(target), power, false)
                }
                Out::ShootCrossbow { target } => {
                    self.mob_shoot(id, Uuid::from_u128(target), 1.0, true)
                }
                Out::Crossbow(pull) => self.mob_crossbow(id, pull),
                Out::LlamaSpit { target } => self.mob_llama_spit(id, Uuid::from_u128(target)),
                Out::JoinSchool { leader, joined } => self.join_school(leader, &joined),
                Out::LeaveSchool { leader } => {
                    if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&leader) {
                        e.mob.school_size = (e.mob.school_size - 1).max(1);
                    }
                }
                Out::DolphinTreasure => self.dolphin_treasure(id),
                Out::DolphinSparkle => self
                    .hub
                    .send_about(id, inv::entity_event(self.ids.entity_event, id, 38)),
                Out::LlamaJoinCaravan { head } => self.llama_join_caravan(id, head),
                Out::LlamaLeaveCaravan { head } => self.llama_leave_caravan(id, head),
                Out::Reinforce { attacker } => {
                    self.zombie_reinforcements(id, Uuid::from_u128(attacker))
                }
                Out::Pickup { item } => self.mob_pickup(id, item),
                // `CatRelaxOnOwnerGoal.stop`: утренний подарок из
                // `gameplay/cat_morning_gift` после случайного телепорта.
                Out::CatMorningGift => self.cat_morning_gift(id),
                // `LongDistancePatrolGoal.tick`: спутники лидера в 16 блоках
                // (`getBoundingBox().inflate(16)`) получают его точку пути.
                Out::PatrolTarget(to) => self.share_patrol_target(id, to),
                Out::RaiderShout { target, attacking } => self.raider_shout(id, target, attacking),
                Out::RaiderAmbient => self.raider_ambient(id),
                Out::RaidRecruit => self.raid_recruit(id),
                Out::RaiderCelebrate => self.raider_celebrate(id),
                Out::RaidBannerPickup(item) => self.raid_banner_pickup(id, item),
                Out::BlazeFireball { target } => {
                    self.mob_blaze_fireball(id, Uuid::from_u128(target))
                }
                Out::GhastWarn => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        let at = [
                            pos[0].floor() as i32,
                            pos[1].floor() as i32,
                            pos[2].floor() as i32,
                        ];
                        self.hub.send(
                            None,
                            play::level_event(self.ids.level_event, 1015, at, 0, false),
                        );
                    }
                }
                Out::BatTakeoff => self.bat_takeoff(id),
                Out::ShulkerSplit { at } => self.shulker_split(id, at),
                Out::DragonFireball { target } => {
                    self.mob_dragon_fireball(id, Uuid::from_u128(target))
                }
                Out::GhastFireball { target } => {
                    self.mob_ghast_fireball(id, Uuid::from_u128(target))
                }
                Out::ShulkerBullet { target } => {
                    self.mob_shulker_bullet(id, Uuid::from_u128(target))
                }
                Out::BreezeWindCharge { target } => {
                    self.mob_breeze_wind_charge(id, Uuid::from_u128(target))
                }
                // `BreezeAi.SlideToTargetSink.start`: звук скольжения.
                Out::BreezeSlide => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(
                            None,
                            "minecraft:entity.breeze.slide",
                            crate::sounds::HOSTILE,
                            pos,
                            1.0,
                            1.0,
                        );
                    }
                }
                // `RemoveBlockGoal.tick` зомби над черепашьим яйцом.
                Out::EggCrumbs(at) => self.egg_crumbs(at),
                Out::EggCrack(at) => {
                    let pitch = 0.9 + rand::random::<f32>() * 0.2;
                    self.play_sound(
                        None,
                        "minecraft:entity.zombie.destroy_egg",
                        crate::sounds::HOSTILE,
                        at.map(|v| f64::from(v) + 0.5),
                        0.5,
                        pitch,
                    );
                }
                Out::EggGone(at) => self.egg_gone(id, at),
                // `Phantom.PhantomAttackStrategyGoal.tick`: звук пикирования.
                Out::PhantomSwoop => {
                    let data = self
                        .sim()
                        .mobs
                        .lock()
                        .unwrap()
                        .get(&id)
                        .map(|e| (e.mob.pos, e.mob.sound("swoop")));
                    if let Some((pos, sound)) = data {
                        self.play_sound(
                            None,
                            &sound,
                            crate::sounds::HOSTILE,
                            pos,
                            10.0,
                            0.95 + rand::random::<f32>() * 0.1,
                        );
                    }
                }
                // `Phantom.PhantomSweepAttackGoal.tick`: укус (`levelEvent 1039`).
                Out::PhantomBite => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        let at = [
                            pos[0].floor() as i32,
                            pos[1].floor() as i32,
                            pos[2].floor() as i32,
                        ];
                        self.hub.send(
                            None,
                            play::level_event(self.ids.level_event, 1039, at, 0, false),
                        );
                    }
                }
                // `Phantom.PhantomSweepAttackGoal`: `Cat.hiss()` у кошки в
                // 16 блоках от пикирующего фантома.
                Out::CatHiss(cat_id) => {
                    let data = self
                        .sim()
                        .mobs
                        .lock()
                        .unwrap()
                        .get(&cat_id)
                        .map(|e| (e.mob.pos, e.mob.sound("hiss")));
                    if let Some((pos, sound)) = data {
                        self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, 0.6, 1.0);
                    }
                }
                // `Armadillo`: звуки roll/land/unroll_*.
                Out::ArmadilloSound(name) => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(None, name, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
                    }
                }
                // `Armadillo.customServerAiStep`: подарок из `armadillo_shed`.
                // `Camel.makeSound` и `GameEvent.ENTITY_ACTION`.
                Out::CamelPose(sound) => {
                    let at = self
                        .sim()
                        .mobs
                        .lock()
                        .unwrap()
                        .get(&id)
                        .map(|e| (e.mob.pos, e.mob.sound(sound)));
                    if let Some((pos, sound)) = at {
                        self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
                        self.emit_vibration(pos, "minecraft:entity_action");
                    }
                }
                Out::Sound(name, volume) => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(None, name, crate::sounds::NEUTRAL, pos, volume, 1.0);
                    }
                }
                Out::SquidPulse => self
                    .hub
                    .send_about(id, inv::entity_event(self.ids.entity_event, id, 19)),
                Out::FrogEat => {
                    self.frog_sound(id, "minecraft:entity.frog.eat");
                }
                Out::FrogCatch(uuid) => {
                    {
                        let mut mobs = self.sim().mobs.lock().unwrap();
                        let pos = mobs.get(&id).map(|e| e.mob.pos);
                        // Добычу рвёт к лягушке со скоростью 0.75.
                        if let Some(pos) = pos
                            && let Some(prey) = mobs.values_mut().find(|e| e.mob.uuid == uuid)
                        {
                            let d: [f64; 3] = std::array::from_fn(|i| pos[i] - prey.mob.pos[i]);
                            let len = d.iter().map(|v| v * v).sum::<f64>().sqrt();
                            prey.mob.vel = if len < 1.0e-5 {
                                [0.0; 3]
                            } else {
                                d.map(|v| v / len * 0.75)
                            };
                        }
                    }
                    self.frog_sound(id, "minecraft:entity.frog.tongue");
                }
                Out::FrogTongue(uuid) => {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let target = uuid.and_then(|u| {
                        mobs.iter()
                            .find(|(_, other)| other.mob.uuid == u)
                            .map(|(&other_id, _)| other_id)
                    });
                    if let Some(e) = mobs.get_mut(&id) {
                        e.mob.frog_tongue_target = target.unwrap_or(-1);
                    }
                }
                Out::SnifferDig => {
                    let pos = {
                        let mut mobs = self.sim().mobs.lock().unwrap();
                        let Some(e) = mobs.get_mut(&id) else {
                            continue;
                        };
                        let pos = e.mob.pos;
                        let dig = [
                            pos[0].floor() as i32,
                            pos[1].floor() as i32 - 1,
                            pos[2].floor() as i32,
                        ];
                        crate::mobs::remember_sniff(&mut e.mob, dig);
                        pos
                    };
                    let name = if rand::random::<bool>() {
                        "minecraft:torchflower_seeds"
                    } else {
                        "minecraft:pitcher_pod"
                    };
                    if let Some(item) = self.item_id(name) {
                        let vel = [
                            (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                            0.15,
                            (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                        ];
                        self.drop_item(
                            [pos[0], pos[1] + 0.5, pos[2]],
                            vel,
                            Stack::new(item, 1),
                            items::BLOCK_DELAY,
                        );
                    }
                    self.play_sound(
                        None,
                        "minecraft:entity.sniffer.drop_seed",
                        crate::sounds::NEUTRAL,
                        pos,
                        1.0,
                        1.0,
                    );
                }
                Out::HorseStand => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(
                            None,
                            "minecraft:entity.horse.angry",
                            crate::sounds::NEUTRAL,
                            pos,
                            1.0,
                            1.0,
                        );
                    }
                }
                Out::SnifferHappy => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(
                            None,
                            "minecraft:entity.sniffer.happy",
                            crate::sounds::NEUTRAL,
                            pos,
                            1.0,
                            1.0,
                        );
                    }
                }
                Out::TurtleEgg(at) => {
                    if let Some(&egg) = self.survival.block_defaults.get("minecraft:turtle_egg")
                        && self
                            .block(at)
                            .is_some_and(|s| self.state_name(s) == "minecraft:air")
                    {
                        // `TurtleLayEggGoal`: `EGGS = random.nextInt(4) + 1`.
                        let eggs = laid.unwrap_or_else(|| 1 + rand::random::<u32>() % 4);
                        let state = self
                            .survival
                            .placement
                            .with_prop(egg, "eggs", &eggs.to_string())
                            .unwrap_or(egg);
                        self.set_block(at, state);
                        self.hub.send(
                            None,
                            play::block_update(self.ids.block_update, at, state as i32),
                        );
                    }
                }
                // `AllayAi.GoAndGiveItemsToTarget`: бросаем всё, кроме
                // предмета в руке, в сторону блока нот или игрока.
                Out::AllayThrow(target) => {
                    let (pos, thrown) = {
                        let mut mobs = self.sim().mobs.lock().unwrap();
                        let Some(e) = mobs.get_mut(&id) else {
                            continue;
                        };
                        if e.mob.species != Species::Allay {
                            continue;
                        }
                        let Some(held) = e.mob.equipment[0] else {
                            continue;
                        };
                        if held.count <= 1 {
                            continue;
                        }
                        e.mob.equipment[0] = Some(Stack { count: 1, ..held });
                        (
                            e.mob.pos,
                            Stack {
                                count: held.count - 1,
                                ..held
                            },
                        )
                    };
                    let d = [target[0] - pos[0], target[1] - pos[1], target[2] - pos[2]];
                    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1.0e-4);
                    self.drop_item(
                        [pos[0], pos[1] + 0.5, pos[2]],
                        [d[0] / len * 0.5, d[1] / len * 0.5 + 0.1, d[2] / len * 0.5],
                        thrown,
                        Duration::from_millis(500),
                    );
                    let pitch = crate::mobs::ALLAY_THROW_PITCHES
                        [rand::random::<usize>() % crate::mobs::ALLAY_THROW_PITCHES.len()];
                    self.play_sound(
                        None,
                        "minecraft:entity.allay.item_thrown",
                        crate::sounds::NEUTRAL,
                        pos,
                        0.25,
                        pitch,
                    );
                    self.refresh_mob(id);
                }
                // `Allay.pickUpItem` → `InventoryCarrier.pickUpItem`: стопка
                // того же вида уходит в единственный слот (до max stack),
                // остаток остаётся на земле.
                Out::AllayPickup(gid) => {
                    let stack = {
                        let dropped = self.sim().dropped.lock().unwrap();
                        dropped.get(&gid).map(|d| d.stack)
                    };
                    let Some(stack) = stack else {
                        continue;
                    };
                    let max = self.max_stack(stack.item);
                    let added = {
                        let mut mobs = self.sim().mobs.lock().unwrap();
                        let Some(e) = mobs.get_mut(&id) else {
                            continue;
                        };
                        if e.mob.species != Species::Allay {
                            continue;
                        }
                        let Some(held) = e.mob.equipment[0] else {
                            continue;
                        };
                        if !held.same_kind(&stack) {
                            continue;
                        }
                        let take = (max - held.count).min(stack.count);
                        if take <= 0 {
                            continue;
                        }
                        e.mob.equipment[0] = Some(Stack {
                            count: held.count + take,
                            ..held
                        });
                        take
                    };
                    if added == stack.count {
                        self.sim().dropped.lock().unwrap().remove(&gid);
                        self.mark_drops_dirty();
                        self.hub.remove_tracked(&[gid]);
                    } else {
                        let mut dropped = self.sim().dropped.lock().unwrap();
                        if let Some(d) = dropped.get_mut(&gid) {
                            d.stack.count -= added;
                            let stack = d.stack;
                            drop(dropped);
                            self.hub.send_about(
                                gid,
                                chunkwake_protocol::inventory::set_entity_item(
                                    self.ids.set_entity_data,
                                    gid,
                                    Some(stack),
                                ),
                            );
                        }
                    }
                    self.refresh_mob(id);
                }
                Out::AgeLockParticle { pos, .. } | Out::GrowSparkle(pos) => {
                    let name = match out {
                        Out::GrowSparkle(_) => "minecraft:happy_villager",
                        Out::AgeLockParticle { locked: true, .. } => "minecraft:pause_mob_growth",
                        _ => "minecraft:reset_mob_growth",
                    };
                    if let Some(particle) = self.particle_id(name) {
                        self.hub.send(
                            None,
                            play::level_particles(
                                self.ids.level_particles,
                                particle,
                                false,
                                pos,
                                [0.0; 3],
                                0.0,
                                1,
                            ),
                        );
                    }
                }
                Out::TadpoleGrow => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        // `Frog.finalizeSpawn(CONVERSION)` ->
                        // `VariantUtils.selectVariantToSpawn` по тегам биома.
                        let variant = self.frog_variant_at(pos);
                        self.spawn_mob_with(
                            Species::Frog,
                            pos,
                            0.0,
                            false,
                            Some("CONVERSION"),
                            |m| {
                                m.frog_variant = variant;
                                m.persistent = true;
                            },
                        );
                        self.remove_entity(id);
                    }
                }
                // `SkeletonTrapGoal.tick`: молния, скелет-всадник и ещё три
                // лошади; всадники пока не поддерживаются — спавним скелета.
                Out::SkeletonTrap => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        // `SkeletonHorseTrapTriggerGoal`: визуальная молния и три
                        // оседланных скелетами скелет-лошади рядом с ловушкой.
                        self.summon_visual_lightning(pos);
                        for i in 0..3 {
                            let at = [pos[0] + f64::from(3 - i) * 0.5, pos[1], pos[2]];
                            let Some(horse) = self.spawn_mob(
                                Species::SkeletonHorse,
                                at,
                                0.0,
                                false,
                                Some("TRAP"),
                            ) else {
                                continue;
                            };
                            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&horse) {
                                e.mob.tamed = true;
                                e.mob.persistent = true;
                            }
                            let Some(rider) =
                                self.spawn_mob(Species::Skeleton, at, 0.0, false, Some("JOCKEY"))
                            else {
                                continue;
                            };
                            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&rider) {
                                e.set_vehicle(Some(horse));
                                e.mob.persistent = true;
                            }
                            self.hub.send_about(
                                horse,
                                play::set_passengers(self.ids.set_passengers, horse, &[rider]),
                            );
                        }
                        self.refresh_mob_meta(id);
                    }
                }
                Out::TurtleGrow => {
                    if self.rule_flag("mob_drops") {
                        let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                        if let Some(pos) = pos
                            && let Some(scute) = self.item_id("minecraft:turtle_scute")
                        {
                            self.drop_item(pos, popped(), Stack::new(scute, 1), items::BLOCK_DELAY);
                        }
                    }
                }
                Out::ArmadilloScute => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos
                        && self.rule_flag("mob_drops")
                        && let Some(scute) = self.item_id("minecraft:armadillo_scute")
                    {
                        self.drop_item(pos, popped(), Stack::new(scute, 1), items::BLOCK_DELAY);
                        let pitch = 1.0 + (rand::random::<f32>() - rand::random::<f32>()) * 0.2;
                        self.play_sound(
                            None,
                            "minecraft:entity.armadillo.scute_drop",
                            crate::sounds::NEUTRAL,
                            pos,
                            1.0,
                            pitch,
                        );
                    }
                }
                // `ArmadilloBallUp.tick`: выглядывание из шара.
                Out::ArmadilloPeek => {
                    self.hub
                        .send_about(id, inv::entity_event(self.ids.entity_event, id, 64));
                }
                Out::PandaPaw { drop } => {
                    self.hub.send_about(
                        id,
                        play::set_equipment(self.ids.set_equipment, id, &[(0, None)]),
                    );
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let (Some(pos), Some(stack)) = (pos, drop) {
                        self.drop_item(pos, [0.0, 0.2, 0.0], stack, items::BLOCK_DELAY);
                    } else if let Some(pos) = pos {
                        self.emit_vibration(pos, "minecraft:eat");
                    }
                }
                // `Panda.aiStep`: первый тик чихания — звук pre_sneeze.
                Out::PandaPreSneeze => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(
                            None,
                            "minecraft:entity.panda.pre_sneeze",
                            crate::sounds::NEUTRAL,
                            pos,
                            1.0,
                            1.0,
                        );
                    }
                }
                // `Panda.afterSneeze`: звук (частицу рисует клиент), прыжки взрослых
                // панд в 10 блоках и редкий дроп слизи (1/700).
                Out::PandaSneeze => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    let Some(pos) = pos else {
                        continue;
                    };
                    self.play_sound(
                        None,
                        "minecraft:entity.panda.sneeze",
                        crate::sounds::NEUTRAL,
                        pos,
                        1.0,
                        1.0,
                    );
                    {
                        let mut mobs = self.sim().mobs.lock().unwrap();
                        for e in mobs.values_mut() {
                            let d2 = (e.mob.pos[0] - pos[0]).powi(2)
                                + (e.mob.pos[1] - pos[1]).powi(2)
                                + (e.mob.pos[2] - pos[2]).powi(2);
                            if e.mob.species == Species::Panda
                                && e.mob.alive()
                                && !e.mob.is_baby()
                                && e.mob.on_ground
                                && !e.mob.in_water
                                && e.mob.panda_can_act()
                                && d2 <= 100.0
                            {
                                e.mob.jump = true;
                            }
                        }
                    }
                    if self.rule_flag("mob_drops")
                        && rand::random::<u32>().is_multiple_of(700)
                        && let Some(slime) = self.item_id("minecraft:slime_ball")
                    {
                        let vel = [
                            (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                            rand::random::<f64>() * 0.05,
                            (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                        ];
                        self.drop_item(
                            [pos[0], pos[1] + 0.5, pos[2]],
                            vel,
                            Stack::new(slime, 1),
                            items::BLOCK_DELAY,
                        );
                    }
                }
                // `Goat.dropHorn`: таран блока из `#minecraft:snaps_goat_horn`
                // снимает рог и роняет `goat_horn` с инструментом.
                Out::GoatHornBreak => {
                    let data = self
                        .sim()
                        .mobs
                        .lock()
                        .unwrap()
                        .get(&id)
                        .map(|e| (e.mob.pos, e.mob.vel, e.mob.is_baby(), e.mob.goat_screaming));
                    let Some((pos, vel, baby, screaming)) = data else {
                        continue;
                    };
                    if baby {
                        continue;
                    }
                    let len = (vel[0] * vel[0] + vel[2] * vel[2]).sqrt();
                    if len < 1e-6 {
                        continue;
                    }
                    let front = [
                        (pos[0] + vel[0] / len).floor() as i32,
                        pos[1].floor() as i32,
                        (pos[2] + vel[2] / len).floor() as i32,
                    ];
                    let tag = self.survival.block_tags.get("minecraft:snaps_goat_horn");
                    let snaps = |p: [i32; 3]| {
                        self.block(p)
                            .is_some_and(|s| tag.is_some_and(|t| t.contains(self.state_name(s))))
                    };
                    if !snaps(front) && !snaps([front[0], front[1] + 1, front[2]]) {
                        continue;
                    }
                    let removed = {
                        let mut mobs = self.sim().mobs.lock().unwrap();
                        mobs.get_mut(&id)
                            .is_some_and(|e| mb::goat_remove_horn(&mut e.mob))
                    };
                    if !removed {
                        continue;
                    }
                    let names: &[&str] = if screaming {
                        &mb::SCREAMING_GOAT_HORNS
                    } else {
                        &mb::REGULAR_GOAT_HORNS
                    };
                    let name = names[rand::random::<usize>() % names.len()];
                    let Some(instrument) = chunkwake_protocol::components::instrument_id(name)
                    else {
                        continue;
                    };
                    let Some(item) = self.item_id("minecraft:goat_horn") else {
                        continue;
                    };
                    let extra = chunkwake_protocol::components::intern(
                        chunkwake_protocol::components::Extra {
                            instrument: Some(instrument),
                            ..Default::default()
                        },
                    );
                    let stack = Stack {
                        item,
                        count: 1,
                        damage: 0,
                        extra,
                    };
                    let v = [
                        (rand::random::<f64>() - rand::random::<f64>()) * 0.2,
                        0.3 + rand::random::<f64>() * 0.4,
                        (rand::random::<f64>() - rand::random::<f64>()) * 0.2,
                    ];
                    self.drop_item([pos[0], pos[1] + 0.5, pos[2]], v, stack, items::BLOCK_DELAY);
                    self.play_sound(
                        None,
                        "minecraft:entity.goat.horn_break",
                        crate::sounds::NEUTRAL,
                        pos,
                        1.0,
                        1.0,
                    );
                    self.refresh_mob_meta(id);
                }
                Out::GuardianTarget { target } => {
                    self.mob_guardian_target(id, target.map(Uuid::from_u128))
                }
                Out::GuardianBeam { target } => self.mob_guardian_beam(id, Uuid::from_u128(target)),
                Out::PiglinBarter => self.mob_piglin_barter(id, true),
                Out::PiglinLetGo => self.mob_piglin_barter(id, false),
                Out::Rout(from) => self.mob_rout(id, from),
                Out::Herd(foe) => self.hoglin_herd(id, foe),
                Out::Climb(pony) => self.piglin_climb(id, Uuid::from_u128(pony)),
                Out::StepOff => {
                    if let Some(rider) = self.command_target(entity_uuid(id)) {
                        self.stop_riding(&rider);
                    }
                }
                Out::SwingDoor { at, open } => self.set_door_open(at, open),
                Out::Stab { used } => self.mob_stab(id, used),
                Out::Voice => {
                    let voice = {
                        let mobs = self.sim().mobs.lock().unwrap();
                        mobs.get(&id).map(|e| e.mob.sound(e.mob.voice()))
                    };
                    if let Some(voice) = voice {
                        self.mob_say(id, &voice);
                    }
                }
                Out::PiglinHunt { target } => self.mob_piglin_hunt(id, target),
                Out::ThrowTrident { target } => self.mob_throw_trident(id, Uuid::from_u128(target)),
                Out::IceBall { target } => self.mob_ice_ball(id, Uuid::from_u128(target)),
                Out::Snowball { target } => self.mob_snowball(id, Uuid::from_u128(target)),
                Out::EvokerFang { fang, low, high } => self.mob_evoker_fang(id, fang, low, high),
                Out::SummonVex { at, life } => self.mob_summon_vex(id, at, life),
                Out::WitchAttack { target } => self.mob_witch_attack(id, Uuid::from_u128(target)),
                Out::Shoulder { owner } => self.mob_shoulder(id, Uuid::from_u128(owner)),
                Out::Say(sound) => self.mob_say(id, sound),
                Out::EvokerWololo { target } => self.mob_evoker_wololo(target),
                Out::IllusionerMirror => self.mob_illusioner_mirror(id),
                Out::IllusionerBlindness { target } => self.mob_illusioner_blindness(target),
                // `Ravager.post_tick`: стан кончился — звук рёва.
                Out::RavagerRoarStart => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(
                            None,
                            "minecraft:entity.ravager.roar",
                            crate::sounds::HOSTILE,
                            pos,
                            1.0,
                            1.0,
                        );
                    }
                }
                Out::RavagerRoar => self.mob_ravager_roar(id),
                Out::ShootSkull { head, target } => {
                    self.wither_shoot(id, head.into(), Uuid::from_u128(target));
                }
                Out::WitherSpit { head, to } => {
                    self.wither_skull_at(id, head.into(), to, true);
                }
                Out::DragonBreathEnd(cloud) => self.drop_cloud(cloud),
                Out::DragonBreathAt(pos) => {
                    let cloud = self.spawn_dragon_breath_cloud(pos);
                    self.dragon_flame(id, cloud);
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    if let Some(d) = mobs.get_mut(&id).and_then(|e| e.mob.dragon.as_mut()) {
                        d.flame = Some(cloud);
                    }
                }
                // `Pufferfish.tick`: звук раздувания/сдувания.
                Out::PufferSound { blow_up } => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(
                            None,
                            if blow_up {
                                "minecraft:entity.puffer_fish.blow_up"
                            } else {
                                "minecraft:entity.puffer_fish.blow_out"
                            },
                            crate::sounds::NEUTRAL,
                            pos,
                            1.0,
                            1.0,
                        );
                    }
                }
                // `Pufferfish.playerTouch`: урон `1 + puff` и яд.
                Out::Thorns { target } => self.guardian_thorns(id, target),
                Out::CreakingStruck { by } => self.creaking_struck(id, by),
                Out::Ink => self.squid_ink(id),
                Out::PufferSting {
                    target,
                    damage,
                    poison,
                } => {
                    let target = Uuid::from_u128(target);
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.mob_strike(Species::Pufferfish, Uuid::nil(), target, pos, damage);
                        if let Some(&effect) = self.survival.effects.get("minecraft:poison") {
                            self.push_control(
                                target,
                                Control::Effect {
                                    effect: crate::survival::Effect::plain(effect, 0, poison),
                                    force: false,
                                    command: false,
                                },
                            );
                        }
                        self.play_sound(
                            None,
                            "minecraft:entity.puffer_fish.sting",
                            crate::sounds::NEUTRAL,
                            pos,
                            1.0,
                            1.0,
                        );
                    }
                }
                // `DolphinSwimWithPlayerGoal.start/tick`: 100 тиков
                // `minecraft:dolphins_grace` плывущему игроку рядом.
                Out::DolphinGrace { target } => {
                    if let Some(&effect) = self.survival.effects.get("minecraft:dolphins_grace") {
                        self.push_control(
                            Uuid::from_u128(target),
                            Control::Effect {
                                effect: crate::survival::Effect::plain(effect, 0, 100),
                                force: false,
                                command: false,
                            },
                        );
                    }
                }
                // `EatBlockGoal.start`: анимация опущенной головы.
                Out::EatStart => self
                    .hub
                    .send_about(id, inv::entity_event(self.ids.entity_event, id, 10)),
                // `EatBlockGoal.tick`: трава ломается, дёрн становится землёй
                // (если `mob_griefing`); овца ест в любом случае (`Sheep.ate`).
                Out::Eat(pos, plant) => {
                    if self.rule_flag("mob_griefing") {
                        let to = if plant {
                            self.survival.block_defaults.get("minecraft:air").copied()
                        } else if self.is_grass(pos) {
                            self.survival.block_defaults.get("minecraft:dirt").copied()
                        } else {
                            None
                        };
                        if let Some(state) = to {
                            let _edit = self.world_edit.lock().unwrap();
                            self.set_block(pos, state);
                        }
                    }
                    if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id)
                        && e.mob.species == Species::Sheep
                    {
                        e.mob.sheared = false;
                        if e.mob.is_baby() {
                            e.mob.age = (e.mob.age + 1200).min(0);
                        }
                    }
                    self.refresh_mob(id);
                }
                // `Rabbit.RaidGardenGoal`: откусить стадию моркови; `None` —
                // возраст 0, блок становится воздухом.
                Out::RabbitRaid { pos, age } => {
                    let Some(state) = self.block(pos) else {
                        continue;
                    };
                    if self.state_name(state) != "minecraft:carrots" {
                        continue;
                    }
                    let next = match age {
                        Some(age) => {
                            self.survival
                                .placement
                                .with_prop(state, "age", &age.to_string())
                        }
                        None => self.survival.block_defaults.get("minecraft:air").copied(),
                    };
                    if let Some(next) = next {
                        let edit = self.world_edit.lock().unwrap();
                        self.set_block(pos, next);
                        drop(edit);
                    }
                    self.hub.send(
                        None,
                        play::level_event(self.ids.level_event, 2001, pos, state as i32, false),
                    );
                    self.emit_vibration(
                        [
                            f64::from(pos[0]) + 0.5,
                            f64::from(pos[1]) + 0.5,
                            f64::from(pos[2]) + 0.5,
                        ],
                        "minecraft:block_change",
                    );
                }
                // `Fox.FoxEatBerriesGoal`: сорвать спелый куст (`age >= 2`)
                // или светящиеся ягоды с пещерной лианы.
                Out::FoxEatBerries {
                    pos,
                    glow,
                    count,
                    mouth,
                } => {
                    let Some(state) = self.block(pos) else {
                        continue;
                    };
                    let name = self.state_name(state);
                    let pl = &self.survival.placement;
                    if glow
                        && matches!(name, "minecraft:cave_vines" | "minecraft:cave_vines_plant")
                        && pl.prop(state, "berries") == Some("true")
                        && let Some(next) = pl.with_prop(state, "berries", "false")
                    {
                        let edit = self.world_edit.lock().unwrap();
                        self.set_block(pos, next);
                        drop(edit);
                        if let Some(item) = self.item_id("minecraft:glow_berries")
                            && count > 0
                        {
                            let at = [
                                f64::from(pos[0]) + 0.5,
                                f64::from(pos[1]) + 1.01,
                                f64::from(pos[2]) + 0.5,
                            ];
                            self.drop_item(
                                at,
                                [0.0, 0.1, 0.0],
                                Stack::new(item, count),
                                items::BLOCK_DELAY,
                            );
                        }
                        self.play_sound(
                            None,
                            "minecraft:block.cave_vines.pick_berries",
                            crate::sounds::BLOCKS,
                            [
                                f64::from(pos[0]) + 0.5,
                                f64::from(pos[1]) + 0.5,
                                f64::from(pos[2]) + 0.5,
                            ],
                            1.0,
                            0.8 + rand::random::<f32>() * 0.4,
                        );
                    } else if name == "minecraft:sweet_berry_bush"
                        && let Some(age) = pl.prop(state, "age").and_then(|v| v.parse::<u8>().ok())
                        && age >= 2
                        && let Some(next) = pl.with_prop(state, "age", "1")
                    {
                        let edit = self.world_edit.lock().unwrap();
                        self.set_block(pos, next);
                        drop(edit);
                        if let Some(item) = self.item_id("minecraft:sweet_berries") {
                            if mouth {
                                let mut mobs = self.sim().mobs.lock().unwrap();
                                if let Some(e) = mobs.get_mut(&id)
                                    && e.mob.equipment[0].is_none()
                                {
                                    e.mob.equipment[0] = Some(Stack::new(item, 1));
                                }
                            }
                            if count > 0 {
                                let at = [
                                    f64::from(pos[0]) + 0.5,
                                    f64::from(pos[1]) + 1.01,
                                    f64::from(pos[2]) + 0.5,
                                ];
                                self.drop_item(
                                    at,
                                    [0.0, 0.1, 0.0],
                                    Stack::new(item, count),
                                    items::BLOCK_DELAY,
                                );
                            }
                            if mouth {
                                self.refresh_mob(id);
                            }
                        }
                        self.play_sound(
                            None,
                            "minecraft:block.sweet_berry_bush.pick_berries",
                            crate::sounds::BLOCKS,
                            [
                                f64::from(pos[0]) + 0.5,
                                f64::from(pos[1]) + 0.5,
                                f64::from(pos[2]) + 0.5,
                            ],
                            1.0,
                            1.0,
                        );
                    }
                    self.emit_vibration(
                        [
                            f64::from(pos[0]) + 0.5,
                            f64::from(pos[1]) + 0.5,
                            f64::from(pos[2]) + 0.5,
                        ],
                        "minecraft:block_change",
                    );
                }
                // `Fox.DefendTrustedTargetGoal.start`: рычание.
                Out::FoxAggro => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(
                            None,
                            "minecraft:entity.fox.aggro",
                            crate::sounds::NEUTRAL,
                            pos,
                            1.0,
                            1.0,
                        );
                    }
                }
                // `Fox.FoxEatBerriesGoal.tick`: принюхивание на пути к кусту.
                Out::FoxSniff => {
                    let data = self
                        .sim()
                        .mobs
                        .lock()
                        .unwrap()
                        .get(&id)
                        .map(|e| (e.mob.pos, e.mob.sound("sniff"), e.mob.species));
                    if let Some((pos, sound, species)) = data {
                        self.play_sound(None, &sound, sound_source(species), pos, 1.0, 1.0);
                    }
                }
                // `BreakDoorGoal.tick`: звук удара по деревянной двери и взмах.
                Out::DoorHit(pos) => {
                    self.hub.send(
                        None,
                        play::level_event(self.ids.level_event, 1019, pos, 0, false),
                    );
                    self.hub.send_about(
                        id,
                        play::swing_animation(self.ids.swing_animation, id, 0, 1, 6),
                    );
                    self.emit_vibration(
                        [
                            pos[0] as f64 + 0.5,
                            pos[1] as f64 + 0.5,
                            pos[2] as f64 + 0.5,
                        ],
                        "minecraft:entity_action",
                    );
                }
                // `Level.destroyBlockProgress`: сетка ломания у зрителей.
                Out::DoorBreakProgress { pos, progress } => {
                    self.hub.send(
                        None,
                        play::block_destruction(
                            self.ids.block_destruction,
                            id,
                            pos,
                            progress as i8,
                        ),
                    );
                }
                Out::DoorBroken(pos) => {
                    self.emit_vibration(
                        [
                            pos[0] as f64 + 0.5,
                            pos[1] as f64 + 0.5,
                            pos[2] as f64 + 0.5,
                        ],
                        "minecraft:entity_action",
                    );
                    self.break_mob_door(pos);
                }
                // `HurtByTargetGoal.alertOthers`: свои того же вида рядом без цели.
                Out::ResetAnger => self.spread_universal_anger(id),
                // `IronGolem.offerFlower`: событие 11 — протянул, 34 — убрал.
                Out::OfferFlower(on) => {
                    let event = if on { 11 } else { 34 };
                    self.hub
                        .send_about(id, inv::entity_event(self.ids.entity_event, id, event));
                }
                Out::GiveFlower(taker) => self.give_flower(taker),
                Out::Alert(attacker) => {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let Some((species, pos, r, owner)) = mobs
                        .get(&id)
                        .map(|e| (e.mob.species, e.mob.pos, e.mob.follow_range(), e.mob.owner))
                    else {
                        continue;
                    };
                    for (&other, e) in mobs.iter_mut() {
                        let m = &mut e.mob;
                        if other != id
                            && m.alive()
                            && m.target.is_none()
                            && mb::heeds_alert(species, owner, m)
                            && (m.pos[0] - pos[0]).abs() < r + 1.0
                            && (m.pos[1] - pos[1]).abs() < 11.0
                            && (m.pos[2] - pos[2]).abs() < r + 1.0
                        {
                            m.target = Some(attacker);
                        }
                    }
                }
                // `ChargeAttack.start`: звук рывка (`SoundEvents.NAUTILUS_DASH` /
                // `ZOMBIE_NAUTILUS_DASH`, volume/pitch 1.0).
                Out::NautilusChargeSound { species } => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        let sound = match species {
                            Species::Nautilus => "minecraft:entity.nautilus.dash",
                            Species::ZombieNautilus => "minecraft:entity.zombie_nautilus.dash",
                            _ => continue,
                        };
                        self.play_sound(None, sound, sound_source(species), pos, 1.0, 1.0);
                    }
                }
                // `ChargeAttack.dealDamageToTarget`/`dealKnockBack`.
                Out::NautilusChargeHit {
                    attacker,
                    victim,
                    player: _,
                    from,
                    yaw,
                    damage,
                    power,
                } => {
                    let species = self
                        .sim()
                        .mobs
                        .lock()
                        .unwrap()
                        .get(&id)
                        .map(|e| e.mob.species)
                        .unwrap_or(Species::Nautilus);
                    self.nautilus_charge_hit(NautilusHit {
                        attacker,
                        victim,
                        species,
                        from,
                        yaw,
                        attack: damage,
                        power,
                    });
                }
                Out::SulfurPrime => {
                    let lit = self.sulfur_ignited(id);
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos.filter(|_| lit) {
                        self.play_sound(
                            None,
                            "minecraft:entity.tnt.primed",
                            crate::sounds::BLOCKS,
                            pos,
                            1.0,
                            1.0,
                        );
                        self.emit_vibration(pos, "minecraft:prime_fuse");
                    }
                }
                Out::SulfurExplode { power, fire } => {
                    if self.rule_flag("tnt_explodes") {
                        let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                        if let Some(pos) = pos {
                            self.explode_at(pos, power, fire, true);
                        }
                    }
                }
                Out::SulfurSound(kind) => {
                    let (pos, sound) = {
                        let mobs = self.sim().mobs.lock().unwrap();
                        let Some(e) = mobs.get(&id) else { continue };
                        let s = match kind {
                            0 => mb::sulfur::SULFUR_SOUND_ABSORB.to_owned(),
                            1 => mb::sulfur::SULFUR_SOUND_EJECT.to_owned(),
                            2 => e.mob.sulfur.sound.push_sound.clone(),
                            3 => e.mob.sulfur.sound.hit_sound.clone(),
                            _ => continue,
                        };
                        (e.mob.pos, s)
                    };
                    self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
                }
                Out::SulfurContact { target, index } => {
                    let (from, contact_type, amount, attribute, cube_uuid) = {
                        let mobs = self.sim().mobs.lock().unwrap();
                        let Some(e) = mobs.get(&id) else { continue };
                        let Some(c) = e.mob.sulfur.contact_damage.get(index as usize) else {
                            continue;
                        };
                        (
                            e.mob.pos,
                            c.damage_type.clone(),
                            c.amount,
                            c.attribute_to_source,
                            e.mob.uuid,
                        )
                    };
                    if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
                        let _ = &mut *e;
                    }
                    self.sulfur_contact_damage(
                        cube_uuid,
                        from,
                        target,
                        &contact_type,
                        amount,
                        attribute,
                    );
                }
                // Обрабатывается в основном цикле до удаления сущности,
                // чтобы событие 20 ушло раньше `remove_entities`.
                Out::SilverfishMerge { .. } => {}
            }
        }
        for (species, pos, mother, father, cause) in births {
            // `Fox.FoxBreedGoal`: игрок, который свёл пару, становится
            // доверенным для обоих родителей.
            if matches!(species, Species::Turtle | Species::Sniffer)
                && !self.egg_fertilized(mother, father, cause)
            {
                continue;
            }
            if species == Species::Turtle {
                let mut mobs = self.sim().mobs.lock().unwrap();
                if let Some(e) = mobs.get_mut(&mother) {
                    e.mob.turtle_has_egg = true;
                }
            }
            if species == Species::Fox
                && let Some(player) = cause
            {
                let mut mobs = self.sim().mobs.lock().unwrap();
                for parent in [mother, father] {
                    if let Some(e) = mobs.get_mut(&parent) {
                        e.mob.fox_trust(player.as_u128());
                    }
                }
            }
            // У черепахи и нюхача детёныша сразу нет: `TurtleBreedGoal.breed`
            // только даёт матери яйцо, `Sniffer.spawnChildFromBreeding` роняет
            // `sniffer_egg`. Опыт и достижение — как у всех.
            if matches!(species, Species::Turtle | Species::Sniffer) {
                if species == Species::Sniffer
                    && let Some(egg) = self.item_id("minecraft:sniffer_egg")
                {
                    let vel = [
                        rand::random::<f64>() * 0.2 - 0.1,
                        0.2,
                        rand::random::<f64>() * 0.2 - 0.1,
                    ];
                    self.drop_item(pos, vel, Stack::new(egg, 1), items::BLOCK_DELAY);
                    self.play_sound(
                        None,
                        "minecraft:block.sniffer_egg.plop",
                        crate::sounds::NEUTRAL,
                        pos,
                        1.0,
                        (rand::random::<f32>() - rand::random::<f32>()) * 0.2 + 0.5,
                    );
                }
                self.breeding_reward(species, pos, 1 + (rand::random::<u32>() % 7) as i32, cause);
                continue;
            }
            let Some(child) = self.bear_child(pos, mother, father, "BREEDING", |_| {}) else {
                continue;
            };
            let mut xp = 1 + (rand::random::<u32>() % 7) as i32;
            let reply = self.sync_event(Event::Breed, || format!("{child} {mother} {father} {xp}"));
            match reply.as_deref().map(str::trim) {
                Some("c") => {
                    self.sim().mobs.lock().unwrap().remove(&child);
                    self.hub.remove_tracked(&[child]);
                    continue;
                }
                Some(v) => xp = v.parse().unwrap_or(xp),
                None => {}
            }
            self.breeding_reward(species, pos, xp, cause);
        }
    }

    /// `Squid.spawnInk`: звук и 30 капель вниз от тела.
    fn squid_ink(&self, id: i32) {
        let Some((pos, turn, baby, sound, volume, glow)) = ({
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&id).map(|e| {
                let m = &e.mob;
                let glow = m.species == Species::GlowSquid;
                let sound = m.sound("squirt");
                (
                    m.pos,
                    (m.squid.tilt, m.yaw),
                    m.is_baby(),
                    sound,
                    m.volume(),
                    glow,
                )
            })
        }) else {
            return;
        };
        let pitch = crate::sounds::pitch_voice(baby);
        self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, volume, pitch);
        let ink = if glow {
            "minecraft:glow_squid_ink"
        } else {
            "minecraft:squid_ink"
        };
        let Some(ink) = self.particle_id(ink) else {
            return;
        };
        // `Squid.rotateVector`: наклон тела, затем его поворот.
        let (tilt_sin, tilt_cos) = f64::from(turn.0).to_radians().sin_cos();
        let (sin, cos) = f64::from(-turn.1).to_radians().sin_cos();
        let rotate = |[x, y, z]: [f64; 3]| {
            let (y, z) = (y * tilt_cos + z * tilt_sin, z * tilt_cos - y * tilt_sin);
            [x * cos + z * sin, y, z * cos - x * sin]
        };
        let mouth = rotate([0.0, -1.0, 0.0]);
        let at = [
            pos[0] + mouth[0],
            pos[1] + mouth[1] + 0.5,
            pos[2] + mouth[2],
        ];
        for _ in 0..30 {
            let side = || f64::from(rand::random::<f32>()) * 0.6 - 0.3;
            let (x, z) = (side(), side());
            let far = if baby { 0.1 } else { 0.3 } + f64::from(rand::random::<f32>()) * 2.0;
            let dir = rotate([x, -1.0, z]).map(|v| (v * far) as f32);
            self.hub.send_about(
                id,
                play::level_particles(self.ids.level_particles, ink, false, at, dir, 0.1, 0),
            );
        }
    }

    /// `Guardian.hurtServer`: 2 урона `thorns` ударившему.
    fn guardian_thorns(&self, id: i32, target: u128) {
        let mobs = self.sim().mobs.lock().unwrap();
        let Some((uuid, pos)) = mobs.get(&id).map(|e| (e.mob.uuid, e.mob.pos)) else {
            return;
        };
        let foe = mobs.iter().find(|(_, e)| e.mob.uuid == target);
        let foe = foe.map(|(&id, _)| id);
        drop(mobs);
        if let Some(foe) = foe {
            let src = mb::Source::at(pos, Some(uuid)).kind("minecraft:thorns");
            self.hurt_mob_by(foe, 2.0, src);
        } else {
            let cause = crate::survival::Cause::from_damage_type("minecraft:thorns");
            let blame = crate::survival::Blame::by(uuid);
            self.push_control(
                Uuid::from_u128(target),
                Control::Hurt(2.0, cause, Some(pos), 0.0, 0, blame),
            );
        }
    }

    /// `SpawnEggItem.spawnOffspringFromSpawnEgg`: яйцо своего вида по мобу
    /// рождает детёныша на его месте.
    pub(super) fn egg_offspring(&self, parent: i32, egg: Stack, player: Uuid) -> bool {
        let Some(kind) = self
            .egg_kind(egg)
            .filter(|_| self.item_name(egg.item).ends_with("_spawn_egg"))
        else {
            return false;
        };
        let (species, pos) = {
            let mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get(&parent).filter(|e| e.mob.alive()) else {
                return false;
            };
            (e.mob.species, e.mob.pos)
        };
        if Species::from_name(&kind) != Some(species) || !mb::can_be_baby(species) {
            return false;
        }
        let nbt = self.item_entity_nbt(egg, &kind);
        let special = self.special_multiplier();
        let child = self.bear_child(pos, parent, parent, "SPAWNER_EGG", |m| {
            if !nbt.is_empty() {
                self.apply_mob_nbt(m, &nbt);
            }
            if species == Species::Fox {
                m.fox_trust(player.as_u128());
            }
            // `Zombie.onOffspringSpawnedFromEgg`.
            if species.is_zombie_like() {
                m.can_pick_up_loot = rand::random::<f32>() < 0.55 * special;
            }
        });
        child.is_some()
    }

    /// `getBreedOffspring`: детёныш пары (у яйца призыва оба родителя — сам моб).
    pub(super) fn bear_child(
        &self,
        pos: [f64; 3],
        mother: i32,
        father: i32,
        reason: &str,
        setup: impl FnOnce(&mut Mob),
    ) -> Option<i32> {
        let species = {
            let mobs = self.sim().mobs.lock().unwrap();
            mb::offspring_species(
                mobs.get(&mother)?.mob.species,
                mobs.get(&father)?.mob.species,
            )
        };
        // `Panda.getBreedOffspring`: гены ребёнка — от родителей.
        let panda_genes = if species == Species::Panda {
            let mobs = self.sim().mobs.lock().unwrap();
            let get = |id: i32| {
                mobs.get(&id)
                    .map(|e| (e.mob.panda_main_gene, e.mob.panda_hidden_gene))
            };
            Some((get(mother), get(father)))
        } else {
            None
        };
        // `Goat.getBreedOffspring`: крик от случайного родителя или 2 %.
        let goat_screaming = if species == Species::Goat {
            let mobs = self.sim().mobs.lock().unwrap();
            let get = |id: i32| mobs.get(&id).map(|e| e.mob.goat_screaming);
            Some((get(mother), get(father)))
        } else {
            None
        };
        // `Llama.getBreedOffspring`: сила/вариант от родителей.
        let llama_genes = if matches!(species, Species::Llama | Species::TraderLlama) {
            let mobs = self.sim().mobs.lock().unwrap();
            let get = |id: i32| {
                mobs.get(&id)
                    .map(|e| (e.mob.llama_strength, e.mob.llama_variant))
            };
            Some((get(mother), get(father)))
        } else {
            None
        };
        // `Horse.getBreedOffspring`: цвет и отметины от родителей.
        let horse_genes = if species == Species::Horse {
            let mobs = self.sim().mobs.lock().unwrap();
            let get = |id: i32| {
                mobs.get(&id)
                    .map(|e| (e.mob.horse_variant, e.mob.horse_markings))
            };
            Some((get(mother), get(father)))
        } else {
            None
        };
        // `Cat`/`Wolf`/`Parrot.getBreedOffspring`: вариант от случайного
        // родителя; у кошки/волка ещё смешивается цвет ошейника и
        // наследуется владелец.
        let cat_genes = if species == Species::Cat {
            let mobs = self.sim().mobs.lock().unwrap();
            let get = |id: i32| {
                mobs.get(&id).map(|e| {
                    (
                        e.mob.cat_variant,
                        e.mob.cat_collar,
                        e.mob.tamed,
                        e.mob.owner,
                    )
                })
            };
            Some((get(mother), get(father)))
        } else {
            None
        };
        let wolf_genes = if species == Species::Wolf {
            let mobs = self.sim().mobs.lock().unwrap();
            let get = |id: i32| {
                mobs.get(&id).map(|e| {
                    (
                        e.mob.wolf_variant,
                        e.mob.wolf_collar,
                        e.mob.tamed,
                        e.mob.owner,
                    )
                })
            };
            Some((get(mother), get(father)))
        } else {
            None
        };
        let parrot_genes = if species == Species::Parrot {
            let mobs = self.sim().mobs.lock().unwrap();
            let get = |id: i32| mobs.get(&id).map(|e| e.mob.parrot_variant);
            Some((get(mother), get(father)))
        } else {
            None
        };
        // `Cow`/`Pig`/`Chicken.getBreedOffspring`: вариант от случайного
        // родителя.
        // Кролик, аксолотль: вид ребёнка — от родителей или редкий.
        let breed_genes = matches!(species, Species::Rabbit | Species::Axolotl).then(|| {
            let mobs = self.sim().mobs.lock().unwrap();
            let get = |id: i32| {
                mobs.get(&id).map(|e| match species {
                    Species::Rabbit => e.mob.rabbit_variant,
                    _ => e.mob.axolotl_variant,
                })
            };
            (get(mother), get(father))
        });
        let farm_genes = if matches!(species, Species::Cow | Species::Pig | Species::Chicken) {
            let mobs = self.sim().mobs.lock().unwrap();
            let get = |id: i32| {
                mobs.get(&id).map(|e| match species {
                    Species::Cow => e.mob.cow_variant,
                    Species::Pig => e.mob.pig_variant,
                    _ => e.mob.chicken_variant,
                })
            };
            Some((get(mother), get(father)))
        } else {
            None
        };
        // `Nautilus.getBreedOffspring`: владелец матери уже в первом пакете детёныша.
        let nautilus_parent = if species == Species::Nautilus {
            self.sim()
                .mobs
                .lock()
                .unwrap()
                .get(&mother)
                .map(|e| (e.mob.tamed, e.mob.owner))
        } else {
            None
        };
        // `finalizeSpawn` у зомби и пиглинов раздал бы снаряжение и наездников.
        let finalize = species.is_ageable();
        let child = self.spawn_mob_final(species, pos, 0.0, true, Some(reason), finalize, |m| {
            if let Some((true, owner)) = nautilus_parent {
                m.tamed = true;
                m.owner = owner;
            }
            setup(m);
        })?;
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            if let Some(mut own) = mobs.remove(&child) {
                if let (Some(one), Some(other)) = (mobs.get(&mother), mobs.get(&father)) {
                    mb::inherit_from_parents(&mut own.mob, &one.mob, &other.mob);
                }
                mobs.insert(child, own);
            }
        }
        if let Some((Some(m), Some(f))) = horse_genes
            && let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&child)
        {
            let (variant, markings) = mb::horse_inherit(
                m,
                f,
                [
                    rand::random(),
                    rand::random(),
                    rand::random(),
                    rand::random(),
                ],
            );
            e.mob.horse_variant = variant;
            e.mob.horse_markings = markings;
        }
        self.refresh_mob(child);
        if let Some((Some(m), Some(f))) = cat_genes {
            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&child) {
                e.mob.cat_variant = if rand::random::<bool>() { m.0 } else { f.0 };
                if m.2 || f.2 {
                    e.mob.tamed = true;
                    e.mob.owner = m.3.or(f.3);
                    e.mob.cat_collar = mb::breed_collar_color(m.1, f.1, rand::random());
                }
            }
            self.refresh_mob_meta(child);
        }
        if let Some((Some(m), Some(f))) = wolf_genes {
            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&child) {
                e.mob.wolf_variant = if rand::random::<bool>() { m.0 } else { f.0 };
                if m.2 || f.2 {
                    e.mob.set_tame(true);
                    e.mob.owner = m.3.or(f.3);
                    e.mob.wolf_collar = mb::breed_collar_color(m.1, f.1, rand::random());
                }
            }
            self.refresh_mob(child);
            self.refresh_mob_attributes(child);
        }
        if let Some((Some(m), Some(f))) = parrot_genes {
            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&child) {
                e.mob.parrot_variant = if rand::random::<bool>() { m } else { f };
            }
            self.refresh_mob_meta(child);
        }
        if let Some((Some(m), Some(f))) = farm_genes {
            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&child) {
                let variant = if rand::random::<bool>() { m } else { f };
                match species {
                    Species::Cow => e.mob.cow_variant = variant,
                    Species::Pig => e.mob.pig_variant = variant,
                    _ => e.mob.chicken_variant = variant,
                }
            }
            self.refresh_mob_meta(child);
        }
        if let Some((Some(m), Some(f))) = breed_genes {
            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&child) {
                let own = if rand::random::<bool>() { m } else { f };
                if species == Species::Rabbit {
                    // `Rabbit.getBreedOffspring`: 1 из 20 — по биому, то есть
                    // тот, что дал `finalizeSpawn`.
                    if !rand::random::<u32>().is_multiple_of(20) {
                        e.mob.set_rabbit_variant(own);
                    }
                } else {
                    // `Axolotl.useRareVariant`: 1 из 1200 — синий.
                    let rare = rand::random::<u32>().is_multiple_of(1200);
                    e.mob.axolotl_variant = if rare { 4 } else { own };
                }
            }
            self.refresh_mob_meta(child);
        }
        if let Some((Some(m), Some(f))) = panda_genes
            && let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&child)
        {
            mb::panda_inherit_genes(&mut e.mob, m, f);
        }
        if let Some((Some(m), Some(f))) = goat_screaming {
            let scream =
                mb::goat_inherit_screaming(m, f, rand::random::<bool>, rand::random::<f64>);
            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&child) {
                e.mob.goat_screaming = scream;
            }
        }
        if let Some((Some(m), Some(f))) = llama_genes
            && let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&child)
        {
            mb::llama_inherit(&mut e.mob, m, f);
        }
        Some(child)
    }

    /// `Animal.finalizeSpawnChildFromBreeding`: опыт (правило `mob_drops`) и
    /// достижение того, кто свёл пару.
    fn breeding_reward(&self, species: Species, pos: [f64; 3], xp: i32, cause: Option<Uuid>) {
        if xp > 0 && self.rule_flag("mob_drops") {
            self.spawn_orbs_with(pos, xp, crate::orbs::REASON_BREED, cause, None);
        }
        if let Some(cause) = cause {
            let name = species.name();
            self.advancement_bred_animals(cause, name, name, name);
        }
    }
}
