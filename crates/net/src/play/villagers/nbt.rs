//! Жители в NBT и обратно.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `MerchantContainer.getRecipeFor`: выбранная сделка, если цена в слотах
    /// подходит, иначе первая подходящая нераспроданная.
    /// `/data merge entity` для жителя: применяет NBT к живому состоянию
    /// (`Offers`, `VillagerData`, `Xp`, `Health`, `Pos`, `Gossips`, ...).
    pub(in crate::play) fn store_villager_nbt(&self, id: i32, nbt: &Compound) -> bool {
        let _loaded_only = LoadedOnly::enter();
        let meta = {
            let mut villagers = self.sim().villagers.lock().unwrap();
            let Some(v) = villagers.get_mut(&id) else {
                return false;
            };
            // `AbstractVillager.resetOffers`: новый набор сделок уровня.
            if nbt.contains_key("cw.reset_offers") {
                v.offers = self.offers_for(&v.profession, v.level, &v.kind, v.pos);
            }
            let names = &self.survival.effects;
            apply_villager_nbt(v, nbt, names, |n| self.item_id(n), |i| self.max_stack(i));
            // `Villager.increaseLevel`: добавляются сделки только новых уровней.
            if let Some(n) = nbt.get("cw.increase_level").and_then(number) {
                let next = (v.level + n as i32).clamp(1, 5);
                if next > v.level {
                    let fresh =
                        self.offers_for_levels(&v.profession, v.level + 1, next, &v.kind, v.pos);
                    v.level = next;
                    v.offers.extend(fresh);
                }
            }
            // `Villager.addTrades`: ещё сделки текущего уровня.
            if let Some(n) = nbt.get("cw.add_trades").and_then(number) {
                let fresh = self.offers_for_level(&v.profession, v.level, &v.kind, v.pos);
                v.offers.extend(fresh.into_iter().take(n.max(0.0) as usize));
            }
            // `Villager.sleep` ложится в кровать по месту, `wakeup` поднимает.
            if let Some(Tag::IntArray(p)) = nbt.get("cw.sleep")
                && let Ok(bed) = <[i32; 3]>::try_from(p.as_slice())
                && v.sleeping.is_none()
            {
                v.home = Some(bed);
                self.start_villager_sleep(id, v);
            }
            if nbt.contains_key("cw.wakeup") && v.sleeping.is_some() {
                self.wake_villager(id, v, &[]);
            }
            // `setMemory`: пустой массив и ноль стирают.
            for (key, slot) in [
                ("cw.mem.home", &mut v.home),
                ("cw.mem.job_site", &mut v.job_site),
                ("cw.mem.potential_job_site", &mut v.potential_job_site),
                ("cw.mem.meeting_point", &mut v.meeting_point),
                ("cw.mem.hiding_place", &mut v.hiding_place),
            ] {
                if let Some(Tag::IntArray(p)) = nbt.get(key) {
                    *slot = <[i32; 3]>::try_from(p.as_slice()).ok();
                }
            }
            for (key, slot) in [
                ("cw.mem.last_slept", &mut v.last_slept),
                ("cw.mem.last_woken", &mut v.last_woken),
                ("cw.mem.last_worked_at_poi", &mut v.last_worked_at),
            ] {
                if let Some(time) = nbt.get(key).and_then(number) {
                    *slot = time as i64;
                }
            }
            if let Some(pos) = list3(nbt.get("Pos")) {
                v.pos = pos;
                v.sent_pos = play::quantize(pos);
            }
            if let Some(Tag::List(rot)) = nbt.get("Rotation")
                && let Some(Tag::Float(yaw)) = rot.first()
            {
                v.yaw = *yaw;
            }
            if let Some(name) = nbt.get("CustomName").and_then(|t| match t {
                Tag::String(s) => Some(s.clone()),
                _ => None,
            }) {
                v.custom_name = Some(name);
            }
            (
                v.trader == TraderKind::Villager,
                self.villager_type_id(&v.kind),
                self.profession_id(&v.profession),
                v.level,
                v.pos,
                v.yaw,
            )
        };
        if meta.0 {
            self.hub.send_about(
                id,
                play::entity_meta(
                    self.ids.set_entity_data,
                    id,
                    &[
                        (
                            19,
                            play::Meta::VillagerData {
                                kind: meta.1,
                                profession: meta.2,
                                level: meta.3,
                            },
                        ),
                        (20, play::Meta::Bool(true)),
                    ],
                ),
            );
        }
        self.hub.send_about(
            id,
            play::entity_position_sync(
                self.ids.entity_position_sync,
                id,
                meta.4,
                meta.5,
                0.0,
                true,
            ),
        );
        true
    }

    /// Таблица сделок в NBT (`Offers.Recipes`).
    pub(super) fn offers_nbt(&self, v: &Villager) -> Tag {
        let mut recipes = Vec::new();
        for o in &v.offers {
            let mut c = Compound::new();
            let cost = |c, wants| item_cost_nbt(c, wants, &|i| self.item_name(i));
            c.insert("buy".into(), cost(o.buy, o.wants[0]));
            if let Some(b) = o.buy_b {
                c.insert("buyB".into(), cost(b, o.wants[1]));
            }
            c.insert(
                "sell".into(),
                crate::stack_nbt::to_nbt(o.sell, self.item_name(o.sell.item))
                    .map_or(Tag::Compound(Compound::new()), Tag::Compound),
            );
            c.insert("uses".into(), Tag::Int(o.uses));
            c.insert("maxUses".into(), Tag::Int(o.max_uses));
            c.insert("xp".into(), Tag::Int(o.xp));
            c.insert("rewardExp".into(), Tag::Byte(i8::from(o.reward_exp)));
            c.insert("priceMultiplier".into(), Tag::Float(o.price_mul));
            c.insert("demand".into(), Tag::Int(o.demand));
            c.insert("specialPrice".into(), Tag::Int(o.special_price));
            c.insert(
                "Paper.IgnoreDiscounts".into(),
                Tag::Byte(i8::from(o.ignore_discounts)),
            );
            recipes.push(Tag::Compound(c));
        }
        let mut offers = Compound::new();
        offers.insert("Recipes".into(), Tag::List(recipes));
        Tag::Compound(offers)
    }

    /// NBT одного жителя.
    pub(super) fn villager_to_nbt(&self, v: &Villager) -> Compound {
        let mut c = Compound::new();
        c.insert("id".into(), Tag::String(v.trader.entity_name().into()));
        c.insert("UUID".into(), Tag::IntArray(uuid_ints(v.uuid)));
        c.insert(
            "Pos".into(),
            Tag::List(v.pos.into_iter().map(Tag::Double).collect()),
        );
        c.insert(
            "Rotation".into(),
            Tag::List(vec![Tag::Float(v.yaw), Tag::Float(0.0)]),
        );
        if v.trader == TraderKind::Villager {
            let mut data = Compound::new();
            data.insert("type".into(), Tag::String(v.kind.clone()));
            data.insert("profession".into(), Tag::String(v.profession.clone()));
            data.insert("level".into(), Tag::Int(v.level));
            c.insert("VillagerData".into(), Tag::Compound(data));
            c.insert("Xp".into(), Tag::Int(v.xp));
            c.insert("LastRestock".into(), Tag::Long(v.last_restock));
            c.insert("RestocksToday".into(), Tag::Int(v.restocks_today));
            c.insert("LastWorkedAtPoi".into(), Tag::Long(v.last_worked_at));
        } else {
            c.insert("DespawnDelay".into(), Tag::Int(v.despawn_delay));
            if let Some(t) = v.wander_target {
                c.insert("WanderTarget".into(), Tag::IntArray(t.to_vec()));
            }
            if let Some((at, radius)) = v.home_range {
                c.insert("home_radius".into(), Tag::Int(radius));
                c.insert("home_pos".into(), Tag::IntArray(at.to_vec()));
            }
        }
        c.insert("Offers".into(), self.offers_nbt(v));
        if v.trader == TraderKind::Villager {
            c.insert("Brain".into(), brain_to_nbt(v, self.active_dim().key()));
        }
        c.insert("Age".into(), Tag::Int(v.age));
        c.insert("Health".into(), Tag::Float(v.health));
        if let Some(attrs) = v.attrs.as_ref().filter(|a| !a.states.is_empty()) {
            let states = attrs.states.iter();
            let list = crate::attributes::to_nbt(
                states.map(|(name, state)| (name.as_str(), v.attr_base(name), state)),
            );
            c.insert("attributes".into(), Tag::List(list));
        }
        c.insert("FoodLevel".into(), Tag::Byte(v.food_level as i8));
        let inventory: Vec<Tag> = v
            .inventory
            .iter()
            .flatten()
            .filter_map(|stack| {
                let name = self.item_name(stack.item);
                crate::stack_nbt::to_nbt(*stack, name).map(Tag::Compound)
            })
            .collect();
        c.insert("Inventory".into(), Tag::List(inventory));
        if v.trader == TraderKind::Villager {
            c.insert("LastGossipDecay".into(), Tag::Long(v.last_gossip_decay));
            let list: Vec<Tag> = v
                .gossips
                .iter()
                .flat_map(|(&target, values)| {
                    GossipType::ALL.into_iter().filter_map(move |kind| {
                        let value = values[kind.id()];
                        if value == 0 {
                            return None;
                        }
                        let mut e = Compound::new();
                        e.insert(
                            "Target".into(),
                            Tag::IntArray(uuid_ints(Uuid::from_u128(target))),
                        );
                        e.insert("Type".into(), Tag::String(kind.name().into()));
                        e.insert("Value".into(), Tag::Int(value));
                        Some(Tag::Compound(e))
                    })
                })
                .collect();
            c.insert("Gossips".into(), Tag::List(list));
        }
        if let Some(n) = &v.custom_name {
            c.insert("CustomName".into(), Tag::String(n.clone()));
        }
        c.insert(
            "PersistenceRequired".into(),
            Tag::Byte(i8::from(v.persistent)),
        );
        if v.no_ai {
            c.insert("NoAI".into(), Tag::Byte(1));
        }
        c.insert(
            "HurtTime".into(),
            Tag::Short((v.hurt_time - self.game_time()).max(0) as i16),
        );
        if !v.effects.is_empty() {
            let list = crate::play::mobs::effects_to_nbt(&v.effects, &self.survival.effects);
            c.insert("active_effects".into(), list);
        }
        v.body.write_nbt(&mut c);
        c
    }

    /// NBT жителя по ID (для `data get`).
    pub(in crate::play) fn villager_nbt_of(&self, id: i32) -> Option<Compound> {
        let villagers = self.sim().villagers.lock().unwrap();
        villagers.get(&id).map(|v| {
            let mut c = self.villager_to_nbt(v);
            if v.sleeping.is_some() {
                c.insert("cw.sleeping".into(), Tag::Byte(1));
            }
            // Память мозга для `getMemory`; в сохранение эти ключи не идут.
            for (key, pos) in [
                ("cw.mem.home", v.home),
                ("cw.mem.job_site", v.job_site),
                ("cw.mem.potential_job_site", v.potential_job_site),
                ("cw.mem.meeting_point", v.meeting_point),
                ("cw.mem.hiding_place", v.hiding_place),
            ] {
                if let Some(p) = pos {
                    c.insert(key.into(), Tag::IntArray(p.to_vec()));
                }
            }
            for (key, time) in [
                ("cw.mem.last_slept", v.last_slept),
                ("cw.mem.last_woken", v.last_woken),
                ("cw.mem.last_worked_at_poi", v.last_worked_at),
            ] {
                if time != 0 {
                    c.insert(key.into(), Tag::Long(time));
                }
            }
            c
        })
    }

    /// NBT жителя для `entities/*.mca`.
    pub(in crate::play) fn villagers_nbt(&self) -> Vec<((i32, i32), Compound)> {
        let villagers = self.sim().villagers.lock().unwrap();
        villagers
            .values()
            .map(|v| {
                (
                    (
                        (v.pos[0].floor() as i32) >> 4,
                        (v.pos[2].floor() as i32) >> 4,
                    ),
                    self.villager_to_nbt(v),
                )
            })
            .collect()
    }

    /// Загрузка жителя или торговца из `entities/*.mca`; `true` — распознан.
    pub(in crate::play) fn load_villager(&self, c: &Compound) -> bool {
        let trader = match c.get("id") {
            Some(Tag::String(id)) if id == "minecraft:villager" => TraderKind::Villager,
            Some(Tag::String(id)) if id == "minecraft:wandering_trader" => TraderKind::Wandering,
            _ => return false,
        };
        let Some(Tag::List(pos)) = c.get("Pos") else {
            return false;
        };
        let nums: Vec<f64> = pos
            .iter()
            .filter_map(|t| match t {
                Tag::Double(v) => Some(*v),
                Tag::Float(v) => Some(*v as f64),
                _ => None,
            })
            .collect();
        if nums.len() < 3 {
            return false;
        }
        let mut v = Villager {
            pos: [nums[0], nums[1], nums[2]],
            yaw: 0.0,
            uuid: Uuid::from_u128(rand::random()),
            trader,
            kind: "minecraft:plains".into(),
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
            home_range: None,
            drink: None,
            last_restock: 0,
            restocks_today: 0,
            last_restock_check_day: 0,
            restock_due: false,
            job_site: None,
            potential_job_site: None,
            potential_job_since: 0,
            last_job_check: 0,
            failed_job_pois: std::collections::HashMap::new(),
            custom_name: None,
            persistent: false,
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
            sent_pos: play::quantize([nums[0], nums[1], nums[2]]),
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
            attrs: None,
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
        };
        let names = &self.survival.effects;
        apply_villager_nbt(&mut v, c, names, |n| self.item_id(n), |i| self.max_stack(i));
        brain_from_nbt(&mut v, c, self.active_dim().key());
        if v.profession == "minecraft:none" {
            v.offers.clear();
        } else if v.offers.is_empty() {
            v.offers = self.offers_for(&v.profession, v.level, &v.kind, v.pos);
        }
        self.sim().villagers_loaded.lock().unwrap().push(v);
        true
    }
}

