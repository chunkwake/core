//! Сделки: предложения, пополнение, оплата.

use super::*;

/// Ответ жителя на щелчок.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::play) enum Talk {
    Trade,
    /// Без сделок: покачал головой, рука не взмахивает (`CONSUME`).
    Refuse,
    /// Детёныш: покачал головой, в статистику не идёт.
    Baby,
    Ignore,
}

#[own_unit]
impl PlayPlan {
    /// Строки сделки для Java (см. `Trades.recipe`).
    pub(super) fn offer_lines(&self, o: &Offer) -> String {
        let cost = |(item, count): (i32, i32), extra: u32| {
            let stack = Stack {
                item,
                count,
                damage: 0,
                extra,
            };
            crate::stack_nbt::to_line(stack, self.item_name(item))
        };
        format!(
            "{} {} {} {} {} {} {} {}\n{}\n{}\n{}",
            o.uses,
            o.max_uses,
            o.xp,
            o.price_mul,
            o.demand,
            o.special_price,
            u8::from(o.reward_exp),
            u8::from(o.ignore_discounts),
            cost(o.buy, o.wants[0]),
            o.buy_b.map_or_else(|| "-".into(), |b| cost(b, o.wants[1])),
            crate::stack_nbt::to_line(o.sell, self.item_name(o.sell.item)),
        )
    }

    pub(super) fn offer_from_lines(&self, text: &str) -> Option<Offer> {
        let lines: Vec<&str> = text.split('\n').collect();
        let [head, a, b, sell] = lines[..] else {
            return None;
        };
        let n: Vec<f64> = head.split(' ').filter_map(|v| v.parse().ok()).collect();
        let stack = |l: &str| crate::stack_nbt::from_line(l, |n| self.item_id(n));
        let buy = stack(a)?;
        let [uses, max_uses, xp, mul, demand, special, exp, ignore] = n[..] else {
            return None;
        };
        Some(Offer {
            buy: (buy.item, buy.count),
            buy_b: stack(b).map(|s| (s.item, s.count)),
            wants: [buy.extra, stack(b).map_or(0, |s| s.extra)],
            sell: stack(sell)?,
            uses: uses as i32,
            max_uses: max_uses as i32,
            xp: xp as i32,
            price_mul: mul as f32,
            demand: demand as i32,
            special_price: special as i32,
            max_stack: self.max_stack(buy.item),
            reward_exp: exp != 0.0,
            ignore_discounts: ignore != 0.0,
        })
    }

    pub(super) fn villager_token(&self, id: i32, trader: TraderKind) -> String {
        self.object_token(id, trader.entity_name())
    }

    /// `AbstractVillager.tryAcquireTrade`: `VillagerAcquireTradeEvent` на сделку.
    /// Звать без замка жителей.
    pub(super) fn acquire_trades(&self, id: i32, offers: Vec<Offer>) -> Vec<Offer> {
        if !self.event_listens(Event::VillagerAcquireTrade) {
            return offers;
        }
        let token = self.villager_token(id, TraderKind::Villager);
        offers
            .into_iter()
            .filter_map(|o| {
                let reply = self.sync_event(Event::VillagerAcquireTrade, || {
                    format!("{token}\n{}", self.offer_lines(&o))
                });
                match reply.as_deref() {
                    Some("c") => None,
                    Some(text) if !text.is_empty() => self.offer_from_lines(text),
                    _ => Some(o),
                }
            })
            .collect()
    }

