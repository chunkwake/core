//! Запись жителя: `Villager`, предложения, слухи.

use super::*;

/// Снимок жителя для сенсоров: id, UUID и позиция.
pub(super) type VillagerRef = (i32, u128, [f64; 3]);

/// Узлы пути жителя: id, позиция, `from`, `to`.
pub(super) type VillagerPath = (i32, [f64; 3], [i32; 3], [i32; 3]);

/// Профессия и голод жителя для `TradeWithVillager`.
pub(super) type VillagerProfile = (i32, String, bool);

/// Отправка движения жителя: id, позиция, yaw, прошлая позиция, on_ground.
pub(super) type VillagerMove = (i32, [f64; 3], f32, [i64; 3], bool);

/// Отложенное рождение (`VillagerMakeLove.tryToGiveBirth`): нельзя спавнить
/// ребёнка под блокировкой жителей, поэтому запрос выполняется после цикла.
pub(super) struct Birth {
    pub(super) parent: i32,
    pub(super) partner: Option<i32>,
    pub(super) pos: [f64; 3],
    pub(super) kind: String,
    pub(super) bed: [i32; 3],
}

/// Вид торговца: обычный житель или странствующий торговец.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraderKind {
    Villager,
    Wandering,
}

#[chunkwake_units::own_unit]
impl TraderKind {
    pub fn entity_name(self) -> &'static str {
        match self {
            TraderKind::Villager => "minecraft:villager",
            TraderKind::Wandering => "minecraft:wandering_trader",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Offer {
    pub buy: (i32, i32),
    pub buy_b: Option<(i32, i32)>,
    /// Компоненты, которых требует каждая цена; 0 — подойдёт любой такой предмет.
    pub wants: [u32; 2],
    pub sell: Stack,
    pub uses: i32,
    pub max_uses: i32,
    pub xp: i32,
    pub price_mul: f32,
    pub demand: i32,
    /// `MerchantOffer.specialPriceDiff` (скидка героя и репутация).
    pub special_price: i32,
    /// `ItemStack.getMaxStackSize()` цены (верхняя граница `getModifiedCostCount`).
    pub max_stack: i32,
    /// `MerchantOffer.rewardExp`: выдавать ли опыт за сделку.
    pub reward_exp: bool,
    /// `Paper.IgnoreDiscounts`: не применять скидки репутации и героя.
    pub ignore_discounts: bool,
}

/// Сделка в `merchant_offers`.
pub(super) fn wire_offer(o: &Offer) -> inv::MerchantOffer {
    inv::MerchantOffer {
        // `writeToStream` шлёт `getItemCostA()` — базовую цену без
        // скидок; клиент сам применяет demand/priceMultiplier/diff.
        buy: o.buy,
        buy_b: o.buy_b,
        wants: o.wants,
        sell: Some(o.sell),
        out_of_stock: o.out_of_stock(),
        uses: o.uses,
        max_uses: o.max_uses,
        xp: o.xp,
        price_diff: o.special_price,
        price_mul: o.price_mul,
        demand: o.demand,
    }
}

/// `ItemCost.test`: предмет и нужные компоненты, без числа.
pub(super) fn pays(s: &Stack, item: i32, wants: u32) -> bool {
    s.item == item && crate::survival::components_satisfy(s.extra, wants)
}

#[chunkwake_units::own_unit]
impl Offer {
    pub(super) fn out_of_stock(&self) -> bool {
        self.uses >= self.max_uses
    }

    /// `MerchantOffer.satisfiedBy`: цена есть в слоте в нужном количестве.
    pub(super) fn satisfied(&self, a: Slot, b: Slot) -> bool {
        let check = |s: Slot, (item, count): (i32, i32), wants: u32| {
            s.is_some_and(|s| s.count >= count && pays(&s, item, wants))
        };
        if !check(a, (self.buy.0, self.price()), self.wants[0]) {
            return false;
        }
        match self.buy_b {
            Some(cost) => check(b, cost, self.wants[1]),
            None => true,
        }
    }

    /// `MerchantOffer.take`: списывает цену A (`getModifiedCostCount`) и B
    /// (сырое количество `ItemCost.count()`); `false` — стеков не хватает.
    pub(in crate::play) fn take(&self, a: &mut Slot, b: &mut Slot) -> bool {
        if !self.satisfied(*a, *b) {
            return false;
        }
        let shrink = |slot: &mut Slot, item: i32, count: i32| {
            if let Some(s) = slot
                && s.item == item
            {
                s.count -= count;
                if s.count <= 0 {
                    *slot = None;
                }
            }
        };
        shrink(a, self.buy.0, self.price());
        if let Some((item, count)) = self.buy_b {
            shrink(b, item, count);
        }
        true
    }

    pub(in crate::play) fn price(&self) -> i32 {
        // `MerchantOffer.getModifiedCostCount`: base + demand + specialPrice,
        // clamp(1..=предмет.getMaxStackSize()).
        let base = self.buy.1.max(1);
        let demand = ((base as f32 * self.demand as f32 * self.price_mul).floor() as i32).max(0);
        (base + demand + self.special_price).clamp(1, self.max_stack.max(1))
    }

    /// `Villager.updateSpecialPrices`: репутация и скидка героя деревни.
    pub(super) fn apply_special_prices(&mut self, amplifier: Option<u8>, reputation: i32) {
        // `resetSpecialPrices` сбрасывает diff, `ignoreDiscounts` пропускает скидки.
        self.special_price = 0;
        if self.ignore_discounts {
            return;
        }
        if reputation != 0 {
            // `addToSpecialPriceDiff(-floor(reputation * priceMultiplier))`.
            self.special_price -= (reputation as f32 * self.price_mul).floor() as i32;
        }
        if let Some(amplifier) = amplifier {
            let modifier = 0.3 + 0.0625 * f64::from(amplifier);
            let reduction = (modifier * f64::from(self.buy.1.max(1))).floor() as i32;
            self.special_price -= reduction.max(1);
        }
    }
}

/// `MerchantOffers.getRecipeFor`: подсказка `selectionHint > 0` проверяется
/// только сама (без fallback), иначе — первая подходящая сделка.
pub(super) fn merchant_recipe_for(
    offers: &[Offer],
    a: Slot,
    b: Slot,
    hint: usize,
) -> Option<usize> {
    if hint > 0 && hint < offers.len() {
        return offers.get(hint).filter(|o| o.satisfied(a, b)).map(|_| hint);
    }
    offers.iter().position(|o| o.satisfied(a, b))
}

#[derive(Clone, Debug)]
pub struct Villager {
    pub pos: [f64; 3],
    pub yaw: f32,
    pub uuid: Uuid,
    pub trader: TraderKind,
    pub kind: String,
    pub profession: String,
    pub level: i32,
    pub xp: i32,
    pub offers: Vec<Offer>,
    /// `WanderingTrader.DespawnDelay`: 0 - не исчезает.
    pub despawn_delay: i32,
    /// `WanderingTrader.WanderTarget`: цель прогулки.
    pub wander_target: Option<[i32; 3]>,
    /// `Mob.setHomeTo` торговца: центр и радиус, дальше которого не уходит.
    pub home_range: Option<([i32; 3], i32)>,
    /// `UseItemGoal`: пьёт зелье (`true`) или молоко, осталось тиков.
    pub drink: Option<(bool, i32)>,
    /// Игровое время последнего пополнения (`LastRestock`).
    pub last_restock: i64,
    /// `RestocksToday`.
    pub restocks_today: i32,
    /// `lastRestockCheckDay`: день последней проверки (сброс бюджета за день).
    pub last_restock_check_day: i64,
    /// Начал работу в этом тике: пополнение ждёт конца обхода.
    pub restock_due: bool,
    /// Последняя проверка рабочего блока (в игровых тиках).
    /// Занятое рабочее место; `None` — безработный или место потеряно.
    pub job_site: Option<[i32; 3]>,
    /// `POTENTIAL_JOB_SITE`: точка, к которой житель идёт для получения
    /// профессии (`GoToPotentialJobSite`, таймаут 1200 тиков).
    pub potential_job_site: Option<[i32; 3]>,
    pub potential_job_since: i64,
    /// Тик последней проверки профессии по точкам интереса.
    /// `AcquirePoi`: время следующего сканирования (jitter 20..40).
    pub last_job_check: i64,
    /// `JitteredLinearRetry`: недостижимые рабочие точки (точка → retry).
    pub failed_job_pois: std::collections::HashMap<[i32; 3], JobRetry>,
    pub custom_name: Option<String>,
    pub persistent: bool,
    /// `GiveGiftToHero.timeUntilNextGift`: тики до подарка.
    pub gift_timer: i32,
    /// `GiveGiftToHero`: пауза на поворот головы перед броском.
    pub gift_wait: Option<i32>,
    /// `GossipContainer`: UUID игрока -> значения `GossipType::ALL`.
    pub gossips: BTreeMap<u128, [i32; 5]>,
    /// `lastGossipDecayTime`.
    pub last_gossip_decay: i64,
    /// `Villager.lastTradedPlayer`: TRADE-слух и event 14 в следующем
    /// `customServerAiStep` (не сохраняется в NBT).
    pub last_traded_player: Option<Uuid>,
    /// `LivingEntity.health`.
    pub health: f32,
    /// Правки атрибутов (`/attribute`, NBT, плагины); без них пусто.
    pub attrs: Option<Box<crate::attributes::MobAttrs>>,
    /// `LivingEntity.activeEffects` (из торговли — `regeneration`).
    pub effects: Vec<crate::survival::Effect>,
    /// Текущее занятие по `villager_schedule`.
    pub activity: Activity,
    /// `MemoryModuleType.HOME`: занятая кровать.
    pub home: Option<[i32; 3]>,
    /// Точка, к которой идёт житель (`WalkTarget`).
    pub move_target: Option<[f64; 3]>,
    /// Скорость `WalkTarget` (0.0 — обычная прогулка).
    pub move_speed: f64,
    /// `WalkTarget.getCloseEnoughDist`: `reachedTarget` по Манхэттену.
    pub move_close: i32,
    /// `MoveToTargetSink.remainingCooldown`: до какого тика не двигаемся.
    pub path_cooldown: i64,
    /// `Behavior.endTimestamp` текущей сессии `MoveToTargetSink` (0 — нет).
    pub walk_deadline: i64,
    /// `MoveToTargetSink.lastTargetPos`: смена блока цели останавливает сессию.
    pub walk_target_cell: Option<[i32; 3]>,
    /// Последняя отправленная позиция (`VecDeltaCodec`).
    pub sent_pos: [i64; 3],
    pub sent_yaw: f32,
    /// `NoAI`: пробы и датапаки отключают мозг.
    pub no_ai: bool,
    /// Счётчик прогулки в `idle`.
    pub wander_timer: i32,
    /// `AcquirePoi(HOME)`: тик следующего поиска кровати (0 — ещё не было).
    pub last_home_check: i64,
    /// `LivingEntity.sleepingPos`: кровать, на которой спит житель.
    pub sleeping: Option<[i32; 3]>,
    /// `Entity.DATA_POSE`: 0 standing, 2 sleeping.
    pub pose: u8,
    /// `SleepInBed.nextOkStartTime`: 40 тиков после пробуждения.
    pub sleep_cooldown: i64,
    /// `MemoryModuleType.DOORS_TO_CLOSE`: открытые жителем двери.
    pub doors_to_close: Vec<[i32; 3]>,
    /// `MemoryModuleType.MEETING_POINT`: колокол на время `meet`.
    pub meeting_point: Option<[i32; 3]>,
    /// `MemoryModuleType.INTERACTION_TARGET`: UUID собеседника.
    pub interaction_target: Option<u128>,
    /// `Villager.lastGossipTime`: 1200 тиков между передачами слухов.
    pub last_gossip_time: i64,
    /// `LivingEntity.lastDamageStamp`: тик последнего урона (сырой источник).
    pub last_hurt_at: Option<i64>,
    /// `LivingEntity.lastDamageSource.getEntity`: uuid последнего обидчика.
    pub last_hurt_entity: Option<u128>,
    /// `LivingEntity.hurtTime`: до какого тика `wasHurtRecently` истинно.
    pub hurt_time: i64,
    /// `HURT_BY`: память `HurtBySensor` (скан раз в 20 тиков).
    pub hurt_by: bool,
    /// `HURT_BY_ENTITY`: память о живом обидчике.
    pub hurt_entity: Option<u128>,
    pub hurt_from: Option<[f64; 3]>,
    /// `NEAREST_HOSTILE`: ближайший видимый монстр (`VillagerHostilesSensor`).
    pub nearest_hostile: Option<[f64; 3]>,
    /// Тики следующих сканов `HurtBySensor`/`VillagerHostilesSensor`; 0 —
    /// скан ещё не назначен (первый со случайным сдвигом 0..19).
    pub hurt_scan_at: i64,
    pub hostile_scan_at: i64,
    /// `Activity.PANIC` активна (`VillagerPanicTrigger.start`).
    pub panicking: bool,
    /// `AgeableMob.age`: <0 ребёнок, >0 кулдаун размножения.
    pub age: i32,
    /// `Entity.tickCount`: тики жизни жителя (UseBonemeal-гейт `% 10`).
    pub tick_count: i64,
    /// `Villager.foodLevel`.
    pub food_level: i32,
    /// `MemoryModuleType.INTERACTION_TARGET` детской игры в салки.
    pub tag_target: Option<u128>,
    /// `SetRaidStatus`: текущая фаза рейда.
    pub raid_phase: RaidPhase,
    /// `MemoryModuleType.HIDING_PLACE`.
    pub hiding_place: Option<[i32; 3]>,
    /// `MemoryModuleType.NEAREST_BED` (сенсор кроватей у малышей).
    pub nearest_bed: Option<[i32; 3]>,
    pub jump_left: i32,
    pub jump_cooldown: i32,
    pub jump_phase: i32,
    pub jump_base_y: f64,
    /// `JumpOnBed.targetBed` (из `NEAREST_BED`).
    pub jump_target: Option<[i32; 3]>,
    /// `JumpOnBed.remainingTimeToReachBed`.
    pub jump_reach: i32,
    pub last_bed_check: i64,
    /// `Entity.onGround`: false в прыжке.
    pub airborne: bool,
    pub body: Body,
    /// `HarvestFarmland`: цель и пауза между действиями.
    pub farm_target: Option<[i32; 3]>,
    pub farm_cooldown: i64,
    /// `HarvestFarmland.validFarmlandAroundVillager`: снимок целей сессии.
    pub farm_valid: Vec<[i32; 3]>,
    /// `Behavior.endTimestamp`/`timeWorkedSoFar`: сессия 200 тиков
    /// (Harvest) или 80 (UseBonemeal); 0 — сессии нет.
    pub farm_deadline: i64,
    /// `UseBonemeal.lastBonemealingSession`: тик остановки сессии.
    pub last_bonemeal: i64,
    /// `InteractWith` с кошкой (`INTERACTION_TARGET`).
    pub cat_target: Option<[f64; 3]>,
    pub cat_timer: i32,
    /// Выбранная ветка `RunOne` и срок её действия.
    pub work_goal: WorkGoal,
    pub idle_goal: IdleGoal,
    pub meet_goal: MeetGoal,
    pub rest_goal: RestGoal,
    pub work_active: bool,
    /// `WorkAtPoi.lastCheck`: тик последнего успешного старта работы.
    pub work_cooldown: i64,
    /// `Behavior` по умолчанию: 60 тиков работы после успешного старта.
    /// `MemoryModuleType.LAST_WORKED_AT_POI`.
    pub last_worked_at: i64,
    /// `GoToWantedItem`: id предмета-сущности, к которому идёт житель.
    pub pickup_target: Option<i32>,
    pub stroll_cooldown: i64,
    /// `UseBonemeal.start/stop`: в основной руке костная мука во время сессии.
    pub bonemeal_holding: bool,
    pub branch_timer: i32,
    /// `LOOK_TARGET`: точка взгляда и пауза перед новым выбором.
    pub look_at: Option<[f64; 3]>,
    pub look_timer: i32,
    /// `SetLookAndInteract(PLAYER, 4)`: цель-игрок.
    pub player_target: Option<Uuid>,
    pub goal_timer: i32,
    /// `MemoryModuleType.BREED_TARGET` и время рождения.
    pub breed_target: Option<u128>,
    pub breed_partner: Option<i32>,
    pub breed_until: i64,
    /// Ухаживающий рядом: где он и в какой тик звал (`WALK_TARGET` партнёра).
    pub courted: Option<([f64; 3], i64)>,
    /// `InteractWithDoor` cooldown после закрытия двери.
    pub door_node: Option<[i32; 3]>,
    pub door_cooldown: i64,
    /// `AbstractVillager.inventory` (8 слотов).
    pub inventory: [Option<Stack>; 8],
    /// `ShowTradesToPlayer`: игрок, которому показываем сделки.
    pub show_player: Option<Uuid>,
    /// `Behavior.endTimestamp`: сессия длится 400..=1600 тиков.
    pub show_end: i64,
    pub show_items: Vec<Stack>,
    pub show_index: usize,
    pub show_cycle: i32,
    pub show_timer: i32,
    pub show_sent: Option<i32>,
    /// `ShowTradesToPlayer.playerItemStack`: предыдущий предмет в руке.
    pub show_held: Option<Stack>,
    /// `Mob.ambientSoundTime`: -80 после звука/удара, растёт каждый тик.
    pub ambient_timer: i32,
    /// `Villager.tradingPlayer`: игрок с открытым окном торговли.
    pub trading_player: Option<Uuid>,
    /// `LookAndFollowTradingPlayerSink` активен (для `stop`: стереть цели).
    pub trading_follow: bool,
    /// `MemoryModuleType.LAST_SLEPT`: когда заснул (для голема).
    pub last_slept: i64,
    /// `MemoryModuleType.LAST_WOKEN`: когда проснулся (`SleepInBed`).
    pub last_woken: i64,
    /// `GOLEM_DETECTED_RECENTLY`: до какого тика видел голема.
    pub golem_seen: i64,
    /// Узлы текущего шага (`Path.getPreviousNode`/`getNextNode`).
    pub path_from: Option<[i32; 3]>,
    pub path_to: Option<[i32; 3]>,
    /// `Path`: очередь узлов A* от текущей клетки до цели.
    pub nav_path: Vec<[i32; 3]>,
    /// Клетка, для которой построен `nav_path`.
    pub nav_goal: Option<[i32; 3]>,
    /// Когда перестроить путь (`PathNavigation.recomputePath`).
    pub nav_repath: i64,
    /// `CANT_REACH_WALK_TARGET_SINCE`: клетка цели и когда путь застрял.
    pub cant_reach_target: Option<[i32; 3]>,
    pub cant_reach_since: i64,
    /// `HEARD_BELL_TIME`: до какого тика житель прячется после звонка.
    pub bell_hide_until: i64,
    /// `SetHiddenState`: тики рядом с укрытием (до 4 — потом выход).
    pub hide_counter: i32,
    /// `CelebrateVillagersSurvivedRaid`: до какого тика идёт праздник.
    pub celebrate_until: i64,
    /// `SetClosestHomeAsWalkTarget`: время последнего поиска и кэш
    /// недостижимых домов (точка → до какого тика).
    pub last_home_scan: i64,
    pub failed_homes: std::collections::HashMap<[i32; 3], i64>,
}

/// Состояние окна торговли: к какому жителю и какая сделка выбрана.
#[chunkwake_units::own_unit]
impl Villager {
    /// `LivingEntity.addEffect`: сильнее — заменяет, равный — продлевает.
    pub(in crate::play) fn has_effect(&self, id: Option<i32>) -> bool {
        id.is_some_and(|id| self.effects.iter().any(|e| e.id == id))
    }

    pub(super) fn add_effect(&mut self, effect: crate::survival::Effect) {
        if let Some(old) = self.effects.iter_mut().find(|e| e.id == effect.id) {
            if effect.amplifier > old.amplifier
                || (effect.amplifier == old.amplifier && effect.duration > old.duration)
            {
                *old = effect;
            }
        } else {
            self.effects.push(effect);
        }
    }

    /// `Villager.updateSpecialPrices`: сброс скидок, репутация и герой.
    pub(super) fn update_special_prices(&mut self, amplifier: Option<u8>, reputation: i32) {
        for offer in &mut self.offers {
            offer.apply_special_prices(amplifier, reputation);
        }
    }

    /// `GossipContainer.add`: слияние, предел и отбрасывание значений < 2.
    pub(in crate::play) fn add_gossip(&mut self, target: u128, kind: GossipType, amount: i32) {
        let idx = kind.id();
        let old = self.gossips.get(&target).map_or(0, |v| v[idx]);
        let sum = old + amount;
        let mut value = if sum > kind.max() {
            old.max(kind.max())
        } else {
            sum
        };
        if value > kind.max() {
            value = kind.max();
        }
        let entry = self.gossips.entry(target).or_insert([0; 5]);
        if value < 2 {
            entry[idx] = 0;
            if entry.iter().all(|&v| v == 0) {
                self.gossips.remove(&target);
            }
        } else {
            entry[idx] = value;
        }
    }

    /// `Villager.onReputationEventFrom(ZOMBIE_VILLAGER_CURED)`: два слуха
    /// излечившему игроку.
    pub(in crate::play) fn cured_by(&mut self, player: u128) {
        self.add_gossip(player, GossipType::MajorPositive, 20);
        self.add_gossip(player, GossipType::MinorPositive, 25);
    }

    /// Кого житель невзлюбил: репутация не выше `limit`.
    pub(in crate::play) fn despised(&self, limit: i32) -> Vec<u128> {
        self.gossips
            .keys()
            .copied()
            .filter(|&who| self.reputation(who) <= limit)
            .collect()
    }

    /// `Villager.getPlayerReputation`: взвешенная сумма слухов.
    pub(in crate::play) fn reputation(&self, target: u128) -> i32 {
        self.gossips.get(&target).map_or(0, |values| {
            GossipType::ALL
                .iter()
                .map(|kind| values[kind.id()] * kind.weight())
                .sum()
        })
    }

    /// `Villager.maybeDecayGossip`: раз в 24000 тиков.
    pub(super) fn maybe_decay_gossip(&mut self, now: i64) {
        if self.last_gossip_decay == 0 {
            self.last_gossip_decay = now;
            return;
        }
        if now < self.last_gossip_decay + 24_000 {
            return;
        }
        self.gossips.retain(|_, values| {
            for kind in GossipType::ALL {
                let next = values[kind.id()] - kind.decay_per_day();
                values[kind.id()] = if next < 2 { 0 } else { next };
            }
            values.iter().any(|&v| v != 0)
        });
        self.last_gossip_decay = now;
    }
}

/// `GossipType` 26.3: вес, предел и суточный спад.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GossipType {
    MajorNegative,
    MinorNegative,
    MinorPositive,
    MajorPositive,
    Trading,
}

#[chunkwake_units::own_unit]
impl GossipType {
    pub const ALL: [GossipType; 5] = [
        GossipType::MajorNegative,
        GossipType::MinorNegative,
        GossipType::MinorPositive,
        GossipType::MajorPositive,
        GossipType::Trading,
    ];