/// `Brain.Packed`: память, у которой в `MemoryModuleType` есть кодек. Без
/// рабочего места житель без опыта теряет профессию (`ResetProfession`).
pub(super) fn brain_to_nbt(v: &Villager, dim: &str) -> Tag {
    let mut memories = Compound::new();
    let mut put = |name: &str, value: Tag| {
        // `ExpirableValue`: само значение в `value`, срок — в `ttl`.
        let cell = Compound::from([("value".to_owned(), value)]);
        memories.insert(name.to_owned(), Tag::Compound(cell));
    };
    for (name, pos) in [
        ("minecraft:home", v.home),
        ("minecraft:job_site", v.job_site),
        ("minecraft:potential_job_site", v.potential_job_site),
        ("minecraft:meeting_point", v.meeting_point),
    ] {
        if let Some(p) = pos {
            let global = Compound::from([
                ("dimension".to_owned(), Tag::String(full_name(dim))),
                ("pos".to_owned(), Tag::IntArray(p.to_vec())),
            ]);
            put(name, Tag::Compound(global));
        }
    }
    for (name, time) in [
        ("minecraft:last_slept", v.last_slept),
        ("minecraft:last_woken", v.last_woken),
        ("minecraft:last_worked_at_poi", v.last_worked_at),
    ] {
        if time != 0 {
            put(name, Tag::Long(time));
        }
    }
    let brain = Compound::from([("memories".to_owned(), Tag::Compound(memories))]);
    Tag::Compound(brain)
}