    /// `PlayerTradeEvent`: `None` — отменено, иначе растить ли `uses` и давать
    /// ли опыт.
    pub(in crate::play) fn trade_event(
        &self,
        player: Uuid,
        id: i32,
        offer: &Offer,
    ) -> Option<(bool, bool)> {
        if id < 0 {
            let reply = self.sync_player_event(Event::PlayerPurchase, player, || {
                format!("{id}\n{}", self.offer_lines(offer))
            });
            return match reply.as_deref().map(str::trim) {
                Some("c") => None,
                Some(r) if r.len() == 3 => Some((r.starts_with('1'), r.ends_with('1'))),
                _ => Some((true, offer.reward_exp)),
            };
        }
        if !self.event_listens(Event::PlayerTrade) {
            return Some((true, offer.reward_exp));
        }
        let trader = self.sim().villagers.lock().unwrap().get(&id)?.trader;
        let reply = self.sync_player_event(Event::PlayerTrade, player, || {
            format!(
                "{}\n{}",
                self.villager_token(id, trader),
                self.offer_lines(offer)
            )
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            Some(r) if r.len() == 3 => Some((r.starts_with('1'), r.ends_with('1'))),
            _ => Some((true, offer.reward_exp)),
        }
    }

    /// Смена профессии после обхода жителей: `VillagerCareerChangeEvent`,
    /// затем данные и сделки. `None` — отменено или житель пропал.
    pub(super) fn change_career(
        &self,
        (id, profession, reason): (i32, String, &str),
    ) -> Option<(i32, String, String, i32)> {
        let mut profession = profession;
        let reply = self.sync_event(Event::VillagerCareer, || {
            format!(
                "{} {profession} {reason}",
                self.villager_token(id, TraderKind::Villager)
            )
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => return None,
            Some(own) if !own.is_empty() => own.clone_into(&mut profession),
            _ => {}
        }
        let (kind, pos) = {
            let mut villagers = self.sim().villagers.lock().unwrap();
            let v = villagers.get_mut(&id)?;
            v.profession.clone_from(&profession);
            v.xp = 0;
            v.level = 1;
            v.offers.clear();
            (v.kind.clone(), v.pos)
        };
        let offers = self.acquire_trades(id, self.offers_for(&profession, 1, &kind, pos));
        self.sim().villagers.lock().unwrap().get_mut(&id)?.offers = offers;
        Some((id, kind, profession, 1))
    }

    /// Жители, начавшие работу в этом тике: пополнение с событиями плагинов.
    pub(super) fn restock_due(&self, now: i64) {
        let due: Vec<(i32, Villager)> = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter_mut()
            .filter_map(|(&id, v)| std::mem::take(&mut v.restock_due).then(|| (id, v.clone())))
            .collect();
        for (id, mut v) in due {
            self.try_restock(id, &mut v, now);
            if let Some(live) = self.sim().villagers.lock().unwrap().get_mut(&id) {
                live.offers = v.offers;
                live.last_restock = v.last_restock;
                live.last_restock_check_day = v.last_restock_check_day;
                live.restocks_today = v.restocks_today;
            }
        }
    }

    /// `Villager.shouldRestock` + `restock` (на старте `WorkAtPoi`).
    pub(super) fn try_restock(&self, id: i32, v: &mut Villager, now: i64) {
        let mut cancelled = |v: &Villager, o: &Offer| {
            let Some(reply) = self.sync_event(Event::VillagerReplenish, || {
                replenish_event_arg(
                    self.active_dim().key(),
                    id,
                    v.uuid,
                    v.trader.entity_name(),
                    v.pos,
                    v.yaw,
                    o,
                    |item| self.item_name(item),
                )
            }) else {
                return false;
            };
            reply.trim() == "c"
        };
        let mut update_prices = |v: &mut Villager| {
            if let Some(player) = v.trading_player {
                let amplifier = self.hero_amplifier(player);
                let reputation = v.reputation(player.as_u128());
                v.update_special_prices(amplifier, reputation);
            }
        };
        restock_trades(v, now, &mut cancelled, &mut update_prices);
    }

    /// Сделки жителя или торговца плагина (номер меньше нуля).
    pub(super) fn with_offers<R>(
        &self,
        id: i32,
        f: impl FnOnce(&mut Vec<Offer>) -> R,
    ) -> Option<R> {
        if id < 0 {
            let mut merchants = self.merchants.lock().unwrap();
            return merchants.get_mut(&id).map(|m| f(&mut m.offers));
        }
        let mut villagers = self.sim().villagers.lock().unwrap();
        villagers.get_mut(&id).map(|v| f(&mut v.offers))
    }

    /// Запросы `Merchant` плагина: `new`, `free <id>`, `get <id>` → игрок и
    /// по четыре строки на сделку, `set <id>\n<строки>`.
    pub(in crate::play) fn merchant_request(&self, line: &str) -> String {
        let (head, rest) = line.split_once('\n').unwrap_or((line, ""));
        let mut f = head.split(' ');
        let op = f.next().unwrap_or("");
        let id = f.next().and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        match op {
            "new" => {
                let id = self.next_merchant.fetch_sub(1, Ordering::Relaxed);
                self.merchants
                    .lock()
                    .unwrap()
                    .insert(id, PluginMerchant::default());
                id.to_string()
            }
            "free" => {
                self.merchants.lock().unwrap().remove(&id);
                String::new()
            }
            "get" => {
                let merchants = self.merchants.lock().unwrap();
                let Some(m) = merchants.get(&id) else {
                    return String::new();
                };
                let mut out = m.trader.map_or_else(|| "-".to_owned(), |u| u.to_string());
                for o in &m.offers {
                    out.push('\n');
                    out.push_str(&self.offer_lines(o));
                }
                out
            }
            "set" => {
                let lines: Vec<&str> = rest.split('\n').filter(|l| !l.is_empty()).collect();
                let offers: Option<Vec<Offer>> = lines
                    .chunks(4)
                    .map(|c| self.offer_from_lines(&c.join("\n")))
                    .collect();
                let Some(offers) = offers else {
                    return "0".into();
                };
                u8::from(self.with_offers(id, |o| *o = offers).is_some()).to_string()
            }
            _ => {
                unknown_request("merchant", line);
                String::new()
            }
        }
    }

    pub(super) fn type_of(&self, trader: TraderKind) -> Option<i32> {
        self.survival
            .entity_types
            .get(trader.entity_name())
            .copied()
    }

    pub(in crate::play) fn profession_id(&self, name: &str) -> i32 {
        self.survival
            .villager_professions
            .get(name)
            .copied()
            .unwrap_or(0)
    }

    /// `Villager.updateTrades`: сделки одного уровня `level`. Прежние жители
    /// набирают по пути, а вызванному сразу пятым достаётся только пятый.
    pub(super) fn offers_for(
        &self,
        profession: &str,
        level: i32,
        kind: &str,
        origin: [f64; 3],
    ) -> Vec<Offer> {
        if profession == "minecraft:none" {
            return Vec::new();
        }
        if profession == "minecraft:wandering_trader" {
            return self.wandering_offers(kind, origin);
        }
        self.offers_for_level(profession, level.max(1), kind, origin)
    }

    /// Сделки для диапазона уровней (при повышении уровня добавляются
    /// только новые).
    pub(super) fn offers_for_levels(
        &self,
        profession: &str,
        from: i32,
        to: i32,
        kind: &str,
        origin: [f64; 3],
    ) -> Vec<Offer> {
        let mut out = Vec::new();
        for level in from.max(1)..=to.max(1) {
            out.extend(self.offers_for_level(profession, level, kind, origin));
        }
        out
    }

    /// Один `TradeSet` уровня: `amount` сделок без повторов, если
    /// `allow_duplicates` не задан.
    pub(super) fn offers_for_level(
        &self,
        profession: &str,
        level: i32,
        kind: &str,
        origin: [f64; 3],
    ) -> Vec<Offer> {
        let short = profession.strip_prefix("minecraft:").unwrap_or(profession);
        let Some(set) = self.survival.trades.set(short, level) else {
            return Vec::new();
        };
        self.offers_from_set(set, kind, origin)
    }

    /// `addOffersFromTradeSet`: до `amount` случайных сделок из набора
    /// (`tryAcquireTrade`: пустой оффер не добавляется и убирается из пула).
    pub(super) fn offers_from_set(
        &self,
        set: &chunkwake_data::trades::TradeSetDef,
        kind: &str,
        origin: [f64; 3],
    ) -> Vec<Offer> {
        let allowed: Vec<&String> = set
            .trades
            .iter()
            .filter(|id| {
                self.survival.trades.defs.get(*id).is_some_and(|def| {
                    !def.unsupported
                        && def
                            .variants
                            .as_ref()
                            .is_none_or(|variants| variants.iter().any(|v| v == kind))
                })
            })
            .collect();
        if allowed.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut pool = allowed.clone();
        while (out.len() as i32) < set.amount {
            if pool.is_empty() {
                break;
            }
            let index = rand::random::<usize>() % pool.len();
            let id = pool[index];
            match self
                .survival
                .trades
                .defs
                .get(id)
                .and_then(|def| self.offer_from_def(def, origin))
            {
                Some(offer) => {
                    out.push(offer);
                    if !set.allow_duplicates {
                        pool.remove(index);
                    }
                }
                None => {
                    pool.remove(index);
                }
            }
        }
        out
    }

    /// `VillagerTrade.getOffer`: предметы, цена, `max_uses`, `xp` и
    /// зачарование из `given_item_modifier`.
    pub(super) fn offer_from_def(
        &self,
        def: &chunkwake_data::trades::TradeDef,
        origin: [f64; 3],
    ) -> Option<Offer> {
        let buy_item = self.item_id(&def.wants.id)?;
        let sell_item = self.item_id(&def.gives.id)?;
        let mut sell = Stack::new(sell_item, def.gives.count.max(1));
        let mut extra = chunkwake_protocol::components::Extra::default();
        let mut decorated = false;
        let mut extra_cost = 0i32;
        if let Some(spec) = &def.enchant {
            let defs = &self.survival.enchanting.defs;
            let mut rng = rand::thread_rng();
            let enchants: Vec<(i32, i32)>;
            if spec.random {
                // `EnchantRandomlyFunction.run`: равномерный выбор из
                // `options`, затем `nextInt(minLevel, maxLevel)`.
                let book = def.gives.id == "minecraft:book";
                let check = !book && spec.only_compatible;
                let pool: Vec<&chunkwake_data::enchanting::EnchantDef> = defs
                    .iter()
                    .filter(|d| {
                        (spec.options.is_empty() || spec.options.iter().any(|n| n == &d.name))
                            && (!check || d.supported.contains(&def.gives.id))
                    })
                    .collect();
                let ench = *pool.get(rng.gen_range(0..pool.len()))?;
                let level = rng.gen_range(1..=ench.max_level.max(1));
                if spec.include_cost {
                    // `enchantItem`: 2 + nextInt(5 + level*10) + 3*level;
                    // `#double_trade_price` удваивает `additional_trade_cost`.
                    let mut cost = random_enchant_cost(level, rng.gen_range(0..5 + level * 10));
                    if def.double_price.iter().any(|name| name == &ench.name) {
                        cost *= 2;
                    }
                    extra_cost = cost;
                }
                enchants = vec![(ench.id, level)];
            } else {
                // `EnchantWithLevelsFunction.run`: `EnchantmentHelper.enchantItem`
                // по стоимости из `levels`, затем `additional_trade_cost`.
                let enchantable = *self.survival.enchanting.enchantable.get(&def.gives.id)?;
                let (min, max) = spec.levels.unwrap_or((1, 1));
                let level_cost = rng.gen_range(min..=max.max(min));
                enchants = select_enchantments(
                    defs,
                    &spec.options,
                    &def.gives.id,
                    enchantable,
                    level_cost,
                    &mut rng,
                );
                // `filtered` с `on_fail: discard`: без чар сделки нет.
                if enchants.is_empty() {
                    return None;
                }
                if spec.include_cost {
                    extra_cost = level_cost;
                }
            }
            if def.gives.id == "minecraft:enchanted_book" || def.gives.id == "minecraft:book" {
                extra.stored = enchants;
            } else {
                extra.enchantments = enchants;
            }
            decorated = true;
        }
        // `ExplorationMapFunction`: ближайшая структура тега в радиусе
        // `search_radius` чанков с пропуском отмеченных (`skip_existing`),
        // карта с `map_id` и значком `+` нужного типа (`map_decoration_type`).
        if let Some(spec) = &def.exploration {
            let origin = [
                origin[0].floor() as i32,
                origin[1].floor() as i32,
                origin[2].floor() as i32,
            ];
            let pos = self.exploration_map_structure(
                &spec.destination,
                origin,
                spec.search_radius,
                spec.skip_existing,
            )?;
            let decoration = *self.survival.map_decorations.get(&spec.decoration)?;
            let map_id = self.create_map(pos[0], pos[2], spec.zoom, true, true);
            self.add_map_target(map_id, decoration, pos[0], pos[2], "+");
            self.claim_map_structure(pos);
            extra.map_id = Some(map_id);
            decorated = true;
        }
        // `SetRandomDyesFunction`: случайные красители, смешанные как
        // `DyedItemColor.applyDyes`.
        let mut rng = rand::thread_rng();
        if let Some(provider) = &def.dyes {
            let count = sample_int(provider, &mut rng).max(0);
            if count > 0 {
                let palette = chunkwake_protocol::components::DYE_COLORS;
                let mut dyes = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    let index = rand::random::<usize>() % palette.len();
                    dyes.push(dye_color(&format!("minecraft:{}_dye", palette[index]))?);
                }
                extra.dyed_color = mix_dyes(extra.dyed_color, &dyes);
                decorated = true;
            }
        }
        // `SetPotionFunction` / `SetRandomPotionFunction`: id зелья в
        // `potion_contents`; эффекты клиент берёт из реестра.
        if let Some(name) = &def.potion {
            extra.potion = Some(chunkwake_protocol::components::potion_id(name)?);
            decorated = true;
        } else if let Some(options) = &def.random_potion {
            let name = options.get(rand::random::<usize>() % options.len())?;
            extra.potion = Some(chunkwake_protocol::components::potion_id(name)?);
            decorated = true;
        }
        // `SetStewEffectFunction`: одна случайная запись; длительность в
        // секундах, кроме мгновенных эффектов, умножается на 20.
        if !def.stew.is_empty() {
            let (name, provider) = &def.stew[rand::random::<usize>() % def.stew.len()];
            let effect = chunkwake_protocol::components::effect_id(name)?;
            let mut duration = sample_int(provider, &mut rng);
            if !crate::survival::is_instant_effect(name) {
                duration *= 20;
            }
            extra.suspicious = vec![chunkwake_protocol::components::PotionEffect {
                effect,
                amplifier: 0,
                duration,
                ambient: false,
                show_particles: true,
                show_icon: true,
            }];
            decorated = true;
        }
        if decorated {
            sell.extra = chunkwake_protocol::components::intern(extra);
        }
        // `TradeCost.toItemCost`: count + additionalCost, зажатый до
        // `getDefaultMaxStackSize` предмета.
        let max_stack = self
            .survival
            .items
            .get(buy_item as usize)
            .map_or(64, |info| i32::from(info.max_stack));
        let buy = (def.wants.count.max(0) + extra_cost).min(max_stack.max(1));
        if buy < 1 {
            return None;
        }
        Some(Offer {
            buy: (buy_item, buy),
            buy_b: def
                .additional
                .as_ref()
                .and_then(|item| Some((self.item_id(&item.id)?, item.count.max(1)))),
            wants: [0; 2],
            sell,
            uses: 0,
            max_uses: def.max_uses.max(1),
            xp: def.xp.max(0),
            price_mul: def.price_mul,
            demand: 0,
            special_price: 0,
            max_stack: max_stack.max(1),
            reward_exp: true,
            ignore_discounts: false,
        })
    }

    /// `Villager.startTrading`: обновить скидки героя деревни.
    pub(super) fn hero_amplifier(&self, uuid: Uuid) -> Option<u8> {
        let id = *self.survival.effects.get("minecraft:hero_of_the_village")?;
        let live = self.live.lock().unwrap();
        live.get(&uuid)?
            .effects
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.amplifier)
    }

