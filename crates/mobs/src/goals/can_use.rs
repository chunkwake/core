//! `Goal.canUse`.

use super::*;

pub(super) fn can_use(g: &mut Goal, m: &mut Mob, c: &mut Ctx) -> bool {
    match g {
        Goal::Aqua(a) => a.can_use(m, c),
        Goal::Errand(e) => e.can_use(m, c),
        Goal::Fox(f) => f.can_use(m, c),
        Goal::Panda(p) => p.can_use(m, c),
        Goal::Visit(v) => v.can_use(m, c),
        Goal::Bee(b) => b.can_use(m, c),
        Goal::OfferFlower { target, .. } => {
            if !c.s.bright_outside || c.next_int(8000) != 0 {
                return false;
            }
            *target = gift_taker(m, c);
            target.is_some()
        }
        Goal::Breeze(_) => true,
        Goal::Roam(_) => m.target.is_none(),
        Goal::Muse(g) => g.may(m),
        Goal::Retreat => nether::may_retreat(m, c),
        Goal::Shun { to, speed } => {
            let Some(way) = nether::shun(m, c) else {
                return false;
            };
            (*to, *speed) = way;
            true
        }
        Goal::Covet(g) => g.can_use(m, c),
        Goal::PiglinLife(_) => m.target.is_none(),
        Goal::Spell(s) => s.can_use(m, c),
        Goal::Lob(l) => l.can_use(m, c),
        Goal::HeadHome { to } => {
            let Some((home, _)) = m.home.filter(|_| !m.within_home(m.pos)) else {
                return false;
            };
            let at = [
                f64::from(home[0]) + 0.5,
                f64::from(home[1]),
                f64::from(home[2]) + 0.5,
            ];
            match pos_towards(m, c, 16, 7, at, std::f64::consts::FRAC_PI_2) {
                Some(p) => {
                    *to = p;
                    true
                }
                None => false,
            }
        }
        Goal::PushDoor { door } => {
            let found = m.raider_raid_active.then(|| door_ahead(m, c.w)).flatten();
            *door = found.unwrap_or(*door);
            found.is_some()
        }
        Goal::Spear(g) => g.can_use(m, c),
        Goal::Lance(g) => g.able(m, c).is_some(),
        Goal::Float => {
            let floats =
                !m.stays_still() && (deep_water(m, c.w) || m.wet.is_some_and(|(_, lava)| lava));
            // `FoxFloatGoal.start`.
            if floats && m.species == Species::Fox {
                fox::fox_clear(m);
            }
            floats
        }
        Goal::FloatAround { .. } => crate::ghast::wants_to_float(m),
        Goal::GhastTempt { calm_down, player } => {
            if *calm_down > 0 {
                *calm_down -= 1;
                return false;
            }
            // Упряжь манит, пока своей нет.
            let harness = m.body_armor.is_none();
            let range = m.attr("minecraft:tempt_range", 16.0);
            *player =
                c.s.tempters
                    .iter()
                    .filter(|p| p.kind == crate::TEMPER_FOOD || harness)
                    .filter(|p| dist2(p.pos, m.pos) <= range * range)
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
                    .copied();
            player.is_some()
        }
        Goal::Spellcast => m.spell_cast > 0,
        Goal::Panic { to, .. } => {
            // `FoxPanicGoal`: защитница не паникует.
            if !should_panic(m) || m.fox_flag(crate::FOX_DEFENDING) {
                return false;
            }
            match panic_pos(m, c) {
                Some(p) => {
                    *to = p;
                    true
                }
                None => false,
            }
        }
        Goal::Breed { partner, .. } => {
            if m.love <= 0 {
                return false;
            }
            // `getFreePartner`: влюблённая пара (`canMate`) в 8 блоках, не в панике.
            let me = c.s.entity_id;
            *partner =
                c.s.kin
                    .iter()
                    .filter(|k| {
                        k.id != me
                            && can_mate(k.species, m.species)
                            && k.in_love
                            && !k.panicking
                            && dist2(k.pos, m.pos) <= 64.0
                            && (k.pos[0] - m.pos[0]).abs() <= 8.0 + m.size().0
                            && (k.pos[1] - m.pos[1]).abs() <= 8.0 + m.size().1
                            && (k.pos[2] - m.pos[2]).abs() <= 8.0 + m.size().0
                    })
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
                    .map(|k| k.id);
            partner.is_some() && (m.species != Species::Panda || panda_mates(m, c))
        }
        Goal::Tempt {
            calm_down, player, ..
        } => {
            // `CatTemptGoal.canUse`: только неприрученная кошка.
            if m.species == Species::Cat && m.tamed {
                return false;
            }
            if *calm_down > 0 {
                *calm_down -= 1;
                return false;
            }
            // Атрибут `tempt_range` — 10.
            *player =
                c.s.tempters
                    .iter()
                    .filter(|p| dist2(p.pos, m.pos) <= 100.0)
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
                    .copied();
            player.is_some()
        }
        Goal::FollowParent { parent, .. } => {
            if m.age >= 0 || m.fox_flag(crate::FOX_DEFENDING) {
                return false;
            }
            let (w, h) = m.size();
            // `BabyFollowAdult`: взрослый в 5–16 блоках (`AdultSensor`).
            let brain = brained(m.species);
            let (wide, tall, from) = if brain {
                (16.0, 16.0, 25.0)
            } else {
                (8.0, 4.0, 9.0)
            };
            let near =
                c.s.kin
                    .iter()
                    .filter(|k| {
                        k.species == m.species
                            && k.age >= 0
                            && (k.pos[0] - m.pos[0]).abs() <= wide + w
                            && (k.pos[1] - m.pos[1]).abs() <= tall + h
                            && (k.pos[2] - m.pos[2]).abs() <= wide + w
                    })
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)));
            match near {
                Some(k) if dist2(k.pos, m.pos) >= from && !m.camel_stays() => {
                    *parent = Some(k.id);
                    true
                }
                _ => false,
            }
        }
        Goal::FollowOwner { start, .. } => {
            // `unableToMoveToOwner`.
            if !m.tamed || m.sitting || m.passenger || m.leash.is_some() {
                return false;
            }
            m.owner
                .and_then(|o| c.player(o))
                .is_some_and(|p| dist2(m.pos, p.pos) >= *start * *start)
        }
        Goal::Stroll {
            interval,
            avoid_water,
            swim,
            to,
            ..
        } => {
            // `CopperGolemAi`: `RunOne(WALK_TARGET absent && cooldown present)`
            // — прогулка только во время памяти кулдауна и без активного пути.
            if m.species == Species::CopperGolem
                && (m.transport_cooldown.is_none() || !m.nav.is_done())
            {
                return false;
            }
            let wet = crate::in_water(m, c.w);
            // Прогулки «мозга» (`RandomStroll`) не ждут своей очереди.
            let brain = *swim
                && matches!(
                    m.species,
                    Species::Axolotl
                        | Species::Tadpole
                        | Species::Frog
                        | Species::Nautilus
                        | Species::ZombieNautilus
                );
            if brain && wet {
                return brain_swim_pos(m, c).inspect(|p| *to = *p).is_some();
            }
            match m.species {
                // `FishSwimGoal`: рыба в стае плывёт за вожаком.
                s if s.is_schooling_fish() && follows(m.school_leader, c) => return false,
                Species::Guardian | Species::ElderGuardian if m.target.is_some() => return false,
                Species::Turtle if wet || m.turtle_going_home || m.turtle_has_egg => return false,
                _ => {}
            }
            // `RandomStrollGoal.trigger`: после атаки страж уплывает сразу.
            if !std::mem::take(&mut m.stroll_now) {
                if m.no_action >= 100 {
                    return false;
                }
                if c.next_int(reduced(*interval)) != 0 {
                    return false;
                }
            }
            let (h, v) = if m.species == Species::CopperGolem {
                (2, 2)
            } else {
                (10, 7)
            };
            // `RandomStroll.swim`, а на суше `RandomStroll.stroll`.
            let ashore = matches!(m.species, Species::Frog | Species::Axolotl) && !wet;
            let p = if ashore {
                land_pos(m, c, h, v)
            } else if *swim {
                swim_pos(m, c, h, v)
            } else if *avoid_water {
                if wet {
                    land_pos(m, c, h + 5, v)
                } else if c.next_float() >= stroll_chance(m.species) {
                    land_pos(m, c, h, v)
                } else {
                    default_pos(m, c, h, v)
                }
            } else {
                default_pos(m, c, h, v)
            };
            match p {
                Some(p) => {
                    *to = p;
                    true
                }
                None => false,
            }
        }
        // `Silverfish.SilverfishMergeWithStoneGoal.canUse`: без цели и при
        // законченной навигации шанс спрятаться в соседний блок-хозяин;
        // иначе — обычный `RandomStrollGoal` с интервалом 10.
        Goal::SilverfishMerge { pos, to } => {
            if m.target.is_some() || !m.nav.is_done() {
                *pos = None;
                return false;
            }
            let base = [
                m.pos[0].floor() as i32,
                (m.pos[1] + 0.5).floor() as i32,
                m.pos[2].floor() as i32,
            ];
            if c.s.mob_griefing && c.next_int(reduced(10)) == 0 {
                let dirs: [[i32; 3]; 6] = [
                    [0, -1, 0],
                    [0, 1, 0],
                    [0, 0, -1],
                    [0, 0, 1],
                    [-1, 0, 0],
                    [1, 0, 0],
                ];
                let dir = dirs[c.next_int(6) as usize];
                let p = [base[0] + dir[0], base[1] + dir[1], base[2] + dir[2]];
                if c.info(p).silverfish_host {
                    *pos = Some(p);
                    *to = [0.0; 3];
                    return true;
                }
            }
            *pos = None;
            if m.no_action >= 100 || c.next_int(reduced(10)) != 0 {
                return false;
            }
            let Some(p) = default_pos(m, c, 10, 7) else {
                return false;
            };
            *to = p;
            true
        }
        Goal::LookAtPlayer { range, at, .. } => {
            // `CopperGolemAi`: взгляд на игрока не перекрывает транспорт.
            if m.species == Species::CopperGolem && m.transport_active()
                || m.fox_flag(crate::FOX_FACEPLANTED | crate::FOX_INTERESTED)
            {
                return false;
            }
            if c.next_float() >= 0.02 {
                return false;
            }
            if m.species == Species::Panda {
                if !m.panda_can_act() {
                    return false;
                }
                if let Some(gaze) = m.panda_gaze.take() {
                    *at = Some(gaze);
                    return true;
                }
            }
            // `getNearestPlayer(lookAtContext, x, eyeY, z)`: в дальности и на
            // виду. Свою цель ванильная цель тут же перезаписывает.
            let eye = m.eye();
            let r = range.max(2.0);
            *at =
                c.s.players
                    .iter()
                    .filter(|p| dist2(p.pos, m.pos) <= r * r && c.sees(m, p))
                    .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
                    .map(|p| p.uuid);
            at.is_some()
        }
        Goal::LookAround { .. } => c.next_float() < 0.02,
        Goal::EatBlock { .. } => {
            let chance = reduced(if m.is_baby() { 50 } else { 1000 });
            if c.next_int(chance) != 0 {
                return false;
            }
            let p = m.pos.map(|v| v.floor() as i32);
            c.info(p).short_grass || c.info([p[0], p[1] - 1, p[2]]).grass_block
        }
        // `RandomStandGoal.canUse`: только приручённая взрослая лошадь без
        // седла и всадника, не ест и не стоит; шанс 1/1000 за проход.
        Goal::RandomStand { time } => {
            if !matches!(
                m.species,
                Species::Horse
                    | Species::Donkey
                    | Species::Mule
                    | Species::SkeletonHorse
                    | Species::ZombieHorse
                    | Species::Llama
                    | Species::TraderLlama
            ) || !m.tamed
                || m.horse_saddle
                || m.ridden
                || m.is_baby()
                || m.horse_eating
                || m.horse_standing
            {
                return false;
            }
            if c.next_int(1000) != 0 {
                return false;
            }
            *time = 20 + c.next_int(20);
            true
        }
        // `MoveToBlockGoal.canUse`: поиск раз в 100–200 тиков.
        Goal::FoxEatBerries {
            target,
            wait,
            next_start,
            try_ticks,
            ..
        } => {
            if m.fox_flag(crate::FOX_SLEEPING) {
                return false;
            }
            if *next_start > 0 {
                *next_start -= 1;
                return false;
            }
            *next_start = reduced(200 + c.next_int(200));
            let Some(p) = find_berry(m, c, 12, 1) else {
                return false;
            };
            *target = Some(p);
            *wait = 0;
            *try_ticks = 0;
            true
        }
        // `Fox.FoxSearchForItemsGoal.canUse`: пустая пасть, нет цели/обидчика,
        // можно двигаться и `nextInt(reducedTickDelay(10)) == 0`.
        Goal::FoxSearchForItems { target } => {
            if m.equipment[0].is_some()
                || m.target.is_some()
                || m.last_hurt_by.is_some()
                || !fox_can_move(m)
                || c.next_int(reduced(10)) != 0
            {
                return false;
            }
            let Some(item) = fox_item_target(m, c) else {
                return false;
            };
            *target = Some(item);
            true
        }
        // `Rabbit.RaidGardenGoal.canUse`: `mobGriefing`, пауза `nextStartTick`,
        // `wantsMoreFood` (`moreCarrotTicks <= 0`) и морковь `age=7`.
        Goal::RabbitRaidGarden {
            target,
            next_start,
            try_ticks,
            can_raid,
            ..
        } => {
            if !c.s.mob_griefing {
                return false;
            }
            if *next_start > 0 {
                *next_start -= 1;
                return false;
            }
            *next_start = reduced(200 + c.next_int(200));
            if m.more_carrot_ticks > 0 {
                return false;
            }
            let Some(p) = find_carrot(m, c, 16, 1) else {
                return false;
            };
            *target = Some(p);
            *try_ticks = 0;
            *can_raid = true;
            true
        }
        Goal::Melee(g) => {
            // `PandaAttackGoal.canUse`.
            if m.species == Species::Panda && !m.panda_can_act() {
                return false;
            }
            // `MeleeAttack` пиглина: не с арбалетом в руке и не детёнышем.
            if m.species == Species::Piglin && (crate::holds_crossbow(m) || m.is_baby()) {
                return false;
            }
            // `AbstractSkeleton.reassessWeaponGoal`: с луком не дерётся.
            if m.species.is_bow_skeleton() && crate::holds_bow(m) {
                return false;
            }
            // `IronGolem.canAttack`: созданный игроком голем не бьёт игроков.
            if m.species == Species::IronGolem
                && m.player_created
                && m.target.is_some_and(|t| c.player(t).is_some())
            {
                return false;
            }
            // `BeeAttackGoal`: пока злится и не потеряла жало.
            if m.species == Species::Bee && !stings(m) {
                return false;
            }
            if i64::from(m.tick_count) - g.last_can_use < 20 {
                return false;
            }
            g.last_can_use = i64::from(m.tick_count);
            let Some(p) = m.target.and_then(|t| target_prey(m, c, t)) else {
                return false;
            };
            let water = crate::in_water(m, c.w);
            let walk = crate::walker(m, c.w, c.s.difficulty, water);
            g.path = m.nav.path_to(c.w, &walk, p.pos, 0, m.follow_range());
            (g.path.is_some() || crate::in_reach(m, &p)) && drowned_ok(m, c, &p)
        }
        Goal::NearestPlayer {
            interval,
            day_neutral,
            found,
            ..
        } => {
            // `ShulkerNearestAttackGoal.canUse`: на мирной сложности не цель.
            if m.species == Species::Shulker && c.s.difficulty == 0 {
                return false;
            }
            // `NearestAttackableWitchTargetGoal`: пока идёт перерыв после
            // лечения своих, игроков ведьма не трогает.
            if m.species == Species::Witch && m.witch_heal_cooldown > 0 {
                return false;
            }
            if *day_neutral && mob_brightness(m, c) >= 0.5 {
                return false;
            }
            if *interval > 0 && c.next_int(*interval) != 0 {
                return false;
            }
            let range = m.follow_range();
            let eye = m.eye();
            *found =
                c.s.prey
                    .iter()
                    // `NearestAttackableTargetGoal<Player>`: не защитная цель
                    // `ShulkerDefenseAttackGoal` (враждебные мобы).
                    .filter(|p| p.kind != PreyKind::Enemy)
                    // `Slime` и `Ghast`: цель не дальше 4 блоков по высоте.
                    .filter(|p| {
                        !matches!(m.species, Species::Slime | Species::Ghast)
                            || (p.pos[1] - m.pos[1]).abs() <= 4.0
                    })
                    // `GuardianAttackSelector`: не ближе трёх блоков.
                    .filter(|p| {
                        !matches!(m.species, Species::Guardian | Species::ElderGuardian)
                            || dist2(p.pos, m.pos) > 9.0
                    })
                    // `ShulkerNearestAttackGoal`: область поиска зависит от
                    // стороны крепления.
                    .filter(|p| m.species != Species::Shulker || shulker_axis_area(m, p))
                    // `NEAREST_TARGETABLE_PLAYER_NOT_WEARING_GOLD`: пиглин не
                    // трогает игрока в золотой броне, детёныш — никого.
                    .filter(|p| m.species != Species::Piglin || (!p.gold && !m.is_baby()))
                    .filter(|p| combat_ok(m, c, p, range))
                    .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
                    .map(|p| p.uuid);
            found.is_some()
        }
        Goal::MoveTowardsTarget { within, to, .. } => {
            let Some(p) = m.target.and_then(|t| target_prey(m, c, t)) else {
                return false;
            };
            if dist2(p.pos, m.pos) > *within * *within {
                return false;
            }
            pos_towards(m, c, 16, 7, p.pos, std::f64::consts::FRAC_PI_2)
                .inspect(|p| *to = *p)
                .is_some()
        }
        Goal::RunCrazy { to, .. } => {
            !m.tamed && m.ridden && default_pos(m, c, 5, 4).inspect(|p| *to = *p).is_some()
        }
        Goal::MoveBackToVillage { to, .. } => {
            !m.ridden && back_to_village(m, c).inspect(|p| *to = *p).is_some()
        }
        Goal::GolemStroll { to, .. } => {
            !m.ridden
                && c.next_int(reduced(240)) == 0
                && golem_stroll(m, c).inspect(|p| *to = *p).is_some()
        }
        Goal::DrownedToWater { to } => water_spot(m, c).inspect(|p| *to = *p).is_some(),
        Goal::DrownedTrident { .. } => {
            m.throws && m.target.is_some_and(|t| target_prey(m, c, t).is_some())
        }
        Goal::DrownedToBeach {
            block, next_start, ..
        } => {
            if *next_start > 0 {
                *next_start -= 1;
                return false;
            }
            *next_start = reduced(200 + c.next_int(200));
            night_swim(m, c)
                && m.pos[1] >= sea_level(m, c) - 3.0
                && beach(m, c).inspect(|p| *block = *p).is_some()
        }
        Goal::DrownedSwimUp { .. } => night_swim(m, c) && m.pos[1] < sea_level(m, c) - 2.0,
        Goal::WitherCharge => m.wither_invul > 0,
        Goal::WitherSkulls { .. } => m.target.is_some_and(|t| c.prey(t).is_some()),
        Goal::FlyingStroll { to, .. } => {
            !m.ridden
                && m.no_action < 100
                && c.next_int(reduced(120)) == 0
                && fly_pos(m, c).inspect(|p| *to = *p).is_some()
        }
        Goal::DefendVillage { foe, .. } => {
            if let Some(found) = village_foe(m, c) {
                *foe = Some(found);
            }
            foe.is_some_and(|f| target_prey(m, c, f).is_some())
        }
        Goal::AngryPlayer { tg } => {
            // `BeeBecomeAngryTargetGoal.beeCanTarget`.
            if m.species == Species::Bee && !stings(m) {
                return false;
            }
            // Злиться не на кого: без перебора игроков.
            if (m.angry_at.is_none() && !c.s.level.universal_anger) || c.next_int(reduced(10)) != 0
            {
                return false;
            }
            let range = m.follow_range();
            let eye = m.eye();
            tg.target_mob =
                c.s.players
                    .iter()
                    .filter(|p| angry_at(m, c, p.uuid) && target_prey(m, c, p.uuid).is_some())
                    .filter(|p| combat_ok(m, c, p, range))
                    .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
                    .map(|p| p.uuid);
            tg.target_mob.is_some()
        }
        Goal::EndermanLook { pending, .. } => {
            let range = m.follow_range();
            *pending =
                c.s.players
                    .iter()
                    .filter(|p| enrages(m, c, p.uuid) && target_prey(m, c, p.uuid).is_some())
                    .filter(|p| combat_ok(m, c, p, range))
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
                    .map(|p| p.uuid);
            pending.is_some()
        }
        Goal::EndermanFreeze => frozen_by(m, c).is_some(),
        Goal::EndermanHands { leave } => {
            let turns = if *leave { 2000 } else { 20 };
            m.carried_block.is_some() == *leave
                && c.s.mob_griefing
                && c.next_int(reduced(turns)) == 0
        }
        Goal::ResetAnger { timestamp, .. } => {
            c.s.level.universal_anger
                && m.last_hurt_by
                    .is_some_and(|(who, at)| at > *timestamp && c.player(who).is_some())
        }
        Goal::HurtBy { timestamp, .. } => {
            let Some((attacker, stamp)) = m.last_hurt_by else {
                return false;
            };
            // При `universalAnger` обидчиком-игроком займётся общая злость.
            if c.s.level.universal_anger && c.player(attacker).is_some() {
                return false;
            }
            // `HURT_BY_TARGETING` без дальности и взгляда: лишь бы можно было бить.
            stamp != *timestamp
                && !mob_allied(c, attacker)
                && target_prey(m, c, attacker).is_some_and(|p| avenges(m.species, p.species))
                && brain_grudge(m, c, attacker)
        }
        Goal::Swell { .. } => {
            m.swell_dir > 0
                || m.target
                    .and_then(|t| c.player(t))
                    .is_some_and(|p| dist2(m.pos, p.pos) < 9.0)
        }
        Goal::RangedBow(_) => m.target.is_some() && crate::holds_bow(m),
        Goal::ZombieThrow { .. } => zombie_throws(m, c, false),
        // `RangedAttackGoal.canUse`: цель жива и видна.
        Goal::LlamaSpit { .. } => {
            if m.species != Species::Llama && m.species != Species::TraderLlama {
                return false;
            }
            if m.is_baby() {
                return false;
            }
            let Some(t) = m.target else {
                return false;
            };
            let Some(p) = c.prey(t).or_else(|| c.player(t)) else {
                return false;
            };
            dist2(m.pos, p.pos) <= 400.0 && c.sees(m, &p)
        }
        // `LlamaFollowCaravanGoal.canUse`: непривязанная лама присоединяется
        // к хвосту каравана или к одинокой ламе на поводке. `joinCaravan`
        // в ванили вызывается прямо здесь, до проверки флагов.
        Goal::LlamaCaravan { .. } => {
            if !matches!(m.species, Species::Llama | Species::TraderLlama)
                || m.leash.is_some()
                || m.caravan_head.is_some()
            {
                return false;
            }
            let nearest = |tail: bool| -> Option<Kin> {
                c.s.kin
                    .iter()
                    .filter(|k| {
                        matches!(k.species, Species::Llama | Species::TraderLlama)
                            && caravan_near(m, k)
                            && if tail {
                                k.caravan_head.is_some() && !k.caravan_tail
                            } else {
                                k.leashed && !k.caravan_tail
                            }
                    })
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
                    .copied()
            };
            let Some(head) = nearest(true).or_else(|| nearest(false)) else {
                return false;
            };
            if dist2(m.pos, head.pos) < 4.0 {
                return false;
            }
            if !head.leashed && !first_is_leashed(c, head.id, 1) {
                return false;
            }
            m.caravan_head = Some(head.id);
            m.out.push(Out::LlamaJoinCaravan { head: head.id });
            true
        }
        // `isValidTarget && isHoldingCrossbow`: оружие в главной руке.
        Goal::RangedCrossbow(_) => m.target.is_some() && crate::holds_crossbow(m),
        Goal::CatRelax => {
            m.species == Species::Cat
                && m.tamed
                && !m.sitting
                && m.cat_relax_target.is_some()
                && m.cat_relax_owner_pos.is_some()
        }
        Goal::CatSitOnBlock => {
            m.species == Species::Cat && m.tamed && !m.sitting && m.cat_sit_target.is_some()
        }
        Goal::CatLieOnBlock => {
            m.species == Species::Cat
                && m.tamed
                && !m.sitting
                && !m.cat_lying
                && m.cat_lie_target.is_some()
        }
        Goal::HoldGround { .. } => hold_ground_eligible(m, c.s.players),
        Goal::ObtainBanner { item } => {
            if cannot_pick_up_banner(m) {
                false
            } else if let Some(found) = ominous_banner_near(m, c) {
                *item = Some(found);
                true
            } else {
                false
            }
        }
        Goal::RaidPathfind { .. } => {
            m.species.is_raider() && m.target.is_none() && m.raider_raid_calling
        }
        Goal::RaidMoveVillage {
            poi,
            visited,
            stuck,
            ..
        } => raid_move_village_can_use(m, c, poi, visited, stuck),
        Goal::RaidCelebration => {
            m.species.is_raider() && m.alive() && m.target.is_none() && m.raider_raid_lost
        }
        Goal::Patrol { cooldown_until, .. } => patrol_can_use(m, *cooldown_until),
        // `RestrictSunGoal.canUse`: при светлом времени суток и пустом слоте
        // головы (шлем отменяет страх солнца).
        Goal::RestrictSun => c.s.bright_outside && m.equipment[5].is_none(),
        Goal::FleeSun { to, .. } => {
            if m.target.is_some() || !c.s.bright_outside || !m.on_fire || m.equipment[5].is_some() {
                return false;
            }
            let b = m.pos.map(|v| v.floor() as i32);
            if !c.info(b).sky {
                return false;
            }
            match fox::hide_pos(m, c) {
                Some(p) => {
                    *to = p;
                    true
                }
                None => false,
            }
        }
        // `Ocelot.reassessTrustingGoals`: без доверия игрок в 16 блоках
        // включает убегание (0.8 → спринт 1.33).
        Goal::AvoidPlayer {
            range, from, to, ..
        } => {
            let range = *range;
            if m.species == Species::Ocelot && m.ocelot_trusting {
                return false;
            }
            if m.species == Species::Cat && m.tamed
                || m.species == Species::Panda
                    && (m.panda_variant() != crate::PANDA_WORRIED || !m.panda_can_act())
                || m.species == Species::Rabbit && m.rabbit_variant == crate::RABBIT_EVIL
            {
                return false;
            }
            let Some(p) =
                c.s.players
                    .iter()
                    .filter(|p| !c.s.untouchable.contains(&p.uuid))
                    .filter(|p| m.species != Species::Fox || !p.sneaking && !m.fox_trusts(p.uuid))
                    .filter(|p| dist2(p.pos, m.pos) <= range * range)
                    // `getBoundingBox().inflate(maxDist, 3, maxDist)`.
                    .filter(|p| {
                        let dy = p.pos[1] - m.pos[1];
                        dy < m.size().1 + 3.0 && dy > -3.0 - 1.8
                    })
                    .filter(|_| !(m.species == Species::Fox && m.fox_flag(crate::FOX_DEFENDING)))
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
            else {
                return false;
            };
            *from = p.pos;
            let Some(pos) = pos_away(m, c, 16, 7, p.pos) else {
                return false;
            };
            // `AvoidEntityGoal.canUse`: новая точка должна быть дальше от
            // угрозы, чем сам моб.
            if dist2(p.pos, pos) < dist2(p.pos, m.pos) {
                return false;
            }
            *to = pos;
            true
        }
        // `AvoidEntityGoal<Wolf>` / `<PolarBear>`: прирученного волка лиса
        // не боится, а в стойке защиты (`FOX_DEFENDING`) не убегает ни от кого.
        Goal::AvoidKin {
            range,
            kind,
            from,
            to,
            ..
        } => {
            if m.species == Species::Fox && m.fox_flag(crate::FOX_DEFENDING) {
                return false;
            }
            let species = match kind {
                AvoidKind::Wolf | AvoidKind::WolfAll => Species::Wolf,
                AvoidKind::PolarBear => Species::PolarBear,
                AvoidKind::Cat => Species::Cat,
                AvoidKind::Ocelot => Species::Ocelot,
                AvoidKind::Creaking => Species::Creaking,
                AvoidKind::Armadillo => Species::Armadillo,
                AvoidKind::Guardian => Species::Guardian,
                AvoidKind::Llama => Species::Llama,
                AvoidKind::Monster => {
                    // `PandaAvoidGoal`: только встревоженная панда.
                    if m.species == Species::Panda
                        && (m.panda_variant() != crate::PANDA_WORRIED || !m.panda_can_act())
                    {
                        return false;
                    }
                    return avoid_monster(m, c, *range, from, to);
                }
            };
            // `WolfAvoidEntityGoal`: ручной волк лам не боится.
            if *kind == AvoidKind::Llama && m.tamed {
                return false;
            }
            let range = *range;
            let Some(k) =
                c.s.kin
                    .iter()
                    .filter(|k| k.species == species)
                    .filter(|k| *kind != AvoidKind::Wolf || !k.tamed)
                    .filter(|k| *kind != AvoidKind::Armadillo || !k.armadillo_scared)
                    .filter(|k| {
                        dist2(k.pos, m.pos) <= range * range && (k.pos[1] - m.pos[1]).abs() <= 3.0
                    })
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
            else {
                return false;
            };
            *from = k.pos;
            let Some(pos) = pos_away(m, c, range as i32, 7, k.pos) else {
                return false;
            };
            if dist2(k.pos, pos) < dist2(k.pos, m.pos) {
                return false;
            }
            *to = pos;
            true
        }
        // `OcelotAttackGoal.canUse`: цель уже выбрана.
        Goal::OcelotAttack { .. } => m.target.is_some(),
        // `GoatAi`: кулдаун 600–6000 (крикун 100–300), затем подготовка
        // 20 тиков и таран в радиусе 7 блоков.
        Goal::GoatRam {
            cooldown,
            target,
            prepare,
            ram,
        } => {
            if *cooldown < 0 {
                *cooldown = goat_ram_cooldown(m, c);
            }
            if *cooldown > 0 {
                *cooldown -= 1;
                return false;
            }
            let eye = m.eye();
            let Some(p) =
                c.s.prey
                    .iter()
                    .filter(|p| combat_ok(m, c, p, 7.0))
                    .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
            else {
                return false;
            };
            *target = Some(p.uuid);
            *prepare = 20;
            *ram = 0;
            true
        }
        Goal::LongJump(jump) => jump.can_use(m, c),
        // `RunOne` лягушки: шагнуть (1 + 1), квакнуть (3), ничего (2). Пустой
        // выбор живёт один тик, поэтому остаётся 3 к 2.
        Goal::Croak { .. } => {
            m.pose == crate::POSE_STANDING
                && m.nav.is_done()
                && m.on_ground
                && !crate::in_water(m, c.w)
                && c.next_int(5) < 3
        }
        Goal::Shore(shore) => shore.can_use(m, c),
        // `StriderGoToLavaGoal`: лава в 8 блоках по горизонтали и 2 по вертикали,
        // над ней проходимая клетка (`isValidTarget`).
        Goal::StriderLava { target } => {
            if m.species != Species::Strider {
                return false;
            }
            let feet = m.pos.map(|v| v.floor() as i32);
            if path::cell(c.w, feet).kind == path::PathType::Lava {
                return false;
            }
            let mut best: Option<(i32, [i32; 3])> = None;
            for dx in -8..=8 {
                for dz in -8..=8 {
                    for dy in -2..=2 {
                        let p = [feet[0] + dx, feet[1] + dy, feet[2] + dz];
                        if path::cell(c.w, p).kind != path::PathType::Lava {
                            continue;
                        }
                        if !path::cell(c.w, [p[0], p[1] + 1, p[2]]).has(path::Cell::LAND) {
                            continue;
                        }
                        let d = dx * dx + dz * dz + dy * dy;
                        if best.is_none_or(|(bd, _)| d < bd) {
                            best = Some((d, p));
                        }
                    }
                }
            }
            let Some((_, p)) = best else {
                return false;
            };
            *target = Some(p);
            true
        }
        // `AllayAi.GoAndGiveItemsToTarget`: собранное сверх предмета в руке
        // несём к блоку нот или к игроку, давшему предмет.
        Goal::AllayDeliver { to } => {
            if m.species != Species::Allay || m.allay_throw_cooldown > 0 {
                return false;
            }
            if !m.equipment[0].is_some_and(|s| s.count > 1) {
                return false;
            }
            let Some(target) = allay_target(m, c) else {
                return false;
            };
            *to = target;
            true
        }
        // `AllayAi.StayCloseToTarget`: подтягиваемся к нотному блоку или `LikedPlayer`,
        // если он ушёл дальше 16 блоков.
        Goal::AllayFollow { to } => {
            if m.species != Species::Allay {
                return false;
            }
            let Some(target) = allay_target(m, c) else {
                return false;
            };
            if dist2(target, m.pos) <= 16.0 * 16.0 {
                return false;
            }
            *to = target;
            true
        }
        Goal::AllayPickup { target, to } => {
            if m.species != Species::Allay || m.allay_throw_cooldown > 0 || !c.s.mob_griefing {
                return false;
            }
            let Some(wanted) = m.equipment[0] else {
                return false;
            };
            if wanted.count >= 64 {
                return false;
            }
            let Some(g) =
                c.s.items
                    .iter()
                    .filter(|g| g.item == wanted.item && g.pickup_delay == 0)
                    // `NearestItemSensor`: 32 блока вокруг, 16 вверх и вниз.
                    .filter(|g| dist2(g.pos, m.pos) < 1024.0 && (g.pos[1] - m.pos[1]).abs() <= 16.0)
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
            else {
                return false;
            };
            *target = Some(g.id);
            *to = g.pos;
            true
        }
        // `mustSee` решает лишь, держать ли цель за стеной: заметить её моб
        // может только глазами (`TargetingConditions.checkLineOfSight`).
        Goal::NearestPrey { interval, tg, .. } => {
            // `NonTameRandomTargetGoal`; лиса и кот выросшие, медведь людей
            // сам не ищет: это дело `PolarBearAttackPlayersGoal`.
            if matches!(m.species, Species::Wolf | Species::Cat) && m.tamed {
                return false;
            }
            let bear = m.species == Species::PolarBear;
            if *interval > 0 && c.next_int(*interval) != 0 {
                return false;
            }
            let range = m.follow_range();
            let eye = m.eye();
            tg.target_mob =
                c.s.prey
                    .iter()
                    .filter(|p| p.kind != PreyKind::Skeleton)
                    .filter(|p| !(bear && p.kind == PreyKind::Player))
                    .filter(|p| combat_ok(m, c, p, range))
                    .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
                    .map(|p| p.uuid);
            tg.target_mob.is_some()
        }
        Goal::NearestOfKind {
            kind,
            interval,
            day_neutral,
            tg,
            ..
        } => {
            let shulker_defense = m.species == Species::Shulker && *kind == PreyKind::Enemy;
            // `ShulkerDefenseAttackGoal.canUse`: без команды цель не ищется.
            if shulker_defense && !mob_has_team(c) {
                return false;
            }
            if *day_neutral && mob_brightness(m, c) >= 0.5 {
                return false;
            }
            if *interval > 0 && c.next_int(*interval) != 0 {
                return false;
            }
            let range = m.follow_range();
            let eye = m.eye();
            // `Slime`/`MagmaCube`: игрок не дальше 4 блоков по высоте.
            let cube_y = matches!(m.species, Species::Slime | Species::MagmaCube)
                && *kind == PreyKind::Player;
            let piglin_player = m.species == Species::Piglin && *kind == PreyKind::Player;
            // `StartHuntingHoglin` / `SpiderTargetGoal` / `Vindicator` Johnny:
            // при выборе вида из общего пула фильтр по `PreyKind`.
            let johnny_any = m.species == Species::Vindicator && *kind == PreyKind::Any;
            if johnny_any && !m.vindicator_johnny {
                return false;
            }
            tg.target_mob =
                c.s.prey
                    .iter()
                    .filter(|p| *kind == PreyKind::Any || p.kind == *kind)
                    // `Drowned.okTarget` касается только игроков.
                    .filter(|p| *kind != PreyKind::Player || drowned_ok(m, c, p))
                    .filter(|p| (!johnny_any && !shulker_defense) || p.uuid != m.uuid)
                    .filter(|p| !piglin_player || (!p.gold && !m.is_baby()))
                    .filter(|p| !cube_y || (p.pos[1] - m.pos[1]).abs() <= 4.0)
                    .filter(|p| !shulker_defense || !mob_allied(c, p.uuid))
                    .filter(|p| !shulker_defense || shulker_axis_area(m, p))
                    .filter(|p| combat_ok(m, c, p, range))
                    .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
                    .map(|p| p.uuid);
            tg.target_mob.is_some()
        }
        Goal::HuntHoglin { tg } => {
            if m.species != Species::Piglin
                || m.is_baby()
                || m.piglin_cannot_hunt
                || m.piglin_hunted_recently > 0
            {
                return false;
            }
            // `StartHuntingHoglin`: не охотиться, если взрослый сородич уже
            // недавно охотился.
            if c.s.kin.iter().any(|k| {
                k.id != c.s.entity_id
                    && k.species == Species::Piglin
                    && k.age >= 0
                    && k.hunted_recently
                    && dist2(k.pos, m.pos) <= 16.0 * 16.0
            }) {
                return false;
            }
            let range = m.follow_range();
            let eye = m.eye();
            tg.target_mob =
                c.s.prey
                    .iter()
                    .filter(|p| p.kind == PreyKind::Hoglin)
                    .filter(|p| combat_ok(m, c, p, range))
                    .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
                    .map(|p| p.uuid);
            tg.target_mob.is_some()
        }
        // `Fox.DefendTrustedTargetGoal.canUse`: обидчик доверенного игрока,
        // не доверенный сам по себе; проверка раз в 10 тиков.
        Goal::DefendTrusted {
            dealt,
            target,
            timestamp,
            tg,
        } if m.species == Species::Wolf => {
            let Some(h) = owner_quarrel(m, c, *dealt, *timestamp) else {
                return false;
            };
            *target = Some(h.attacker.uuid);
            tg.target_mob = Some(h.attacker.uuid);
            *timestamp = h.at;
            true
        }
        Goal::DefendTrusted {
            target,
            timestamp,
            tg,
            ..
        } => {
            if c.next_int(10) != 0 {
                return false;
            }
            let range = m.follow_range();
            let Some(h) = c.s.trusted_hurts.iter().find(|h| {
                !h.dealt
                    && m.protects_trusted(h.trusted)
                    && !m.protects_trusted(h.attacker.uuid)
                    && h.at != *timestamp
                    && combat_ok(m, c, &h.attacker, range)
            }) else {
                return false;
            };
            *target = Some(h.attacker.uuid);
            tg.target_mob = Some(h.attacker.uuid);
            *timestamp = h.at;
            true
        }
        // `TraderLlama.TraderLlamaDefendWanderingTraderGoal.canUse`: лама на
        // поводке у торговца мстит тому, кто его ударил. Проверки раз в тик,
        // как у `TargetGoal`, без случайного интервала.
        Goal::TraderDefend {
            target,
            timestamp,
            tg,
        } => {
            if m.species != Species::TraderLlama {
                return false;
            }
            let Some(chunkwake_mechanics::leash::LeashHolder::Entity(holder)) =
                m.leash.map(|l| l.holder)
            else {
                return false;
            };
            let range = m.follow_range();
            let Some(h) = c.s.trusted_hurts.iter().find(|h| {
                h.trusted == holder.as_u128()
                    && h.at != *timestamp
                    && combat_ok(m, c, &h.attacker, range)
            }) else {
                return false;
            };
            *target = Some(h.attacker.uuid);
            tg.target_mob = Some(h.attacker.uuid);
            *timestamp = h.at;
            true
        }
        // `PandaSitGoal`/`PandaLieOnBackGoal`/`PandaRollGoal`: редкая поза,
        // только без цели, любви, еды и воды.
        // `Panda.PandaSneezeGoal.canUse`: только младенец; слабый чихает
        // в 500 раз чаще (1/500 против 1/6000 за тик).
        Goal::PandaSneeze => {
            let chance = if m.panda_variant() == crate::PANDA_WEAK {
                500
            } else {
                6000
            };
            m.is_baby() && m.panda_can_act() && c.next_int(reduced(chance)) == 0
        }
        // `FrogAi.Tongue`: цель — мелкий куб в 10 блоках, до которого есть путь.
        Goal::FrogTongue {
            target, wait, shun, ..
        } => {
            // Выбор идёт раз в два тика.
            *wait = (*wait - 2).max(0);
            if *wait == 0 {
                *shun = None;
            }
            // `BehaviorUtils.isBreeding`, `IS_PANICKING`.
            if m.panicking() {
                return false;
            }
            let eye = m.eye();
            let Some(p) =
                c.s.prey
                    .iter()
                    .filter(|p| *shun != Some(p.uuid) && combat_ok(m, c, p, 10.0))
                    .min_by(|a, b| dist2(a.pos, eye).total_cmp(&dist2(b.pos, eye)))
            else {
                return false;
            };
            let water = crate::in_water(m, c.w);
            let walk = crate::walker(m, c.w, c.s.difficulty, water);
            let path = m.nav.path_to(c.w, &walk, p.pos, 0, m.follow_range());
            if path.is_none_or(|p| p.dist_to_target >= 1.75) {
                (*shun, *wait) = (Some(p.uuid), 100);
                return false;
            }
            *target = Some(p.uuid);
            true
        }
        // `Sniffer.canDig`: взрослый, на земле, не в воде, без паники.
        Goal::SnifferDig {
            cooldown,
            phase,
            time,
            target,
        } => {
            if *cooldown < 0 {
                *cooldown = 0;
            }
            if *cooldown > 0 {
                *cooldown -= 1;
                return false;
            }
            if m.is_baby()
                || m.target.is_some()
                || m.love > 0
                || !m.on_ground
                || crate::in_water(m, c.w)
            {
                return false;
            }
            if target.is_some_and(|t| m.sniffer_explored.contains(&t)) {
                *target = None;
            }
            if target.is_none() {
                let feet = m.pos.map(|v| v.floor() as i32);
                let dig = [feet[0], feet[1] - 1, feet[2]];
                if c.info(dig).sniffable && !m.sniffer_explored.contains(&dig) {
                    *target = Some(dig);
                } else if let Some(p) = land_pos(m, c, 10, 3) {
                    let dig = [
                        p[0].floor() as i32,
                        p[1].floor() as i32 - 1,
                        p[2].floor() as i32,
                    ];
                    if c.info(dig).sniffable && !m.sniffer_explored.contains(&dig) {
                        *target = Some(dig);
                    } else {
                        return false;
                    }
                } else {
                    return false;
                }
            }
            *phase = 0;
            *time = 0;
            true
        }
        // `TurtleGoToWaterGoal`: раз в 200–400 тиков ищет воду двумя блоками
        // ниже себя в 24 блоках (`verticalSearchStart = -1`).
        Goal::TurtleGoWater { target, wait, .. } => {
            let busy = m.turtle_going_home || m.turtle_has_egg;
            if crate::in_water(m, c.w) || busy && !m.is_baby() {
                return false;
            }
            if *wait > 0 {
                *wait -= 1;
                return false;
            }
            *wait = reduced(200 + c.next_int(200));
            let at = m.pos.map(|v| v.floor() as i32);
            // Порядок обхода `findNearestBlock`: 0, 1, −1, 2, −2…
            let out = |r: i32| (0..=2 * r).map(|i| if i & 1 == 1 { i / 2 + 1 } else { -i / 2 });
            *target = (0..24i32).find_map(|r| {
                out(r)
                    .flat_map(|x| out(r).map(move |z| [x, z]))
                    .filter(|[x, z]| x.abs().max(z.abs()) == r)
                    .map(|[x, z]| [at[0] + x, at[1] - 2, at[2] + z])
                    .find(|&p| (c.w.water)(p))
            });
            target.is_some()
        }
        // `Turtle.TurtleGoHomeGoal`: с яйцом или изредка издалека.
        Goal::TurtleGoHome { .. } => {
            !m.is_baby()
                && m.turtle_home.is_some()
                && (m.turtle_has_egg || c.next_int(reduced(700)) == 0 && !m.near_home(64.0))
        }
        // `Turtle.TurtleTravelGoal`: плавание без яйца.
        Goal::TurtleTravel { .. } => {
            !m.turtle_going_home && !m.turtle_has_egg && crate::in_water(m, c.w)
        }
        // `Turtle.TurtleLayEggGoal`: взрослая самка с яйцом.
        Goal::TurtleLayEgg { cooldown, .. } => {
            if *cooldown > 0 {
                *cooldown -= 1;
                return false;
            }
            if m.is_baby() || !m.turtle_has_egg || m.turtle_laying {
                return false;
            }
            if m.turtle_home.is_none() {
                m.turtle_home = Some(m.pos.map(|v| v.floor() as i32));
            }
            true
        }
        Goal::CubeFloat => m.vetoed & crate::VETO_SWIM == 0 && crate::in_liquid(m, c.w),
        Goal::CubeAttack { .. } => {
            m.vetoed & crate::VETO_ATTACK == 0 && m.target.and_then(|t| c.prey(t)).is_some()
        }
        Goal::CubeRandomDir { .. } => {
            m.target.is_none() && (m.on_ground || crate::in_liquid(m, c.w))
        }
        Goal::CubeKeepJumping => m.vetoed & crate::VETO_WANDER == 0,
        Goal::SulfurTempt { calm_down, player } => {
            if *calm_down > 0 {
                *calm_down -= 1;
                return false;
            }
            let baby = m.is_baby();
            *player =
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
            player.is_some()
        }
        Goal::SulfurSearch { target } => {
            if m.is_baby() || m.sulfur.pickup_timer > 0 {
                return false;
            }
            let (w, h) = m.size();
            *target =
                c.s.items
                    .iter()
                    .filter(|i| i.swallowable && i.pickup_delay == 0)
                    .filter(|i| {
                        (i.pos[0] - m.pos[0]).abs() <= 8.0 + w / 2.0
                            && (i.pos[1] - m.pos[1]).abs() <= 8.0 + h / 2.0
                            && (i.pos[2] - m.pos[2]).abs() <= 8.0 + w / 2.0
                    })
                    .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
                    .map(|i| i.id);
            target.is_some()
        }
        Goal::BreakDoor(g) => break_door_can_use(g, m, c),
        Goal::Leap { target, .. } => {
            let Some(p) = m.target.and_then(|t| c.prey(t).or_else(|| c.player(t))) else {
                return false;
            };
            *target = Some(p.uuid);
            let d = dist2(m.pos, p.pos);
            if !(4.0..=16.0).contains(&d) || !m.on_ground {
                return false;
            }
            c.next_int(reduced(5)) == 0
        }
        // `Phantom.PhantomAttackPlayerTargetGoal.canUse`: сначала ждёт
        // `nextScanTick`, затем ищет игроков в рамке `inflate(16, 64, 16)`
        // и дальше 64 блоков; сортировка по `getY()` по убыванию.
        Goal::PhantomTarget { next_scan, found } => {
            if *next_scan > 0 {
                *next_scan -= 1;
                return false;
            }
            *next_scan = reduced(60);
            let (w, h) = m.size();
            let max_dx = w / 2.0 + 16.0;
            let min_y = m.pos[1] - 64.0;
            let max_y = m.pos[1] + h + 64.0;
            let mut list: Vec<Prey> =
                c.s.prey
                    .iter()
                    .filter(|p| p.kind == PreyKind::Player)
                    .filter(|p| {
                        (p.pos[0] - m.pos[0]).abs() <= max_dx
                            && (p.pos[2] - m.pos[2]).abs() <= max_dx
                            && p.pos[1] >= min_y
                            && p.pos[1] <= max_y
                    })
                    .filter(|p| dist2(p.pos, m.pos) <= 64.0 * 64.0)
                    .copied()
                    .collect();
            // `Comparator.comparing(Entity::getY).reversed()`, сортировка
            // устойчивая, как `List.sort` (TimSort).
            list.sort_by(|a, b| b.pos[1].total_cmp(&a.pos[1]));
            *found = list
                .into_iter()
                .find(|p| !mob_allied(c, p.uuid) && c.sees(m, p))
                .map(|p| p.uuid);
            found.is_some()
        }
        // `Phantom.PhantomAttackStrategyGoal.canUse`: цель можно атаковать
        // (`TargetingConditions.DEFAULT`).
        Goal::PhantomAttackStrategy { .. } => m
            .target
            .and_then(|t| target_prey(m, c, t))
            .is_some_and(|p| !mob_allied(c, p.uuid) && c.sees(m, &p)),
        // `Phantom.PhantomSweepAttackGoal.canUse`.
        Goal::PhantomSweepAttack { .. } => {
            m.target.is_some() && m.phantom_phase == crate::PHANTOM_SWOOP
        }
        // `Phantom.PhantomCircleAroundAnchorGoal.canUse`.
        Goal::PhantomCircleAroundAnchor { .. } => {
            m.target.is_none() || m.phantom_phase == crate::PHANTOM_CIRCLE
        }
    }
}