/// Обратное к [`brain_to_nbt`]; точки другого измерения отбрасываются
/// (`ValidateNearbyPoi` стёр бы их на первом тике).
pub(super) fn brain_from_nbt(v: &mut Villager, c: &Compound, dim: &str) {
    let Some(Tag::Compound(brain)) = c.get("Brain") else {
        return;
    };
    let Some(Tag::Compound(memories)) = brain.get("memories") else {
        return;
    };
    let value = |name: &str| match memories.get(name) {
        Some(Tag::Compound(cell)) => cell.get("value"),
        _ => None,
    };
    for (name, slot) in [
        ("minecraft:home", &mut v.home),
        ("minecraft:job_site", &mut v.job_site),
        ("minecraft:potential_job_site", &mut v.potential_job_site),
        ("minecraft:meeting_point", &mut v.meeting_point),
    ] {
        if let Some(Tag::Compound(global)) = value(name)
            && matches!(global.get("dimension"), Some(Tag::String(d)) if full_name(d) == full_name(dim))
            && let Some(Tag::IntArray(p)) = global.get("pos")
        {
            *slot = <[i32; 3]>::try_from(p.as_slice()).ok();
        }
    }
    for (name, slot) in [
        ("minecraft:last_slept", &mut v.last_slept),
        ("minecraft:last_woken", &mut v.last_woken),
        ("minecraft:last_worked_at_poi", &mut v.last_worked_at),
    ] {
        if let Some(time) = value(name).and_then(number) {
            *slot = time as i64;
        }
    }
}

