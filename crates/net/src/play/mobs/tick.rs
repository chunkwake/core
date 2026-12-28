//! Тик мобов измерения.

use super::super::steps::Footing;
use super::*;

/// `PowderSnowBlock.FALLING_COLLISION_SHAPE`.
pub(in crate::play) const SNOW_CATCH: &[[f64; 6]] = &[[0.0, 0.0, 0.0, 1.0, 0.9f32 as f64, 1.0]];

/// `Direction.values()`: низ, верх, север, юг, запад, восток.
const SHULKER_FACES: [[i32; 3]; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

/// `ServerEntity`: раз в столько рассылок уходит точная позиция вместо дельты
/// (`teleportDelay > 400`).
const SYNC_TICKS: u32 = 400;

/// Рейд глазами разбойника.
#[derive(Clone, Copy)]
struct RaidSnap {
    /// `Raider.hasActiveRaid`.
    active: bool,
    ongoing: bool,
    lost: bool,
    center: [f64; 3],
}

#[own_unit]
impl PlayPlan {
    pub(in crate::play) fn tick_mobs(&self) {
        let pending = std::mem::take(&mut *self.sim().structure_entities.lock().unwrap());
        for nbt in &pending {
            self.spawn_structure_entity_tag(nbt);
        }
        let loaded = std::mem::take(&mut *self.sim().mobs_loaded.lock().unwrap());
        if !loaded.is_empty() {
            // Все пакеты появления с диска — одной рассылкой.
            let mut restored = std::collections::HashSet::new();
            for (e, passengers) in loaded {
                restored.insert(e.mob.uuid);
                let id = self.new_mob_id(e.mob.species);
                let packets = self.mob_packets(id, &e.mob);
                let tracked = self.mob_tracked(id, &e.mob);
                let rich = e.shared.is_some();
                self.sim().mobs.lock().unwrap().insert(id, e);
                self.hub.spawn_tracked(tracked, packets);
                if rich {
                    self.send_shared(id);
                }
                let mut ids = Vec::with_capacity(passengers.len());
                for (seat, mut rider) in passengers.into_iter().enumerate() {
                    restored.insert(rider.mob.uuid);
                    let rid = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
                    rider.set_vehicle(Some(id));
                    rider.vehicle_seat = seat as u8;
                    let packets = self.mob_packets(rid, &rider.mob);
                    let tracked = self.mob_tracked(rid, &rider.mob);
                    let rich = rider.shared.is_some();
                    self.sim().mobs.lock().unwrap().insert(rid, rider);
                    self.hub.spawn_tracked(tracked, packets);
                    if rich {
                        self.send_shared(rid);
                    }
                    ids.push(rid);
                }
                if !ids.is_empty() {
                    self.hub
                        .send_about(id, play::set_passengers(self.ids.set_passengers, id, &ids));
                }
            }
            let mut parked = self.sim().parked_mobs.lock().unwrap();
            for list in parked.values_mut() {
                list.retain(|c| compound_uuid(c).is_none_or(|u| !restored.contains(&u)));
            }
            parked.retain(|_, list| !list.is_empty());
            drop(parked);
            self.mark_work();
        }
        // Сердца крикинга тикают и без живых мобов: именно они поднимают
        // защитника, когда рядом появляется игрок.
        self.tick_creaking_hearts();
        if self.sim().mobs.lock().unwrap().is_empty() {
            return;
        }
        // Мобы вне радиуса симуляции спят: как в ванили, где тик идёт только
        // по чанкам рядом с игроками.
        let simulated = self.simulated_set();
        // Без игроков, форсед-чанков и набора симуляции мобы спят: пустой
        // набор — это ещё и режим лабораторий, но не «тикать всё».
        if simulated.is_empty()
            && self.hub.players.lock().unwrap().is_empty()
            && self.sim().forced.lock().unwrap().is_empty()
        {
            return;
        }
        let awake = |pos: [f64; 3]| {
            simulated.is_empty()
                || simulated.contains(&((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4))
        };
        // Игроки и еда в руках (основная и вторая). Строки берутся один раз
        // на тик, а не на каждого моба: раньше здесь на моба строился `Vec`
        // с `is_food` по строкам предметов.
        let dim = self.active_dim();
        let in_water = |p: [f64; 3]| {
            self.block([
                p[0].floor() as i32,
                (p[1] + 0.1).floor() as i32,
                p[2].floor() as i32,
            ])
            .is_some_and(|s| self.water_at(Some(s)))
        };
        mb::set_crossbow_item(self.item_id("minecraft:crossbow"));
        // Кого монстры могут атаковать: игроки этого мира не в творческом.
        let mut prey: Vec<mb::Prey> = Vec::new();
        let mut player_modes: FastMap<u128, u8> = FastMap::default();
        let mut warden_players: FastSet<u128> = FastSet::default();
        let mut known_speed: Vec<(u128, f64)> = Vec::new();
        let hands: Vec<Hands> = {
            let live = self.live.lock().unwrap();
            let mut players = self.hub.players.lock().unwrap();
            players
                .values_mut()
                .filter(|p| p.collects && p.dimension == dim)
                .map(|p| {
                    let dx = p.pos[0] - p.known_from[0];
                    let dy = p.pos[1] - p.known_from[1];
                    let dz = p.pos[2] - p.known_from[2];
                    let speed2 = dx * dx + dy * dy + dz * dz;
                    // Телепорт и лаг не считаются бегом: иначе куб улетает на пол-блока.
                    let speed = if speed2 > 4.0 { 0.0 } else { speed2.sqrt() };
                    p.known_motion = if speed2 > 4.0 { [0.0; 3] } else { [dx, dy, dz] };
                    p.known_from = p.pos;
                    known_speed.push((p.entry.uuid.as_u128(), speed));
                    let l = live.get(&p.entry.uuid);
                    player_modes.insert(p.entry.uuid.as_u128(), l.map_or(0, |l| l.game_mode));
                    let swimming = in_water(p.pos) && l.is_some_and(|l| l.sprinting);
                    if l.is_none_or(|l| matches!(l.game_mode, 0 | 2)) {
                        warden_players.insert(p.entry.uuid.as_u128());
                    }
                    if l.is_none_or(|l| l.game_mode != 1) {
                        // `#piglin_safe_armor`: любая золотая часть брони (5–8).
                        let gold = l.is_some_and(|l| {
                            (5..=8).any(|i| {
                                l.slots[i].is_some_and(|s| {
                                    matches!(
                                        self.item_name(s.item),
                                        "minecraft:golden_helmet"
                                            | "minecraft:golden_chestplate"
                                            | "minecraft:golden_leggings"
                                            | "minecraft:golden_boots"
                                    )
                                })
                            })
                        });
                        prey.push(mb::Prey {
                            kind: crate::mobs::PreyKind::Player,
                            uuid: p.entry.uuid.as_u128(),
                            pos: p.pos,
                            swimming,
                            gold,
                            sprinting: l.is_some_and(|l| l.sprinting),
                        });
                    }
                    let held = l.map_or([None, None], |l| {
                        [
                            l.slots[36 + l.selected].map(|s| self.item_name(s.item)),
                            l.slots[survival::OFFHAND].map(|s| self.item_name(s.item)),
                        ]
                    });
                    // `LivingEntity.PLAYER_NOT_WEARING_DISGUISE_ITEM`:
                    // тыква в слоте головы прячет игрока от эндермена.
                    let pumpkin = l.is_some_and(|l| {
                        l.slots[5]
                            .is_some_and(|s| self.item_name(s.item) == "minecraft:carved_pumpkin")
                    });
                    (
                        p.pos,
                        held,
                        p.entry.uuid.as_u128(),
                        swimming,
                        p.yaw,
                        p.pitch,
                        pumpkin,
                    )
                })
                .collect()
        };
        // Спящие владельцы для `CatRelaxOnOwnerGoal` (позиция, голова кровати)
        // и таймеры сна всех игроков этого измерения.
        let sleeping_owners: FastMap<u128, ([f64; 3], [i32; 3])>;
        let sleep_timers: FastMap<u128, i32>;
        {
            let players = self.hub.players.lock().unwrap();
            let mut sleeping = FastMap::default();
            let mut timers = FastMap::default();
            for p in players.values().filter(|p| p.dimension == dim) {
                let uuid = p.entry.uuid.as_u128();
                timers.insert(uuid, p.sleep_timer);
                if let Some(head) = p.sleeping {
                    sleeping.insert(uuid, (p.pos, head));
                }
            }
            sleeping_owners = sleeping;
            sleep_timers = timers;
        }
        // Открытые контейнеры: `CatSitOnBlockGoal` не садится на сундук с
        // наблюдателями (`ChestBlockEntity.getViewerCount() > 0`).
        let viewed_chests: FastSet<[i32; 3]> = self
            .sim()
            .open_blocks
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, viewers)| !viewers.is_empty())
            .map(|(&p, _)| p)
            .collect();
        // Кого приманивает еда — по видам. Все игроки с подходящим
        // предметом в руке (`TemptingSensor`), а не только первый найденный.
        let mut food_by_species: Vec<Vec<mb::Temper>> = vec![Vec::new(); mb::Species::ALL.len()];
        for (pos, held, _, _, yaw, pitch, _) in &hands {
            for species in mb::Species::ALL {
                let slot = species as usize;
                let mut kind = None;
                for n in held.iter().flatten() {
                    if species == Species::CamelHusk {
                        if self
                            .survival
                            .item_tags
                            .get("minecraft:camel_husk_food")
                            .is_some_and(|tag| tag.contains(*n))
                        {
                            kind = Some(mb::TEMPER_FOOD);
                            break;
                        }
                    } else if species.is_nautilus() {
                        if self
                            .survival
                            .item_tags
                            .get("minecraft:nautilus_food")
                            .is_some_and(|tag| tag.contains(*n))
                        {
                            kind = Some(mb::TEMPER_FOOD);
                            break;
                        }
                    } else if species == Species::SulfurCube {
                        if self
                            .survival
                            .item_tags
                            .get("minecraft:sulfur_cube_food")
                            .is_some_and(|tag| tag.contains(*n))
                        {
                            kind = Some(mb::TEMPER_FOOD);
                            break;
                        }
                        if mb::sulfur::can_swallow(n, &self.survival.item_tags) {
                            kind = Some(mb::TEMPER_SWALLOW);
                            break;
                        }
                    } else if species.is_tempted(n) {
                        kind = Some(mb::TEMPER_FOOD);
                        break;
                    } else if species == Species::HappyGhast && n.ends_with("_harness") {
                        // `#happy_ghast_tempt_items`: еда или упряжь.
                        kind = Some(mb::TEMPER_HARNESS);
                    }
                }
                if let Some(kind) = kind {
                    food_by_species[slot].push(mb::Temper {
                        pos: *pos,
                        yaw: *yaw,
                        pitch: *pitch,
                        kind,
                    });
                }
            }
        }
        // Все игроки мира: на них смотрят мобы, от них считается исчезновение.
        let watchers: Vec<mb::Prey> = hands
            .iter()
            .map(|h| mb::Prey {
                kind: crate::mobs::PreyKind::Player,
                uuid: h.2,
                pos: h.0,
                swimming: h.3,
                gold: false,
                sprinting: false,
            })
            .collect();
        let untouchable: Vec<u128> = player_modes
            .iter()
            .filter(|(_, mode)| matches!(mode, 1 | 3))
            .map(|(uuid, _)| *uuid)
            .collect();
        let lookers: Vec<(u128, [f64; 3], f32, f32, bool)> =
            hands.iter().map(|h| (h.2, h.0, h.4, h.5, h.6)).collect();
        let peaceful = self.difficulty() == Difficulty::Peaceful;
        // Снимок рейдов: идёт ли, проигран ли и центр для целей; капитаны
        // волн — для `ObtainRaidLeaderBannerGoal`.
        let mut raid_snaps: FastMap<i32, RaidSnap> = FastMap::default();
        let mut raid_leaders: FastSet<(i32, i32)> = FastSet::default();
        for r in self.raids.lock().unwrap().iter().filter(|r| r.dim == dim) {
            raid_snaps.insert(
                r.id,
                RaidSnap {
                    active: r.active(),
                    ongoing: r.ongoing(),
                    lost: r.active() && r.over() && r.status == raids::Status::Loss,
                    center: r.middle(),
                },
            );
            raid_leaders.extend(r.leaders().map(|wave| (r.id, wave)));
        }
        let raid_village = if raid_snaps.is_empty() {
            raids::Village::default()
        } else {
            self.village()
        };
        // Домашние POI деревни для `RaiderMoveThroughVillageGoal`.
        let raid_homes: Vec<[i32; 3]> = if raid_snaps.is_empty() {
            Vec::new()
        } else {
            let map = self.dim_state().pois.lock().unwrap();
            let mut homes = Vec::new();
            for list in map.values() {
                for (pos, kind) in list {
                    if *kind == "minecraft:home" {
                        homes.push(*pos);
                    }
                }
            }
            homes
        };
        let level = self.level_view();
        let difficulty = self.difficulty().id();
        let mob_griefing = self.vars.flag("mob_griefing");
        // Правила и ID эффектов не меняются за тик: каждый `vars.flag` — замок
        // и поиск по строке, а спрашивались они на каждого моба.
        let fire_damage = self.vars.flag("fire_damage");
        let drowning_damage = self.vars.flag("drowning_damage");
        let freeze_damage = self.vars.flag("freeze_damage");
        let wither_id = (difficulty > 0)
            .then(|| self.survival.effects.get("minecraft:wither").copied())
            .flatten();
        let jump_boost_id = self.survival.effects.get("minecraft:jump_boost").copied();
        let darkness_id = self.survival.effects.get("minecraft:darkness").copied();
        let fireproof_id = self
            .survival
            .effects
            .get("minecraft:fire_resistance")
            .copied();
        let min_y = self.min_y();
        let weather = self.vars.weather();
        let darken = self.sky_darken_now(dim, weather.rain, weather.thunder);
        let mut strikes = Vec::new();
        let mut outs = Vec::new();
        let mut blasts = Vec::new();
        let mut sulfur_blasts: Vec<([f64; 3], f32, bool)> = Vec::new();
        let mut despawned = Vec::new();
        let mut packets: Vec<(i32, Vec<u8>)> = Vec::new();
        let mut gone = Vec::new();
        let mut statues = Vec::new();
        let mut sounds = Vec::new();
        // Звуки с точной ванильной высотой (`Parrot.imitateNearby`, `Cat.begForFood`).
        let mut exact_sounds: Vec<(String, [f64; 3], f32, f32, i32)> = Vec::new();
        // `RunAroundLikeCrazyGoal`: кого сбросить с дикой лошади в этом тике.
        let mut bucks: Vec<(Uuid, [f64; 3], f32)> = Vec::new();
        // `ElderGuardian.customServerAiStep`: кому наложить усталость.
        let mut elder_curses: Vec<Uuid> = Vec::new();
        let mut nautilus_riders = Vec::new();
        // Мобы под игроками и счастливые гасты — для `tick_saddles`.
        let mut ridden: Vec<i32> = Vec::new();
        let mut happy: Vec<i32> = Vec::new();
        // `Warden.applyDarknessAround`: кому наложить тьму в этот тик.
        let mut darkness: Vec<Uuid> = Vec::new();
        // `SonicBoom.tick`: (цель, грудь стража, глаза цели, направление).
        type BoomShot = (Uuid, [f64; 3], [f64; 3], [f64; 3], u128);
        let mut booms: Vec<BoomShot> = Vec::new();
        // `EvokerSummonSpellGoal.performSpellCasting`: 3 позиции vexes.
        let mut vex_summons: Vec<[f64; 3]> = Vec::new();
        let mut trampling = Vec::new();
        let mut bee_works = Vec::new();
        // Шаги и плавание: место, событие и кто идёт.
        let mut treads: Vec<([f64; 3], &'static str, u128)> = Vec::new();
        // `SulfurCube.onChangedBlock`: вода под холодным кубом.
        let mut frosts: Vec<(i32, u128, [f64; 3], f64)> = Vec::new();
        let mut vibrations = Vec::new();
        // `OfferFlowerGoal.stop`: кому вручить цветок (UUID, item).
        let mut gift_poppies: Vec<(u128, i32)> = Vec::new();
        let mut enderman_blocks: Vec<([i32; 3], u32)> = Vec::new();
        // `BrittleIceBlock.stepOn`: хрупкий лёд под мобами.
        let mut cracks: Vec<[i32; 3]> = Vec::new();
        let now = self.game_time.load(Ordering::Relaxed);
        let border = self.border_at(now);
        // Снимок жителей берём до `sim.mobs`: канонический порядок —
        // `sim.villagers` -> `sim.mobs` (иначе deadlock в параллельном тике).
        let (villager_points, trader_hurts): VillagerSnapshot = {
            let villagers = self.sim().villagers.lock().unwrap();
            let mut points = Vec::new();
            let mut hurts = Vec::new();
            for v in villagers.values().filter(|v| v.health > 0.0) {
                let uuid = v.uuid.as_u128();
                points.push((uuid, v.pos));
                // `TraderLlama.TraderLlamaDefendWanderingTraderGoal` смотрит
                // на `getLastHurtByMob` и его метку времени у торговца.
                if v.trader == super::villagers::TraderKind::Wandering
                    && let (Some(attacker), Some(at)) = (v.last_hurt_entity, v.last_hurt_at)
                {
                    hurts.push((uuid, attacker, at));
                }
            }
            (points, hurts)
        };
        // Цели наутилуса собираются ниже и только если такой моб вообще есть:
        // иначе каждый живой моб брал замок мира через `block`.
        let mut nautilus_targets: Vec<mb::NautilusTarget> = Vec::new();
        // Вагонетки как транспорт для мобов (`Entity.startRiding`).
        let cart_vehicles: FastMap<i32, ([f64; 3], f32, f64, f64)> = {
            let carts = self.sim().minecarts.lock().unwrap();
            carts
                .iter()
                .map(|(&id, e)| (id, (e.cart.pos, e.cart.yaw, 0.1875, 0.0)))
                .collect()
        };
        let target_events = self.hooks().is_some_and(|h| h.listens(Event::EntityTarget));
        let mut target_changes: Vec<(i32, Species, Option<u128>, Option<u128>)> = Vec::new();
        // `Allay`: музыкальный блок в 16 блоках включает танец.
        let jukeboxes: Vec<[i32; 3]> = self
            .sim()
            .jukeboxes
            .lock()
            .unwrap()
            .keys()
            .copied()
            .collect();
        // `Fox.FoxSearchForItemsGoal`: снимок предметов на земле до тика.
        let white_banner = self.item_id("minecraft:white_banner");
        let items: Vec<mb::GroundItem> = {
            let dropped = self.sim().dropped.lock().unwrap();
            dropped
                .iter()
                .map(|(&id, d)| mb::GroundItem {
                    id,
                    pos: d.pos,
                    item: d.stack.item,
                    count: d.stack.count,
                    pickup_delay: if d.mob_pickup {
                        d.pickup_delay
                    } else {
                        u32::MAX
                    },
                    ominous_banner: white_banner == Some(d.stack.item)
                        && d.stack.count == 1
                        && ominous_banner_stack(&d.stack),
                    swallowable: {
                        let name = self.item_name(d.stack.item);
                        mb::sulfur::can_swallow(name, &self.survival.item_tags)
                    },
                })
                .collect()
        };
        // `Fox.DefendTrustedTargetGoal`: кто недавно ударил игрока.
        let player_hurts: Vec<(u128, u128, i64)> = {
            let live = self.live.lock().unwrap();
            live.iter()
                .filter_map(|(uuid, l)| {
                    l.last_hurt_by
                        .map(|attacker| (uuid.as_u128(), attacker, l.last_hurt_by_at))
                })
                .collect()
        };
        // `Witch.performRangedAttack`: здоровье и эффекты цели-игрока.
        let player_status: Vec<(u128, f32, Vec<crate::survival::Effect>)> = {
            let live = self.live.lock().unwrap();
            live.iter()
                .map(|(uuid, l)| (uuid.as_u128(), l.health, l.effects.clone()))
                .collect()
        };
        let team_board = self.team_board();
        let watch = self.watch_mobs();
        let mut resync = Vec::new();
        {
            // Вопросы плагинам о блоках внутри мобов задаются до замка.
            let inside_ignored = self.mob_inside_blocks();
            let mut mobs = self.sim().mobs.lock().unwrap();
            let mob_uuids: FastMap<i32, u128> =
                mobs.iter().map(|(&id, e)| (id, e.mob.uuid)).collect();
            let nautilus_hostiles = self
                .survival
                .entity_type_tags
                .get("minecraft:nautilus_hostiles");
            // Снимки до тика — одним проходом по мобам. Раньше их было девять,
            // по проходу на снимок, и на 10 тыс. мобов каждый проход по
            // большим `MobEntry` стоил промахов кэша больше, чем сам снимок.
            // Порядок внутри каждого списка — порядок обхода карты, как был.
            // Списки для зоглина, грубого пиглина и аксолотля нужны только
            // этим видам: строятся, только если такой моб есть.
            //
            // Животные: пары (`BreedGoal`) и родители (`FollowParentGoal`).
            let mut kin: Vec<mb::goals::Kin> = Vec::new();
            // `LongDistancePatrolGoal.findPatrolCompanions`: разбойники вне
            // рейда (`Raider.canJoinPatrol`).
            let mut patrollers: Vec<mb::goals::Kin> = Vec::new();
            let mut any_vehicle = false;
            let mut has_nautilus = false;
            let mut dismounts = Vec::new();
            // `EvokerSummonSpellGoal`: vexes в 16 блоках.
            let mut vex_positions: Vec<[f64; 3]> = Vec::new();
            // `OfferFlowerGoal`: кандидаты `#candidate_for_iron_golem_gift`.
            let mut copper_golems: Vec<(u128, [f64; 3], bool)> = Vec::new();
            // `EvokerWololoSpellGoal`: синие овцы в 16 блоках для превращения.
            let mut blue_sheep: Vec<(u128, [f64; 3])> = Vec::new();
            // `DragonHoldingPatternPhase.findNewTarget`: шанс посадки и атаки
            // зависит от числа живых кристаллов Края.
            let mut alive_crystals = 0i32;
            let mut iron_golem_uuids: FastSet<u128> = FastSet::default();
            let mut golem_spots: Vec<[f64; 3]> = Vec::new();
            let has_warden = mobs
                .values()
                .any(|e| e.mob.species == Species::Warden && e.mob.alive());
            let mut warden_mob_targets: FastSet<u128> = FastSet::default();
            let lying_cats: Vec<(u128, [f64; 3])> = mobs
                .values()
                .filter(|e| e.mob.species == Species::Cat && (e.mob.cat_lying || e.mob.cat_relaxed))
                .map(|e| (e.mob.uuid, e.mob.pos))
                .collect();
            // `ChestBlock.isCatSittingOnChest`: сидящая кошка на сундуке
            // блокирует голема. Снимок до тика: размеры берём один раз.
            let sitting_cats: Vec<([f64; 3], f64, f64)> = mobs
                .values()
                .filter(|e| e.mob.species == Species::Cat && e.mob.sitting)
                .map(|e| {
                    let (w, h) = e.mob.size();
                    (e.mob.pos, w, h)
                })
                .collect();
            let (
                mut has_dragon,
                mut has_axolotl,
                mut has_zoglin,
                mut has_brute,
                mut has_ocelot,
                mut has_fox,
                mut has_llama,
                mut has_trader_llama,
                mut has_goat,
                mut has_panda,
                mut has_frog,
                mut has_zombie,
                mut has_snow_golem,
                mut has_iron_golem,
                mut has_wolf,
                mut has_shulker,
            ) = (
                false, false, false, false, false, false, false, false, false, false, false, false,
                false, false, false, false,
            );
            for (&id, e) in mobs.iter() {
                any_vehicle |= e.vehicle.is_some();
                if let Some(v) = e.vehicle
                    && let Some(mount) = mobs.get(&v)
                    && matches!(mount.mob.species, Species::CamelHusk | Species::HappyGhast)
                    && (!mount.mob.alive() || !e.mob.alive())
                {
                    dismounts.push((v, id));
                }
                let species = e.mob.species;
                if e.rider.is_some() {
                    ridden.push(id);
                }
                if species == Species::HappyGhast && awake(e.mob.pos) {
                    happy.push(id);
                }
                if species.is_nautilus() && e.mob.alive() {
                    has_nautilus = true;
                    if let Some((uuid, _)) = e.rider {
                        nautilus_riders.push(uuid);
                    }
                }
                match species {
                    Species::EnderDragon => has_dragon = true,
                    Species::Axolotl => has_axolotl = true,
                    Species::Zoglin => has_zoglin = true,
                    Species::PiglinBrute => has_brute = true,
                    Species::Ocelot => has_ocelot = true,
                    Species::Fox => has_fox = true,
                    Species::Llama => has_llama = true,
                    Species::TraderLlama => {
                        has_llama = true;
                        has_trader_llama = true;
                    }
                    Species::Goat => has_goat = true,
                    Species::Panda => has_panda = true,
                    Species::Frog => has_frog = true,
                    Species::Zombie
                    | Species::Husk
                    | Species::Drowned
                    | Species::Frostbite
                    | Species::ZombieVillager => {
                        has_zombie = true;
                    }
                    Species::SnowGolem => has_snow_golem = true,
                    Species::IronGolem => has_iron_golem = true,
                    Species::Wolf => has_wolf = true,
                    Species::Shulker => has_shulker = true,
                    Species::Sheep if e.mob.alive() && e.mob.color == 11 => {
                        blue_sheep.push((e.mob.uuid, e.mob.pos));
                    }
                    _ => {}
                }
                if !e.mob.alive() {
                    continue;
                }
                if has_warden && species != Species::Warden {
                    warden_mob_targets.insert(e.mob.uuid);
                }
                if species == Species::IronGolem {
                    iron_golem_uuids.insert(e.mob.uuid);
                    golem_spots.push(e.mob.pos);
                }
                // `Armadillo.isScaredBy` смотрит на `#minecraft:undead`; нежить
                // попадает в общий снапшот соседей и не мешает `BreedGoal`
                // (там фильтр по виду).
                if species.is_animal() || species.is_undead() {
                    kin.push(e.mob.kin(id));
                } else if species.is_raider()
                    && !e
                        .mob
                        .raider_raid_id
                        .and_then(|r| raid_snaps.get(&r))
                        .is_some_and(|r| r.active)
                {
                    patrollers.push(e.mob.kin(id));
                }
                if species == Species::Creaking {
                    // `AvoidEntityGoal<Creaking>` у эвокера и иллюзиониста.
                    patrollers.push(e.mob.kin(id));
                }
                if species == Species::Piglin {
                    // `PiglinAi.HUNTED_RECENTLY` у соседних взрослых пиглинов.
                    kin.push(e.mob.kin(id));
                }
                match species {
                    Species::Vex => vex_positions.push(e.mob.pos),
                    Species::CopperGolem => copper_golems.push((e.mob.uuid, e.mob.pos, true)),
                    Species::EndCrystal => alive_crystals += 1,
                    _ => {}
                }
            }
            self.sim().golem_watch.lock().unwrap().golems = golem_spots;
            // Один замок мира на все проверки воды, и только когда наутилус
            // реально тикает. `block()` на каждого моба ждал пролив света и
            // держал тик по 250–400 мс, пока клиент не получал чанки.
            if has_nautilus {
                let hostiles = nautilus_hostiles;
                self.with_world(|w| {
                    let wet = |p: [f64; 3]| {
                        self.water_at(w.block([
                            p[0].floor() as i32,
                            (p[1] + 0.1).floor() as i32,
                            p[2].floor() as i32,
                        ]))
                    };
                    for p in &watchers {
                        let mode = player_modes.get(&p.uuid).copied().unwrap_or(0);
                        if mode == 3 {
                            continue;
                        }
                        nautilus_targets.push(mb::NautilusTarget {
                            uuid: p.uuid,
                            pos: p.pos,
                            width: 0.6,
                            height: 1.8,
                            eye_height: 1.62,
                            water: wet(p.pos),
                            hostile: false,
                            ghast: false,
                            player: true,
                            game_mode: mode,
                            tamed: false,
                            owner: None,
                            vehicle: None,
                        });
                    }
                    for &(uuid, pos) in &villager_points {
                        nautilus_targets.push(mb::NautilusTarget {
                            uuid,
                            pos,
                            width: 0.6,
                            height: 1.95,
                            eye_height: 1.62,
                            water: wet(pos),
                            hostile: false,
                            ghast: false,
                            player: false,
                            game_mode: 0,
                            tamed: false,
                            owner: None,
                            vehicle: None,
                        });
                    }
                    for e in mobs.values() {
                        if !e.mob.alive() {
                            continue;
                        }
                        let (tw, th) = e.mob.size();
                        nautilus_targets.push(mb::NautilusTarget {
                            uuid: e.mob.uuid,
                            pos: e.mob.pos,
                            width: tw,
                            height: th,
                            eye_height: e.mob.eye_height(),
                            water: wet(e.mob.pos),
                            hostile: hostiles.is_some_and(|tag| tag.contains(e.mob.species.name())),
                            ghast: e.mob.species == Species::Ghast,
                            player: false,
                            game_mode: 0,
                            tamed: e.mob.tamed,
                            owner: e.mob.owner,
                            vehicle: e.vehicle.and_then(|v| mob_uuids.get(&v).copied()),
                        });
                    }
                });
            }
            // `Phantom.PhantomAttackPlayerTargetGoal`: только бессонные игроки
            // (`time_since_rest >= playerInsomniaStartTicks`, по умолчанию 72000)
            // и уже выбранная цель (пока она в `prey`). Наблюдатели отсеиваются.
            let phantom_prey: Vec<mb::Prey> =
                if mobs.values().any(|e| e.mob.species == Species::Phantom) {
                    let stats = self.stats.lock().unwrap();
                    let key = (
                        "minecraft:custom".to_owned(),
                        "minecraft:time_since_rest".to_owned(),
                    );
                    let mut targets: FastSet<u128> = FastSet::default();
                    for e in mobs.values() {
                        if e.mob.species == Species::Phantom
                            && let Some(t) = e.mob.target
                        {
                            targets.insert(t);
                        }
                    }
                    prey.iter()
                        .filter(|p| player_modes.get(&p.uuid).is_none_or(|&m| m != 3))
                        .filter(|p| {
                            targets.contains(&p.uuid)
                                || stats
                                    .get(&Uuid::from_u128(p.uuid))
                                    .and_then(|s| s.get(&key))
                                    .copied()
                                    .unwrap_or(0)
                                    >= mb::PHANTOM_INSOMNIA_TICKS
                        })
                        .copied()
                        .collect()
                } else {
                    Vec::new()
                };
            // `EatBlockGoal.IS_EDIBLE` (`#edible_for_sheep`), вода и среда — таблицей.
            let cells = self.mob_cells();
            let edits = self.sim().edits.load(Ordering::Relaxed);
            // Транспорт для наездников (`Ravager` + разбойник).
            // Карта строится, только если кто-то едет: обычно не едет никто.
            // `rideTick` пропускает обычный тик смерти. Сначала снимаем погибших.
            if !dismounts.is_empty() {
                for &(_, id) in &dismounts {
                    mobs.get_mut(&id).unwrap().set_vehicle(None);
                }
                dismounts.sort_unstable();
                dismounts.dedup_by_key(|pair| pair.0);
                for (vehicle, _) in dismounts {
                    let ids = reseat(&mut mobs, vehicle);
                    self.hub.send_about(
                        vehicle,
                        play::set_passengers(self.ids.set_passengers, vehicle, &ids),
                    );
                }
            }
            let mut camel_mounts = FastSet::default();
            let mut ghast_mounts = FastSet::default();
            // Ширина скакунов: паук на широкой спине сидит глубже.
            let vehicle_sizes: FastMap<i32, f64> = mobs
                .values()
                .filter(|_| any_vehicle)
                .filter_map(|e| e.vehicle)
                .filter_map(|id| Some((id, mobs.get(&id)?.mob.size().0)))
                .collect();
            let vehicle_pos: FastMap<i32, ([f64; 3], f32, f64, f64)> = if any_vehicle {
                let mut map: FastMap<_, _> = mobs
                    .iter()
                    .map(|(&id, e)| {
                        let (mut offset, mut back) = mb::riding::seat(&e.mob);
                        if e.mob.species == Species::HappyGhast {
                            ghast_mounts.insert(id);
                        }
                        if e.mob.species == Species::CamelHusk {
                            camel_mounts.insert(id);
                            (offset, back) = (e.mob.size().1 - 0.375, 0.0);
                        }
                        (id, (e.mob.pos, e.mob.yaw, offset, back))
                    })
                    .collect();
                map.extend(cart_vehicles);
                map
            } else {
                FastMap::default()
            };
            let gift_candidates: Vec<(u128, [f64; 3], bool)> = {
                let mut list: Vec<(u128, [f64; 3], bool)> = villager_points
                    .iter()
                    .map(|&(uuid, pos)| (uuid, pos, false))
                    .collect();
                list.extend(copper_golems);
                list
            };
            // Живые цели вида `wanted` — для списков добычи ниже.
            let targets = |wanted: fn(Species) -> bool, swimming: bool| -> Vec<mb::Prey> {
                mobs.values()
                    .filter(|e| e.mob.alive() && wanted(e.mob.species))
                    .map(|e| mb::Prey {
                        kind: crate::mobs::PreyKind::Other,
                        uuid: e.mob.uuid,
                        pos: e.mob.pos,
                        swimming,
                        gold: false,
                        sprinting: false,
                    })
                    .collect()
            };
            // `SnowGolem`: `NearestAttackableTargetGoal<Mob>` с `Enemy` —
            // враждебные мобы (`Category::Monster`).
            let snow_prey: Vec<mb::Prey> = if has_snow_golem {
                targets(|s| s.category() == mb::Category::Monster, false)
            } else {
                Vec::new()
            };
            // `IronGolem`: `NearestAttackableTargetGoal<Mob>` `Enemy && !Creeper`.
            let golem_prey: Vec<mb::Prey> = if has_iron_golem {
                targets(
                    |s| s.category() == mb::Category::Monster && s != Species::Creeper,
                    false,
                )
            } else {
                Vec::new()
            };
            // `Wolf`: дичь — овцы, кролики, лисы и детёныши черепах на суше.
            let wolf_prey: Vec<mb::Prey> = if has_wolf {
                let mut list = targets(
                    |s| matches!(s, Species::Sheep | Species::Rabbit | Species::Fox),
                    false,
                );
                list.extend(
                    mobs.values()
                        .filter(|e| e.mob.alive() && turtle_baby_on_land(&e.mob))
                        .map(|e| mb::Prey {
                            kind: crate::mobs::PreyKind::Other,
                            uuid: e.mob.uuid,
                            pos: e.mob.pos,
                            swimming: false,
                            gold: false,
                            sprinting: false,
                        }),
                );
                // Скелеты — тоже добыча, прочим монстрам волк лишь отвечает.
                let monsters = targets(|s| s.category() == mb::Category::Monster, false);
                let bones: FastSet<u128> = mobs
                    .values()
                    .filter(|e| e.mob.species.is_skeleton_like())
                    .map(|e| e.mob.uuid)
                    .collect();
                list.extend(monsters.into_iter().map(|p| mb::Prey {
                    kind: if bones.contains(&p.uuid) {
                        crate::mobs::PreyKind::Skeleton
                    } else {
                        crate::mobs::PreyKind::Enemy
                    },
                    ..p
                }));
                list
            } else {
                Vec::new()
            };
            // `#minecraft:axolotl_hunt_targets`: кого ищет аксолотль.
            let hunt: Vec<mb::Prey> = if has_axolotl {
                targets(mb::axolotl_hunt_target, true)
            } else {
                Vec::new()
            };
            // `Ocelot.registerGoals`: куры и детёныши черепах на суше
            // (`Turtle.BABY_ON_LAND_SELECTOR`).
            let ocelot_prey: Vec<mb::Prey> = if has_ocelot {
                let mut list = targets(|s| s == Species::Chicken, false);
                list.extend(
                    mobs.values()
                        .filter(|e| e.mob.alive() && turtle_baby_on_land(&e.mob))
                        .map(|e| mb::Prey {
                            kind: crate::mobs::PreyKind::Other,
                            uuid: e.mob.uuid,
                            pos: e.mob.pos,
                            swimming: false,
                            gold: false,
                            sprinting: false,
                        }),
                );
                list
            } else {
                Vec::new()
            };
            // `Fox`: куры, кролики и рыба.
            let fox_prey: Vec<mb::Prey> = if has_fox {
                targets(mb::fox_prey, false)
            } else {
                Vec::new()
            };
            // `Llama.LlamaAttackWolfGoal`: только неприрученные волки.
            let llama_prey: Vec<mb::Prey> = if has_llama {
                mobs.values()
                    .filter(|e| e.mob.alive() && e.mob.species == Species::Wolf && !e.mob.tamed)
                    .map(|e| mb::Prey {
                        kind: crate::mobs::PreyKind::Other,
                        uuid: e.mob.uuid,
                        pos: e.mob.pos,
                        swimming: false,
                        gold: false,
                        sprinting: false,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            // `TraderLlama.registerGoals`: кроме унаследованного волка,
            // зомби (кроме зомбифицированного пиглина) и разбойники.
            let trader_prey: Vec<mb::Prey> = if has_trader_llama {
                let mut list = llama_prey.clone();
                list.extend(targets(
                    |s| {
                        matches!(
                            s,
                            Species::Zombie
                                | Species::ZombieVillager
                                | Species::Husk
                                | Species::Drowned
                                | Species::Frostbite
                                | Species::Pillager
                                | Species::Vindicator
                                | Species::Evoker
                                | Species::Illusioner
                        )
                    },
                    false,
                ));
                list
            } else {
                Vec::new()
            };
            // `Zombie.registerGoals`: игроки, жители, железные големы и
            // черепахи (голем/черепаха — мобы, жители лежат отдельно).
            let zombie_prey: Vec<mb::Prey> = if has_zombie {
                let mut list = prey.clone();
                list.extend(villager_points.iter().map(|&(uuid, pos)| mb::Prey {
                    kind: crate::mobs::PreyKind::Villager,
                    uuid,
                    pos,
                    swimming: false,
                    gold: false,
                    sprinting: false,
                }));
                let kinds = [
                    (Species::IronGolem, crate::mobs::PreyKind::IronGolem),
                    (Species::Axolotl, crate::mobs::PreyKind::Axolotl),
                ];
                for (species, kind) in kinds {
                    list.extend(
                        mobs.values()
                            .filter(|e| e.mob.alive() && e.mob.species == species)
                            .map(|e| mb::Prey {
                                kind,
                                uuid: e.mob.uuid,
                                pos: e.mob.pos,
                                swimming: false,
                                gold: false,
                                sprinting: false,
                            }),
                    );
                }
                // `NearestAttackableTargetGoal<Turtle>` с `BABY_ON_LAND_SELECTOR`.
                list.extend(
                    mobs.values()
                        .filter(|e| e.mob.alive() && turtle_baby_on_land(&e.mob))
                        .map(|e| mb::Prey {
                            kind: crate::mobs::PreyKind::Other,
                            uuid: e.mob.uuid,
                            pos: e.mob.pos,
                            swimming: false,
                            gold: false,
                            sprinting: false,
                        }),
                );
                list
            } else {
                Vec::new()
            };
            // `GoatAi.RAM_TARGET_CONDITIONS`: все живые, кроме коз.
            let goat_prey: Vec<mb::Prey> = if has_goat {
                let mut list = prey.clone();
                list.extend(targets(mb::goat_ram_target, false));
                list
            } else {
                Vec::new()
            };
            // `Panda` отвечает на удар по обидчику (HurtByTargetGoal).
            let panda_prey: Vec<mb::Prey> = if has_panda {
                let mut list = prey.clone();
                list.extend(targets(|s| s != Species::Panda, false));
                list
            } else {
                Vec::new()
            };
            // `Frog.canEat`: только мелкие слизни и магмовые кубы.
            let frog_prey: Vec<mb::Prey> = if has_frog {
                mobs.values()
                    .filter(|e| e.mob.alive() && mb::frog_can_eat(&e.mob))
                    .map(|e| mb::Prey {
                        kind: crate::mobs::PreyKind::Other,
                        uuid: e.mob.uuid,
                        pos: e.mob.pos,
                        swimming: false,
                        gold: false,
                        sprinting: false,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            // `ShulkerDefenseAttackGoal`: чужие `Enemy` (враждебные мобы),
            // но не гасты (`Mob.canAttack` запрещает бить гастов).
            let shulker_prey: Vec<mb::Prey> = if has_shulker {
                let mut list = prey.clone();
                list.extend(
                    mobs.values()
                        .filter(|e| {
                            e.mob.alive()
                                && e.mob.species.is_monster()
                                && e.mob.species != Species::Ghast
                        })
                        .map(|e| mb::Prey {
                            kind: crate::mobs::PreyKind::Enemy,
                            uuid: e.mob.uuid,
                            pos: e.mob.pos,
                            swimming: false,
                            gold: false,
                            sprinting: false,
                        }),
                );
                list
            } else {
                Vec::new()
            };
            // `Guardian.GuardianAttackSelector`: игроки, спруты (включая
            // светящихся) и аксолотли; цель ближе 3 блоков не берётся.
            let guardian_prey: Vec<mb::Prey> = if mobs.values().any(|e| {
                e.mob.alive() && matches!(e.mob.species, Species::Guardian | Species::ElderGuardian)
            }) {
                let mut list = prey.clone();
                list.extend(targets(
                    |s| matches!(s, Species::Squid | Species::GlowSquid | Species::Axolotl),
                    false,
                ));
                list
            } else {
                Vec::new()
            };
            // `Zoglin` атакует почти всех живых, `PiglinBrute` — игроков и
            // големов. Игроки уже в `prey`, добавлены до захвата `mobs`.
            let zoglin_prey: Vec<mb::Prey> = if has_zoglin {
                let mut list = prey.clone();
                list.extend(targets(mb::zoglin_target, false));
                list.extend(villager_points.iter().map(|&(uuid, pos)| mb::Prey {
                    kind: crate::mobs::PreyKind::Other,
                    uuid,
                    pos,
                    swimming: false,
                    gold: false,
                    sprinting: false,
                }));
                list
            } else {
                Vec::new()
            };
            // `WitherBoss.LIVING_ENTITY_SELECTOR`: всё живое, кроме нежити.
            let wither_prey: Vec<mb::Prey> = if mobs
                .values()
                .any(|e| e.mob.species == Species::Wither && e.mob.alive())
            {
                let mut list = prey.clone();
                list.extend(targets(mb::wither_target, false));
                list.extend(villager_points.iter().map(|&(uuid, pos)| mb::Prey {
                    kind: crate::mobs::PreyKind::Other,
                    uuid,
                    pos,
                    swimming: false,
                    gold: false,
                    sprinting: false,
                }));
                list
            } else {
                Vec::new()
            };
            let brute_prey: Vec<mb::Prey> = if has_brute {
                let mut list = prey.clone();
                list.extend(targets(mb::piglin_brute_target, false));
                list
            } else {
                Vec::new()
            };
            // Общий список целей разбойников, пауков и слизней: игроки,
            // жители и железные големы; `NearestOfKind` выбирает нужный вид.
            let hostile_prey: Vec<mb::Prey> = if mobs.values().any(|e| {
                e.mob.alive()
                    && matches!(
                        e.mob.species,
                        Species::Pillager
                            | Species::Vindicator
                            | Species::Evoker
                            | Species::Illusioner
                            | Species::Ravager
                            | Species::Spider
                            | Species::CaveSpider
                            | Species::Slime
                            | Species::MagmaCube
                    )
            }) {
                let mut list = prey.clone();
                list.extend(villager_points.iter().map(|&(uuid, pos)| mb::Prey {
                    kind: crate::mobs::PreyKind::Villager,
                    uuid,
                    pos,
                    swimming: false,
                    gold: false,
                    sprinting: false,
                }));
                list.extend(targets(|s| s == Species::IronGolem, false).into_iter().map(
                    |mut p| {
                        p.kind = crate::mobs::PreyKind::IronGolem;
                        p
                    },
                ));
                list
            } else {
                Vec::new()
            };
            // `PiglinAi`: игроки и взрослые способные к охоте хоглины.
            let piglin_prey: Vec<mb::Prey> = if mobs
                .values()
                .any(|e| e.mob.alive() && e.mob.species == Species::Piglin)
            {
                let mut list = prey.clone();
                list.extend(
                    mobs.values()
                        .filter(|e| {
                            e.mob.alive()
                                && e.mob.species == Species::Hoglin
                                && !e.mob.is_baby()
                                && !e.mob.hoglin_cannot_be_hunted
                        })
                        .map(|e| mb::Prey {
                            kind: crate::mobs::PreyKind::Hoglin,
                            uuid: e.mob.uuid,
                            pos: e.mob.pos,
                            swimming: false,
                            gold: false,
                            sprinting: false,
                        }),
                );
                list
            } else {
                Vec::new()
            };
            // `VindicatorJohnnyAttackGoal`: любая живая цель.
            // `AdultSensorAnyType` детёныша гаста видит и жителей.
            let ghast_prey: Vec<mb::Prey> = if happy.is_empty() {
                Vec::new()
            } else {
                villager_points
                    .iter()
                    .map(|&(uuid, pos)| mb::Prey {
                        kind: crate::mobs::PreyKind::Villager,
                        uuid,
                        pos,
                        swimming: false,
                        gold: false,
                        sprinting: false,
                    })
                    .collect()
            };
            let johnny_prey: Vec<mb::Prey> = if mobs.values().any(|e| {
                e.mob.alive() && e.mob.species == Species::Vindicator && e.mob.vindicator_johnny
            }) {
                let mut list = prey.clone();
                list.extend(villager_points.iter().map(|&(uuid, pos)| mb::Prey {
                    kind: crate::mobs::PreyKind::Villager,
                    uuid,
                    pos,
                    swimming: false,
                    gold: false,
                    sprinting: false,
                }));
                list.extend(targets(|s| s == Species::IronGolem, false).into_iter().map(
                    |mut p| {
                        p.kind = crate::mobs::PreyKind::IronGolem;
                        p
                    },
                ));
                list.extend(mobs.values().filter(|e| e.mob.alive()).map(|e| mb::Prey {
                    kind: crate::mobs::PreyKind::Other,
                    uuid: e.mob.uuid,
                    pos: e.mob.pos,
                    swimming: false,
                    gold: false,
                    sprinting: false,
                }));
                list
            } else {
                Vec::new()
            };
            let resolve_prey = |attacker: u128| -> Option<mb::Prey> {
                if let Some(p) = watchers.iter().find(|p| p.uuid == attacker) {
                    return Some(*p);
                }
                let e = mobs
                    .values()
                    .find(|e| e.mob.uuid == attacker && e.mob.alive())?;
                Some(mb::Prey {
                    kind: crate::mobs::PreyKind::Other,
                    uuid: attacker,
                    pos: e.mob.pos,
                    swimming: false,
                    gold: false,
                    sprinting: false,
                })
            };
            let mut trusted_hurts: Vec<mb::TrustedHurt> = Vec::new();
            // `Fox.DefendTrustedTargetGoal`: кто недавно ударил игрока.
            if !player_hurts.is_empty() {
                let now = self.game_time.load(Ordering::Relaxed);
                trusted_hurts.extend(player_hurts.iter().filter_map(|&(trusted, attacker, at)| {
                    if now.saturating_sub(at) > 600 {
                        return None;
                    }
                    Some(mb::TrustedHurt {
                        trusted,
                        attacker: resolve_prey(attacker)?,
                        at,
                    })
                }));
            }
            // `TraderLlama.TraderLlamaDefendWanderingTraderGoal`: последний
            // обидчик странствующего торговца, к поводку которого привязана
            // лама. Срок давности не проверяется — как `lastHurtByMobTimestamp`.
            trusted_hurts.extend(trader_hurts.iter().filter_map(|&(trusted, attacker, at)| {
                Some(mb::TrustedHurt {
                    trusted,
                    attacker: resolve_prey(attacker)?,
                    at,
                })
            }));
            let server_tick = self.server_tick();
            let job = self.hooks().map_or(0, |h| h.job());
            if has_dragon {
                let in_end = self.active_dim() == crate::play::Dimension::End;
                for e in mobs.values_mut() {
                    if e.mob.species == Species::EnderDragon {
                        // Вне Края боя нет (`getDragonFight() == null`).
                        e.mob.dragon_crystals = if in_end { alive_crystals } else { -1 };
                    }
                }
            }
            // `EntityTargetEvent`: цели до тика (только если плагин слушает).
            let targets_before: Vec<(i32, Option<u128>)> = if target_events {
                mobs.iter().map(|(&id, e)| (id, e.mob.target)).collect()
            } else {
                Vec::new()
            };
            // `Parrot.imitateNearby`: цели из `MOB_SOUND_MAP` в этом мире.
            let parrot_targets: Vec<([f64; 3], (f64, f64), &'static str)> = mobs
                .values()
                .filter(|e| e.mob.alive())
                .filter_map(|e| {
                    mb::parrot_imitation_sound(e.mob.species)
                        .map(|sound| (e.mob.pos, e.mob.size(), sound))
                })
                .collect();
            // Всадники-мобы берут поводья: ведут навигацию скакуна.
            let reins = if any_vehicle {
                take_reins(&mut mobs, min_y, difficulty)
            } else {
                Vec::new()
            };
            // `PlayWithItemsGoal`: до чтения мира — замок предметов под
            // ним не берут (`scripts/lock_order.py`).
            for e in mobs.values_mut() {
                if e.mob.species == Species::Dolphin
                    && e.mob.alive()
                    && awake(e.mob.pos)
                    && e.mob.born_tick != server_tick
                    && (job == 0 || e.mob.born_job != job)
                {
                    self.dolphin_item_tick(&mut e.mob);
                }
            }
            // Один замок мира на всю фазу: коробки коллизий читаются тысячами раз.
            self.with_world(|w| {
                // Мобы считаются кусками на пуле тика (`crate::par`): каждый
                // кусок меняет только своих мобов, мир лишь читает, а всё, что
                // касается других (пакеты, звуки, удары, выпадения), копит в
                // своих списках. Списки сливаются в порядке кусков — как при
                // последовательном проходе.
                // Рамки для `SulfurCube.pushEntities`: только живые рядом с кубом.
                let sulfur_at: Vec<[f64; 3]> = mobs
                    .values()
                    .filter(|e| e.mob.alive() && e.mob.species == Species::SulfurCube)
                    .map(|e| e.mob.pos)
                    .collect();
                let touch_boxes: Vec<mb::sulfur::TouchBox> = if sulfur_at.is_empty() {
                    Vec::new()
                } else {
                    mobs.values()
                        .filter(|e| e.mob.alive() && e.vehicle.is_none())
                        .filter(|e| {
                            sulfur_at
                                .iter()
                                .any(|c| mb::dist2(*c, e.mob.pos) <= 8.0 * 8.0)
                        })
                        .map(|e| {
                            let (w, h) = e.mob.size();
                            mb::sulfur::TouchBox {
                                uuid: e.mob.uuid,
                                pos: e.mob.pos,
                                half_w: w / 2.0,
                                height: h,
                            }
                        })
                        .collect()
                };
                let player_pushes: Vec<mb::sulfur::PlayerPush> = if sulfur_at.is_empty() {
                    Vec::new()
                } else {
                    known_speed
                        .iter()
                        .filter_map(|&(uuid, speed)| {
                            let pos = watchers.iter().find(|p| p.uuid == uuid)?.pos;
                            sulfur_at
                                .iter()
                                .any(|c| mb::dist2(*c, pos) <= 4.0 * 4.0)
                                .then_some(mb::sulfur::PlayerPush {
                                    uuid,
                                    pos,
                                    speed,
                                    passenger: false,
                                })
                        })
                        .collect()
                };
                let mut entries: Vec<(i32, &mut MobEntry)> =
                    mobs.iter_mut().map(|(&id, e)| (id, e)).collect();
                let run = |chunk: &mut [(i32, &mut MobEntry)]| {
                    super::with_dim(dim, || {
                        let mut strikes = Vec::new();
                        let mut outs = Vec::new();
                        let mut blasts = Vec::new();
                        let mut sulfur_blasts: Vec<([f64; 3], f32, bool)> = Vec::new();
                        let mut despawned = Vec::new();
                        let mut packets = Vec::new();
                        let mut gone = Vec::new();
                        let mut statues = Vec::new();
                        let mut sounds = Vec::new();
                        let mut exact_sounds = Vec::new();
                        let mut bucks = Vec::new();
                        let mut darkness = Vec::new();
                        let mut elder_curses = Vec::new();
                        let mut booms = Vec::new();
                        let mut vex_summons = Vec::new();
                        let mut trampling = Vec::new();
                        let mut bee_works = Vec::new();
                        let mut treads = Vec::new();
                        let mut frosts = Vec::new();
                        let mut steps = Vec::new();
                        let mut vibrations = Vec::new();
                        let mut gift_poppies = Vec::new();
                        let mut enderman_blocks = Vec::new();
                        let mut cracks = Vec::new();
                        let mut rng = rand::thread_rng();
                        let mut rand = || rand::Rng::r#gen::<f64>(&mut rng);
                        for (id, e) in chunk.iter_mut() {
                            let id = *id;
                            let e: &mut MobEntry = e;
                            // Выгруженный чанк не тикает: иначе исследование мира копит
                            // работу, которую никто не видит.
                            if !awake(e.mob.pos) {
                                continue;
                            }
                            // Плагин ещё настраивает нового моба (`setGravity`, `setAI`):
                            // у Paper тик мира ждал бы конца его кода.
                            if e.mob.born_tick == server_tick || job != 0 && e.mob.born_job == job {
                                continue;
                            }
                            e.mob.passenger = e.vehicle.is_some();
                            // `Entity.rideTick`: моб думает, но не идёт — место ему
                            // каждый тик задаёт транспорт.
                            if let Some(vehicle) = e.vehicle {
                                if let Some((vpos, yaw, height, back)) = vehicle_pos.get(&vehicle) {
                                    let wide = vehicle_sizes.get(&vehicle);
                                    let low = mb::riding::sink(&e.mob, wide.copied());
                                    // Точка посадки крутится вместе с телом; на гасте
                                    // места стоят по кругу через четверть оборота.
                                    let turn = if ghast_mounts.contains(&vehicle) {
                                        f32::from(e.vehicle_seat) * 90.0
                                    } else {
                                        0.0
                                    };
                                    let (sin, cos) = f64::from(*yaw + turn).to_radians().sin_cos();
                                    e.mob.pos = [
                                        vpos[0] - back * sin,
                                        vpos[1] + height - low,
                                        vpos[2] + back * cos,
                                    ];
                                    if camel_mounts.contains(&vehicle) {
                                        e.mob.pos = camel_seat_pos(e.mob.pos, *yaw, e.vehicle_seat);
                                    }
                                    e.mob.yaw = *yaw;
                                    if e.mob.no_ai {
                                        e.mob.head_yaw = *yaw;
                                    }
                                }
                                e.mob.vel = [0.0; 3];
                                e.mob.on_ground = false;
                                e.fall = 0.0;
                            }
                            let species = e.mob.species;
                            if species.is_raider() {
                                let raid = e
                                    .mob
                                    .raider_raid_id
                                    .and_then(|id| raid_snaps.get(&id).copied());
                                if let Some(raid) = raid {
                                    let raid_id = e.mob.raider_raid_id.unwrap_or(0);
                                    let block = [
                                        e.mob.pos[0].floor() as i32,
                                        e.mob.pos[1].floor() as i32,
                                        e.mob.pos[2].floor() as i32,
                                    ];
                                    let in_village = raid_village.has(block);
                                    e.mob.raider_raid_ongoing = raid.ongoing;
                                    e.mob.raider_raid_lost = raid.lost;
                                    e.mob.raider_raid_calling = raid.ongoing && !in_village;
                                    e.mob.raider_raid_center = Some(raid.center);
                                    e.mob.raider_raid_has_leader =
                                        raid_leaders.contains(&(raid_id, e.mob.raider_wave));
                                    e.mob.raid_homes.clear();
                                    if raid.ongoing {
                                        e.mob.raid_homes.extend_from_slice(&raid_homes);
                                    }
                                } else {
                                    e.mob.raider_raid_ongoing = false;
                                    e.mob.raider_raid_lost = false;
                                    e.mob.raider_raid_calling = false;
                                    e.mob.raider_raid_center = None;
                                    e.mob.raider_raid_has_leader = false;
                                    e.mob.raid_homes.clear();
                                }
                            }
                            // `RunAroundLikeCrazyGoal`: под всадником дикая
                            // лошадь раз в два тика (4%) сравнивает Temper с
                            // порогом: приручение (сердца) или брыкание.
                            if let Some((rider, _)) = e.rider
                                && !e.mob.tamed
                                && crate::mobs::horse_tameable(species)
                            {
                                e.mob.horse_tame_check += 1;
                                if e.mob.horse_tame_check >= 2 {
                                    e.mob.horse_tame_check = 0;
                                    // `nextInt(adjustedTickDelay(50))`.
                                    if rand() < 0.04 {
                                        let roll = crate::mobs::horse_tame_threshold(
                                            rand::random(),
                                            crate::mobs::horse_max_temper(species),
                                        );
                                        if crate::mobs::horse_tamed_by(e.mob.horse_temper, roll) {
                                            e.mob.tamed = true;
                                            e.mob.owner = Some(rider.as_u128());
                                            e.mob.horse_tame_threshold = -1;
                                            packets.push((
                                                id,
                                                inv::entity_event(self.ids.entity_event, id, 7),
                                            ));
                                        } else {
                                            let max = crate::mobs::horse_max_temper(species);
                                            e.mob.horse_temper = crate::mobs::horse_buck_temper(
                                                e.mob.horse_temper,
                                                max,
                                            );
                                            packets.push((
                                                id,
                                                inv::entity_event(self.ids.entity_event, id, 6),
                                            ));
                                            bucks.push((rider, e.mob.pos, e.mob.yaw));
                                        }
                                    }
                                }
                            }
                            // `Allay`: танец у играющего музыкального блока,
                            // кулдаун дублирования 6000 тиков.
                            if species == Species::Allay {
                                e.mob.allay_dancing = jukeboxes.iter().any(|&j| {
                                    let dx = e.mob.pos[0] - f64::from(j[0]);
                                    let dy = e.mob.pos[1] - f64::from(j[1]);
                                    let dz = e.mob.pos[2] - f64::from(j[2]);
                                    dx * dx + dy * dy + dz * dz <= 256.0
                                });
                                e.mob.allay_throw_cooldown =
                                    (e.mob.allay_throw_cooldown - 1).max(0);
                                // `Allay.VibrationUser`: фокус на блоке нот
                                // живёт 30 секунд после последнего звука.
                                if e.mob.allay_note_block.is_some()
                                    && i64::from(e.mob.tick_count)
                                        >= i64::from(e.mob.allay_note_block_until)
                                {
                                    e.mob.allay_note_block = None;
                                }
                                if e.mob.allay_duplication_cooldown > 0 {
                                    e.mob.allay_duplication_cooldown -= 1;
                                    e.mob.allay_can_duplicate = false;
                                } else {
                                    e.mob.allay_can_duplicate = true;
                                }
                            }
                            // `Pig.tickRidden`, `Strider.tickRidden`: правит
                            // седок с удочкой в любой руке.
                            if matches!(species, Species::Pig | Species::Strider) {
                                let hand = e.rider.and_then(|(rider, _)| {
                                    hands.iter().find(|h| h.2 == rider.as_u128())
                                });
                                e.mob.steer_held = hand.is_some_and(|h| {
                                    h.1.iter().flatten().any(|item| {
                                        mb::food_on_a_stick(item).is_some_and(|s| s.0 == species)
                                    })
                                });
                                if e.mob.steered()
                                    && let Some(h) = hand
                                {
                                    e.mob.tick_steered(h.4, h.5);
                                }
                            }
                            // `OfferFlowerGoal` + `IronGolem.offerFlower`.
                            if species == Species::IronGolem && e.mob.alive() {
                                if e.mob.offer_flower > 0 {
                                    e.mob.offer_flower -= 1;
                                    if e.mob.offer_flower == 0 {
                                        packets.push((
                                            id,
                                            inv::entity_event(self.ids.entity_event, id, 34),
                                        ));
                                        let target = e.mob.offer_target.take();
                                        if let Some(target) = target
                                            && let Some((_, pos, accepts)) =
                                                gift_candidates.iter().find(|c| c.0 == target)
                                            && *accepts
                                            && (pos[0] - e.mob.pos[0]).abs() <= 6.3
                                            && (pos[2] - e.mob.pos[2]).abs() <= 6.3
                                            && (pos[1] - e.mob.pos[1]).abs() <= 3.0
                                            && let Some(poppy) = self.item_id("minecraft:poppy")
                                        {
                                            gift_poppies.push((target, poppy));
                                        }
                                    }
                                } else if darken < 4 && rand::random::<u32>().is_multiple_of(8000) {
                                    let target = gift_candidates
                                        .iter()
                                        .filter(|(_, pos, _)| {
                                            (pos[0] - e.mob.pos[0]).abs() <= 6.3
                                                && (pos[2] - e.mob.pos[2]).abs() <= 6.3
                                                && (pos[1] - e.mob.pos[1]).abs() <= 3.0
                                        })
                                        .min_by(|a, b| {
                                            mb::dist2(a.1, e.mob.pos)
                                                .total_cmp(&mb::dist2(b.1, e.mob.pos))
                                        });
                                    if let Some((target, _, _)) = target {
                                        e.mob.offer_flower = 400;
                                        e.mob.offer_target = Some(*target);
                                        packets.push((
                                            id,
                                            inv::entity_event(self.ids.entity_event, id, 11),
                                        ));
                                    }
                                }
                            }
                            let monster = species.is_monster();
                            // Замыкания мира — по два указателя, без аллокаций: они лишь
                            // держат ссылку на `WorldView` этой фазы.
                            // `PowderSnowBlock.getCollisionShape`: упавшего с высоты
                            // больше 2.5 блока снег подхватывает на 0.9.
                            let diving = e.fall > 2.5;
                            // `canEntityWalkOnPowderSnow`: сверху снег держит.
                            let snow_top = (matches!(
                                species,
                                Species::Rabbit
                                    | Species::Endermite
                                    | Species::Silverfish
                                    | Species::Fox
                                    | Species::Frostbite
                            ) || e.mob.equipment[2].is_some_and(|s| {
                                self.item_name(s.item) == "minecraft:leather_boots"
                            }))
                            .then_some(e.mob.pos[1] + 1.0e-5);
                            let shape = |c: [i32; 3]| {
                                let state = w.block(c);
                                if diving && self.surface(state).grip == mb::Grip::Snow {
                                    SNOW_CATCH
                                } else if snow_top.is_some_and(|y| y > f64::from(c[1]) + 1.0)
                                    && self.surface(state).grip == mb::Grip::Snow
                                {
                                    mb::FULL
                                } else {
                                    self.shape_at(state, c)
                                }
                            };
                            let water = |c: [i32; 3]| self.water_at(w.block(c));
                            let cell = |c: [i32; 3]| self.cell_at(w.block(c), c);
                            // `getWalkTargetValue` и `EatBlockGoal`: дёрн, трава и яркость.
                            let info = |c: [i32; 3]| {
                                let state = w.block(c);
                                let sky = w.sky_light_at(c).unwrap_or(0);
                                let raw = mb::raw_brightness(
                                    sky,
                                    w.block_light_at(c).unwrap_or(0),
                                    darken,
                                );
                                mb::goals::CellInfo {
                                    grass_block: state.is_some_and(|s| {
                                        chunkwake_world::has_flag(s, chunkwake_world::flags::GRASS)
                                    }),
                                    short_grass: state.is_some_and(|s| {
                                        cells.get(s as usize).is_some_and(|c| c.edible_sheep)
                                    }),
                                    brightness: mb::brightness(raw),
                                    sky: sky == 15,
                                    sea_level: self.login.spawn.sea_level,
                                    conductor: species == Species::Bat
                                        && state.is_some_and(|s| {
                                            crate::redstone::conductor_block(
                                                &self.survival.placement,
                                                s,
                                                self.state_name(s),
                                            )
                                        }),
                                    air: matches!(
                                        species,
                                        Species::Phantom | Species::Bat | Species::Drowned
                                    ) && state
                                        .is_some_and(|s| self.state_name(s).ends_with(":air")),
                                    sweet_berry_age: state.and_then(|s| {
                                        (self.state_name(s) == "minecraft:sweet_berry_bush")
                                            .then(|| {
                                                self.survival
                                                    .placement
                                                    .prop(s, "age")
                                                    .and_then(|v| v.parse::<u8>().ok())
                                            })
                                            .flatten()
                                    }),
                                    glow_berries: state.is_some_and(|s| {
                                        matches!(
                                            self.state_name(s),
                                            "minecraft:cave_vines" | "minecraft:cave_vines_plant"
                                        ) && self.survival.placement.prop(s, "berries")
                                            == Some("true")
                                    }),
                                    carrot_age: state.and_then(|s| {
                                        (self.state_name(s) == "minecraft:carrots")
                                            .then(|| {
                                                self.survival
                                                    .placement
                                                    .prop(s, "age")
                                                    .and_then(|v| v.parse::<u8>().ok())
                                            })
                                            .flatten()
                                    }),
                                    warm: state.is_some_and(|s| {
                                        self.survival
                                            .block_tags
                                            .get("minecraft:strider_warm_blocks")
                                            .is_some_and(|t| t.contains(self.state_name(s)))
                                    }),
                                    sniffable: state.is_some_and(|s| {
                                        self.survival
                                            .block_tags
                                            .get("minecraft:sniffer_diggable_block")
                                            .is_some_and(|t| t.contains(self.state_name(s)))
                                    }),
                                    water: self.water_at(state),
                                    sand_below: w.block([c[0], c[1] - 1, c[2]]).is_some_and(|s| {
                                        self.survival
                                            .block_tags
                                            .get("minecraft:sand")
                                            .is_some_and(|t| t.contains(self.state_name(s)))
                                    }),
                                    silverfish_host: state.is_some_and(|s| {
                                        matches!(
                                            self.state_name(s),
                                            "minecraft:stone"
                                                | "minecraft:cobblestone"
                                                | "minecraft:stone_bricks"
                                                | "minecraft:mossy_stone_bricks"
                                                | "minecraft:cracked_stone_bricks"
                                                | "minecraft:chiseled_stone_bricks"
                                                | "minecraft:deepslate"
                                        )
                                    }),
                                }
                            };
                            let surface = |c: [i32; 3]| self.surface(w.block(c));
                            let world = mb::World {
                                shape: &shape,
                                water: &water,
                                cell: Some(&cell),
                                info: Some(&info),
                                surface: Some(&surface),
                                min_y,
                            };
                            if matches!(species, Species::Bat | Species::Parrot | Species::Bee)
                                && !e.mob.on_ground
                                && e.mob.ticks.is_multiple_of(10)
                            {
                                vibrations.push((e.mob.pos, "minecraft:flap"));
                            }
                            if species == Species::Enderman && e.mob.alive() {
                                let cell = info(e.mob.pos.map(|v| v.floor() as i32));
                                let roll = rand::random();
                                e.mob.enderman_teleport |= e.mob.enderman_shuns_sun(
                                    darken < 4,
                                    cell.brightness,
                                    cell.sky,
                                    roll,
                                );
                            }
                            if e.mob.enderman_teleport {
                                e.mob.enderman_teleport = false;
                                let from = e.mob.pos;
                                let attempts = e.mob.enderman_teleport_attempts.max(1);
                                e.mob.enderman_teleport_attempts = 0;
                                let forbidden = self
                                    .survival
                                    .block_tags
                                    .get("minecraft:enderman_does_not_teleport_to");
                                let boxes = |q: [i32; 3]| self.shape_at(w.block(q), q);
                                let liquid = |q: [i32; 3]| {
                                    w.block(q).is_some_and(|s| {
                                        crate::fluids::state_fluid(&self.survival.placement, s)
                                            .is_some()
                                    })
                                };
                                let (width, height) = e.mob.size();
                                let half = width / 2.0;
                                // `teleport(x, y, z)` + `randomTeleport`: вниз до
                                // опоры, место для рамки и никакой жидкости.
                                let spot = (0..attempts).find_map(|_| {
                                    let x = from[0] + (rand::random::<f64>() - 0.5) * 64.0;
                                    let z = from[2] + (rand::random::<f64>() - 0.5) * 64.0;
                                    let y = from[1]
                                        + f64::from((rand::random::<u32>() % 64) as i32 - 32);
                                    let (bx, bz) = (x.floor() as i32, z.floor() as i32);
                                    let mut by = y.floor() as i32;
                                    w.block([bx, by, bz])?;
                                    while by > min_y && boxes([bx, by, bz]).is_empty() {
                                        by -= 1;
                                    }
                                    let floor = [bx, by, bz];
                                    let banned = liquid(floor)
                                        || w.block(floor).is_none_or(|s| {
                                            forbidden
                                                .is_some_and(|t| t.contains(self.state_name(s)))
                                        });
                                    if by <= min_y || banned {
                                        return None;
                                    }
                                    let feet = f64::from(by + 1);
                                    let lo = [x - half, feet, z - half];
                                    let hi = [x + half, feet + height, z + half];
                                    let cells = |i: usize| {
                                        lo[i].floor() as i32..=(hi[i] - 1.0e-7).floor() as i32
                                    };
                                    let free = cells(0).all(|cx| {
                                        cells(2).all(|cz| {
                                            cells(1).all(|cy| {
                                                let q = [cx, cy, cz];
                                                !liquid(q)
                                                    && boxes(q).iter().all(|b| {
                                                        (0..3).any(|i| {
                                                            let c = f64::from(q[i]);
                                                            c + b[i] >= hi[i]
                                                                || c + b[i + 3] <= lo[i]
                                                        })
                                                    })
                                            })
                                        })
                                    });
                                    free.then_some([x, feet, z])
                                });
                                if let Some(pos) = spot {
                                    e.mob.pos = pos;
                                    e.mob.vel = [0.0; 3];
                                    e.mob.on_ground = true;
                                    sounds.push((
                                        "minecraft:entity.enderman.teleport".to_owned(),
                                        from,
                                        1.0,
                                        false,
                                        crate::sounds::HOSTILE,
                                    ));
                                    vibrations.push((from, "minecraft:teleport"));
                                }
                            }
                            // `Shulker.teleportSomewhere`: 5 попыток в кубе
                            // ±8, пустая клетка и твёрдая опора с любой стороны.
                            let bitten = std::mem::take(&mut e.mob.shulker_hit);
                            // `Shulker.tick`: опоры нет — другая грань или прочь.
                            if species == Species::Shulker && e.vehicle.is_none() {
                                let at = e.mob.pos.map(|v| v.floor() as i32);
                                let stays = |face: u8| {
                                    let d = SHULKER_FACES[usize::from(face)];
                                    let support = std::array::from_fn(|i| at[i] + d[i]);
                                    w.block(support).is_none_or(|s| {
                                        self.survival.placement.sturdy(s, usize::from(face ^ 1))
                                    })
                                };
                                if !stays(e.mob.shulker_attach) {
                                    match (0..6).find(|&f| stays(f)) {
                                        Some(face) => e.mob.shulker_attach = face,
                                        None => e.mob.shulker_teleport = true,
                                    }
                                }
                            }
                            if e.mob.shulker_teleport || bitten {
                                e.mob.shulker_teleport = false;
                                let base = [
                                    e.mob.pos[0].floor() as i32,
                                    e.mob.pos[1].floor() as i32,
                                    e.mob.pos[2].floor() as i32,
                                ];
                                let off = || (rand::random::<u32>() % 17) as i32 - 8;
                                let old = e.mob.pos;
                                'find: for _ in 0..5 {
                                    let p = [base[0] + off(), base[1] + off(), base[2] + off()];
                                    if p[1] <= min_y {
                                        continue;
                                    }
                                    if !w
                                        .block(p)
                                        .is_some_and(|s| self.state_name(s).ends_with(":air"))
                                    {
                                        continue;
                                    }
                                    for (face, d) in (0u8..).zip(SHULKER_FACES) {
                                        let support = [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
                                        if w.block(support).is_some_and(|s| {
                                            self.survival.placement.sturdy(s, usize::from(face ^ 1))
                                                && self
                                                    .survival
                                                    .block_tags
                                                    .get("minecraft:shulker_does_not_teleport_to")
                                                    .is_none_or(|tag| {
                                                        !tag.contains(self.state_name(s))
                                                    })
                                        }) {
                                            e.mob.pos = [
                                                f64::from(p[0]) + 0.5,
                                                f64::from(p[1]),
                                                f64::from(p[2]) + 0.5,
                                            ];
                                            e.mob.vel = [0.0; 3];
                                            e.mob.on_ground = true;
                                            e.mob.shulker_attach = face;
                                            e.mob.shulker_peek = 0;
                                            e.mob.target = None;
                                            sounds.push((
                                                "minecraft:entity.shulker.teleport".to_owned(),
                                                old,
                                                1.0,
                                                false,
                                                crate::sounds::HOSTILE,
                                            ));
                                            vibrations.push((old, "minecraft:teleport"));
                                            if bitten {
                                                outs.push((
                                                    id,
                                                    mb::goals::Out::ShulkerSplit { at: old },
                                                ));
                                            }
                                            break 'find;
                                        }
                                    }
                                }
                            }
                            if species == Species::Enderman
                                && e.mob.alive()
                                && e.mob.target.is_none()
                            {
                                let eye = [e.mob.pos[0], e.mob.pos[1] + 2.55, e.mob.pos[2]];
                                for &(uuid, feet, yaw, pitch, pumpkin) in &lookers {
                                    if pumpkin {
                                        continue;
                                    }
                                    let from = [feet[0], feet[1] + mb::PLAYER_EYE, feet[2]];
                                    let to = [eye[0] - from[0], eye[1] - from[1], eye[2] - from[2]];
                                    let distance =
                                        (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
                                    if distance < 1e-6 || distance > 16.0 {
                                        continue;
                                    }
                                    let look =
                                        crate::arrows::aim(f64::from(yaw), f64::from(pitch), 0.0);
                                    let dot = (look[0] * to[0] + look[1] * to[1] + look[2] * to[2])
                                        / distance;
                                    if dot > 1.0 - 0.025 / distance {
                                        e.mob.target = Some(uuid);
                                        e.mob.enderman_stare = Some(uuid);
                                        break;
                                    }
                                }
                            }
                            if species == Species::Creaking {
                                let eye = [
                                    e.mob.pos[0],
                                    e.mob.pos[1] + e.mob.size().1 * 0.5,
                                    e.mob.pos[2],
                                ];
                                e.mob.creaking_observed =
                                    lookers.iter().any(|&(_, feet, yaw, pitch, _)| {
                                        let from = [feet[0], feet[1] + mb::PLAYER_EYE, feet[2]];
                                        let to =
                                            [eye[0] - from[0], eye[1] - from[1], eye[2] - from[2]];
                                        let distance =
                                            (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
                                        if distance < 1e-6 || distance > 32.0 {
                                            return false;
                                        }
                                        let look = crate::arrows::aim(
                                            f64::from(yaw),
                                            f64::from(pitch),
                                            0.0,
                                        );
                                        let dot =
                                            (look[0] * to[0] + look[1] * to[1] + look[2] * to[2])
                                                / distance;
                                        dot > 1.0 - 0.1 / distance
                                    });
                            }
                            if species == Species::Enderman && e.mob.in_water && e.mob.alive() {
                                e.mob.health = (e.mob.health - 1.0).max(0.0);
                                if e.mob.health <= 0.0 {
                                    e.mob.death_time = 1;
                                }
                            }
                            // `ElderGuardian.customServerAiStep`: раз в 1200
                            // тиков игроки в 50 блоках получают усталость III.
                            if species == Species::ElderGuardian
                                && e.mob.alive()
                                && (i64::from(e.mob.tick_count) + i64::from(id)).rem_euclid(1200)
                                    == 0
                            {
                                for p in &watchers {
                                    if mb::dist2(p.pos, e.mob.pos) <= 2500.0 {
                                        elder_curses.push(Uuid::from_u128(p.uuid));
                                    }
                                }
                            }
                            if species == Species::Enderman
                                && e.mob.alive()
                                && e.mob.ticks.is_multiple_of(20)
                            {
                                let holdable =
                                    self.survival.block_tags.get("minecraft:enderman_holdable");
                                let air = |p: [i32; 3]| {
                                    w.block(p)
                                        .is_some_and(|s| self.state_name(s).ends_with(":air"))
                                };
                                if let Some(state) = e.mob.carried_block {
                                    if rand::random::<f32>() < 0.15 {
                                        let p = [
                                            e.mob.pos[0].floor() as i32
                                                + rand::random::<i32>().rem_euclid(3)
                                                - 1,
                                            e.mob.pos[1].floor() as i32
                                                + rand::random::<i32>().rem_euclid(2),
                                            e.mob.pos[2].floor() as i32
                                                + rand::random::<i32>().rem_euclid(3)
                                                - 1,
                                        ];
                                        let floor = [p[0], p[1] - 1, p[2]];
                                        if air(p)
                                            && w.block(floor).is_some_and(|s| {
                                                self.survival.placement.sturdy(s, 1)
                                            })
                                        {
                                            e.mob.carried_block = None;
                                            enderman_blocks.push((p, state as u32));
                                        }
                                    }
                                } else {
                                    let p = [
                                        e.mob.pos[0].floor() as i32
                                            + rand::random::<i32>().rem_euclid(3)
                                            - 1,
                                        e.mob.pos[1].floor() as i32
                                            + rand::random::<i32>().rem_euclid(2),
                                        e.mob.pos[2].floor() as i32
                                            + rand::random::<i32>().rem_euclid(3)
                                            - 1,
                                    ];
                                    if let Some(state) = w.block(p)
                                        && holdable
                                            .is_some_and(|tag| tag.contains(self.state_name(state)))
                                        && air([p[0], p[1] + 1, p[2]])
                                    {
                                        e.mob.carried_block = Some(state as i32);
                                        enderman_blocks.push((p, AIR));
                                    }
                                }
                            }
                            let sight = |a: [f64; 3], b: [f64; 3]| self.clear_line(w, a, b);
                            let jump_boost = jump_boost_id.and_then(|id| {
                                e.mob
                                    .effects
                                    .iter()
                                    .find(|effect| effect.id == id)
                                    .map(|effect| effect.amplifier)
                            });
                            if species == Species::Bee {
                                if e.mob.anger_time == 0
                                    && !e.mob.has_nectar
                                    && e.mob.flower_target.is_none()
                                {
                                    e.mob.flower_target = self.bee_flower(w, &e.mob);
                                }
                                if e.mob.has_nectar
                                    && let Some((at, next)) = self.bee_grow_crop(w, &e.mob)
                                {
                                    bee_works.push(BeeWork::Grow(at, next));
                                    e.mob.crops_grown = e.mob.crops_grown.saturating_add(1);
                                }
                            }
                            if species == Species::Axolotl {
                                if e.mob.axolotl_play_dead > 0 {
                                    e.mob.target = None;
                                } else if e
                                    .mob
                                    .target
                                    .is_none_or(|t| !hunt.iter().any(|p| p.uuid == t))
                                {
                                    e.mob.target = hunt
                                        .iter()
                                        .filter(|p| mb::dist2(p.pos, e.mob.pos) <= 16.0 * 16.0)
                                        .min_by(|a, b| {
                                            mb::dist2(a.pos, e.mob.pos)
                                                .total_cmp(&mb::dist2(b.pos, e.mob.pos))
                                        })
                                        .map(|p| p.uuid);
                                }
                                // `PlayDead.start`: Регенерация I на 200 тиков.
                                if e.mob.axolotl_play_dead > 0
                                    && let Some(&regen) =
                                        self.survival.effects.get("minecraft:regeneration")
                                    && !e.mob.effects.iter().any(|x| x.id == regen)
                                {
                                    e.mob
                                        .add_effect(crate::survival::Effect::plain(regen, 0, 200));
                                }
                            }
                            let team_member = if species == Species::Shulker {
                                uuid::Uuid::from_u128(e.mob.uuid).to_string()
                            } else {
                                String::new()
                            };
                            let team = (species == Species::Shulker).then_some(mb::TeamView {
                                board: &team_board,
                                member: &team_member,
                            });
                            let mut senses = mb::Senses {
                                players: &watchers,
                                untouchable: &untouchable,
                                rand: &mut rand,
                                prey: if species == Species::Wolf {
                                    &wolf_prey[..]
                                } else if species == Species::IronGolem {
                                    &golem_prey[..]
                                } else if species == Species::SnowGolem {
                                    &snow_prey[..]
                                } else if species == Species::Axolotl {
                                    &hunt[..]
                                } else if species == Species::Zoglin {
                                    &zoglin_prey[..]
                                } else if species == Species::Wither {
                                    &wither_prey[..]
                                } else if species == Species::PiglinBrute {
                                    &brute_prey[..]
                                } else if species == Species::Ocelot {
                                    &ocelot_prey[..]
                                } else if species == Species::Fox {
                                    &fox_prey[..]
                                } else if species == Species::Goat {
                                    &goat_prey[..]
                                } else if species == Species::Panda {
                                    &panda_prey[..]
                                } else if species == Species::Frog {
                                    &frog_prey[..]
                                } else if species == Species::TraderLlama {
                                    &trader_prey[..]
                                } else if species == Species::Llama {
                                    &llama_prey[..]
                                } else if matches!(
                                    species,
                                    Species::Zombie
                                        | Species::Husk
                                        | Species::Drowned
                                        | Species::Frostbite
                                        | Species::ZombieVillager
                                ) {
                                    &zombie_prey[..]
                                } else if species == Species::Vindicator {
                                    if e.mob.vindicator_johnny {
                                        &johnny_prey[..]
                                    } else {
                                        &hostile_prey[..]
                                    }
                                } else if matches!(
                                    species,
                                    Species::Pillager
                                        | Species::Evoker
                                        | Species::Illusioner
                                        | Species::Ravager
                                        | Species::Spider
                                        | Species::CaveSpider
                                        | Species::Slime
                                        | Species::MagmaCube
                                ) {
                                    &hostile_prey[..]
                                } else if species == Species::Piglin {
                                    &piglin_prey[..]
                                } else if matches!(
                                    species,
                                    Species::Guardian | Species::ElderGuardian
                                ) {
                                    &guardian_prey[..]
                                } else if species == Species::Shulker {
                                    &shulker_prey[..]
                                } else if species == Species::HappyGhast {
                                    &ghast_prey[..]
                                } else if species == Species::Phantom {
                                    &phantom_prey[..]
                                } else if monster
                                    || matches!(species, Species::PolarBear | Species::Armadillo)
                                {
                                    &prey[..]
                                } else {
                                    &[]
                                },
                                // Уже отфильтрованные по виду: строки предметов не сравниваются.
                                tempters: &food_by_species[species as usize][..],
                                kin: if species.is_raider() {
                                    &patrollers[..]
                                } else if matches!(
                                    species,
                                    Species::Spider | Species::CaveSpider | Species::Piglin
                                ) {
                                    &kin[..]
                                } else if monster
                                    && species != Species::Hoglin
                                    && species != Species::Creeper
                                    && species != Species::Phantom
                                    && !matches!(
                                        species,
                                        Species::Skeleton
                                            | Species::Stray
                                            | Species::Bogged
                                            | Species::Parched
                                    )
                                {
                                    &[]
                                } else {
                                    // Скелетам нужен список животных: среди них
                                    // волки для `AvoidEntityGoal<Wolf>`.
                                    &kin[..]
                                },
                                items: &items,
                                trusted_hurts: &trusted_hurts,
                                sight: &sight,
                                difficulty,
                                entity_id: id,
                                bright_outside: darken < 4,
                                mob_griefing,
                                jump_boost,
                                nautilus_targets: &nautilus_targets,
                                team,
                                level: &level,
                            };
                            if species == Species::Creaking {
                                if e.mob.creaking_home.is_none()
                                    && e.mob.tick_count.is_multiple_of(20)
                                {
                                    e.mob.creaking_home = self.nearest_creaking_heart(w, e.mob.pos);
                                }
                                if let Some(home) = e.mob.creaking_home {
                                    let state = w.block(home);
                                    let heart = state.is_some_and(|s| {
                                        self.state_name(s) == "minecraft:creaking_heart"
                                    });
                                    if !heart {
                                        if e.mob.creaking_tearing == 0 {
                                            e.mob.creaking_tearing = 100;
                                            sounds.push((
                                                "minecraft:entity.creaking.death".to_owned(),
                                                e.mob.pos,
                                                1.0,
                                                false,
                                                crate::sounds::HOSTILE,
                                            ));
                                        }
                                    } else if let Some(state) = state {
                                        // `updateCreakingState`: с защитником сердце
                                        // не бывает `uprooted` — только `active`
                                        // ночью и `dormant` днём.
                                        let desired = if crate::plants::eyeblossom_open_at(
                                            self.day_time.load(Ordering::Relaxed),
                                        ) {
                                            "awake"
                                        } else {
                                            "dormant"
                                        };
                                        if self
                                            .survival
                                            .placement
                                            .prop(state, "creaking_heart_state")
                                            != Some(desired)
                                            && let Some(next) = self.survival.placement.with_prop(
                                                state,
                                                "creaking_heart_state",
                                                desired,
                                            )
                                        {
                                            enderman_blocks.push((home, next));
                                        }
                                    }
                                }
                                if e.mob.creaking_tearing > 0 {
                                    e.mob.creaking_tearing -= 1;
                                    if e.mob.creaking_tearing == 0 {
                                        e.mob.discard = true;
                                    }
                                }
                            }
                            if species == Species::Hoglin && e.mob.tick_count.is_multiple_of(10) {
                                e.mob.flee_from = self.nearest_hoglin_repellent(w, e.mob.pos);
                            }
                            // `CatRelaxOnOwnerGoal.canUse`: спящий владелец в 10
                            // блоках, его кровать/блок из `#cats_can_lie_on`,
                            // место не занято другой лежащей/отдыхающей кошкой.
                            if species == Species::Cat {
                                let had_relax = e.mob.cat_relax_target.is_some();
                                let mut relax = None;
                                if e.mob.tamed
                                    && !e.mob.sitting
                                    && let Some(owner) = e.mob.owner
                                    && let Some(&(owner_pos, head)) = sleeping_owners.get(&owner)
                                    && mb::dist2(e.mob.pos, owner_pos) <= 100.0
                                    && let Some(state) = w.block(head)
                                {
                                    let name = self.state_name(state);
                                    if self
                                        .survival
                                        .block_tags
                                        .get("minecraft:cats_can_lie_on")
                                        .is_some_and(|tag| tag.contains(name))
                                    {
                                        let goal = if name.ends_with("_bed") {
                                            self.survival.placement.partner(state).map(|off| {
                                                [
                                                    head[0] + off[0],
                                                    head[1] + off[1],
                                                    head[2] + off[2],
                                                ]
                                            })
                                        } else {
                                            Some(head)
                                        };
                                        if let Some(goal) = goal {
                                            let gx = f64::from(goal[0]) + 0.5;
                                            let gy = f64::from(goal[1]);
                                            let gz = f64::from(goal[2]) + 0.5;
                                            let occupied = lying_cats.iter().any(|(uuid, pos)| {
                                                *uuid != e.mob.uuid
                                                    && (pos[0] - gx).abs() <= 2.3
                                                    && (pos[1] - gy).abs() <= 2.0
                                                    && (pos[2] - gz).abs() <= 2.3
                                            });
                                            if !occupied {
                                                relax = Some((goal, owner_pos));
                                            }
                                        }
                                    }
                                }
                                if let Some((goal, owner_pos)) = relax {
                                    e.mob.cat_relax_target = Some(goal);
                                    e.mob.cat_relax_owner_pos = Some(owner_pos);
                                } else {
                                    e.mob.cat_relax_target = None;
                                    e.mob.cat_relax_owner_pos = None;
                                }
                                // `CatRelaxOnOwnerGoal.stop` смотрит
                                // `owner.getSleepTimer() >= 100`: держим признак
                                // последнего активного отдыха, пока цель не снята.
                                if had_relax || e.mob.cat_relax_target.is_some() {
                                    e.mob.cat_relax_owner_slept = e.mob.owner.is_some_and(|o| {
                                        sleep_timers
                                            .get(&o)
                                            .is_some_and(|&t| t >= mb::FULL_SLEEP_TICKS)
                                    });
                                } else {
                                    e.mob.cat_relax_owner_slept = false;
                                }
                            }
                            // `CatSitOnBlockGoal` и `CatLieOnBlockGoal`: поиск
                            // подходящего блока в радиусе 8 и проверка цели.
                            if species == Species::Cat && e.mob.tamed && !e.mob.sitting {
                                let air = |q: [i32; 3]| {
                                    w.block(q)
                                        .is_some_and(|s| self.state_name(s).ends_with(":air"))
                                };
                                let sit_ok = |p: [i32; 3]| -> bool {
                                    if !air([p[0], p[1] + 1, p[2]]) {
                                        return false;
                                    }
                                    let Some(state) = w.block(p) else {
                                        return false;
                                    };
                                    let name = self.state_name(state);
                                    let tag = self
                                        .survival
                                        .block_tags
                                        .get("minecraft:cats_can_sit_on")
                                        .is_some_and(|t| t.contains(name));
                                    if !tag
                                        && name != "minecraft:chest"
                                        && name != "minecraft:furnace"
                                        && !name.ends_with("_bed")
                                    {
                                        return false;
                                    }
                                    if name == "minecraft:chest" {
                                        return !viewed_chests.contains(&p);
                                    }
                                    if name == "minecraft:furnace" {
                                        return self.survival.placement.prop(state, "lit")
                                            == Some("true");
                                    }
                                    if name.ends_with("_bed") {
                                        return self.survival.placement.prop(state, "part")
                                            != Some("head");
                                    }
                                    true
                                };
                                let lie_ok = |p: [i32; 3]| -> bool {
                                    if !air([p[0], p[1] + 1, p[2]]) {
                                        return false;
                                    }
                                    let Some(state) = w.block(p) else {
                                        return false;
                                    };
                                    let name = self.state_name(state);
                                    self.survival
                                        .block_tags
                                        .get("minecraft:cats_can_lie_on")
                                        .is_some_and(|t| t.contains(name))
                                        || name.ends_with("_bed")
                                };
                                let base = [
                                    e.mob.pos[0].floor() as i32,
                                    e.mob.pos[1].floor() as i32,
                                    e.mob.pos[2].floor() as i32,
                                ];
                                if let Some(target) = e.mob.cat_sit_target
                                    && !sit_ok(target)
                                {
                                    e.mob.cat_sit_target = None;
                                    e.mob.cat_sit_next = e.mob.tick_count.saturating_add(120);
                                }
                                if let Some(target) = e.mob.cat_lie_target
                                    && !lie_ok(target)
                                {
                                    e.mob.cat_lie_target = None;
                                    e.mob.cat_lying = false;
                                    e.mob.cat_lie_next = e.mob.tick_count.saturating_add(40);
                                }
                                if e.mob.cat_relax_target.is_none() {
                                    if e.mob.cat_sit_target.is_none()
                                        && e.mob.tick_count >= e.mob.cat_sit_next
                                    {
                                        e.mob.cat_sit_target = Self::cat_find_block(base, &sit_ok);
                                        if e.mob.cat_sit_target.is_none() {
                                            e.mob.cat_sit_next =
                                                e.mob.tick_count.saturating_add(120);
                                        }
                                    }
                                    if e.mob.cat_lie_target.is_none()
                                        && !e.mob.cat_lying
                                        && e.mob.tick_count >= e.mob.cat_lie_next
                                    {
                                        e.mob.cat_lie_target = Self::cat_find_block(base, &lie_ok);
                                        if e.mob.cat_lie_target.is_none() {
                                            e.mob.cat_lie_next =
                                                e.mob.tick_count.saturating_add(40);
                                        }
                                    }
                                }
                            }
                            if species == Species::CopperGolem {
                                self.copper_golem_transport_tick(
                                    &mut e.mob,
                                    w,
                                    &world,
                                    &mut senses,
                                    &viewed_chests,
                                    &sitting_cats,
                                );
                            }
                            if species == Species::Warden && e.mob.alive() {
                                // `Warden.tick` → `VibrationSystem.Ticker` + `customServerAiStep`:
                                // таймеры, затухание злости, рык и выбор цели из
                                // `AngerManagement` (цели-селекторы у стража пусты).
                                if e.mob.warden_vibration_cooldown > 0 {
                                    e.mob.warden_vibration_cooldown -= 1;
                                }
                                if e.mob.warden_recent_projectile > 0 {
                                    e.mob.warden_recent_projectile -= 1;
                                }
                                let targetable = |u: u128| {
                                    warden_players.contains(&u) || warden_mob_targets.contains(&u)
                                };
                                let tick20 = (e.mob.tick_count.wrapping_add(1)).is_multiple_of(20);
                                if tick20 {
                                    e.mob.warden_decay_anger();
                                }
                                e.mob.warden_sort_anger(|u| warden_players.contains(&u));
                                if e.mob.warden_roar_remaining > 0 {
                                    e.mob.warden_roar_remaining -= 1;
                                    if e.mob.warden_roar_remaining == 84 - 25 {
                                        exact_sounds.push((
                                            "minecraft:entity.warden.roar".to_owned(),
                                            e.mob.pos,
                                            3.0,
                                            1.0,
                                            sound_source(species),
                                        ));
                                    }
                                    if e.mob.warden_roar_remaining == 0 {
                                        let t = e.mob.warden_roar_target.take();
                                        e.mob.pose = crate::mobs::POSE_STANDING;
                                        if let Some(t) = t
                                            && targetable(t)
                                            && e.mob.warden_anger_for(t) >= 80
                                        {
                                            e.mob.target = Some(t);
                                            e.mob.sonic_cooldown = 200;
                                        }
                                    }
                                } else {
                                    if let Some(t) = e.mob.target {
                                        if !targetable(t) {
                                            e.mob.target = None;
                                            e.mob.warden_clear_anger(t);
                                        } else if e.mob.warden_anger_for(t) < 80 {
                                            e.mob.target = None;
                                        }
                                    }
                                    if e.mob.target.is_none()
                                        && let Some((top, anger)) =
                                            e.mob.warden_top_target(targetable)
                                        && anger >= 80
                                    {
                                        // `SetRoarTarget` + `Roar.start`: 84 тика
                                        // `ROARING`, +20 злости цели, затем
                                        // `setAttackTarget` и кулдаун sonic boom 200.
                                        e.mob.warden_roar_target = Some(top);
                                        e.mob.warden_roar_remaining = 84;
                                        e.mob.pose = crate::mobs::POSE_ROARING;
                                        e.mob.warden_increase_anger(top, 20);
                                        e.mob.nav.stop();
                                    }
                                }
                                if tick20 {
                                    e.mob.warden_client_anger = e.mob.warden_active_anger() as i32;
                                }
                            }
                            if species.is_nautilus() {
                                if let Some((rider, _)) = e.rider
                                    && let Some(&(_, _, yaw, pitch, _)) =
                                        lookers.iter().find(|p| p.0 == rider.as_u128())
                                {
                                    nautilus::tick_ridden(&mut e.mob, yaw, pitch);
                                }
                                if nautilus::tick_dash(&mut e.mob) {
                                    exact_sounds.push((
                                        e.mob.sound("dash_ready"),
                                        e.mob.pos,
                                        1.0,
                                        1.0,
                                        sound_source(species),
                                    ));
                                }
                            }
                            // `Entity.baseTick` и `LivingEntity.baseTick`: огонь, удушье,
                            // воздух, неуязвимость и эффекты идут до движения.
                            let look = |m: &Mob| {
                                self.look_around(w, m.pos, m.size(), m.eye_height(), |p| {
                                    inside_ignored.get(&id).is_some_and(|c| c.contains(&p))
                                })
                            };
                            let before = match e.seen {
                                Some((at, seen, view)) if at == e.mob.pos && seen == edits => view,
                                _ => look(&e.mob),
                            };
                            e.mob.wet = Some((before.water, before.lava));
                            e.mob.deep = Some(
                                (before.water || before.lava) && {
                                    let p = e.mob.pos;
                                    let y = p[1] + e.mob.float_threshold();
                                    let r = e.mob.size().0 / 2.0 - 0.001;
                                    let span =
                                        |c: f64| (c - r).floor() as i32..=(c + r).floor() as i32;
                                    span(p[0]).any(|x| {
                                        span(p[2])
                                            .any(|z| self.wades(w, y, [x, y.floor() as i32, z]))
                                    })
                                },
                            );
                            let old = e.environment;
                            // `fireImmune` и `LivingEntity.hurtServer`: огонь не ранит
                            // с Огнестойкостью.
                            let burns = fire_damage
                                && !e.mob.species.info().fire_immune
                                && !e.mob.effects.iter().any(|x| Some(x.id) == fireproof_id);
                            let inert = species.info().fire_immune;
                            let mut air = before;
                            air.submerged &= !species.breathes_under_water()
                                && !(species == Species::HappyGhast && e.mob.is_baby());
                            // `IronGolem.decreaseAirSupply` ничего не отнимает.
                            air.hold_air |= species == Species::IronGolem;
                            let pulse = e.environment.base(air, inert);
                            if !e.mob.alive() {
                                e.environment.air = old.air;
                            }
                            // `WaterAnimal` и `Axolotl.handleAirSupply`: на суше
                            // задыхаются, в воде и мёртвыми — полный запас.
                            let axolotl = species == Species::Axolotl;
                            let rained = |m: &Mob| {
                                let cell = m.pos.map(|v| v.floor() as i32);
                                weather.rain
                                    && w.sky_light_at(cell) == Some(15)
                                    && self.raining_in_view(w, cell)
                            };
                            // `Dolphin.tick`: без воды кожа сохнет 2400 тиков.
                            let mut parched = false;
                            if species == Species::Dolphin && !e.mob.no_ai && e.mob.alive() {
                                if before.water || rained(&e.mob) {
                                    e.mob.moistness = 2400;
                                } else {
                                    e.mob.moistness -= 1;
                                    parched = e.mob.moistness <= 0;
                                }
                            }
                            let mut gasps = false;
                            // `Nautilus.baseTick` — то же, но дождь не помогает.
                            let shell = species == Species::Nautilus;
                            if (axolotl || shell) && !e.mob.no_ai || species.is_water_animal() {
                                let wet = before.water || axolotl && rained(&e.mob);
                                e.environment.air = if e.mob.alive() && !wet {
                                    old.air - 1
                                } else {
                                    species.max_air()
                                };
                                if e.environment.air <= -20 {
                                    e.environment.air = 0;
                                    gasps = true;
                                }
                            } else if e.mob.alive()
                                && (before.water
                                    && matches!(
                                        species,
                                        Species::Guardian | Species::ElderGuardian
                                    )
                                    || species == Species::Dolphin
                                        && (e.mob.no_ai || !before.submerged))
                            {
                                // `Guardian.aiStep` и `Dolphin.tick`.
                                e.environment.air = species.max_air();
                            }
                            let below = e.mob.pos[1] < f64::from(min_y - 64);
                            let astray = border.outside_damage(now, e.mob.pos[0], e.mob.pos[2]);
                            let in_wall = before.walls
                                && !matches!(species, Species::Vex | Species::EnderDragon)
                                && crate::environment::in_wall(
                                    e.mob.pos,
                                    e.mob.size().0,
                                    e.mob.eye_height(),
                                    |c| self.suffocating(w.block(c), c),
                                );
                            for (hit, amount, kind) in [
                                // `Entity.checkBelowWorld`.
                                (below, 4.0, "minecraft:out_of_world"),
                                (pulse.burn && burns, 1.0, "minecraft:on_fire"),
                                (in_wall, 1.0, "minecraft:in_wall"),
                                (astray > 0.0 && !in_wall, astray, "minecraft:outside_border"),
                                (
                                    (pulse.drown || gasps && !axolotl && !shell) && drowning_damage,
                                    2.0,
                                    "minecraft:drown",
                                ),
                                (gasps && (axolotl || shell), 2.0, "minecraft:dry_out"),
                                (parched, 1.0, "minecraft:dry_out"),
                            ]
                            .into_iter()
                            {
                                if hit
                                    && let Some(died) =
                                        mb::hurt(&mut e.mob, amount, mb::Source::of(kind), 0.0)
                                {
                                    packets.extend(self.hurt_packet(id, &mut e.mob));
                                    packets.push((
                                        id,
                                        play::mob_data(
                                            self.ids.set_entity_data,
                                            id,
                                            e.mob.synced_health(),
                                            None,
                                            None,
                                            None,
                                        ),
                                    ));
                                    sounds.push((
                                        e.mob.sound(if died { "death" } else { "hurt" }),
                                        e.mob.pos,
                                        e.mob.volume(),
                                        e.mob.is_baby(),
                                        sound_source(species),
                                    ));
                                    vibrations.push((e.mob.pos, "minecraft:entity_damage"));
                                    if died {
                                        // Высыхание — уже после `tickDeath`.
                                        e.mob.just_died += u8::from(gasps || parched);
                                        vibrations.push((e.mob.pos, "minecraft:entity_die"));
                                    }
                                }
                            }
                            e.mob.invulnerable = e.mob.invulnerable.saturating_sub(1);
                            // Зелья: регенерация лечит, яд и иссушение бьют раз в
                            // `25 >> amp` / `40 >> amp` тиков (`LivingEntity.tickEffects`).
                            let worn = e.mob.worn();
                            crate::attributes::MobAttrs::refresh(
                                &mut e.mob.attrs,
                                worn,
                                |item| self.survival.items.get(item as usize),
                                &self.survival.enchanting,
                            );
                            let dead_before_fx = !e.mob.alive();
                            let fx = e.mob.tick_effects(self.effect_kinds());
                            let effect_meta = if !no_fx_fastpath()
                                && e.mob.effects.is_empty()
                                && e.effect_meta.0.is_empty()
                            {
                                // Быстрый путь: у моба нет эффектов и кэш пуст —
                                // не создаём Vec каждый тик.
                                e.effect_meta.clone()
                            } else {
                                self.effect_particles(&e.mob.effects)
                            };
                            if effect_meta != e.effect_meta {
                                // `MobEffect.onEffectAdded`: слышно появление мороза.
                                let chilled = |look: &EffectLook| {
                                    let cold = self.particle_id("minecraft:freezing");
                                    cold.is_some() && look.0.iter().any(|p| Some(p.0) == cold)
                                };
                                if chilled(&effect_meta) && !chilled(&e.effect_meta) {
                                    exact_sounds.push((
                                        "minecraft:event.mob_effect.freezing".to_owned(),
                                        e.mob.pos,
                                        1.0,
                                        1.0,
                                        sound_source(species),
                                    ));
                                }
                                e.effect_meta = effect_meta;
                                let (list, ambient) = &e.effect_meta;
                                packets.push((
                                    id,
                                    play::entity_meta(
                                        self.ids.set_entity_data,
                                        id,
                                        &[
                                            (10, play::Meta::Particles(list.clone())),
                                            (11, play::Meta::Bool(*ambient)),
                                        ],
                                    ),
                                ));
                            }
                            if fx.heal > 0.0 && e.mob.alive() {
                                e.mob.health = (e.mob.health + fx.heal).min(e.mob.max_health());
                                packets.push((
                                    id,
                                    play::mob_data(
                                        self.ids.set_entity_data,
                                        id,
                                        e.mob.synced_health(),
                                        None,
                                        None,
                                        None,
                                    ),
                                ));
                            }
                            for (hit, amount, kind) in [
                                // `PoisonMobEffect`: не добивает, пока здоровье > 1.
                                (fx.poison && e.mob.health > 1.0, 1.0, "poison"),
                                (fx.wither, 1.0, "minecraft:wither"),
                            ]
                            .into_iter()
                            {
                                if hit
                                    && let Some(died) =
                                        mb::hurt(&mut e.mob, amount, mb::Source::of(kind), 0.0)
                                {
                                    packets.extend(self.hurt_packet(id, &mut e.mob));
                                    packets.push((
                                        id,
                                        play::mob_data(
                                            self.ids.set_entity_data,
                                            id,
                                            e.mob.synced_health(),
                                            None,
                                            None,
                                            None,
                                        ),
                                    ));
                                    sounds.push((
                                        e.mob.sound(if died { "death" } else { "hurt" }),
                                        e.mob.pos,
                                        e.mob.volume(),
                                        e.mob.is_baby(),
                                        sound_source(species),
                                    ));
                                    vibrations.push((e.mob.pos, "minecraft:entity_damage"));
                                    if died {
                                        vibrations.push((e.mob.pos, "minecraft:entity_die"));
                                    }
                                }
                            }
                            if e.mob.levitation.is_some() || e.mob.slow_falling {
                                e.fall = 0.0;
                            }
                            if (before.water || before.lava)
                                && species.pushed_by_fluid()
                                && !e.mob.swims
                            {
                                self.fluid_push(w, e.mob.pos, e.mob.size(), &mut e.mob.vel);
                            }
                            let was_grounded = e.mob.on_ground;
                            // Смерть от эффекта ваниль отсчитывает со следующего
                            // тика: `tickDeath` в этом уже прошёл.
                            let late_death = !dead_before_fx && !e.mob.alive();
                            let moving = !e.mob.no_ai && !e.mob.no_physics;
                            let old_pos = e.mob.pos;
                            let old_y = e.mob.pos[1];
                            e.mob.on_fire = e.environment.burning > 0;
                            let prev_target = e.mob.target;
                            // `baseTick` → `onChangedBlock`, потом
                            // `detectEquipmentUpdates`: оба до движения, поэтому
                            // место и опора — с прошлого тика.
                            if species == Species::SulfurCube && e.mob.alive() {
                                let mut due = e.mob.sulfur.entered_cell(old_pos)
                                    && e.mob.sulfur.frost.is_some();
                                // Загрузка и команды меняют предмет мимо `sulfur_refresh`.
                                let body = e.mob.body_armor.map(|s| s.item);
                                if body != e.mob.sulfur.worn {
                                    self.sulfur_refresh(
                                        &mut e.mob,
                                        body.map(|i| self.item_name(i)),
                                    );
                                }
                                due |= std::mem::take(&mut e.mob.sulfur.frost_due);
                                if due
                                    && e.mob.on_ground
                                    && let Some(radius) = e.mob.sulfur.frost
                                {
                                    frosts.push((id, e.mob.uuid, old_pos, radius));
                                }
                            }
                            let removed = mb::tick(&mut e.mob, &world, &mut senses);
                            if late_death {
                                e.mob.just_died = 1;
                            }
                            if species == Species::SulfurCube && e.mob.alive() && !e.mob.discard {
                                mb::sulfur::shove_players(&mut e.mob, &player_pushes);
                                mb::sulfur::touch_boxes(&mut e.mob, &touch_boxes);
                            }
                            // `Raider.updateNoActionTime`: в активном рейде с целью
                            // игрок/железный голем таймер простоя сбрасывается.
                            if species.is_raider()
                                && e.mob
                                    .raider_raid_id
                                    .and_then(|r| raid_snaps.get(&r))
                                    .is_some_and(|r| r.active)
                                && e.mob.target.is_some_and(|t| {
                                    watchers.iter().any(|p| p.uuid == t)
                                        || iron_golem_uuids.contains(&t)
                                })
                            {
                                e.mob.no_action = 0;
                            }
                            if let Some(hive) = e.mob.enter_hive.take() {
                                let data =
                                    mob_to_nbt(&e.mob, &self.survival.effects, &self.item_names);
                                if self.wants(Event::EntityEnterBlock) {
                                    bee_works.push(BeeWork::AskHive(id, hive, data));
                                } else {
                                    bee_works.push(BeeWork::Hive(hive, data));
                                    despawned.push(id);
                                }
                                continue;
                            }
                            // `Vex.setLimitedLife`: истёк срок — discard без лута.
                            // Серный куб в этот же тик кладёт `SulfurExplode`:
                            // событие надо снять до `continue`, иначе взрыва нет.
                            if e.mob.discard {
                                let pos = e.mob.pos;
                                for o in e.mob.out.drain(..) {
                                    match o {
                                        mb::goals::Out::SulfurExplode { power, fire } => {
                                            sulfur_blasts.push((pos, power, fire));
                                        }
                                        other => outs.push((id, other)),
                                    }
                                }
                                despawned.push(id);
                                continue;
                            }
                            // `FollowOwnerGoal.tryTeleportToOwner`: волк
                            // переносится к владельцу, если тот дальше 12 блоков.
                            if species == Species::Wolf
                                && let Some(owner) = e.mob.wolf_teleport_to.take()
                                && let Some(p) = watchers.iter().find(|p| p.uuid == owner).copied()
                            {
                                let air = |q: [i32; 3]| {
                                    w.block(q)
                                        .is_some_and(|s| self.state_name(s).ends_with(":air"))
                                };
                                let mut spot = None;
                                for _ in 0..10 {
                                    let x = (p.pos[0] + (rand() * 2.0 - 1.0) * 3.0).floor() as i32;
                                    let y = (p.pos[1] + (rand() * 2.0 - 1.0)).floor() as i32;
                                    let z = (p.pos[2] + (rand() * 2.0 - 1.0) * 3.0).floor() as i32;
                                    let floor = [x, y - 1, z];
                                    if air([x, y, z])
                                        && air([x, y + 1, z])
                                        && w.block(floor)
                                            .is_some_and(|s| self.survival.placement.sturdy(s, 1))
                                    {
                                        spot = Some([
                                            f64::from(x) + 0.5,
                                            f64::from(y),
                                            f64::from(z) + 0.5,
                                        ]);
                                        break;
                                    }
                                }
                                if let Some(pos) = spot {
                                    e.mob.pos = pos;
                                    e.mob.vel = [0.0; 3];
                                    e.mob.on_ground = true;
                                    e.mob.nav.stop();
                                }
                            }
                            // `Evoker`: приоритет призыва vexes (4), затем
                            // `EvokerAttackSpellGoal` (5) и `EvokerWololoSpellGoal` (6).
                            if species == Species::Evoker && e.mob.alive() {
                                e.mob.spell_cooldown = e.mob.spell_cooldown.saturating_sub(1);
                                e.mob.evoker_fang_cooldown =
                                    e.mob.evoker_fang_cooldown.saturating_sub(1);
                                e.mob.evoker_wololo_cooldown =
                                    e.mob.evoker_wololo_cooldown.saturating_sub(1);
                                if e.mob.spell_cast > 0 {
                                    e.mob.spell_cast -= 1;
                                    if e.mob.spell_cast == 0 {
                                        match e.mob.evoker_spell {
                                            1 => {
                                                let near = vex_positions
                                                    .iter()
                                                    .filter(|p| {
                                                        mb::dist2(**p, e.mob.pos) <= 16.0 * 16.0
                                                    })
                                                    .count();
                                                if near < (rand::random::<u32>() % 8 + 1) as usize {
                                                    for _ in 0..3 {
                                                        let ox = i32::try_from(
                                                            rand::random::<u32>() % 5,
                                                        )
                                                        .unwrap_or(0)
                                                            - 2;
                                                        let oz = i32::try_from(
                                                            rand::random::<u32>() % 5,
                                                        )
                                                        .unwrap_or(0)
                                                            - 2;
                                                        vex_summons.push([
                                                            e.mob.pos[0] + f64::from(ox),
                                                            e.mob.pos[1] + 1.0,
                                                            e.mob.pos[2] + f64::from(oz),
                                                        ]);
                                                    }
                                                }
                                            }
                                            2 => {
                                                if let Some(p) = e.mob.target.and_then(|t| {
                                                    watchers.iter().find(|p| p.uuid == t).copied()
                                                }) {
                                                    for (pos, warmup) in
                                                        mb::evoker_fang_layout(e.mob.pos, p.pos)
                                                    {
                                                        e.mob.out.push(
                                                            mb::goals::Out::EvokerFang {
                                                                pos,
                                                                warmup,
                                                            },
                                                        );
                                                    }
                                                }
                                            }
                                            3 => {
                                                let eye = e.mob.eye();
                                                let best = blue_sheep
                                                    .iter()
                                                    .filter(|(_, pos)| {
                                                        mb::dist2(*pos, e.mob.pos) <= 16.0 * 16.0
                                                            && sight(
                                                                eye,
                                                                [pos[0], pos[1] + 0.8, pos[2]],
                                                            )
                                                    })
                                                    .min_by(|a, b| {
                                                        mb::dist2(a.1, e.mob.pos)
                                                            .total_cmp(&mb::dist2(b.1, e.mob.pos))
                                                    })
                                                    .map(|(uuid, _)| *uuid);
                                                if let Some(target) = best {
                                                    e.mob.out.push(mb::goals::Out::EvokerWololo {
                                                        target,
                                                    });
                                                }
                                            }
                                            _ => {}
                                        }
                                        e.mob.evoker_spell = 0;
                                        sounds.push((
                                            "minecraft:entity.evoker.cast_spell".to_owned(),
                                            e.mob.eye(),
                                            1.0,
                                            false,
                                            crate::sounds::HOSTILE,
                                        ));
                                    }
                                } else if e.mob.target.is_some() && e.mob.spell_cooldown == 0 {
                                    e.mob.evoker_spell = 1;
                                    e.mob.spell_cast = 100;
                                    e.mob.spell_cooldown = 340;
                                    e.mob.nav.stop();
                                    sounds.push((
                                        "minecraft:entity.evoker.prepare_summon".to_owned(),
                                        e.mob.eye(),
                                        1.0,
                                        false,
                                        crate::sounds::HOSTILE,
                                    ));
                                } else if e.mob.target.is_some() && e.mob.evoker_fang_cooldown == 0
                                {
                                    e.mob.evoker_spell = 2;
                                    e.mob.spell_cast = 40;
                                    e.mob.evoker_fang_cooldown = 60;
                                    e.mob.nav.stop();
                                    sounds.push((
                                        "minecraft:entity.evoker.prepare_attack".to_owned(),
                                        e.mob.eye(),
                                        1.0,
                                        false,
                                        crate::sounds::HOSTILE,
                                    ));
                                } else if e.mob.target.is_none()
                                    && e.mob.evoker_wololo_cooldown == 0
                                    && mob_griefing
                                {
                                    let eye = e.mob.eye();
                                    let has_target = blue_sheep.iter().any(|(_, pos)| {
                                        mb::dist2(*pos, e.mob.pos) <= 16.0 * 16.0
                                            && sight(eye, [pos[0], pos[1] + 0.8, pos[2]])
                                    });
                                    if has_target {
                                        e.mob.evoker_spell = 3;
                                        e.mob.spell_cast = 40;
                                        e.mob.evoker_wololo_cooldown = 140;
                                        e.mob.nav.stop();
                                        sounds.push((
                                            "minecraft:entity.evoker.prepare_wololo".to_owned(),
                                            eye,
                                            1.0,
                                            false,
                                            crate::sounds::HOSTILE,
                                        ));
                                    }
                                }
                            }
                            // `Illusioner`: зеркало (4) → невидимость 1200 тиков,
                            // слепота (5) на сложной сложности; каст 20 тиков,
                            // кулдауны 340/180, приоритет зеркала выше.
                            if species == Species::Illusioner && e.mob.alive() {
                                e.mob.illusioner_mirror_cooldown =
                                    e.mob.illusioner_mirror_cooldown.saturating_sub(1);
                                e.mob.illusioner_blindness_cooldown =
                                    e.mob.illusioner_blindness_cooldown.saturating_sub(1);
                                if e.mob.spell_cast > 0 {
                                    e.mob.spell_cast -= 1;
                                    if e.mob.spell_cast == 0 {
                                        match e.mob.evoker_spell {
                                            4 => e.mob.out.push(mb::goals::Out::IllusionerMirror),
                                            5 => {
                                                if let Some(t) = e.mob.target {
                                                    e.mob.out.push(
                                                        mb::goals::Out::IllusionerBlindness {
                                                            target: t,
                                                        },
                                                    );
                                                }
                                            }
                                            _ => {}
                                        }
                                        if e.mob.evoker_spell != 0 {
                                            sounds.push((
                                                "minecraft:entity.illusioner.cast_spell".to_owned(),
                                                e.mob.eye(),
                                                1.0,
                                                false,
                                                crate::sounds::HOSTILE,
                                            ));
                                        }
                                        e.mob.evoker_spell = 0;
                                    }
                                } else if let Some(t) = e.mob.target {
                                    let invisible = self
                                        .survival
                                        .effects
                                        .get("minecraft:invisibility")
                                        .is_some_and(|id| {
                                            e.mob.effects.iter().any(|fx| fx.id == *id)
                                        });
                                    if !invisible && e.mob.illusioner_mirror_cooldown == 0 {
                                        e.mob.evoker_spell = 4;
                                        e.mob.spell_cast = 20;
                                        e.mob.illusioner_mirror_cooldown = 340;
                                        e.mob.nav.stop();
                                        sounds.push((
                                            "minecraft:entity.illusioner.prepare_mirror".to_owned(),
                                            e.mob.eye(),
                                            1.0,
                                            false,
                                            crate::sounds::HOSTILE,
                                        ));
                                    } else if difficulty == 3
                                        && e.mob.illusioner_blindness_cooldown == 0
                                        && e.mob.illusioner_blind_target != Some(t)
                                    {
                                        e.mob.evoker_spell = 5;
                                        e.mob.spell_cast = 20;
                                        e.mob.illusioner_blindness_cooldown = 180;
                                        e.mob.illusioner_blind_target = Some(t);
                                        e.mob.nav.stop();
                                        sounds.push((
                                            "minecraft:entity.illusioner.prepare_blindness"
                                                .to_owned(),
                                            e.mob.eye(),
                                            1.0,
                                            false,
                                            crate::sounds::HOSTILE,
                                        ));
                                    }
                                }
                            }
                            // `Warden.customServerAiStep` + `SonicBoom`.
                            if species == Species::Warden && e.mob.alive() {
                                // `setAttackTarget`: первый sonic boom не раньше 200 тиков.
                                if prev_target != e.mob.target && e.mob.target.is_some() {
                                    e.mob.sonic_cooldown = 200;
                                }
                                if let Some(id) = darkness_id
                                    && (e.mob.tick_count.wrapping_add(id as u32))
                                        .is_multiple_of(120)
                                {
                                    for p in &watchers {
                                        if mb::dist2(e.mob.pos, p.pos) <= 20.0 * 20.0 {
                                            darkness.push(Uuid::from_u128(p.uuid));
                                        }
                                    }
                                }
                                let target_near =
                                    |t: u128| watchers.iter().find(|p| p.uuid == t).copied();
                                if e.mob.sonic_charge > 0 {
                                    e.mob.sonic_charge -= 1;
                                    if e.mob.sonic_charge == 0 {
                                        if let Some(t) = e.mob.sonic_target.take().or(e.mob.target)
                                            && let Some(p) = target_near(t)
                                        {
                                            let source =
                                                [e.mob.pos[0], e.mob.pos[1] + 1.6, e.mob.pos[2]];
                                            let eye = p.eye();
                                            let d = [
                                                eye[0] - source[0],
                                                eye[1] - source[1],
                                                eye[2] - source[2],
                                            ];
                                            let horizontal = (d[0] * d[0] + d[2] * d[2]).sqrt();
                                            let len =
                                                (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                                            if horizontal <= 15.0
                                                && d[1].abs() <= 20.0
                                                && len > 1e-4
                                            {
                                                booms.push((
                                                    Uuid::from_u128(t),
                                                    source,
                                                    eye,
                                                    [d[0] / len, d[1] / len, d[2] / len],
                                                    e.mob.uuid,
                                                ));
                                            }
                                        }
                                        // 26 тиков остатка поведения + 40 кулдауна.
                                        e.mob.sonic_cooldown = 66;
                                    }
                                } else {
                                    e.mob.sonic_cooldown = e.mob.sonic_cooldown.saturating_sub(1);
                                    if e.mob.sonic_cooldown == 0
                                        && let Some(t) = e.mob.target
                                        && let Some(p) = target_near(t)
                                    {
                                        let dx = p.pos[0] - e.mob.pos[0];
                                        let dz = p.pos[2] - e.mob.pos[2];
                                        let dy = p.pos[1] - e.mob.pos[1];
                                        if (dx * dx + dz * dz).sqrt() <= 15.0 && dy.abs() <= 20.0 {
                                            e.mob.sonic_charge = 34;
                                            e.mob.sonic_target = Some(t);
                                            packets.push((
                                                id,
                                                inv::entity_event(self.ids.entity_event, id, 62),
                                            ));
                                            sounds.push((
                                                "minecraft:entity.warden.sonic_charge".to_owned(),
                                                e.mob.pos,
                                                3.0,
                                                false,
                                                crate::sounds::HOSTILE,
                                            ));
                                        }
                                    }
                                }
                            }
                            // `CopperGolem` полностью окислился: статую поставим
                            // после тика, без дропа и статистик смерти.
                            if e.mob.statue {
                                statues.push(id);
                                continue;
                            }
                            if removed {
                                // Крипер взорвался (`discard`): без лута и анимации смерти.
                                let blast = e.mob.out.iter().find_map(|o| match o {
                                    mb::goals::Out::Explode(p) => Some(*p),
                                    _ => None,
                                });
                                if let Some(power) = blast {
                                    blasts.push((
                                        id,
                                        e.mob.uuid,
                                        e.mob.powered,
                                        e.mob.effects.clone(),
                                        e.mob.pos,
                                        power,
                                        species.name(),
                                    ));
                                    e.mob.out.clear();
                                    continue;
                                }
                                gone.push(id);
                                continue;
                            }
                            let clipped =
                                border.clip_movement(now, old_pos, e.mob.pos, e.mob.size().0);
                            for axis in [0, 2] {
                                if clipped[axis] != e.mob.pos[axis] {
                                    e.mob.pos[axis] = clipped[axis];
                                    e.mob.vel[axis] = 0.0;
                                }
                            }
                            let descent = (old_y - e.mob.pos[1]).max(0.0);
                            // Стоящий моб видит то же, что до движения.
                            let view = if e.mob.pos == old_pos {
                                before
                            } else {
                                look(&e.mob)
                            };
                            // `applyEffectsFromBlocks`: сначала задетые блоки —
                            // паутина и рыхлый снег сбрасывают высоту, — затем
                            // высота этого шага и урон от неё.
                            let grounded_slime = e.mob.on_ground && e.mob.vel[1].abs() < 0.1;
                            let perched = view.powder_snow && mb::perched_on_snow(&e.mob, e.fall);
                            if (view.sticky || view.bubbles || grounded_slime)
                                && !perched
                                && mb::block_contact(&mut e.mob, &world)
                            {
                                e.fall = 0.0;
                            }
                            let soaked = view.water
                                || before.water
                                || descent >= 1.0
                                    && self.water_between(w, old_y, e.mob.pos, e.mob.size().0);
                            let soften = if soaked {
                                0.0
                            } else if before.lava {
                                0.5
                            } else {
                                1.0
                            };
                            e.fall = (e.fall + descent) * soften;
                            let landed_fall = if !was_grounded && e.mob.on_ground {
                                let fall = e.fall;
                                if species != Species::Phantom
                                    && rand() < crate::soil::trample_chance(fall)
                                {
                                    trampling.push((id, species, e.mob.pos));
                                }
                                e.fall = 0.0;
                                Some(fall)
                            } else {
                                if e.mob.on_ground {
                                    e.fall = 0.0;
                                }
                                None
                            };
                            e.seen =
                                (inside_ignored.is_empty()).then_some((e.mob.pos, edits, view));
                            e.trigger = view.trigger;
                            // Беда для `ConversionTracker`: глаза в воде, рыхлый снег.
                            e.mob.eye_in_water = view.submerged;
                            e.mob.was_in_powder_snow = e.mob.in_powder_snow;
                            e.mob.in_powder_snow = view.powder_snow && !perched;
                            if view.powder_snow {
                                e.mob.warm_clothes = self.warmly_dressed(&e.mob);
                            }
                            let missile = match species {
                                Species::Frostbite => "minecraft:ice_ball",
                                Species::Drowned => "minecraft:trident",
                                _ => "",
                            };
                            if !missile.is_empty() {
                                e.mob.throws = e.mob.equipment[0]
                                    .is_some_and(|s| self.item_name(s.item) == missile);
                            }
                            // Рывок дальше четырёх блоков — перенос, а не ходьба.
                            let moved: [f64; 3] =
                                std::array::from_fn(|i| e.mob.pos[i] - old_pos[i]);
                            if moving && e.mob.alive() && moved.iter().all(|d| d.abs() < 4.0) {
                                let footing = Footing {
                                    pos: e.mob.pos,
                                    moved,
                                    width: e.mob.size().0,
                                    grounded: e.mob.on_ground,
                                    crouching: false,
                                    swimming: false,
                                    in_water: view.water,
                                    in_lava: view.lava,
                                };
                                let pos = e.mob.pos;
                                let near = |range: f64| {
                                    watchers
                                        .iter()
                                        .any(|p| mb::dist2(p.pos, pos) < range * range)
                                };
                                let ridden = e.rider.is_some();
                                let stride = &mut e.stride;
                                if let Some(event) = self.mob_tread(
                                    w, &e.mob, ridden, stride, &footing, now, near, &mut steps,
                                ) {
                                    treads.push((pos, event, e.mob.uuid));
                                }
                                for (name, volume, pitch) in steps.drain(..) {
                                    exact_sounds.push((
                                        name,
                                        pos,
                                        volume,
                                        pitch,
                                        sound_source(species),
                                    ));
                                }
                            }
                            if landed_fall.is_some_and(|fall| fall > 0.0)
                                && species != Species::Warden
                                && !self.muffles(w, e.mob.pos, e.mob.size().0)
                            {
                                vibrations.push((e.mob.pos, "minecraft:hit_ground"));
                            }
                            if let Some(fall) = landed_fall {
                                mb::creeper_fall_swell(&mut e.mob, fall);
                                // `Phantom.checkFallDamage` — пустой.
                                let on = self.landing(w, e.mob.pos, e.mob.size().0);
                                let damage = if species == Species::Phantom {
                                    0.0
                                } else {
                                    mb::fall_damage_for(
                                        species,
                                        fall,
                                        mb::safe_fall_distance(e.mob.safe_fall(), jump_boost),
                                        on,
                                    )
                                };
                                if fall > 0.0 && !e.mob.silent {
                                    let big = e.mob.fall_sound(5);
                                    let llama =
                                        matches!(species, Species::Llama | Species::TraderLlama);
                                    let voice = match e.mob.step_voice(false, false) {
                                        // `AbstractHorse.causeFallDamage`: стук копыт
                                        // уже с блока высоты.
                                        mb::steps::StepVoice::Hooves => None,
                                        _ if species.is_camel() || llama => None,
                                        _ => Some([e.mob.fall_sound(1), big]),
                                    };
                                    let p = e.mob.pos;
                                    if voice.is_none() && !llama && fall > 1.0 {
                                        let baby = if e.mob.is_baby() { "baby_" } else { "" };
                                        exact_sounds.push((
                                            format!("minecraft:entity.{baby}horse.land"),
                                            p,
                                            0.4,
                                            1.0,
                                            sound_source(species),
                                        ));
                                    }
                                    let under =
                                        w.block([p[0], p[1] - 0.2, p[2]].map(|v| v.floor() as i32));
                                    let harm = damage.floor() as i32;
                                    for (name, volume, pitch) in
                                        self.step_table().fall_sounds(under, fall, harm, voice)
                                    {
                                        exact_sounds.push((
                                            name,
                                            p,
                                            volume,
                                            pitch,
                                            sound_source(species),
                                        ));
                                    }
                                }
                                let harm = if on.spike {
                                    mb::Source::of(on.damage_type())
                                } else {
                                    mb::Source::default()
                                };
                                if damage > 0.0
                                    && let Some(died) = mb::hurt(&mut e.mob, damage, harm, 0.0)
                                {
                                    packets.extend(self.hurt_packet(id, &mut e.mob));
                                    packets.push((
                                        id,
                                        play::mob_data(
                                            self.ids.set_entity_data,
                                            id,
                                            e.mob.synced_health(),
                                            None,
                                            None,
                                            None,
                                        ),
                                    ));
                                    sounds.push((
                                        e.mob.sound(if died { "death" } else { "hurt" }),
                                        e.mob.pos,
                                        e.mob.volume(),
                                        e.mob.is_baby(),
                                        sound_source(species),
                                    ));
                                    vibrations.push((e.mob.pos, "minecraft:entity_damage"));
                                    if died {
                                        vibrations.push((e.mob.pos, "minecraft:entity_die"));
                                    }
                                }
                            }
                            if monster && e.mob.alive() {
                                // Сырая яркость у глаз: монстр на свету быстрее «скучает»
                                // (`Monster.updateNoActionTime`), зомби горит на солнце.
                                let cell = e.mob.eye().map(|v| v.floor() as i32);
                                let sky = w.sky_light_at(cell).unwrap_or(0);
                                let raw = mb::raw_brightness(
                                    sky,
                                    w.block_light_at(cell).unwrap_or(0),
                                    darken,
                                );
                                if mb::brightness(raw) > 0.5 {
                                    e.mob.no_action = e.mob.no_action.saturating_add(2);
                                }
                                let sees_sky = sky == 15;
                                let wet = view.water
                                    || (weather.rain && sees_sky && self.raining_in_view(w, cell));
                                if species.burns_in_sun()
                                    && (species != Species::Phantom || e.mob.should_burn_in_day)
                                    && mb::sun_burn_tick(raw, darken, sees_sky, wet, rand())
                                {
                                    // `Mob.burnUndead`: шлем в слоте головы
                                    // защищает и теряет `nextInt(2)` прочности;
                                    // без шлема — `igniteForSeconds(8)`.
                                    let protection = |m: &Mob| {
                                        if species == Species::ZombieNautilus {
                                            (6, m.body_armor)
                                        } else {
                                            (5, m.equipment[5])
                                        }
                                    };
                                    if let (_, Some(helmet)) = protection(&e.mob) {
                                        let max = self.stack_max_damage(&helmet);
                                        if wear_sun_helmet(&mut e.mob, (rand() * 2.0) as i32, max)
                                            .is_some()
                                        {
                                            packets.push((
                                                id,
                                                play::set_equipment(
                                                    self.ids.set_equipment,
                                                    id,
                                                    &[protection(&e.mob)],
                                                ),
                                            ));
                                        }
                                    } else {
                                        e.environment.burning = e.environment.burning.max(160);
                                    }
                                }
                            }
                            // `LivingEntity.aiStep`: `isSensitiveToWater` — вода и
                            // дождь бьют на 1; `Vex.tick`: вышел срок жизни.
                            if species.sensitive_to_water() || e.mob.limited_life > 0 {
                                let cell = e.mob.eye().map(|v| v.floor() as i32);
                                let sees_sky = w.sky_light_at(cell).is_some_and(|sky| sky == 15);
                                let wet = view.water
                                    || (weather.rain && sees_sky && self.raining_in_view(w, cell));
                                let hit = if species == Species::Vex {
                                    mb::vex_starves(&mut e.mob).then_some("minecraft:starve")
                                } else {
                                    wet.then_some("minecraft:drown")
                                };
                                if e.mob.alive()
                                    && let Some(kind) = hit
                                    && let Some(died) =
                                        mb::hurt(&mut e.mob, 1.0, mb::Source::of(kind), 0.0)
                                {
                                    packets.extend(self.hurt_packet(id, &mut e.mob));
                                    packets.push((
                                        id,
                                        play::mob_data(
                                            self.ids.set_entity_data,
                                            id,
                                            e.mob.synced_health(),
                                            None,
                                            None,
                                            None,
                                        ),
                                    ));
                                    sounds.push((
                                        e.mob.sound(if died { "death" } else { "hurt" }),
                                        e.mob.pos,
                                        e.mob.volume(),
                                        e.mob.is_baby(),
                                        sound_source(species),
                                    ));
                                    vibrations.push((e.mob.pos, "minecraft:entity_damage"));
                                    if died {
                                        vibrations.push((e.mob.pos, "minecraft:entity_die"));
                                    }
                                }
                            }
                            // `SnowGolem.aiStep`: тает в горячих биомах,
                            // оставляя снежный след из 4 позиций (`mobGriefing`).
                            if e.mob.species == Species::SnowGolem && e.mob.alive() {
                                let feet = e.mob.pos.map(|v| v.floor() as i32);
                                let biome_weather = w
                                    .biome_at(feet)
                                    .and_then(|b| self.survival.weather_biomes.get(b as usize))
                                    .copied()
                                    .unwrap_or_default();
                                if mb::snow_golem_melts(biome_weather.temperature, false)
                                    && let Some(died) =
                                        mb::hurt(&mut e.mob, 1.0, mb::Source::of("melting"), 0.0)
                                {
                                    packets.extend(self.hurt_packet(id, &mut e.mob));
                                    packets.push((
                                        id,
                                        play::mob_data(
                                            self.ids.set_entity_data,
                                            id,
                                            e.mob.synced_health(),
                                            None,
                                            None,
                                            None,
                                        ),
                                    ));
                                    sounds.push((
                                        e.mob.sound(if died { "death" } else { "hurt" }),
                                        e.mob.pos,
                                        e.mob.volume(),
                                        e.mob.is_baby(),
                                        sound_source(species),
                                    ));
                                    vibrations.push((e.mob.pos, "minecraft:entity_damage"));
                                    if died {
                                        vibrations.push((e.mob.pos, "minecraft:entity_die"));
                                    }
                                }
                            }
                            if e.mob.species == Species::SnowGolem
                                && e.mob.alive()
                                && mob_griefing
                                && let Some(&snow) =
                                    self.survival.block_defaults.get("minecraft:snow")
                            {
                                for p in mb::snow_golem_trail_positions(e.mob.pos) {
                                    let Some(top) = w.block(p) else {
                                        continue;
                                    };
                                    if !self.state_name(top).ends_with(":air") {
                                        continue;
                                    }
                                    let Some(below) = w.block([p[0], p[1] - 1, p[2]]) else {
                                        continue;
                                    };
                                    if !self.snow_survives_on(below) {
                                        continue;
                                    }
                                    enderman_blocks.push((p, snow));
                                    vibrations.push((
                                        [
                                            f64::from(p[0]) + 0.5,
                                            f64::from(p[1]),
                                            f64::from(p[2]) + 0.5,
                                        ],
                                        "minecraft:block_place",
                                    ));
                                }
                            }
                            // `Witch.aiStep` + `RangedAttackGoal`: питьё защитных зелий
                            // и броски splash-зелий раз в 60 тиков.
                            if species == Species::Witch && e.mob.alive() && !e.mob.no_ai {
                                if e.mob.witch_drink_time > 0 {
                                    e.mob.witch_drink_time -= 1;
                                    if e.mob.witch_drink_time == 0 {
                                        match e.mob.witch_drink_kind {
                                            1 => {
                                                e.mob.health =
                                                    (e.mob.health + 4.0).min(e.mob.max_health());
                                                packets.push((
                                                    id,
                                                    play::mob_data(
                                                        self.ids.set_entity_data,
                                                        id,
                                                        e.mob.synced_health(),
                                                        None,
                                                        None,
                                                        None,
                                                    ),
                                                ));
                                            }
                                            2 => {
                                                if let Some(&effect) = self
                                                    .survival
                                                    .effects
                                                    .get("minecraft:fire_resistance")
                                                {
                                                    e.mob.add_effect(
                                                        crate::survival::Effect::plain(
                                                            effect, 0, 3600,
                                                        ),
                                                    );
                                                }
                                            }
                                            3 => {
                                                if let Some(&effect) =
                                                    self.survival.effects.get("minecraft:speed")
                                                {
                                                    e.mob.add_effect(
                                                        crate::survival::Effect::plain(
                                                            effect, 0, 3600,
                                                        ),
                                                    );
                                                }
                                            }
                                            4 => {
                                                if let Some(&effect) = self
                                                    .survival
                                                    .effects
                                                    .get("minecraft:water_breathing")
                                                {
                                                    e.mob.add_effect(
                                                        crate::survival::Effect::plain(
                                                            effect, 0, 3600,
                                                        ),
                                                    );
                                                }
                                            }
                                            _ => {}
                                        }
                                        e.mob.witch_drink_kind = 0;
                                    }
                                } else {
                                    let target_prey = e.mob.target.and_then(|t| {
                                        watchers.iter().find(|p| p.uuid == t).copied()
                                    });
                                    let target_dist2 = target_prey
                                        .map_or(f64::INFINITY, |p| mb::dist2(p.pos, e.mob.pos));
                                    let has_effect = |m: &mb::Mob, name: &str| {
                                        self.survival
                                            .effects
                                            .get(name)
                                            .is_some_and(|id| m.effects.iter().any(|x| x.id == *id))
                                    };
                                    let mut kind = 0u8;
                                    if rand() < 0.15
                                        && view.submerged
                                        && !has_effect(&e.mob, "minecraft:water_breathing")
                                    {
                                        kind = 4;
                                    } else if rand() < 0.15
                                        && (e.mob.on_fire || e.environment.burning > 0)
                                        && !has_effect(&e.mob, "minecraft:fire_resistance")
                                    {
                                        kind = 2;
                                    } else if rand() < 0.05 && e.mob.health < e.mob.max_health() {
                                        kind = 1;
                                    } else if rand() < 0.5
                                        && target_prey.is_some()
                                        && !has_effect(&e.mob, "minecraft:speed")
                                        && target_dist2 > 121.0
                                    {
                                        kind = 3;
                                    }
                                    if kind != 0 {
                                        e.mob.witch_drink_time = 32;
                                        e.mob.witch_drink_kind = kind;
                                        sounds.push((
                                            "minecraft:entity.witch.drink".to_owned(),
                                            e.mob.pos,
                                            1.0,
                                            false,
                                            crate::sounds::HOSTILE,
                                        ));
                                        vibrations.push((e.mob.pos, "minecraft:drink"));
                                    } else if let Some((target, p)) = e.mob.target.zip(target_prey)
                                    {
                                        let target_eye =
                                            [p.pos[0], p.pos[1] + mb::PLAYER_EYE, p.pos[2]];
                                        let eye = e.mob.eye();
                                        let see = self.clear_line(w, eye, target_eye);
                                        let dx = p.pos[0] - e.mob.pos[0];
                                        let dz = p.pos[2] - e.mob.pos[2];
                                        let dist = (dx * dx + dz * dz).sqrt();
                                        e.mob.witch_attack_time -= 1;
                                        if e.mob.witch_attack_time == 0 {
                                            if see {
                                                let (health, effects) = match player_status
                                                    .iter()
                                                    .find(|(id, _, _)| *id == target)
                                                {
                                                    Some((_, h, e)) => (*h, e.as_slice()),
                                                    None => (20.0, &[][..]),
                                                };
                                                let target_has = |name: &str| {
                                                    self.survival.effects.get(name).is_some_and(
                                                        |id| effects.iter().any(|e| e.id == *id),
                                                    )
                                                };
                                                let potion = mb::witch_attack_potion(
                                                    dist,
                                                    health,
                                                    target_has("minecraft:poison"),
                                                    target_has("minecraft:slowness"),
                                                    target_has("minecraft:weakness"),
                                                    rand(),
                                                );
                                                e.mob.out.push(mb::goals::Out::WitchThrow {
                                                    target,
                                                    potion,
                                                });
                                                e.mob.witch_attack_time = 60;
                                            }
                                        } else if e.mob.witch_attack_time < 0 {
                                            let f = (dist / 10.0).clamp(0.1, 1.0);
                                            e.mob.witch_attack_time = (f * 60.0) as i32;
                                        }
                                    } else {
                                        e.mob.witch_attack_time = -1;
                                    }
                                }
                            }
                            // Мороз и ожоги: после движения.
                            if view.trigger
                                && e.mob.alive()
                                && let Some(wither) = wither_id
                                && !matches!(species, Species::Wither | Species::WitherSkeleton)
                                && self.in_wither_rose(w, e.mob.pos, e.mob.size())
                            {
                                // `WitherRoseBlock.entityInside`: иссушение на 2 секунды.
                                e.mob
                                    .add_effect(crate::survival::Effect::plain(wither, 0, 40));
                            }
                            if view.underfoot
                                && e.mob.on_ground
                                && e.mob.alive()
                                && !matches!(species, Species::Stray | Species::Frostbite)
                            {
                                let p = e.mob.pos;
                                cracks.push([p[0], p[1] - 0.2, p[2]].map(|v| v.floor() as i32));
                            }
                            let mut touch = view;
                            touch.powder_snow = e.mob.in_powder_snow;
                            touch.magma &= e.mob.on_ground;
                            if e.environment.burning > 0 && weather.rain {
                                let cell = e.mob.eye().map(|v| v.floor() as i32);
                                touch.rain = w.sky_light_at(cell) == Some(15)
                                    && self.raining_in_view(w, cell);
                            }
                            touch.freezing = !e.mob.effects.is_empty()
                                && self
                                    .effect_kinds()
                                    .freezing
                                    .is_some_and(|id| mb::effect_amplifier(&e.mob, id).is_some());
                            let warm = (e.mob.in_powder_snow || touch.freezing)
                                && (species.never_freezes() || self.warmly_dressed(&e.mob));
                            // Мёртвых блоки уже не трогают (`isAffectedByBlocks`).
                            let pulse = if e.mob.alive() {
                                e.environment.contact(
                                    touch,
                                    u64::from(e.mob.tick_count),
                                    warm,
                                    inert,
                                )
                            } else {
                                Default::default()
                            };
                            let moved = [0, 2]
                                .iter()
                                .any(|&i| (e.mob.pos[i] - old_pos[i]).abs() >= f64::from(0.003f32))
                                && !matches!(species, Species::Fox | Species::Bee);
                            let frost = if species.hates_frost() { 5.0 } else { 1.0 };
                            let frost = pulse.freeze * frost;
                            for (hit, amount, kind) in [
                                (pulse.magma && burns, 1.0, "minecraft:hot_floor"),
                                (pulse.cactus, 1.0, "minecraft:cactus"),
                                (pulse.berries && moved, 1.0, "minecraft:sweet_berry_bush"),
                                (
                                    pulse.campfire > 0.0 && burns,
                                    pulse.campfire,
                                    "minecraft:campfire",
                                ),
                                (pulse.fire > 0.0 && burns, pulse.fire, "minecraft:in_fire"),
                                (pulse.lava && burns, 4.0, "minecraft:lava"),
                                (frost > 0.0 && freeze_damage, frost, "minecraft:freeze"),
                            ]
                            .into_iter()
                            {
                                if hit
                                    && let Some(died) =
                                        mb::hurt(&mut e.mob, amount, mb::Source::of(kind), 0.0)
                                {
                                    packets.extend(self.hurt_packet(id, &mut e.mob));
                                    packets.push((
                                        id,
                                        play::mob_data(
                                            self.ids.set_entity_data,
                                            id,
                                            e.mob.synced_health(),
                                            None,
                                            None,
                                            None,
                                        ),
                                    ));
                                    sounds.push((
                                        e.mob.sound(if died { "death" } else { "hurt" }),
                                        e.mob.pos,
                                        e.mob.volume(),
                                        e.mob.is_baby(),
                                        sound_source(species),
                                    ));
                                    vibrations.push((e.mob.pos, "minecraft:entity_damage"));
                                    if died {
                                        vibrations.push((e.mob.pos, "minecraft:entity_die"));
                                    }
                                }
                            }
                            // `Allay.aiStep`: +1 здоровья раз в 10 тиков, уже после
                            // урона среды (`baseTick`).
                            if species == Species::Allay
                                && e.mob.tick_count.is_multiple_of(10)
                                && e.mob.alive()
                            {
                                e.mob.health = (e.mob.health + 1.0).min(e.mob.max_health());
                            }
                            let swims = e.mob.swims;
                            let posed = std::mem::replace(&mut e.swims, swims) != swims;
                            if posed
                                || old.burning == 0 && e.environment.burning > 0
                                || old.burning > 0 && e.environment.burning == 0
                            {
                                packets.push((
                                    id,
                                    inv::set_entity_flags(
                                        self.ids.set_entity_data,
                                        id,
                                        u8::from(e.environment.burning > 0) | e.shared_bits(),
                                    ),
                                ));
                            }
                            if old.air != e.environment.air {
                                packets.push((
                                    id,
                                    inv::set_entity_air(
                                        self.ids.set_entity_data,
                                        id,
                                        e.environment.air,
                                    ),
                                ));
                            }
                            if old.frozen != e.environment.frozen {
                                packets.push((
                                    id,
                                    inv::set_entity_frozen(
                                        self.ids.set_entity_data,
                                        id,
                                        e.environment.frozen as i32,
                                    ),
                                ));
                            }
                            if let Some(target) = e.mob.strike.take() {
                                let damage = if species == Species::IronGolem {
                                    mb::iron_golem_attack_damage(
                                        e.mob.attack_damage(),
                                        rand::random(),
                                    )
                                } else {
                                    e.mob.attack_damage()
                                };
                                strikes.push((
                                    species,
                                    e.mob.uuid,
                                    Uuid::from_u128(target),
                                    e.mob.pos,
                                    damage,
                                ));
                                if species == Species::IronGolem {
                                    packets.push((
                                        id,
                                        inv::entity_event(self.ids.entity_event, id, 4),
                                    ));
                                    sounds.push((
                                        "minecraft:entity.iron_golem.attack".to_owned(),
                                        e.mob.pos,
                                        1.0,
                                        false,
                                        crate::sounds::HOSTILE,
                                    ));
                                }
                                // `Ravager.doHurtTarget`: `attackTick = 10`,
                                // событие 4 и звук удара.
                                if species == Species::Ravager {
                                    e.mob.ravager_attack_tick = 10;
                                    packets.push((
                                        id,
                                        inv::entity_event(self.ids.entity_event, id, 4),
                                    ));
                                    sounds.push((
                                        "minecraft:entity.ravager.attack".to_owned(),
                                        e.mob.pos,
                                        1.0,
                                        false,
                                        crate::sounds::HOSTILE,
                                    ));
                                }
                            }
                            // `Slime.playerTouch` вызывается для каждого игрока,
                            // чья раздутая рамка пересекла слизня.
                            for target in std::mem::take(&mut e.mob.touch_strikes) {
                                strikes.push((
                                    species,
                                    e.mob.uuid,
                                    Uuid::from_u128(target),
                                    e.mob.pos,
                                    e.mob.attack_damage(),
                                ));
                            }
                            if !e.mob.out.is_empty() {
                                outs.extend(e.mob.out.drain(..).map(|o| (id, o)));
                            }
                            let current_effects: Vec<(i32, u8, u8)> = e
                                .mob
                                .effects
                                .iter()
                                .map(|fx| (fx.id, fx.amplifier, fx.flags()))
                                .collect();
                            if current_effects != e.sent_effects {
                                for fx in &e.mob.effects {
                                    let key = (fx.id, fx.amplifier, fx.flags());
                                    if !e.sent_effects.contains(&key) {
                                        packets.push((
                                            id,
                                            chunkwake_protocol::inventory::update_mob_effect(
                                                self.ids.update_mob_effect,
                                                id,
                                                fx.id,
                                                i32::from(fx.amplifier),
                                                fx.duration,
                                                fx.flags(),
                                            ),
                                        ));
                                    }
                                }
                                for &(old_id, _, _) in &e.sent_effects {
                                    if !e.mob.effects.iter().any(|fx| fx.id == old_id) {
                                        packets.push((
                                            id,
                                            chunkwake_protocol::inventory::remove_mob_effect(
                                                self.ids.remove_mob_effect,
                                                id,
                                                old_id,
                                            ),
                                        ));
                                    }
                                }
                                e.sent_effects = current_effects;
                            }
                            let meta = MobMeta::of(&e.mob);
                            if meta != e.meta {
                                let fields = meta.fields(species, Some(e.meta));
                                e.meta = meta;
                                if !fields.is_empty() {
                                    packets.push((
                                        id,
                                        play::entity_meta(self.ids.set_entity_data, id, &fields),
                                    ));
                                }
                            }
                            if let Some(own) = &mut e.mob.mannequin
                                && !own.changed.is_empty()
                            {
                                let fields = std::mem::take(&mut own.changed);
                                packets.push((
                                    id,
                                    play::entity_meta(self.ids.set_entity_data, id, &fields),
                                ));
                            }
                            let aggressive = e.mob.aggressive;
                            if aggressive != e.aggressive {
                                e.aggressive = aggressive;
                                packets.push((
                                    id,
                                    play::mob_flags(
                                        self.ids.set_entity_data,
                                        id,
                                        super::meta::mob_flags(&e.mob, aggressive),
                                    ),
                                ));
                            }
                            // `Mob.checkDespawn`: монстры вдали от игроков и в мирной сложности.
                            let nearest = watchers
                                .iter()
                                .map(|p| mb::dist2(p.pos, e.mob.pos))
                                .min_by(f64::total_cmp);
                            let ctx = mb::DespawnCtx {
                                passenger: e.vehicle.is_some(),
                                in_raid: e.mob.raider_raid_id.is_some(),
                            };
                            if e.mob.alive()
                                && mb::check_despawn(&mut e.mob, ctx, nearest, peaceful, rand())
                            {
                                despawned.push(id);
                                continue;
                            }
                            // `Mob.baseTick`: `random.nextInt(1000) < ambientSoundTime++`.
                            let ambient_event = if e.mob.alive() && species.info().ambient {
                                let roll = rand::random::<i32>().rem_euclid(1000);
                                let old = e.mob.ambient;
                                if roll < old {
                                    e.mob.ambient = -e.mob.ambient_interval();
                                    let m = &e.mob;
                                    let ambient = if species == Species::Parrot {
                                        mb::parrot_ambient_sound(
                                            peaceful,
                                            rand::random::<u32>(),
                                            rand::random::<u32>(),
                                        )
                                        .map(str::to_owned)
                                    } else if species == Species::Turtle {
                                        (!m.in_water && m.on_ground && !m.is_baby())
                                            .then(|| m.sound("ambient"))
                                    } else if species == Species::Warden
                                        && m.pose == crate::mobs::POSE_ROARING
                                    {
                                        // `Warden.getAmbientSound` в рыке — null.
                                        None
                                    } else {
                                        Some(m.sound("ambient"))
                                    };
                                    ambient.map(|ambient| {
                                        (
                                            ambient,
                                            m.pos,
                                            species.volume(),
                                            m.is_baby(),
                                            sound_source(species),
                                        )
                                    })
                                } else {
                                    e.mob.ambient = old.saturating_add(1);
                                    None
                                }
                            } else {
                                None
                            };
                            if let Some(event) = ambient_event {
                                sounds.push(event);
                            }
                            let m = &e.mob;
                            // `Cat.mobTick`: неприрученная кошка выпрашивает еду
                            // каждые 100 тиков, пока работает `CatTemptGoal`.
                            if mb::cat_begs_for_food(
                                species,
                                m.tamed,
                                m.tick_count,
                                m.goals.running(|g| {
                                    matches!(g, crate::mobs::goals::Goal::Tempt { .. })
                                }),
                            ) {
                                exact_sounds.push((
                                    m.sound("beg_for_food"),
                                    m.pos,
                                    1.0,
                                    1.0,
                                    sound_source(species),
                                ));
                            }
                            // `Cat.handleLieDown`: лежащая/отдыхающая кошка
                            // урчит раз в 5 тиков с громкостью 0.6 ± 0.4.
                            if species == Species::Cat
                                && (m.cat_lying || m.cat_relaxed)
                                && m.tick_count.is_multiple_of(5)
                            {
                                let diff = rand::random::<f32>() - rand::random::<f32>();
                                exact_sounds.push((
                                    m.sound("purr"),
                                    m.pos,
                                    0.6 + 0.4 * diff,
                                    1.0,
                                    sound_source(species),
                                ));
                            }
                            // `Parrot.aiStep` → `imitateNearby`: раз в 400 тиков с
                            // шансом 1/2 повторяет звук случайного моба в 20 блоках.
                            if species == Species::Parrot
                                && m.alive()
                                && mb::parrot_imitation_roll(
                                    rand::random::<u32>(),
                                    rand::random::<u32>(),
                                )
                            {
                                let candidates: Vec<_> = parrot_targets
                                    .iter()
                                    .filter(|(pos, size, _)| {
                                        mb::parrot_target_in_range(m.pos, m.size(), *pos, *size)
                                    })
                                    .collect();
                                if !candidates.is_empty() {
                                    let pick = candidates
                                        [(rand::random::<u32>() as usize) % candidates.len()];
                                    exact_sounds.push((
                                        pick.2.to_owned(),
                                        m.pos,
                                        0.7,
                                        mb::parrot_imitation_pitch(
                                            rand::random::<f32>(),
                                            rand::random::<f32>(),
                                        ),
                                        sound_source(species),
                                    ));
                                }
                            }
                            let q = play::quantize(m.pos);
                            let rot = (m.yaw, m.pitch, m.head_yaw);
                            // Место седока клиент считает сам (`ServerEntity`),
                            // а после высадки ему нужна точная точка.
                            let seated = e.vehicle.is_some();
                            if seated {
                                e.sent = q;
                                e.moves = SYNC_TICKS - 1;
                            }
                            // Стоячий моб молчит, поэтому землю под ним клиент
                            // узнаёт отдельной точной позицией.
                            let landed = m.on_ground != e.sent_ground;
                            if landed && !seated {
                                e.sent_ground = m.on_ground;
                                e.moves = SYNC_TICKS - 1;
                            }
                            let moved = q != e.sent || landed && !seated;
                            let turned = (rot.0 - e.sent_rot.0).abs() > 1.0
                                || (rot.1 - e.sent_rot.1).abs() > 1.0;
                            if seated && turned {
                                let [yaw, pitch] = [m.yaw, m.pitch];
                                packets.push((
                                    id,
                                    play::move_entity_rot(
                                        self.ids.move_entity_rot,
                                        id,
                                        yaw,
                                        pitch,
                                        false,
                                    ),
                                ));
                                (e.sent_rot.0, e.sent_rot.1) = (yaw, pitch);
                            } else if moved || turned {
                                e.moves += 1;
                                let packet = match play::delta(e.sent, q)
                                    .filter(|_| !e.moves.is_multiple_of(SYNC_TICKS))
                                {
                                    Some(d) => play::move_entity_pos_rot(
                                        self.ids.move_entity_pos_rot,
                                        id,
                                        d,
                                        m.yaw,
                                        m.pitch,
                                        m.on_ground,
                                    ),
                                    None => play::entity_position_sync_head(
                                        self.ids.entity_position_sync,
                                        id,
                                        m.pos,
                                        (m.yaw, m.pitch, m.head_yaw),
                                        m.on_ground,
                                    ),
                                };
                                packets.push((id, packet));
                                e.sent = q;
                                (e.sent_rot.0, e.sent_rot.1) = (rot.0, rot.1);
                            }
                            if (rot.2 - e.sent_rot.2).abs() > 1.0 {
                                packets.push((
                                    id,
                                    play::rotate_head(self.ids.rotate_head, id, m.head_yaw),
                                ));
                                e.sent_rot.2 = rot.2;
                            }
                        }
                        (
                            strikes,
                            outs,
                            blasts,
                            despawned,
                            packets,
                            gone,
                            statues,
                            sounds,
                            bucks,
                            darkness,
                            booms,
                            vex_summons,
                            trampling,
                            vibrations,
                            gift_poppies,
                            enderman_blocks,
                            elder_curses,
                            exact_sounds,
                            sulfur_blasts,
                            bee_works,
                            cracks,
                            treads,
                            frosts,
                        )
                    })
                };
                // Регион владеет сущностями (как в Folia), но размер
                // адаптивный: par::regions дробит его, если регионов
                // меньше, чем потоков пула.
                let chunk = |(_, e): &(i32, &mut MobEntry)| {
                    let p = e.mob.pos;
                    ((p[0].floor() as i32) >> 4, (p[2].floor() as i32) >> 4)
                };
                // A/B: `CHUNKWAKE_TICK_REGIONS=1` — 8x8-регионы, по умолчанию
                // куски по 64 сущности: синтетический A/B (200 NoAI-свиней,
                // без плагинов) стабильно дал куски не медленнее регионов,
                // поэтому регионный тик остаётся opt-in.
                let parts = if crate::par::regions_enabled() {
                    crate::par::regions(&mut entries, chunk, run)
                } else {
                    crate::par::chunks(&mut entries, 64, run)
                };
                for part in parts {
                    strikes.extend(part.0);
                    outs.extend(part.1);
                    blasts.extend(part.2);
                    despawned.extend(part.3);
                    packets.extend(part.4);
                    gone.extend(part.5);
                    statues.extend(part.6);
                    sounds.extend(part.7);
                    bucks.extend(part.8);
                    darkness.extend(part.9);
                    booms.extend(part.10);
                    vex_summons.extend(part.11);
                    trampling.extend(part.12);
                    vibrations.extend(part.13);
                    gift_poppies.extend(part.14);
                    enderman_blocks.extend(part.15);
                    elder_curses.extend(part.16);
                    exact_sounds.extend(part.17);
                    sulfur_blasts.extend(part.18);
                    bee_works.extend(part.19);
                    cracks.extend(part.20);
                    treads.extend(part.21);
                    frosts.extend(part.22);
                }
            });
            drop_reins(&mut mobs, &reins);
            // `TransportItemsBetweenContainers`: отложенные операции големов
            // применяются после снятия читающего снимка мира.
            let mut transport_ops = Vec::new();
            for e in mobs.values_mut() {
                transport_ops.append(&mut e.mob.transport_ops);
            }
            for (id, old) in targets_before {
                if let Some(e) = mobs.get(&id)
                    && e.mob.target != old
                    && e.mob.alive()
                {
                    target_changes.push((id, e.mob.species, old, e.mob.target));
                }
            }
            drop(mobs);
            self.apply_copper_transport_ops(transport_ops);
        }
        if let Some(watch) = watch {
            resync = self.check_mobs(watch, &mut outs, &mut vex_summons, &mut enderman_blocks);
            packets.retain(|(id, _)| !resync.contains(id));
        }
        // `Mob.aiStep` + `Fox.pickUpItem`: лиса подбирает предмет, с которым
        // пересекается её хитбокс (+1 по XZ), и меняет несъедобный предмет
        // в пасти на еду. Остаток стопки остаётся в мире.
        let mut fox_taken = Vec::new();
        let mut fox_equipment = Vec::new();
        let mut fox_spits = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let mut dropped = self.sim().dropped.lock().unwrap();
            let reach = |m: &Mob, pos: [f64; 3]| {
                let (w, h) = m.size();
                (pos[0] - m.pos[0]).abs() <= w / 2.0 + 1.0 + 0.125
                    && (pos[2] - m.pos[2]).abs() <= w / 2.0 + 1.0 + 0.125
                    && pos[1] >= m.pos[1] - 0.25
                    && pos[1] <= m.pos[1] + h + 0.25
            };
            let food = |s: Stack| {
                self.survival
                    .items
                    .get(s.item as usize)
                    .is_some_and(|i| i.food.is_some())
            };
            for (&id, e) in mobs.iter_mut() {
                if e.mob.species != Species::Fox || !e.mob.alive() {
                    continue;
                }
                // `Fox.aiStep`: жуёт/съедает еду из пасти до подбора.
                let food_in_mouth = e.mob.equipment[0].is_some_and(food);
                match e.mob.fox_eat_tick(food_in_mouth, rand::random::<f64>()) {
                    mb::FoxEat::Finish => {
                        e.mob.equipment[0] = None;
                        fox_equipment.push((id, None));
                        sounds.push((
                            "minecraft:entity.generic.eat".to_owned(),
                            e.mob.pos,
                            1.0,
                            false,
                            crate::sounds::NEUTRAL,
                        ));
                        vibrations.push((e.mob.pos, "minecraft:eat"));
                    }
                    mb::FoxEat::Sound => {
                        sounds.push((
                            "minecraft:entity.fox.eat".to_owned(),
                            e.mob.pos,
                            1.0,
                            false,
                            crate::sounds::NEUTRAL,
                        ));
                        packets.push((id, inv::entity_event(self.ids.entity_event, id, 45)));
                    }
                    mb::FoxEat::None => {}
                }
                let Some((item_id, stack)) = dropped
                    .iter()
                    .filter(|(_, d)| d.free_for_mobs() && reach(&e.mob, d.pos))
                    .min_by(|a, b| {
                        mb::dist2(a.1.pos, e.mob.pos).total_cmp(&mb::dist2(b.1.pos, e.mob.pos))
                    })
                    .map(|(&item_id, d)| (item_id, d.stack))
                else {
                    continue;
                };
                let can_hold = e.mob.equipment[0].is_none()
                    || (food(stack) && e.mob.equipment[0].is_none_or(|held| !food(held)));
                if !can_hold {
                    continue;
                }
                if let Some(d) = dropped.get_mut(&item_id) {
                    if d.stack.count > 1 {
                        d.stack.count -= 1;
                    } else {
                        fox_taken.push(item_id);
                    }
                }
                let one = Stack::new(stack.item, 1);
                if let Some(old) = e.mob.equipment[0].replace(one) {
                    fox_spits.push((e.mob.pos, e.mob.yaw, old));
                }
                e.mob.fox_ticks_since_eaten = 0;
                fox_equipment.push((id, Some(one)));
            }
            for id in &fox_taken {
                dropped.remove(id);
            }
        }
        for (id, stack) in fox_equipment {
            packets.push((
                id,
                play::set_equipment(self.ids.set_equipment, id, &[(0, stack)]),
            ));
        }
        for (pos, yaw, stack) in fox_spits {
            let a = f64::from(yaw).to_radians();
            self.drop_item(
                [pos[0] - a.sin(), pos[1] + 1.0, pos[2] + a.cos()],
                [-a.sin() * 0.1, 0.1, a.cos() * 0.1],
                stack,
                items::THROW_DELAY,
            );
            sounds.push((
                "minecraft:entity.fox.spit".to_owned(),
                pos,
                1.0,
                false,
                crate::sounds::NEUTRAL,
            ));
        }
        if !fox_taken.is_empty() {
            self.hub.send(
                None,
                play::remove_entities(self.ids.remove_entities, &fox_taken),
            );
            self.hub.remove_tracked(&fox_taken);
            self.mark_drops_dirty();
        }
        if !target_changes.is_empty() {
            self.target_events(target_changes);
        }
        self.nautilus_breath(&nautilus_riders, now);
        self.tick_saddles(&ridden, &happy);
        // `RunAroundLikeCrazyGoal`: сброс всадника, `Temper` уже вырос в тике
        // моба; игрок получает телепорт на безопасную точку, как при высадке.
        for (rider, pos, yaw) in bucks {
            let pitch = self.player_at(rider).map_or(0.0, |p| p.2);
            if let Some(spot) = self.leave_horse(rider) {
                let _ = self.push_control(rider, Control::Teleport(spot, yaw, pitch));
            }
            sounds.push((
                "minecraft:entity.horse.angry".to_owned(),
                pos,
                0.8,
                false,
                crate::sounds::NEUTRAL,
            ));
        }
        for (pos, state) in enderman_blocks {
            if let Some(old) = self.set_block(pos, state) {
                self.wake(pos, old);
            }
        }
        // `OfferFlowerGoal.stop`: цветок в antenna-слот медного голема.
        if !gift_poppies.is_empty() {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (target, poppy) in gift_poppies {
                let target_id = mobs
                    .iter()
                    .find(|(_, e)| e.mob.uuid == target)
                    .map(|(&id, _)| id);
                let Some(target_id) = target_id else {
                    continue;
                };
                let stack = Stack::new(poppy, 1);
                let Some(entry) = mobs.get_mut(&target_id) else {
                    continue;
                };
                if entry.mob.antenna.is_some() {
                    continue;
                }
                entry.mob.antenna = Some(stack);
                packets.push((
                    target_id,
                    play::set_equipment(self.ids.set_equipment, target_id, &[(7, Some(stack))]),
                ));
            }
        }
        for (pos, event) in vibrations {
            self.emit_vibration(pos, event);
        }
        self.emit_treads(&treads);
        for (id, uuid, feet, radius) in frosts {
            let by = entity_events::mob_token(id, Species::SulfurCube);
            self.freeze_water(&by, Uuid::from_u128(uuid), feet, radius);
        }
        for pos in cracks {
            self.step_brittle(pos, Stepper::Mob);
        }
        // Движения и повороты всех мобов тика — одной рассылкой: при стаде,
        // где сдвинулись все, это одна запись в канал вместо сотни.
        self.hub.send_many_about(packets);
        self.resync_mobs(&resync);
        // Пчёлы правят блоки после снятия замка мобов: `set_block` будит соседей.
        for work in bee_works {
            match work {
                BeeWork::Grow(at, next) => {
                    self.hub.send(
                        None,
                        play::level_event(self.ids.level_event, 2011, at, 15, false),
                    );
                    self.set_block(at, next);
                }
                BeeWork::Hive(hive, data) => self.bee_enter_hive(hive, data),
                BeeWork::AskHive(id, hive, data) => {
                    if self.hive_entry_allowed(id, hive) && self.remove_entity(id) {
                        self.bee_enter_hive(hive, data);
                    }
                }
            }
        }
        for (id, species, feet) in trampling {
            let cell = [
                feet[0].floor() as i32,
                (feet[1] - 0.2).floor() as i32,
                feet[2].floor() as i32,
            ];
            if self.wants(crate::live::Event::EntityInteract)
                && self
                    .block(cell)
                    .is_some_and(|s| self.state_name(s) == "minecraft:farmland")
                && self.entity_cancelled(crate::live::Event::EntityInteract, || {
                    format!(
                        "{} {} {} {}",
                        entity_events::mob_token(id, species),
                        cell[0],
                        cell[1],
                        cell[2]
                    )
                })
            {
                continue;
            }
            self.trample_farmland(feet);
        }
        for (name, pos, vol, baby, source) in sounds {
            self.play_sound(None, &name, source, pos, vol, mob_pitch(&name, baby));
        }
        for (name, pos, vol, pitch, source) in exact_sounds {
            self.play_sound(None, &name, source, pos, vol, pitch);
        }
        // `ElderGuardian`: усталость III на 5 минут и вспышка у клиента.
        if !elder_curses.is_empty()
            && let Some(effect) = self
                .survival
                .effects
                .get("minecraft:mining_fatigue")
                .copied()
        {
            for uuid in elder_curses {
                if !self.elder_curse_allowed(uuid) {
                    continue;
                }
                let _ = self.push_control(
                    uuid,
                    Control::Effect {
                        effect: crate::survival::Effect::plain(effect, 2, 6000),
                        force: false,
                        command: false,
                    },
                );
                self.send_to(
                    uuid,
                    play::game_event(
                        self.ids.game_event,
                        play::game_event::GUARDIAN_ELDER_EFFECT,
                        1.0,
                    ),
                );
            }
        }
        // `MobEffectUtil.addEffectToPlayersAround`: только выжившие и без
        // достаточно долгой тьмы (эффект короче 200 тиков — обновляем).
        if !darkness.is_empty()
            && let Some(&effect_id) = self.survival.effects.get("minecraft:darkness")
        {
            let targets: Vec<Uuid> = {
                let live = self.live.lock().unwrap();
                darkness
                    .into_iter()
                    .filter(|uuid| {
                        live.get(uuid).is_some_and(|l| {
                            matches!(l.game_mode, 0 | 2)
                                && !l
                                    .effects
                                    .iter()
                                    .any(|e| e.id == effect_id && e.duration > 199)
                        })
                    })
                    .collect()
            };
            for uuid in targets {
                let mut effect = survival::Effect::plain(effect_id, 0, 260);
                effect.particles = false;
                self.push_control(
                    uuid,
                    Control::Effect {
                        effect,
                        force: false,
                        command: false,
                    },
                );
            }
        }
        // `EvokerSummonSpellGoal.performSpellCasting`: 3 vexes.
        for pos in vex_summons {
            if let Some(id) = self.spawn_mob(Species::Vex, pos, 0.0, false, None) {
                let mut mobs = self.sim().mobs.lock().unwrap();
                if let Some(entry) = mobs.get_mut(&id) {
                    entry.mob.limited_life =
                        20 * (30 + i32::try_from(rand::random::<u32>() % 90).unwrap_or(0));
                    entry.mob.no_gravity = true;
                }
            }
        }
        // `SonicBoom.tick`: частицы по лучу, звук, 10 урона и отбрасывание.
        for (target, source, eye, dir, warden) in booms {
            self.play_sound(
                None,
                "minecraft:entity.warden.sonic_boom",
                crate::sounds::HOSTILE,
                source,
                3.0,
                1.0,
            );
            if let Some(&particle) = self
                .particle_types
                .lock()
                .unwrap()
                .get("minecraft:sonic_boom")
            {
                let len = ((eye[0] - source[0]).powi(2)
                    + (eye[1] - source[1]).powi(2)
                    + (eye[2] - source[2]).powi(2))
                .sqrt();
                let steps = len.floor() as i32 + 7;
                for i in 1..steps {
                    let f = f64::from(i);
                    let at = [
                        source[0] + dir[0] * f,
                        source[1] + dir[1] * f,
                        source[2] + dir[2] * f,
                    ];
                    self.hub.send(
                        None,
                        play::level_particles(
                            self.ids.level_particles,
                            particle,
                            false,
                            at,
                            [0.0; 3],
                            0.0,
                            1,
                        ),
                    );
                }
            }
            let entity = self
                .hub
                .players
                .lock()
                .unwrap()
                .get(&target)
                .map(|p| p.entity_id);
            self.push_control(
                target,
                Control::Hurt(
                    10.0,
                    Cause::SonicBoom("minecraft:warden"),
                    Some(source),
                    0.0,
                    0,
                    survival::Blame::by(warden),
                ),
            );
            if let Some(entity) = entity {
                self.hub.send(
                    None,
                    play::set_entity_motion(
                        self.ids.set_entity_motion,
                        entity,
                        [dir[0] * 2.5, dir[1] * 0.5, dir[2] * 2.5],
                    ),
                );
            }
        }
        // `SilverfishMergeWithStoneGoal.start`: блок-хозяин становится
        // заражённым, клиентам уходит событие 20 (`Mob.spawnAnim`), и только
        // затем сущность удаляется — иначе событие не успеет сыграть по
        // уже удалённому id. Если блок успел измениться (две чешуйницы в
        // одном тике выбрали один блок), моб остаётся жив.
        let mut merged = Vec::new();
        let mut revived = Vec::new();
        let mut rest = Vec::with_capacity(outs.len());
        for (id, out) in outs {
            match out {
                mb::goals::Out::SilverfishMerge { pos } => merged.push((id, pos)),
                other => rest.push((id, other)),
            }
        }
        let outs = rest;
        for (id, pos) in merged {
            if let Some(state) = self.block(pos)
                && let Some(infested) = self.infested_state_for(state)
            {
                {
                    let _edit = self.world_edit.lock().unwrap();
                    self.set_block(pos, infested);
                }
                self.hub
                    .send_about(id, inv::entity_event(self.ids.entity_event, id, 20));
            } else {
                revived.push(id);
            }
        }
        if !revived.is_empty() {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for id in &revived {
                if let Some(e) = mobs.get_mut(id) {
                    e.mob.discard = false;
                    e.mob.out.clear();
                }
            }
            despawned.retain(|id| !revived.contains(id));
        }
        if !despawned.is_empty() {
            let released: Vec<Uuid> = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                despawned
                    .iter()
                    .filter_map(|id| {
                        let e = mobs.remove(id)?;
                        if e.mob.species == Species::CamelHusk {
                            detach_riders(&mut mobs, *id);
                        }
                        e.mob
                            .opened_chest_pos
                            .is_some()
                            .then_some(Uuid::from_u128(e.mob.uuid))
                    })
                    .collect()
            };
            for uuid in released {
                self.release_viewer(uuid);
            }
            let mut causes = self.love_cause.lock().unwrap();
            for id in &despawned {
                causes.remove(id);
            }
            drop(causes);
            self.hub.remove_tracked(&despawned);
        }
        for (species, attacker, target, from, damage) in strikes {
            self.mob_strike(species, Uuid::from_u128(attacker), target, from, damage);
        }
        // `ExplosionPrimeEvent`: отменённый крипер остаётся и сдувается.
        let blasts: Vec<_> = blasts
            .into_iter()
            .filter_map(|(id, uuid, powered, effects, pos, power, kind)| {
                let species = Species::from_name(kind).unwrap_or(Species::Creeper);
                let token = self.blast_token(|| entity_events::mob_token(id, species));
                match self.prime_explosion(&token, power, false) {
                    Some((power, fire)) => {
                        Some((id, uuid, powered, effects, pos, power, kind, token, fire))
                    }
                    None => {
                        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
                            e.mob.swell = 0;
                            e.mob.swell_dir = -1;
                            e.mob.ignited = false;
                        }
                        None
                    }
                }
            })
            .collect();
        if !blasts.is_empty() {
            let ids: Vec<i32> = blasts.iter().map(|b| b.0).collect();
            // Сущность убираем после взрыва: `EntityExplodeEvent` её читает.
            for (_, uuid, powered, effects, pos, power, kind, token, fire) in blasts {
                entity_events::as_exploder(token, fire, || {
                    self.explode_self(pos, power, kind, uuid, powered);
                });
                self.spawn_creeper_cloud(pos, effects);
            }
            let released: Vec<Uuid> = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                ids.iter()
                    .filter_map(|id| {
                        let e = mobs.remove(id)?;
                        e.mob
                            .opened_chest_pos
                            .is_some()
                            .then_some(Uuid::from_u128(e.mob.uuid))
                    })
                    .collect()
            };
            for uuid in released {
                self.release_viewer(uuid);
            }
            self.removal_cause(&ids, "EXPLODE");
            self.hub.remove_tracked(&ids);
        }
        for (pos, power, fire) in sulfur_blasts {
            if self.vars.flag("tnt_explodes") {
                self.explode_at(pos, power, fire, true);
            }
        }
        self.apply_mob_outs(outs);
        if !statues.is_empty() {
            let converted: Vec<(i32, MobEntry)> = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                statues
                    .iter()
                    .filter_map(|id| Some((*id, mobs.remove(id)?)))
                    .collect()
            };
            self.hub.remove_tracked(&statues);
            for (_, e) in converted {
                if e.mob.opened_chest_pos.is_some() {
                    self.release_viewer(Uuid::from_u128(e.mob.uuid));
                }
                self.golem_statue(&e.mob);
            }
        }
        if !gone.is_empty() {
            // `Slime.remove`: число детей решается (и `SlimeSplitEvent` идёт),
            // пока умерший ещё в мире.
            let splits: Vec<(i32, i32)> = {
                let mobs = self.sim().mobs.lock().unwrap();
                gone.iter()
                    .filter(|id| {
                        mobs.get(id)
                            .is_some_and(|e| e.mob.species.is_cube() && e.mob.cube_size > 1)
                    })
                    .map(|&id| (id, 2 + rand::random::<u32>().rem_euclid(3) as i32))
                    .collect()
            };
            let splits: Vec<(i32, i32)> = splits
                .into_iter()
                .filter_map(|(id, count)| {
                    let reply =
                        self.sync_event(Event::SlimeSplit, || format!("{id} slime {count}"));
                    match reply.as_deref().map(str::trim) {
                        Some("c") => None,
                        Some(n) if !n.is_empty() => n
                            .parse()
                            .ok()
                            .map(|n: i32| (id, n.clamp(0, MAX_SLIME_SPLIT))),
                        _ => Some((id, count.clamp(0, MAX_SLIME_SPLIT))),
                    }
                })
                .collect();
            let dead: Vec<(i32, MobEntry)> = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                gone.iter()
                    .filter_map(|id| Some((*id, mobs.remove(id)?)))
                    .collect()
            };
            for (id, e) in &dead {
                // `LivingEntity.tickDeath`: облачко; дракон исчезает без него.
                if e.mob.death_time > 0 && e.mob.species != Species::EnderDragon {
                    self.hub
                        .send_about(*id, inv::entity_event(self.ids.entity_event, *id, 60));
                }
            }
            self.hub.remove_tracked(&gone);
            // Смерть наездника/раввагера: снять посадку и обновить
            // `set_passengers` живого транспорта.
            let refresh: Vec<(i32, Vec<i32>)> = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                let mut vehicles: Vec<i32> = Vec::new();
                for (id, e) in &dead {
                    if let Some(v) = e.vehicle {
                        vehicles.push(v);
                    }
                    detach_riders(&mut mobs, *id);
                }
                let mut out = Vec::new();
                for v in vehicles {
                    if !mobs.contains_key(&v) {
                        continue;
                    }
                    out.push((v, reseat(&mut mobs, v)));
                }
                out
            };
            for (vehicle, riders) in refresh {
                self.hub.send_about(
                    vehicle,
                    play::set_passengers(self.ids.set_passengers, vehicle, &riders),
                );
            }
            for (id, e) in dead {
                if e.mob.opened_chest_pos.is_some() {
                    self.release_viewer(Uuid::from_u128(e.mob.uuid));
                }
                if !e.looted {
                    self.mob_loot(id, &e);
                }
                if e.mob.species == Species::EnderDragon {
                    // Последняя порция опыта — до отметки «убит впервые».
                    if !e.mob.discard {
                        self.dragon_throes(e.mob.pos, e.mob.death_time as i32, true);
                    }
                    if self.active_dim() == crate::play::Dimension::End {
                        self.dragon_killed();
                    }
                }
                if let Some(&(_, count)) = splits.iter().find(|s| s.0 == id) {
                    self.slime_split(&e.mob, count);
                }
            }
        }
        self.tick_zombie_villager_cures();
        self.tick_hoglin_zombification();
        self.tick_husk_conversion();
        self.tick_silverfish_wake();
        self.tick_witch_heals();
    }
}