    /// `WanderingTrader`: его исход клиент не предсказывает.
    pub(in crate::play) fn is_wandering_trader(&self, id: i32) -> bool {
        let villagers = self.sim().villagers.lock().unwrap();
        villagers
            .get(&id)
            .is_some_and(|v| v.trader == TraderKind::Wandering)
    }

    /// `Mob.checkAndHandleImportantInteractions`: бирка и яйцо призыва.
    /// `Some(тратить)` — клик на них и кончился.
    pub(in crate::play) fn villager_item(
        &self,
        player: Uuid,
        id: i32,
        stack: Slot,
    ) -> Option<bool> {
        let held = stack?;
        let (uuid, trader, pos, kind) = {
            let villagers = self.sim().villagers.lock().unwrap();
            let v = villagers.get(&id).filter(|v| v.alive())?;
            (v.uuid, v.trader, v.pos, v.kind.clone())
        };
        let item = self.item_name(held.item);
        if item == "minecraft:name_tag" {
            let components = chunkwake_protocol::components::get(held.extra);
            let own = components.custom_name.clone()?;
            let Some(named) = self.name_event(player, id, stack) else {
                return Some(false);
            };
            let json = named.map_or(own, |n| n.1);
            let name = serde_json::from_str::<serde_json::Value>(&json)
                .unwrap_or(serde_json::Value::String(json));
            self.edit_shared(id, |s| s.name = Some(crate::stack_nbt::json_to_tag(&name)));
            self.note_spawned(id, uuid, true);
            return Some(true);
        }
        if trader != TraderKind::Villager || item != "minecraft:villager_spawn_egg" {
            return None;
        }
        // `Villager.getBreedOffspring`: наполовину порода здешняя.
        let local = self.villager_type_at(pos).to_owned();
        let kind = if rand::random::<bool>() { local } else { kind };
        let child = self.summon_trader(TraderKind::Villager, pos, None)?;
        if let Some(c) = self.sim().villagers.lock().unwrap().get_mut(&child) {
            c.age = -24_000;
            c.kind = kind;
            c.offers.clear();
        }
        let baby = [(16, play::Meta::Bool(true))];
        self.hub.send_about(
            child,
            play::entity_meta(self.ids.set_entity_data, child, &baby),
        );
        Some(true)
    }