/// Число из NBT (Int/Float/Double/Long).
pub(super) fn number(tag: &Tag) -> Option<f64> {
    match tag {
        Tag::Byte(v) => Some(f64::from(*v)),
        Tag::Short(v) => Some(f64::from(*v)),
        Tag::Int(v) => Some(f64::from(*v)),
        Tag::Float(v) => Some(f64::from(*v)),
        Tag::Double(v) => Some(*v),
        Tag::Long(v) => Some(*v as f64),
        _ => None,
    }
}

/// Имя реестра с пространством: `farmer` → `minecraft:farmer`.
fn full_name(name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

/// Три координаты из NBT-списка.
pub(super) fn list3(tag: Option<&Tag>) -> Option<[f64; 3]> {
    let Tag::List(list) = tag? else {
        return None;
    };
    let mut out = [0.0; 3];
    for (i, tag) in list.iter().take(3).enumerate() {
        out[i] = number(tag)?;
    }
    (list.len() >= 3).then_some(out)
}

/// `Villager.shouldIncreaseLevel`: `VillagerData.canLevelUp(level)` и
/// `Xp >= NEXT_LEVEL_XP_THRESHOLDS[level]` (за сделку — максимум один уровень).
pub(super) fn should_increase_level(level: i32, xp: i32) -> bool {
    (1..5).contains(&level) && xp >= LEVEL_XP[level as usize]
}

pub(super) fn item_cost_nbt<'a>(
    (item, count): (i32, i32),
    wants: u32,
    name_of: &dyn Fn(i32) -> &'a str,
) -> Tag {
    let mut c = Compound::new();
    let stack = Stack {
        item,
        count,
        damage: 0,
        extra: wants,
    };
    if wants != 0
        && let Some(components) = crate::stack_nbt::to_nbt(stack, name_of(item))
            .and_then(|mut full| full.remove("components"))
    {
        c.insert("components".into(), components);
    }
    c.insert("id".into(), Tag::String(name_of(item).to_owned()));
    c.insert("count".into(), Tag::Int(count));
    Tag::Compound(c)
}