/// Вероятность `WaterAvoidingRandomStrollGoal` выбрать точку не на суше.
fn stroll_chance(species: Species) -> f32 {
    match species {
        Species::Blaze => 0.0,
        Species::SnowGolem | Species::Cat | Species::Ocelot => 1.0e-5,
        _ => 0.001,
    }
}

/// `HurtByTargetGoal.toIgnoreDamage`: каким обидчикам вид не отвечает.
fn avenges(species: Species, attacker: Option<Species>) -> bool {
    let Some(by) = attacker else {
        // `Breeze.canAttack`: житель его не заботит, а игрок не из мобов.
        return true;
    };
    match species {
        // `Mob.canAttack`: гаста не берёт целью никто.
        _ if by == Species::Ghast => false,
        s if s.is_raider() || s == Species::Vex => !by.is_raider(),
        Species::Drowned | Species::Shulker => by != species,
        Species::Dolphin => !matches!(by, Species::Guardian | Species::ElderGuardian),
        Species::IronGolem => by != Species::Creeper,
        Species::Breeze => by == Species::IronGolem,
        Species::Hoglin => by != Species::Hoglin,
        Species::Zoglin => !matches!(by, Species::Zoglin | Species::Creeper),
        Species::Piglin => by != Species::Piglin,
        Species::PiglinBrute => !matches!(by, Species::Piglin | Species::PiglinBrute),
        _ => true,
    }
}