    /// `Villager.mobInteract`: станет ли житель торговать.
    ///
    /// Мёртвый, спящий и занятый другим игроком не отзываются, ребёнок и
    /// житель без сделок качают головой.
    pub(in crate::play) fn villager_talk(&self, id: i32) -> Talk {
        if id < 0 {
            return Talk::Trade;
        }
        let (pos, baby) = {
            let villagers = self.sim().villagers.lock().unwrap();
            let Some(v) = villagers.get(&id) else {
                return Talk::Ignore;
            };
            let busy = v.trading_player;
            if !v.alive()
                || v.sleeping.is_some()
                || busy.is_some_and(|p| self.live.lock().unwrap().contains_key(&p))
            {
                return Talk::Ignore;
            }
            let baby = v.age < 0;
            if v.trader == TraderKind::Wandering {
                return if baby { Talk::Ignore } else { Talk::Trade };
            }
            if !baby && !v.offers.is_empty() {
                return Talk::Trade;
            }
            (v.pos, baby)
        };
        // `setUnhappy`: счётчик качания головой и звук отказа.
        let shake = [(18, play::Meta::Int(40))];
        self.hub
            .send_about(id, play::entity_meta(self.ids.set_entity_data, id, &shake));
        let voice = if baby { 1.5 } else { 1.0 };
        let pitch = (rand::random::<f32>() - rand::random::<f32>()) * 0.2 + voice;
        let source = crate::sounds::NEUTRAL;
        self.play_sound(
            None,
            "minecraft:entity.villager.no",
            source,
            pos,
            1.0,
            pitch,
        );
        if baby { Talk::Baby } else { Talk::Refuse }
    }