pub(super) fn uuid_ints(uuid: Uuid) -> Vec<i32> {
    let u = uuid.as_u128();
    (0..4)
        .rev()
        .map(|i| (u >> (32 * i)) as u32 as i32)
        .collect()
}

pub(super) fn apply_villager_nbt(
    v: &mut Villager,
    c: &Compound,
    effects: &std::collections::HashMap<String, i32>,
    item: impl Fn(&str) -> Option<i32>,
    max_stack: impl Fn(i32) -> i32,
) {
    if let Some(Tag::IntArray(u)) = c.get("UUID")
        && u.len() == 4
    {
        v.uuid = Uuid::from_u128(u.iter().fold(0u128, |acc, &w| acc << 32 | w as u32 as u128));
    }
    if let Some(Tag::Compound(data)) = c.get("VillagerData") {
        if let Some(Tag::String(kind)) = data.get("type") {
            v.kind = full_name(kind);
        }
        if let Some(Tag::String(profession)) = data.get("profession") {
            v.profession = full_name(profession);
        }
        if let Some(level) = data.get("level").and_then(Tag::as_i64) {
            v.level = (level as i32).clamp(1, 5);
        }
    }
    if let Some(xp) = c.get("Xp").and_then(Tag::as_i64) {
        // `VillagerData.level` — отдельное поле; `Xp` его не пересчитывает.
        v.xp = xp.max(0) as i32;
    }
    if let Some(Tag::Compound(offers)) = c.get("Offers")
        && let Some(Tag::List(recipes)) = offers.get("Recipes")
    {
        let parsed: Vec<Offer> = recipes
            .iter()
            .filter_map(|r| {
                let Tag::Compound(r) = r else { return None };
                let cost = |tag: &Tag| -> Option<((i32, i32), u32)> {
                    let Tag::Compound(c) = tag else { return None };
                    let Tag::String(id) = c.get("id")? else {
                        return None;
                    };
                    let found = item(id)?;
                    let count = c.get("count").and_then(Tag::as_i64).unwrap_or(1) as i32;
                    let wants = if c.contains_key("components") {
                        crate::stack_nbt::from_nbt(c, &item)?.extra
                    } else {
                        0
                    };
                    Some(((found, count), wants))
                };
                let (buy, want_a) = cost(r.get("buy")?)?;
                let (buy_b, want_b) = r.get("buyB").and_then(cost).unzip();
                let sell_tag = r.get("sell")?;
                let Tag::Compound(sell_c) = sell_tag else {
                    return None;
                };
                let sell = crate::stack_nbt::from_nbt(sell_c, &item)?;
                Some(Offer {
                    buy,
                    buy_b,
                    wants: [want_a, want_b.unwrap_or(0)],
                    sell,
                    uses: r.get("uses").and_then(Tag::as_i64).unwrap_or(0) as i32,
                    max_uses: r.get("maxUses").and_then(Tag::as_i64).unwrap_or(4) as i32,
                    xp: r.get("xp").and_then(Tag::as_i64).unwrap_or(1) as i32,
                    price_mul: match r.get("priceMultiplier") {
                        Some(Tag::Float(f)) => *f,
                        Some(Tag::Double(f)) => *f as f32,
                        _ => 0.0,
                    },
                    demand: r.get("demand").and_then(Tag::as_i64).unwrap_or(0) as i32,
                    special_price: r.get("specialPrice").and_then(Tag::as_i64).unwrap_or(0) as i32,
                    max_stack: max_stack(buy.0).max(1),
                    reward_exp: r
                        .get("rewardExp")
                        .and_then(Tag::as_i64)
                        .is_none_or(|v| v != 0),
                    ignore_discounts: r
                        .get("Paper.IgnoreDiscounts")
                        .and_then(Tag::as_i64)
                        .is_some_and(|v| v != 0),
                })
            })
            .collect();
        if !parsed.is_empty() {
            v.offers = parsed;
        }
    }
    if let Some(age) = c.get("Age").and_then(Tag::as_i64) {
        v.age = age as i32;
    }
    if let Some(Tag::Byte(food)) = c.get("FoodLevel") {
        v.food_level = i32::from(*food);
    }
    if let Some(Tag::List(items)) = c.get("Inventory") {
        // `/data merge` заменяет список, а не дополняет его.
        v.inventory = [None; 8];
        // `SimpleContainer.fromItemList`: номеров мест нет, стопки идут подряд.
        let stacks = items
            .iter()
            .filter_map(|e| crate::stack_nbt::from_nbt(e.as_compound()?, &item));
        for (slot, stack) in v.inventory.iter_mut().zip(stacks) {
            *slot = Some(stack);
        }
    }
    if let Some(Tag::List(gossips)) = c.get("Gossips") {
        for entry in gossips {
            let Tag::Compound(e) = entry else { continue };
            let Some(Tag::IntArray(target)) = e.get("Target") else {
                continue;
            };
            if target.len() != 4 {
                continue;
            }
            let Some(Tag::String(kind)) = e.get("Type") else {
                continue;
            };
            let Some(kind) = GossipType::from_name(kind) else {
                continue;
            };
            let Some(value) = e.get("Value").and_then(Tag::as_i64) else {
                continue;
            };
            let uuid = ((target[0] as u32 as u128) << 96)
                | ((target[1] as u32 as u128) << 64)
                | ((target[2] as u32 as u128) << 32)
                | (target[3] as u32 as u128);
            v.gossips.entry(uuid).or_insert([0; 5])[kind.id()] =
                (value as i32).clamp(0, kind.max());
        }
    }
    if let Some(Tag::String(n)) = c.get("CustomName") {
        v.custom_name = Some(n.clone());
    }
    if let Some(delay) = c.get("DespawnDelay").and_then(Tag::as_i64) {
        v.despawn_delay = delay.max(0) as i32;
    }
    if let Some(Tag::IntArray(at)) = c.get("home_pos")
        && let [x, y, z] = at[..]
        && let Some(radius) = c.get("home_radius").and_then(Tag::as_i64)
        && radius >= 0
    {
        v.home_range = Some(([x, y, z], radius as i32));
    }
    if let Some(t) = c.get("WanderTarget") {
        let nums = match t {
            Tag::IntArray(a) => (a.len() == 3).then(|| [a[0], a[1], a[2]]),
            Tag::List(list) if list.len() == 3 => {
                let mut out = [0i32; 3];
                let mut ok = true;
                for (dst, item) in out.iter_mut().zip(list) {
                    match item.as_i64() {
                        Some(n) => *dst = n as i32,
                        None => {
                            ok = false;
                            break;
                        }
                    }
                }
                ok.then_some(out)
            }
            _ => None,
        };
        // Пустой массив забывает цель (`setWanderingTowards(null)`).
        if nums.is_some() || matches!(t, Tag::IntArray(a) if a.is_empty()) {
            v.wander_target = nums;
        }
    }
    if let Some(last) = c.get("LastRestock").and_then(Tag::as_i64) {
        v.last_restock = last;
    }
    if let Some(n) = c.get("RestocksToday").and_then(Tag::as_i64) {
        v.restocks_today = n as i32;
    }
    if let Some(last) = c.get("LastWorkedAtPoi").and_then(Tag::as_i64) {
        v.last_worked_at = last;
    }
    if let Some(last) = c.get("LastGossipDecay").and_then(Tag::as_i64) {
        v.last_gossip_decay = last;
    }
    if c.contains_key("attributes") {
        let mut states = crate::attributes::from_nbt(c, |name| Some(v.attr_base(name)));
        states.retain(|(_, s)| !s.is_empty());
        v.attrs.get_or_insert_default().states = states;
        v.health = v.health.min(v.max_health());
    }
    if let Some(health) = c.get("Health").and_then(number) {
        v.health = (health as f32).clamp(0.0, v.max_health());
    }
    if c.contains_key("active_effects") {
        v.effects = crate::play::mobs::effects_from_nbt(c, effects);
    }
    v.body.read_nbt(c);
    if v.health <= 0.0 {
        // Умиравший при сохранении доигрывает смерть.
        v.body.death_time = v.body.death_time.max(1);
    }
    if let Some(Tag::Byte(p)) = c.get("PersistenceRequired") {
        v.persistent = *p != 0;
    }
    if let Some(Tag::Byte(p)) = c.get("NoAI") {
        v.no_ai = *p != 0;
    }
    if let Some(Tag::List(rot)) = c.get("Rotation")
        && let Some(Tag::Float(yaw)) = rot.first()
    {
        v.yaw = *yaw;
    }
    if let Some(Tag::IntArray(u)) = c.get("UUID")
        && u.len() == 4
    {
        v.uuid = Uuid::from_u128(u.iter().fold(0u128, |acc, &w| acc << 32 | w as u32 as u128));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names_get_the_namespace() {
        assert_eq!(full_name("nitwit"), "minecraft:nitwit");
        assert_eq!(full_name("mod:smith"), "mod:smith");
    }

    #[test]
    fn effects_survive_saving() {
        use crate::play::mobs::{effects_from_nbt, effects_to_nbt};
        let names = std::collections::HashMap::from([("minecraft:poison".to_owned(), 7)]);
        let mut poison = crate::survival::Effect::plain(7, 1, 120);
        poison.particles = false;
        let mut c = Compound::new();
        c.insert("active_effects".into(), effects_to_nbt(&[poison], &names));
        let back = effects_from_nbt(&c, &names);
        assert_eq!(back.len(), 1);
        assert_eq!((back[0].id, back[0].amplifier), (7, 1));
        assert_eq!((back[0].duration, back[0].particles), (120, false));
        // Незнакомые имена пропускаются.
        assert!(effects_from_nbt(&c, &Default::default()).is_empty());
    }
}