/// Мстит ли моб с «мозгом»: детёныш хоглина только бежит, а целью, что
/// дальше прежней на 4 блока, никто из них не прельстится
/// (`isOtherTargetMuchFurtherAwayThanCurrentAttackTarget`).
fn brain_grudge(m: &Mob, c: &Ctx, attacker: u128) -> bool {
    let calm = match m.species {
        Species::Hoglin => !m.is_baby(),
        Species::Zoglin | Species::Piglin | Species::PiglinBrute => true,
        _ => return true,
    };
    let far = |uuid| c.prey(uuid).map(|p| dist2(p.pos, m.pos));
    calm && match (m.target.and_then(far), far(attacker)) {
        (Some(now), Some(new)) => new <= now + 16.0,
        _ => true,
    }
}

/// `AvoidEntityGoal<Monster>`: бежать от ближайшего чудовища.
fn avoid_monster(m: &Mob, c: &mut Ctx, range: f64, from: &mut [f64; 3], to: &mut [f64; 3]) -> bool {
    if m.species == Species::Rabbit && m.rabbit_variant == crate::RABBIT_EVIL {
        return false;
    }
    let Some(foe) =
        c.s.crowd
            .iter()
            .filter(|p| p.species.is_some_and(Species::is_monster_class))
            .filter(|p| dist2(p.pos, m.pos) <= range * range && (p.pos[1] - m.pos[1]).abs() <= 3.0)
            .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
            .copied()
    else {
        return false;
    };
    let Some(pos) = pos_away(m, c, 16, 7, foe.pos) else {
        return false;
    };
    if dist2(foe.pos, pos) < dist2(foe.pos, m.pos) {
        return false;
    }
    (*from, *to) = (foe.pos, pos);
    true
}