    /// `ClientboundMerchantOffersPacket` для окна.
    pub(in crate::play) fn villager_offers_packet(
        &self,
        window: i32,
        id: i32,
        uuid: Uuid,
    ) -> Option<Vec<u8>> {
        if id < 0 {
            let offers: Vec<inv::MerchantOffer> =
                self.with_offers(id, |o| o.iter().map(wire_offer).collect())?;
            return Some(inv::merchant_offers(
                self.ids.merchant_offers,
                window,
                &offers,
                1,
                0,
                false,
                false,
            ));
        }
        let amplifier = self.hero_amplifier(uuid);
        let mut villagers = self.sim().villagers.lock().unwrap();
        let v = villagers.get_mut(&id)?;
        // `Villager.startTrading` считает скидки; у странствующего торговца
        // их нет (`updateSpecialPrices` объявлен только в `Villager`).
        let wandering = v.trader == TraderKind::Wandering;
        if !wandering {
            let reputation = v.reputation(uuid.as_u128());
            v.update_special_prices(amplifier, reputation);
        }
        let offers: Vec<inv::MerchantOffer> = v.offers.iter().map(wire_offer).collect();
        // `openTradingScreen(..., level)`: у торговца уровень 1,
        // `showProgressBar`/`canRestock` — false (у жителя — true).
        let (level, xp) = if wandering { (1, 0) } else { (v.level, v.xp) };
        Some(inv::merchant_offers(
            self.ids.merchant_offers,
            window,
            &offers,
            level,
            xp,
            !wandering,
            !wandering,
        ))
    }