    /// Индекс в массиве значений `Villager.gossips`.
    pub(super) fn id(self) -> usize {
        self as usize
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            GossipType::MajorNegative => "major_negative",
            GossipType::MinorNegative => "minor_negative",
            GossipType::MinorPositive => "minor_positive",
            GossipType::MajorPositive => "major_positive",
            GossipType::Trading => "trading",
        }
    }

    pub(super) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "major_negative" => GossipType::MajorNegative,
            "minor_negative" => GossipType::MinorNegative,
            "minor_positive" => GossipType::MinorPositive,
            "major_positive" => GossipType::MajorPositive,
            "trading" => GossipType::Trading,
            _ => return None,
        })
    }

    pub(super) fn weight(self) -> i32 {
        match self {
            GossipType::MajorNegative => -5,
            GossipType::MinorNegative => -1,
            GossipType::MinorPositive => 1,
            GossipType::MajorPositive => 5,
            GossipType::Trading => 1,
        }
    }

    pub(super) fn max(self) -> i32 {
        match self {
            GossipType::MajorNegative => 100,
            GossipType::MinorNegative => 200,
            GossipType::MinorPositive => 25,
            GossipType::MajorPositive => 20,
            GossipType::Trading => 25,
        }
    }

    pub(super) fn decay_per_day(self) -> i32 {
        match self {
            GossipType::MajorNegative => 10,
            GossipType::MinorNegative => 20,
            GossipType::MinorPositive => 1,
            GossipType::MajorPositive => 0,
            GossipType::Trading => 2,
        }
    }

    pub(super) fn decay_per_transfer(self) -> i32 {
        match self {
            GossipType::MajorNegative => 10,
            GossipType::MinorNegative => 20,
            GossipType::MinorPositive => 5,
            GossipType::MajorPositive => 20,
            GossipType::Trading => 20,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MerchantWindow {
    pub villager: i32,
    pub selected: Option<usize>,
}

/// Торговец плагина (`CraftMerchantCustom`): только сделки, без сущности.
#[derive(Default)]
pub struct PluginMerchant {
    pub offers: Vec<Offer>,
    pub trader: Option<Uuid>,
}
