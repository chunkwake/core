//! Бродячий торговец и появление жителей.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `TradeWithVillager.tick`: еда и requestedItems.
    pub(super) fn trader_threat(&self, v: &Villager) -> Option<[f64; 3]> {
        let mobs = self.sim().mobs.lock().unwrap();
        mobs.values()
            .filter(|e| e.mob.alive() && trader_avoids(e.mob.species))
            .filter(|e| crate::mobs::dist2(e.mob.pos, v.pos) <= 64.0)
            .min_by(|a, b| {
                crate::mobs::dist2(a.mob.pos, v.pos)
                    .total_cmp(&crate::mobs::dist2(b.mob.pos, v.pos))
            })
            .map(|e| e.mob.pos)
    }

    /// `WanderingTrader` использует обычные goals, а не `Villager`-мозг:
    /// торговля/убегание/`WanderTarget` тикают отдельно.
    pub(super) fn trader_ai_step(&self, v: &mut Villager) -> Option<([f64; 3], f32)> {
        if let Some(player) = v.trading_player
            && let Some(step) = self.trading_follow_step(v, player)
        {
            return Some(step);
        }
        if v.trading_player.is_none()
            && let Some(threat) = self.trader_threat(v)
        {
            let away = trader_flee_target(v.pos, threat);
            v.move_target = Some(away);
            v.move_speed = 0.5;
            return self.walk_step(v, away, 0.5);
        }
        if v.trading_player.is_none()
            && let Some(target) = v.wander_target
        {
            let center = [
                f64::from(target[0]) + 0.5,
                f64::from(target[1]),
                f64::from(target[2]) + 0.5,
            ];
            if crate::mobs::dist2(v.pos, center) < 2.25 {
                v.wander_target = None;
            } else {
                v.move_target = Some(center);
                v.move_speed = 0.35;
                return self.walk_step(v, center, 0.35);
            }
        }
        None
    }

    pub(in crate::play) fn villager_type_id(&self, name: &str) -> i32 {
        self.survival.villager_types.get(name).copied().unwrap_or(0)
    }

    /// `VillagerDataHolder.finalizeVillagerType`: вид по биому в точке.
    pub(in crate::play) fn villager_type_at(&self, pos: [f64; 3]) -> &'static str {
        self.biome_name_at(pos.map(|v| v.floor() as i32))
            .map_or("minecraft:plains", |name| villager_type_for_biome(&name))
    }

    /// `WanderingTrader.updateTrades`: `WANDERING_TRADER_BUYING`,
    /// `WANDERING_TRADER_UNCOMMON`, `WANDERING_TRADER_COMMON` из данных
    /// (2/2/5 сделок, без повторов внутри набора).
    pub(super) fn wandering_offers(&self, kind: &str, origin: [f64; 3]) -> Vec<Offer> {
        let mut out = Vec::new();
        for id in [
            "wandering_trader/buying",
            "wandering_trader/uncommon",
            "wandering_trader/common",
        ] {
            if let Some(set) = self.survival.trades.named_set(id) {
                out.extend(self.offers_from_set(set, kind, origin));
            }
        }
        out
    }

    /// `VillagerProfession.name`: безработный — `villager.none`.
    pub(in crate::play) fn villager_named(&self, trader: TraderKind, profession: &str) -> String {
        if trader == TraderKind::Wandering {
            return "entity.minecraft.wandering_trader".into();
        }
        let short = profession.trim_start_matches("minecraft:");
        format!("entity.minecraft.villager.{short}")
    }

    /// `/summon minecraft:villager <pos> <nbt>`.
    pub(in crate::play) fn summon_villager(
        &self,
        pos: [f64; 3],
        nbt: Option<&Compound>,
    ) -> Option<i32> {
        self.summon_trader(TraderKind::Villager, pos, nbt)
    }

    /// `/summon minecraft:wandering_trader <pos> <nbt>`.
    pub(in crate::play) fn summon_wandering_trader(
        &self,
        pos: [f64; 3],
        nbt: Option<&Compound>,
    ) -> Option<i32> {
        self.summon_trader(TraderKind::Wandering, pos, nbt)
    }

    pub(super) fn summon_trader(
        &self,
        trader: TraderKind,
        pos: [f64; 3],
        nbt: Option<&Compound>,
    ) -> Option<i32> {
        let mut v = Villager {
            pos,
            yaw: 0.0,
            uuid: Uuid::from_u128(rand::random()),
            trader,
            kind: self.villager_type_at(pos).into(),
            profession: if trader == TraderKind::Wandering {
                "minecraft:wandering_trader".into()
            } else {
                "minecraft:none".into()
            },
            level: 1,
            xp: 0,
            offers: Vec::new(),
            despawn_delay: 0,
            wander_target: None,
            last_restock: 0,
            restocks_today: 0,
            last_restock_check_day: 0,
            restock_due: false,
            gift_timer: 600,
            gift_wait: None,
            gossips: BTreeMap::new(),
            last_gossip_decay: 0,
            last_traded_player: None,
            health: MAX_HEALTH,
            effects: Vec::new(),
            activity: Activity::Idle,
            home: None,
            move_target: None,
            move_speed: 0.0,
            move_close: 1,
            path_cooldown: 0,
            walk_deadline: 0,
            walk_target_cell: None,
            sent_pos: play::quantize(pos),
            sent_yaw: 0.0,
            no_ai: false,
            wander_timer: 0,
            last_home_check: 0,
            sleeping: None,
            pose: 0,
            sleep_cooldown: 0,
            doors_to_close: Vec::new(),
            meeting_point: None,
            interaction_target: None,
            last_gossip_time: 0,
            last_hurt_at: None,
            last_hurt_entity: None,
            hurt_time: 0,
            hurt_by: false,
            hurt_entity: None,
            hurt_from: None,
            nearest_hostile: None,
            hurt_scan_at: 0,
            hostile_scan_at: 0,
            panicking: false,
            age: 0,
            tick_count: 0,
            food_level: 0,
            tag_target: None,
            raid_phase: RaidPhase::None,
            hiding_place: None,
            nearest_bed: None,
            jump_left: 0,
            jump_cooldown: 0,
            jump_phase: 0,
            jump_base_y: 0.0,
            jump_target: None,
            jump_reach: 0,
            last_bed_check: 0,
            airborne: false,
            body: Body::default(),
            farm_target: None,
            farm_cooldown: 0,
            last_bonemeal: 0,
            cat_target: None,
            cat_timer: 0,
            work_goal: WorkGoal::WorkAtPoi,
            idle_goal: IdleGoal::Stroll,
            meet_goal: MeetGoal::Socialize,
            rest_goal: RestGoal::DoNothing,
            work_active: false,
            work_cooldown: 0,
            last_worked_at: 0,
            pickup_target: None,
            stroll_cooldown: 0,
            farm_valid: Vec::new(),
            farm_deadline: 0,
            bonemeal_holding: false,
            branch_timer: 0,
            look_at: None,
            look_timer: 0,
            player_target: None,
            goal_timer: 0,
            breed_target: None,
            breed_partner: None,
            breed_until: 0,
            courted: None,
            door_node: None,
            door_cooldown: 0,
            inventory: [None; 8],
            show_player: None,
            show_end: 0,
            show_items: Vec::new(),
            show_index: 0,
            show_cycle: 0,
            show_timer: 0,
            show_sent: None,
            show_held: None,
            ambient_timer: 0,
            trading_player: None,
            trading_follow: false,
            last_slept: 0,
            last_woken: 0,
            golem_seen: 0,
            path_from: None,
            path_to: None,
            nav_path: Vec::new(),
            nav_goal: None,
            nav_repath: 0,
            cant_reach_target: None,
            cant_reach_since: 0,
            bell_hide_until: 0,
            hide_counter: 0,
            celebrate_until: 0,
            last_home_scan: 0,
            failed_homes: std::collections::HashMap::new(),
            job_site: None,
            potential_job_site: None,
            potential_job_since: 0,
            last_job_check: 0,
            failed_job_pois: std::collections::HashMap::new(),
            custom_name: None,
            persistent: false,
        };
        if let Some(nbt) = nbt {
            let names = &self.survival.effects;
            apply_villager_nbt(
                &mut v,
                nbt,
                names,
                |n| self.item_id(n),
                |i| self.max_stack(i),
            );
        }
        if v.profession == "minecraft:none" {
            v.offers.clear();
        } else if v.offers.is_empty() {
            v.offers = self.offers_for(&v.profession, v.level, &v.kind, v.pos);
        }
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        self.sim().villagers.lock().unwrap().insert(id, v.clone());
        self.note_native(id, v.uuid);
        self.mark_work();
        self.sim().entity_new.lock().unwrap().insert((
            (v.pos[0].floor() as i32) >> 4,
            (v.pos[2].floor() as i32) >> 4,
        ));
        self.hub.spawn_tracked(
            Tracked {
                id,
                pos: v.pos,
                range: self.tracking_range(self.type_of(v.trader)?),
            },
            self.villager_packets(id, &v).unwrap_or_default(),
        );
        Some(id)
    }

    pub(in crate::play) fn villager_packets(&self, id: i32, v: &Villager) -> Option<Vec<Vec<u8>>> {
        let mut out = vec![play::add_entity_moving(
            self.ids.add_entity,
            id,
            v.uuid,
            self.type_of(v.trader)?,
            v.pos,
            [0.0; 3],
            v.yaw,
            0.0,
            0,
        )];
        if v.trader == TraderKind::Villager {
            // `Villager.DATA_VILLAGER_DATA` (индекс 19) и
            // `DATA_VILLAGER_DATA_FINALIZED` (20).
            out.push(play::entity_meta(
                self.ids.set_entity_data,
                id,
                &[
                    // Флаг ребёнка первым: клиентские сенсоры читают его
                    // раньше остальных метаданных.
                    (16, play::Meta::Bool(v.age < 0)),
                    (
                        19,
                        play::Meta::VillagerData {
                            kind: self.villager_type_id(&v.kind),
                            profession: self.profession_id(&v.profession),
                            level: v.level,
                        },
                    ),
                    (20, play::Meta::Bool(true)),
                ],
            ));
        } else {
            // `AbstractVillager.DATA_UNHAPPY_COUNTER` (18).
            out.push(play::entity_meta(
                self.ids.set_entity_data,
                id,
                &[(18, play::Meta::Int(0))],
            ));
        }
        out.push(play::mob_data(
            self.ids.set_entity_data,
            id,
            Some(v.health),
            None,
            None,
            None,
        ));
        if v.no_ai {
            // `Mob.DATA_MOB_FLAGS_ID`.
            out.push(play::mob_flags(self.ids.set_entity_data, id, 1));
        }
        if v.body.death_time > 0 {
            out.push(play::entity_meta(
                self.ids.set_entity_data,
                id,
                &[(6, play::Meta::Pose(crate::mobs::POSE_DYING))],
            ));
        }
        // `Villager.createAttributes` даёт 0,5, торговцу остаётся `Mob` — 0,7.
        if let Some(speed) =
            chunkwake_protocol::components::attribute_id("minecraft:movement_speed")
        {
            let base = match v.trader {
                TraderKind::Villager => 0.5,
                TraderKind::Wandering => 0.7,
            };
            out.push(inv::update_attribute(
                self.ids.update_attributes,
                id,
                speed,
                base,
                &[],
            ));
        }
        // Без места кровати клиент кладёт спящего поперёк неё.
        if v.sleeping.is_some() {
            out.push(chunkwake_protocol::inventory::set_entity_sleeping(
                self.ids.set_entity_data,
                id,
                v.sleeping,
            ));
        }
        Some(out)
    }

    /// Тик загруженных жителей: спавн, исчезновение торговца и пополнение
    /// запасов у рабочего блока (`WorkAtPoi` + `Villager.shouldRestock`).
    /// `WanderingTraderSpawner.tick`: раз в 1200 тиков уменьшает задержку,
    /// затем с шансом `spawnChance` пытается поставить торговца и двух лам.
    /// Работает только в Верхнем мире и при включённом
    /// `spawn_wandering_traders`.
    pub(super) fn tick_wandering_trader_spawner(&self) {
        if self.active_dim() != Dimension::Overworld || !self.rule_flag("spawn_wandering_traders") {
            return;
        }
        let path = self
            .world_dir
            .as_ref()
            .map(|d| d.join("data").join("wandering_trader.json"));
        let chance = {
            let mut st = WANDER_SPAWN.lock().unwrap();
            if !st.loaded || st.world != path {
                let saved = path
                    .as_ref()
                    .and_then(|p| std::fs::read_to_string(p).ok())
                    .and_then(|s| serde_json::from_str::<WanderSave>(&s).ok())
                    .unwrap_or(WanderSave {
                        spawn_delay: 24000,
                        spawn_chance: 25,
                    });
                st.loaded = true;
                st.world.clone_from(&path);
                st.tick_delay = 1200;
                st.spawn_delay = if saved.spawn_delay > 0 {
                    saved.spawn_delay
                } else {
                    24000
                };
                st.spawn_chance = if (25..=75).contains(&saved.spawn_chance) {
                    saved.spawn_chance
                } else {
                    25
                };
            }
            let Some(chance) = wander_check(&mut st) else {
                return;
            };
            save_wander(path.as_ref(), st.spawn_delay, st.spawn_chance);
            chance
        };
        if rand::random::<u32>() % 100 > chance as u32 {
            return;
        }
        if self.spawn_wandering_trader_caravan() {
            let mut st = WANDER_SPAWN.lock().unwrap();
            st.spawn_chance = 25;
            save_wander(path.as_ref(), st.spawn_delay, st.spawn_chance);
        }
    }

    /// `WanderingTraderSpawner.spawn`: случайный игрок, бросок 1/10, точка
    /// встречи в 48 блоках (иначе позиция игрока), торговец и две ламы на
    /// поводке. `true` — попытка удалась (в том числе без игроков).
    pub(super) fn spawn_wandering_trader_caravan(&self) -> bool {
        let player = {
            let players = self.hub.players.lock().unwrap();
            if players.is_empty() {
                return true;
            }
            let values: Vec<[f64; 3]> = players.values().map(|p| p.pos).collect();
            values[rand::random::<usize>() % values.len()]
        };
        if !rand::random::<u32>().is_multiple_of(10) {
            return false;
        }
        let player_block = [
            player[0].floor() as i32,
            player[1].floor() as i32,
            player[2].floor() as i32,
        ];
        let base = self.meeting_point_near(player).unwrap_or(player_block);
        let Some(pos) = self.find_wandering_spawn_near(base, 48) else {
            return false;
        };
        let Some(id) = self.summon_wandering_trader(pos, None) else {
            return false;
        };
        let uuid = {
            let mut villagers = self.sim().villagers.lock().unwrap();
            let Some(v) = villagers.get_mut(&id) else {
                return false;
            };
            v.despawn_delay = 48000;
            v.wander_target = Some(base);
            v.uuid
        };
        let base = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        for _ in 0..2 {
            let Some(llama_pos) = self.find_wandering_spawn_near(base, 4) else {
                continue;
            };
            let _ = self.spawn_mob_with(
                crate::mobs::Species::TraderLlama,
                llama_pos,
                0.0,
                false,
                Some("EVENT"),
                |m| {
                    m.leash = Some(crate::leash::Leash::to(crate::leash::LeashHolder::Entity(
                        uuid,
                    )));
                },
            );
        }
        true
    }

    /// `WanderingTraderSpawner.findSpawnPositionNear`: до 10 попыток в
    /// радиусе `radius` по heightmap, проверка опоры, места и биома.
    pub(super) fn find_wandering_spawn_near(
        &self,
        base: [i32; 3],
        radius: i32,
    ) -> Option<[f64; 3]> {
        for _ in 0..10 {
            let x = base[0] + rand::random::<i32>().rem_euclid(radius * 2) - radius;
            let z = base[2] + rand::random::<i32>().rem_euclid(radius * 2) - radius;
            let y = self.heightmap_top(x, z);
            if !self.wandering_spawn_ok([x, y, z]) {
                continue;
            }
            return Some([f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5]);
        }
        None
    }

    /// `SpawnPlacementTypes.ON_GROUND` + `hasEnoughSpace` + тег биома
    /// `#minecraft:without_wandering_trader_spawns`.
    pub(super) fn wandering_spawn_ok(&self, p: [i32; 3]) -> bool {
        let solid = self
            .block([p[0], p[1] - 1, p[2]])
            .is_some_and(|s| chunkwake_world::has_flag(s, chunkwake_world::flags::SOLID));
        if !solid || self.motion_blocking(p) || self.motion_blocking([p[0], p[1] + 1, p[2]]) {
            return false;
        }
        if let Some(names) = self
            .survival
            .biome_tags
            .get("minecraft:without_wandering_trader_spawns")
            && self
                .biome_name_at(p)
                .is_some_and(|b| names.contains(b.as_str()))
        {
            return false;
        }
        true
    }
}