    /// Сделка жителя по индексу.
    pub(in crate::play) fn villager_offer(&self, id: i32, idx: usize) -> Option<Offer> {
        self.with_offers(id, |offers| offers.get(idx).copied())?
    }

    /// Уровень и число сделок: по ним видно, что список устарел.
    pub(in crate::play) fn villager_level(&self, id: i32) -> (i32, usize) {
        let villagers = self.sim().villagers.lock().unwrap();
        villagers
            .get(&id)
            .map_or((0, 0), |v| (v.level, v.offers.len()))
    }

    /// `MerchantMenu.tryMoveItems`: щелчок по сделке возвращает прошлую
    /// оплату в инвентарь и кладёт новую.
    pub(in crate::play) fn move_payment(
        &self,
        m: MerchantWindow,
        inv: &mut [Slot],
        pay: &mut [Slot],
    ) {
        let Some(offer) = m.selected.and_then(|i| self.villager_offer(m.villager, i)) else {
            return;
        };
        for slot in pay.iter_mut().take(2) {
            let Some(mut old) = slot.take() else {
                continue;
            };
            let max = self.max_stack(old.item);
            // `moveItemStackTo(…, 3, 39, true)`: с конца пояса, сначала к таким же.
            for merge in [true, false] {
                for held in inv[9..45].iter_mut().rev() {
                    match held {
                        Some(s) if merge && s.same_kind(&old) && s.count < max => {
                            let n = old.count.min(max - s.count);
                            s.count += n;
                            old.count -= n;
                        }
                        None if !merge && old.count > 0 => {
                            *held = Some(old);
                            old.count = 0;
                        }
                        _ => {}
                    }
                }
            }
            if old.count > 0 {
                *slot = Some(old);
                return;
            }
        }
        let costs = [Some(offer.buy), offer.buy_b];
        for (slot, cost) in costs.into_iter().enumerate() {
            let Some((item, _)) = cost else { continue };
            for held in &mut inv[9..45] {
                let Some(s) = held.filter(|s| pays(s, item, offer.wants[slot])) else {
                    continue;
                };
                let have = pay[slot].map_or(0, |p| p.count);
                if pay[slot].is_some_and(|p| !p.same_kind(&s)) {
                    continue;
                }
                let max = self.max_stack(s.item);
                let n = s.count.min(max - have);
                pay[slot] = Some(Stack {
                    count: have + n,
                    ..s
                });
                *held = (s.count > n).then_some(Stack {
                    count: s.count - n,
                    ..s
                });
                if have + n >= max {
                    break;
                }
            }
        }
    }

    pub(in crate::play) fn merchant_match(
        &self,
        m: MerchantWindow,
        slots: &[Slot],
    ) -> Option<usize> {
        // `MerchantContainer.updateSellItem`: если слот 0 пуст, оплата
        // берётся из слота 1 (`stackB` тогда пуст).
        let (a, b) = if slots.first().copied().flatten().is_none() {
            (*slots.get(1)?, None)
        } else {
            (*slots.first()?, *slots.get(1)?)
        };
        let hint = m.selected.unwrap_or(0);
        self.with_offers(m.villager, |offers| {
            let mut idx = merchant_recipe_for(offers, a, b, hint);
            // `updateSellItem`: если сделка не найдена или распродана, ваниль
            // повторяет поиск с переставленными стеками.
            if idx.is_none_or(|i| offers[i].out_of_stock())
                && let Some(swapped) = merchant_recipe_for(offers, b, a, hint)
            {
                idx = Some(swapped);
            }
            idx.filter(|&i| !offers[i].out_of_stock())
        })?
    }

    /// Результат обмена для слота 2 (`MerchantOffer.assemble`).
    pub(in crate::play) fn merchant_result(&self, m: MerchantWindow, slots: &[Slot]) -> Slot {
        let idx = self.merchant_match(m, slots)?;
        self.villager_offer(m.villager, idx).map(|o| o.sell)
    }

    /// `MerchantResultSlot.onTake`: `uses += 1`, `Xp += xp`, уровень по
    /// порогам. Возвращает `(сделка, сменился ли уровень)`.
    pub(in crate::play) fn notify_trade(
        &self,
        id: i32,
        idx: usize,
        player: Uuid,
        uses: bool,
        reward_exp: bool,
        quick: bool,
    ) -> Option<(Offer, bool)> {
        if id < 0 {
            // `MinecraftMerchant.processTrade`: опыт падает у покупателя.
            let offer = self.with_offers(id, |offers| {
                let o = offers.get_mut(idx)?;
                o.uses += i32::from(uses);
                Some(*o)
            })??;
            if reward_exp && let Some((pos, _, _)) = self.player_at(player) {
                self.spawn_orbs_with(
                    pos,
                    offer.xp,
                    crate::orbs::REASON_VILLAGER_TRADE,
                    Some(player),
                    None,
                );
            }
            return Some((offer, false));
        }
        let amplifier = self.hero_amplifier(player);
        let mut villagers = self.sim().villagers.lock().unwrap();
        let v = villagers.get_mut(&id)?;
        let offer = *v.offers.get(idx)?;
        if uses && let Some(o) = v.offers.get_mut(idx) {
            o.uses += 1;
        }
        // `Villager.rewardTradeXp`: Xp += xp, затем ровно один уровень при
        // `shouldIncreaseLevel`; у странствующего торговца уровня/опыта нет.
        let wandering = v.trader == TraderKind::Wandering;
        if !wandering {
            // `onReputationEvent(TRADE, lastTradedPlayer)` выполняется в
            // следующем `customServerAiStep`.
            v.last_traded_player = Some(player);
        }
        let leveled = if wandering {
            false
        } else {
            v.xp += offer.xp;
            let leveled = should_increase_level(v.level, v.xp);
            if leveled {
                v.level += 1;
                // `increaseMerchantCareer` -> `updateTrades(level)`: сделки
                // только нового уровня (`VillagerProfession.getTrades`) и
                // пересчёт скидок для текущего торговца.
                // `increaseMerchantCareer`: регенерация на 200 тиков.
                if let Some(id) = self.survival.effects.get("minecraft:regeneration").copied() {
                    v.add_effect(crate::survival::Effect::plain(id, 0, 200));
                }
            }
            leveled
        };
        let pos = v.pos;
        let career = (v.profession.clone(), v.level, v.kind.clone());
        // `AbstractVillager.notifyTrade`: `ambientSoundTime = -interval`.
        v.ambient_timer = -80;
        drop(villagers);
        if leveled {
            let (profession, level, kind) = career;
            let fresh = self.offers_for_levels(&profession, level, level, &kind, pos);
            let fresh = self.acquire_trades(id, fresh);
            if let Some(v) = self.sim().villagers.lock().unwrap().get_mut(&id) {
                v.offers.extend(fresh);
                let reputation = v.reputation(player.as_u128());
                v.update_special_prices(amplifier, reputation);
            }
        }
        // `MerchantMenu.playTradeSound` звучит только из `quickMoveStack`.
        if quick {
            self.play_sound(
                None,
                notify_trade_sound(wandering),
                crate::sounds::NEUTRAL,
                pos,
                1.0,
                1.0,
            );
        }
        if reward_exp {
            self.spawn_orbs_with(
                [pos[0], pos[1] + 0.5, pos[2]],
                trade_xp_orb(rand::random::<i32>(), leveled),
                crate::orbs::REASON_VILLAGER_TRADE,
                Some(player),
                None,
            );
        }
        Some((offer, leveled))
    }

    /// `AbstractVillager.notifyTradeUpdated`: `entity.villager.yes` при
    /// валидном результате и `entity.villager.no` при пустом; не чаще, чем
    /// через 20 тиков после сброса ambient (`-80 + 20`).
    pub(in crate::play) fn notify_trade_updated(&self, id: i32, valid: bool) {
        let mut villagers = self.sim().villagers.lock().unwrap();
        let Some(v) = villagers.get_mut(&id) else {
            return;
        };
        if v.ambient_timer <= -60 {
            return;
        }
        v.ambient_timer = -80;
        let pos = v.pos;
        let pitch = villager_voice_pitch(v);
        let wandering = v.trader == TraderKind::Wandering;
        drop(villagers);
        self.play_sound(
            None,
            trade_updated_sound(wandering, valid),
            crate::sounds::NEUTRAL,
            pos,
            1.0,
            pitch,
        );
    }

    /// `Villager.setTradingPlayer`: открыто/закрыто окно торговли.
    pub(in crate::play) fn set_villager_trading(&self, id: i32, player: Option<Uuid>) {
        if id < 0 {
            if let Some(m) = self.merchants.lock().unwrap().get_mut(&id) {
                m.trader = player;
            }
            return;
        }
        if let Some(v) = self.sim().villagers.lock().unwrap().get_mut(&id) {
            v.trading_player = player;
        }
    }

    /// Отключение игрока: сбросить его торговые окна.
    pub(in crate::play) fn clear_trading_player(&self, uuid: Uuid) {
        for m in self.merchants.lock().unwrap().values_mut() {
            if m.trader == Some(uuid) {
                m.trader = None;
            }
        }
        for v in self.sim().villagers.lock().unwrap().values_mut() {
            if v.trading_player == Some(uuid) {
                v.trading_player = None;
            }
        }
    }
}

/// `ContextIntProvider`: число для `set_random_dyes` и длительности эффекта
/// подозрительного супа.
pub(super) fn sample_int(
    provider: &chunkwake_data::trades::IntProvider,
    rng: &mut impl Rng,
) -> i32 {
    use chunkwake_data::trades::IntProvider;
    match provider {
        IntProvider::Constant(n) => *n,
        IntProvider::Uniform { min, max } => rng.gen_range(*min..=*max),
        IntProvider::Binomial { n, p } => {
            let mut hits = 0;
            for _ in 0..(*n).max(0) {
                if rng.gen_range(0.0..1.0f32) < *p {
                    hits += 1;
                }
            }
            hits
        }
        IntProvider::Add(list) => list.iter().map(|p| sample_int(p, rng)).sum(),
    }
}

/// `DyedItemColor.applyDyes`: средний цвет красителей и ванильное осветление.
pub(super) fn mix_dyes(existing: Option<i32>, dyes: &[i32]) -> Option<i32> {
    fn add(rgb: i32, sums: &mut [i32; 3], count: &mut i32, max_sum: &mut i32) {
        let r = (rgb >> 16) & 0xff;
        let g = (rgb >> 8) & 0xff;
        let b = rgb & 0xff;
        sums[0] += r;
        sums[1] += g;
        sums[2] += b;
        *max_sum += r.max(g).max(b);
        *count += 1;
    }
    let (mut sums, mut count, mut max_sum) = ([0i32; 3], 0i32, 0i32);
    if let Some(rgb) = existing {
        add(rgb, &mut sums, &mut count, &mut max_sum);
    }
    for &rgb in dyes {
        add(rgb, &mut sums, &mut count, &mut max_sum);
    }
    if count == 0 {
        return None;
    }
    let avg = [sums[0] / count, sums[1] / count, sums[2] / count];
    let f = max_sum as f32 / count as f32;
    let f1 = avg[0].max(avg[1]).max(avg[2]) as f32;
    let scale = if f1 > 0.0 { f / f1 } else { 0.0 };
    let channel = |c: i32| (c as f32 * scale) as i32;
    Some((channel(avg[0]) << 16) | (channel(avg[1]) << 8) | channel(avg[2]))
}
