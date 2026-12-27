//! События игрока, окон и сервера для плагинов (номера 101–169).
//!
//! Всё синхронное ждёт ответа плагинов, поэтому вызывать только без замков.
//! Без слушателей цена — проверка одного бита.

use super::*;
use crate::live::Event;

/// Что видел прошлый тик сессии: события разницы состояния (`ServerPlayer.doTick`,
/// `LivingEntity.detectEquipmentUpdates`, слушатель контейнера).
pub(super) struct Watch {
    level: Option<i32>,
    slots: [Slot; 46],
    equipment: [Slot; 6],
    sleep: i32,
    /// Последние биты `player_input`.
    pub(super) input: Option<u8>,
    /// Сколько тиков используется предмет (`getTicksUsingItem`).
    pub(super) use_ticks: u32,
    /// Предмет в руках не даёт вибраций при использовании.
    pub(super) silent_use: bool,
}

impl Default for Watch {
    fn default() -> Self {
        Self {
            level: None,
            slots: [None; 46],
            equipment: [None; 6],
            sleep: 0,
            input: None,
            use_ticks: 0,
            silent_use: false,
        }
    }
}

/// За кем следит камера игрока (`/spectate`, `spectator_action`).
static CAMERAS: std::sync::LazyLock<Mutex<FastMap<Uuid, i32>>> =
    std::sync::LazyLock::new(Default::default);

/// `EquipmentSlot` Bukkit в порядке `net.minecraft…EquipmentSlot` игрока.
const EQUIPMENT: [&str; 6] = ["HAND", "OFF_HAND", "FEET", "LEGS", "CHEST", "HEAD"];

/// Входы и результат последнего вызова `Prepare*` игрока: событие зовётся на
/// смену входов, правка плагина держится, пока они те же.
type Prepared = (Vec<Slot>, String, Slot, i32);

static PREPARED: std::sync::LazyLock<Mutex<FastMap<(Uuid, u8), Prepared>>> =
    std::sync::LazyLock::new(Default::default);

const PREPARE_CRAFT: u8 = 0;
const PREPARE_ANVIL: u8 = 1;
const PREPARE_SMITHING: u8 = 2;

#[own_unit]
impl PlayPlan {
    /// Есть ли слушатели события.
    pub(super) fn event_listens(&self, kind: Event) -> bool {
        self.hooks().is_some_and(|h| h.listens(kind))
    }

    /// Синхронное событие, у которого из ответа есть только отмена.
    pub(super) fn veto(&self, kind: Event, uuid: Uuid, arg: impl FnOnce() -> String) -> bool {
        self.sync_player_event(kind, uuid, arg)
            .is_some_and(|r| r.trim() == "c")
    }

    /// [`Self::veto`] из мест, где вызывающий мог держать замок игроков или
    /// мобов: тогда событие уходит без ожидания и без отмены.
    fn veto_unlocked(&self, kind: Event, uuid: Uuid, arg: impl FnOnce() -> String) -> bool {
        if !self.event_listens(kind) {
            return false;
        }
        let free = self.hub.players.try_lock().is_ok() && self.sim().mobs.try_lock().is_ok();
        if free {
            self.veto(kind, uuid, arg)
        } else {
            self.notify_event(kind, uuid, arg);
            false
        }
    }

    /// `ServerPlayer.setCamera`: начало и конец слежения; `true` — отменено.
    pub(super) fn camera_vetoed(&self, uuid: Uuid, entity: i32) -> bool {
        if self.hooks().is_none() {
            return false;
        }
        let own = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| p.entity_id);
        let old = CAMERAS.lock().unwrap().get(&uuid).copied();
        let stop = own == Some(entity);
        let vetoed = match (stop, old) {
            (true, Some(old)) => {
                self.veto_unlocked(Event::PlayerStopSpectatingEntity, uuid, || {
                    self.event_entity(old)
                })
            }
            (false, _) if old != Some(entity) => {
                self.veto_unlocked(Event::PlayerStartSpectatingEntity, uuid, || {
                    self.event_entity(entity)
                })
            }
            _ => false,
        };
        if !vetoed {
            let mut cameras = CAMERAS.lock().unwrap();
            if stop {
                cameras.remove(&uuid);
            } else {
                cameras.insert(uuid, entity);
            }
        }
        vetoed
    }

    /// `ServerPlayer.updateOptions`: настройки клиента, рука и язык. Зовётся
    /// до записи новых значений в таблицу игроков.
    pub(super) fn client_options_event(&self, uuid: Uuid, payload: &[u8]) {
        if !self.event_listens(Event::PlayerClientOptionsChange)
            && !self.event_listens(Event::PlayerChangedMainHand)
            && !self.event_listens(Event::PlayerLocaleChange)
        {
            return;
        }
        let mut r = chunkwake_protocol::Reader::new(payload);
        let Ok(info) = (|| -> chunkwake_protocol::Result<_> {
            let language = r.string(16)?.to_owned();
            let view = r.u8()?;
            let chat = r.var_int()?.clamp(0, 2);
            let colors = r.bool()?;
            let skin = r.u8()?;
            let hand = r.var_int()?.clamp(0, 1) as u8;
            let filter = r.bool()?;
            let listing = r.bool()?;
            let particles = r.var_int()?.clamp(0, 2);
            Ok((
                language, view, chat, colors, skin, hand, filter, listing, particles,
            ))
        })() else {
            return;
        };
        let (language, view, chat, colors, skin, hand, filter, listing, particles) = info;
        self.sync_player_event(Event::PlayerClientOptionsChange, uuid, || {
            format!(
                "{view} {chat} {} {skin} {hand} {} {} {particles}\n{language}",
                u8::from(colors),
                u8::from(filter),
                u8::from(listing)
            )
        });
        let old = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| (p.model[0], p.locale.clone()));
        let Some((old_hand, old_language)) = old else {
            return;
        };
        if old_hand != hand {
            self.sync_player_event(Event::PlayerChangedMainHand, uuid, || {
                if hand == 0 { "LEFT" } else { "RIGHT" }.into()
            });
        }
        if old_language != language {
            self.sync_player_event(Event::PlayerLocaleChange, uuid, || language);
        }
    }

    /// Имя узора знамени по id реестра.
    pub(super) fn pattern_name(&self, id: i32) -> String {
        self.survival
            .banner_patterns
            .iter()
            .find(|&(_, &v)| v == id)
            .map_or_else(String::new, |(name, _)| name.clone())
    }

    /// `AsyncPlayerSpawnLocationEvent` и `PlayerSpawnLocationEvent`: место
    /// первого появления в этом входе. `None` — оставить как есть.
    pub(super) fn initial_spawn_event(
        &self,
        uuid: Uuid,
        dim: Dimension,
        [x, y, z]: [f64; 3],
        yaw: f32,
        pitch: f32,
        newcomer: bool,
    ) -> Option<(Dimension, [f64; 5])> {
        if !self.wants(Event::InitialSpawn) {
            return None;
        }
        let reply = self.sync_player_event(Event::InitialSpawn, uuid, || {
            format!(
                "{} {x} {y} {z} {yaw} {pitch} {}",
                dim.key(),
                u8::from(newcomer)
            )
        })?;
        let mut f = reply.split(' ');
        let to = Dimension::from_key(f.next()?).filter(|d| self.dims.contains_key(d))?;
        let at: Vec<f64> = f.filter_map(|v| v.parse().ok()).collect();
        let at: [f64; 5] = at.try_into().ok()?;
        at.iter().all(|v| v.is_finite()).then_some((to, at))
    }

    /// `PlayerHandshakeEvent`: ответ плагинов для `lib.rs`, `None` — без слушателей.
    pub fn handshake_event(&self, addr: std::net::SocketAddr, host: &str) -> Option<String> {
        let kind = Event::Handshake;
        let hooks = self.hooks().filter(|h| h.listens(kind))?;
        hooks
            .event(kind, Uuid::nil(), format!("{}\n{host}", addr.ip()))
            .and_then(|rx| block_on_reply(rx, PLUGIN_TIMEOUT))
            .filter(|r| !r.is_empty())
    }

    /// `ServerListPingEvent`/`PaperServerListPingEvent` поверх ответа по
    /// умолчанию; `None` — плагин отменил, не отвечать.
    pub fn server_list_ping(
        &self,
        addr: std::net::SocketAddr,
        protocol: i32,
        host: &str,
        port: u16,
        json: String,
    ) -> Option<String> {
        let json = {
            let (max, motd) = self.listing.lock().unwrap().clone();
            match serde_json::from_str::<serde_json::Value>(&json) {
                Ok(mut status) if max.is_some() || motd.is_some() => {
                    if let Some(max) = max {
                        status["players"]["max"] = max.into();
                    }
                    if let Some(motd) = motd {
                        status["description"] = motd;
                    }
                    status.to_string()
                }
                _ => json,
            }
        };
        let kind = Event::ServerListPing;
        let Some(hooks) = self.hooks().filter(|h| h.listens(kind)) else {
            return Some(json);
        };
        let Ok(mut status) = serde_json::from_str::<serde_json::Value>(&json) else {
            return Some(json);
        };
        let host: String = host
            .chars()
            .take_while(|c| !c.is_whitespace() && *c != '\0')
            .collect();
        let mut arg = format!(
            "{} {} {protocol}\n{host} {port}\n{}\n{} {} {}\n{}",
            addr.ip(),
            addr.port(),
            status["description"],
            status["players"]["max"],
            status["players"]["online"],
            status["version"]["protocol"],
            status["version"]["name"].as_str().unwrap_or_default()
        );
        // Выборка игроков, как `MinecraftServer.buildPlayerStatus`: до 12.
        for p in self.hub.players.lock().unwrap().values().take(12) {
            arg.push_str(&format!("\n{} {}", p.entry.uuid, p.entry.name));
        }
        let reply = hooks
            .event(kind, Uuid::nil(), arg)
            .and_then(|rx| block_on_reply(rx, PLUGIN_TIMEOUT));
        let Some(reply) = reply.filter(|r| !r.is_empty()) else {
            return Some(json);
        };
        if reply == "c" {
            return None;
        }
        let mut lines = reply.split('\n');
        let head: Vec<i64> = lines
            .next()?
            .split(' ')
            .filter_map(|v| v.parse().ok())
            .collect();
        let [protocol, max, online, hide] = head[..] else {
            return Some(json);
        };
        status["version"] = serde_json::json!({"name": lines.next()?, "protocol": protocol});
        status["description"] = serde_json::from_str(lines.next()?).ok()?;
        let icon = lines.next()?;
        if icon != "-" {
            status["favicon"] = icon.into();
        }
        let sample: Vec<serde_json::Value> = lines
            .filter_map(|l| l.split_once(' '))
            .map(|(id, name)| serde_json::json!({"id": id, "name": name}))
            .collect();
        if hide == 1 {
            status.as_object_mut()?.remove("players");
        } else {
            status["players"] = serde_json::json!({"max": max, "online": online, "sample": sample});
        }
        Some(status.to_string())
    }

    /// `PlayerNameEntityEvent`: `None` — отмена, `Some(None)` — без правок,
    /// иначе (`persistent`, JSON имени от плагина).
    pub(super) fn name_event(
        &self,
        uuid: Uuid,
        target: i32,
        stack: Slot,
    ) -> Option<Option<(bool, String)>> {
        if !self.event_listens(Event::PlayerNameEntity) {
            return Some(None);
        }
        let Some(name) = stack
            .filter(|s| self.item_name(s.item) == "minecraft:name_tag")
            .and_then(|s| {
                chunkwake_protocol::components::get(s.extra)
                    .custom_name
                    .clone()
            })
        else {
            return Some(None);
        };
        let reply = self.sync_player_event(Event::PlayerNameEntity, uuid, || {
            format!("{}\n{name}", self.event_entity(target))
        });
        match reply.as_deref() {
            Some("c") => None,
            Some(r) => Some(
                r.split_once('\n')
                    .map(|(keep, json)| (keep == "1", json.to_owned())),
            ),
            None => Some(None),
        }
    }

    pub(super) fn parse_line(&self, line: &str) -> Option<Slot> {
        if line == "-" {
            return Some(None);
        }
        crate::stack_nbt::from_line(line, |name| self.item_id(name)).map(Some)
    }

    /// Разница состояния игрока с прошлого тика.
    pub(super) fn watch_player(&self, uuid: Uuid, watch: &mut Watch, state: &mut PlayerState) {
        if self.hooks().is_none() {
            return;
        }
        let level = state.xp.level;
        if let Some(old) = watch.level.replace(level)
            && old != level
        {
            self.notify_event(Event::PlayerLevelChange, uuid, || format!("{old} {level}"));
        }
        let held = state.inv.held_slot();
        let now = [
            state.inv.slots[held],
            state.inv.slots[survival::OFFHAND],
            state.inv.slots[8],
            state.inv.slots[7],
            state.inv.slots[6],
            state.inv.slots[5],
        ];
        if now != watch.equipment
            && !self.event_listens(Event::PlayerArmorChange)
            && !self.event_listens(Event::EntityEquipmentChanged)
        {
            // Запоминаем и без слушателей: плагин, включённый позже, не увидит
            // старую разницу.
            watch.equipment = now;
        }
        if now != watch.equipment {
            let mut names = Vec::new();
            let mut lines = String::new();
            for (i, (old, new)) in watch.equipment.iter().zip(&now).enumerate() {
                if old == new {
                    continue;
                }
                names.push(EQUIPMENT[i]);
                let (old, new) = (self.slot_line(*old), self.slot_line(*new));
                if i >= 2 {
                    self.notify_event(Event::PlayerArmorChange, uuid, || {
                        format!("{}\n{old}\n{new}", EQUIPMENT[i])
                    });
                }
                lines.push_str(&format!("\n{old}\n{new}"));
            }
            watch.equipment = now;
            self.notify_event(Event::EntityEquipmentChanged, uuid, || {
                format!("{}{lines}", names.join(" "))
            });
        }
        if self.event_listens(Event::PlayerInventorySlotChange) {
            // Слот 0 — результат крафта (`ResultSlot`), сетка крафта — не инвентарь.
            for i in 5..46 {
                let (old, new) = (watch.slots[i], state.inv.slots[i]);
                if old != new {
                    watch.slots[i] = new;
                    self.notify_event(Event::PlayerInventorySlotChange, uuid, || {
                        format!("{i}\n{}\n{}", self.slot_line(old), self.slot_line(new))
                    });
                }
            }
        }
        // `Player.tick`: на сотом тике сна — `PlayerDeepSleepEvent`.
        if self.event_listens(Event::PlayerDeepSleep) {
            let sleeping = self
                .hub
                .players
                .lock()
                .unwrap()
                .get(&uuid)
                .is_some_and(|p| p.sleeping.is_some());
            if !sleeping {
                watch.sleep = 0;
            } else {
                watch.sleep = watch.sleep.saturating_add(1).min(101);
                if watch.sleep == 100 && self.veto(Event::PlayerDeepSleep, uuid, String::new) {
                    // Отмена: этот сон не становится глубоким и ночь не пропускает.
                    watch.sleep = i32::MIN;
                }
                if watch.sleep < 0
                    && let Some(p) = self.hub.players.lock().unwrap().get_mut(&uuid)
                {
                    p.sleep_timer = 0;
                }
            }
        }
    }

    /// `Entity.setAirSupply`: новое значение после плагинов.
    pub(super) fn air_event(&self, uuid: Uuid, old: i32, new: i32) -> i32 {
        if old == new {
            return new;
        }
        match self.sync_player_event(Event::EntityAirChange, uuid, || new.to_string()) {
            Some(r) if r.trim() == "c" => old,
            Some(r) => r.trim().parse().unwrap_or(new),
            None => new,
        }
    }

    /// `LivingEntity.heal`: сколько здоровья игрок в итоге получит.
    pub(super) fn regain_event(&self, uuid: Uuid, amount: f32, reason: &str) -> f32 {
        match self.sync_player_event(Event::EntityRegainHealth, uuid, || {
            format!("{amount} {reason}")
        }) {
            Some(r) if r.trim() == "c" => 0.0,
            Some(r) => r.trim().parse().unwrap_or(amount),
            None => amount,
        }
    }

    /// Уже применённое лечение (голод, эффекты): поправить по ответу плагинов.
    pub(super) fn regained(&self, uuid: Uuid, before: f32, v: &mut Vitals, reason: &str) {
        if v.health <= before || !self.event_listens(Event::EntityRegainHealth) {
            return;
        }
        let amount = self.regain_event(uuid, v.health - before, reason);
        v.health = before;
        v.heal(amount.max(0.0));
    }

    /// `ItemStack.hurtAndBreak` игрока: `PlayerItemDamageEvent` после
    /// Прочности, затем `PlayerItemBreakEvent`. `true` — предмет сломан.
    pub(super) fn wear_player(&self, uuid: Uuid, stack: &mut Stack, amount: i32) -> bool {
        if !self.event_listens(Event::PlayerItemDamage)
            && !self.event_listens(Event::PlayerItemBreak)
        {
            return self.wear_many(stack, amount);
        }
        let mut worn = *stack;
        let broke = self.wear_many(&mut worn, amount);
        // Сколько прочности снимает этот удар после зачарования; сломанный
        // предмет `worn_damage` держит на `max - 1`.
        let loss = if broke {
            (self.stack_max_damage(stack) - stack.damage).max(1)
        } else {
            worn.damage - stack.damage
        };
        if loss <= 0 {
            *stack = worn;
            return broke;
        }
        let line = self.slot_line(Some(*stack));
        let reply = self.sync_player_event(Event::PlayerItemDamage, uuid, || {
            format!("{loss} {amount}\n{line}")
        });
        let broke = match reply.as_deref().map(str::trim) {
            Some("c") => return false,
            Some(r) if r.parse::<i32>().is_ok() => {
                let loss: i32 = r.parse().unwrap_or(0);
                let max = self.stack_max_damage(stack);
                let (damage, broke) = worn_damage(stack.damage, loss.max(0), max);
                stack.damage = damage;
                broke
            }
            _ => {
                *stack = worn;
                broke
            }
        };
        if broke {
            self.notify_event(Event::PlayerItemBreak, uuid, || format!("\n{line}"));
        }
        broke
    }

    /// `ServerPlayer.awardStat`: `true` — плагин отменил прибавку.
    pub(super) fn statistic_vetoed(
        &self,
        uuid: Uuid,
        kind: &str,
        value: &str,
        old: i32,
        new: i32,
    ) -> bool {
        self.veto_unlocked(Event::PlayerStatisticIncrement, uuid, || {
            format!("{kind} {value} {old} {new}")
        })
    }

    /// `PlayerAdvancementCriterionGrantEvent`: `true` — критерий не выдавать.
    pub(super) fn criterion_vetoed(&self, uuid: Uuid, id: &str, criterion: &str) -> bool {
        self.veto_unlocked(Event::PlayerAdvancementCriterionGrant, uuid, || {
            format!("{id}\n{criterion}")
        })
    }

    /// `PlayerAdvancementDoneEvent`: `None` — сообщение не менялось,
    /// `Some(None)` — не объявлять, иначе новый JSON.
    pub(super) fn advancement_done(
        &self,
        uuid: Uuid,
        id: &str,
        message: Option<&str>,
    ) -> Option<Option<String>> {
        if !self.event_listens(Event::PlayerAdvancementDone) {
            return None;
        }
        let arg = || format!("{id}\n{}", message.unwrap_or("-"));
        if self.hub.players.try_lock().is_err() {
            self.notify_event(Event::PlayerAdvancementDone, uuid, arg);
            return None;
        }
        let reply = self.sync_player_event(Event::PlayerAdvancementDone, uuid, arg)?;
        if reply == "n" {
            return Some(None);
        }
        reply.strip_prefix("m ").map(|m| Some(m.to_owned()))
    }

    /// `PlayerRecipeDiscoverEvent`: `true` — рецепт не открывать.
    pub(super) fn discover_vetoed(&self, uuid: Uuid, id: &str, notify: bool) -> bool {
        self.veto_unlocked(Event::PlayerRecipeDiscover, uuid, || {
            format!("{id} {}", u8::from(notify))
        })
    }

    /// `PlayerSetSpawnEvent`: `None` — отменено; иначе точка, угол, `forced` и
    /// сообщать ли игроку.
    pub(super) fn set_spawn_event(
        &self,
        uuid: Uuid,
        cause: &str,
        pos: [i32; 3],
        yaw: f32,
        forced: bool,
        notify: bool,
    ) -> Option<([i32; 3], f32, bool, bool)> {
        let reply = self.sync_player_event(Event::PlayerSetSpawn, uuid, || {
            format!(
                "{cause} {} {} {} {yaw} {} {}",
                pos[0],
                pos[1],
                pos[2],
                u8::from(forced),
                u8::from(notify)
            )
        });
        let same = Some((pos, yaw, forced, notify));
        let Some(reply) = reply else {
            return same;
        };
        if reply == "c" {
            return None;
        }
        let f: Vec<&str> = reply.split(' ').collect();
        if f.len() < 6 {
            return same;
        }
        let at = |i: usize| f[i].parse::<f64>().ok().map(|v| v.floor() as i32);
        match (at(0), at(1), at(2), f[3].parse()) {
            (Some(x), Some(y), Some(z), Ok(yaw)) => {
                Some(([x, y, z], yaw, f[4] == "1", f[5] == "1"))
            }
            _ => same,
        }
    }

    /// Выбор предмета (`ServerGamePacketListenerImpl.tryPickItem`): ячейка-источник
    /// и цель после плагинов; `false` — отменено.
    pub(super) fn pick_event(
        &self,
        uuid: Uuid,
        kind: Event,
        inv: &mut Inventory,
        item: Stack,
        creative: bool,
        head: impl FnOnce(i32, i32) -> String,
    ) -> Option<Vec<usize>> {
        if !self.event_listens(kind) {
            return inv.pick_stack(item, creative);
        }
        // Прикидка на копии: какие ячейки выберет ваниль (номера Bukkit).
        let mut probe = inv.clone();
        let changed = probe.pick_stack(item, creative);
        let target = probe.selected as i32;
        let source = changed
            .as_ref()
            .and_then(|c| {
                c.iter()
                    .copied()
                    .find(|&i| i != survival::HOTBAR + probe.selected)
            })
            .map_or(-1, |i| {
                if i >= survival::HOTBAR {
                    (i - survival::HOTBAR) as i32
                } else {
                    i as i32
                }
            });
        let arg = format!("{}\n{}", head(source, target), self.slot_line(Some(item)));
        match self.sync_player_event(kind, uuid, || arg) {
            Some(r) if r == "c" => None,
            Some(r) if !r.is_empty() => {
                // Плагин сменил ячейки: меняем их содержимое местами.
                let mut f = r.split(' ').filter_map(|v| v.parse::<i32>().ok());
                let (source, target) = (f.next()?, f.next()?);
                if !(0..9).contains(&target) {
                    return None;
                }
                let slot = |i: i32| match i {
                    0..9 => Some(survival::HOTBAR + i as usize),
                    9..36 => Some(i as usize),
                    _ => None,
                };
                inv.selected = target as usize;
                let held = inv.held_slot();
                match slot(source) {
                    Some(from) => {
                        inv.slots.swap(from, held);
                        Some(vec![from, held])
                    }
                    None if creative => {
                        inv.slots[held] = Some(item);
                        Some(vec![held])
                    }
                    None => Some(Vec::new()),
                }
            }
            _ => inv.pick_stack(item, creative),
        }
    }

    /// Забыть входы `Prepare*`: окно закрыто или открыто другое.
    pub(super) fn forget_prepared(&self, uuid: Uuid) {
        if self.hooks().is_some() {
            PREPARED.lock().unwrap().retain(|k, _| k.0 != uuid);
        }
    }

    fn prepared(&self, key: (Uuid, u8), inputs: &[Slot], text: &str) -> Option<(Slot, i32)> {
        PREPARED
            .lock()
            .unwrap()
            .get(&key)
            .filter(|p| p.0 == inputs && p.1 == text)
            .map(|p| (p.2, p.3))
    }

    fn remember(&self, key: (Uuid, u8), inputs: &[Slot], text: &str, out: Slot, cost: i32) {
        PREPARED
            .lock()
            .unwrap()
            .insert(key, (inputs.to_vec(), text.to_owned(), out, cost));
    }

    /// Результат сетки крафта после `PrepareItemCraftEvent`.
    pub(super) fn craft_prepared(&self, uuid: Uuid, grid: &[Slot], size: usize) -> Slot {
        let out = self.craft_result(grid, size, Some(uuid));
        if !self.event_listens(Event::PrepareItemCraft) || grid.iter().all(Option::is_none) {
            return out;
        }
        let key = (uuid, PREPARE_CRAFT);
        if let Some((out, _)) = self.prepared(key, grid, "") {
            return out;
        }
        let recipe = self.craft_with_id(grid, size, Some(uuid)).map(|(id, _)| id);
        let mut arg = format!(
            "{size} {} 0\n{}",
            recipe.as_deref().filter(|_| out.is_some()).unwrap_or("-"),
            self.slot_line(out)
        );
        for slot in grid {
            arg.push('\n');
            arg.push_str(&self.slot_line(*slot));
        }
        let new = self
            .sync_player_event(Event::PrepareItemCraft, uuid, || arg)
            .and_then(|r| r.strip_prefix("i ").and_then(|l| self.parse_line(l)))
            .unwrap_or(out);
        self.remember(key, grid, "", new, 0);
        new
    }

    /// Результат наковальни после `PrepareAnvilEvent` (результат и цена).
    pub(super) fn anvil_prepared(
        &self,
        uuid: Uuid,
        left: Slot,
        right: Slot,
        name: Option<&str>,
        creative: bool,
    ) -> crate::anvil::Result {
        let mut result = self.anvil_result(left, right, name, creative);
        if !self.event_listens(Event::PrepareAnvil) || (left.is_none() && right.is_none()) {
            return result;
        }
        let key = (uuid, PREPARE_ANVIL);
        let text = name.unwrap_or("-");
        if let Some((out, cost)) = self.prepared(key, &[left, right], text) {
            result.output = out;
            result.cost = cost;
            return result;
        }
        let arg = format!(
            "{} {}\n{}\n{}\n{}",
            result.cost,
            text.replace('\n', " "),
            self.slot_line(left),
            self.slot_line(right),
            self.slot_line(result.output)
        );
        if let Some(reply) = self.sync_player_event(Event::PrepareAnvil, uuid, || arg)
            && let Some((cost, line)) = reply.split_once('\n')
            && let (Ok(cost), Some(out)) = (cost.parse(), self.parse_line(line))
        {
            result.cost = cost;
            result.output = out;
        }
        self.remember(key, &[left, right], text, result.output, result.cost);
        result
    }

    /// Результат кузнечного стола после `PrepareSmithingEvent`.
    pub(super) fn smithing_prepared(&self, uuid: Uuid, slots: &[Slot]) -> Slot {
        let out = self.smithing_result(slots);
        if !self.event_listens(Event::PrepareSmithing) || slots[..3].iter().all(Option::is_none) {
            return out;
        }
        let key = (uuid, PREPARE_SMITHING);
        if let Some((out, _)) = self.prepared(key, &slots[..3], "") {
            return out;
        }
        let mut arg = String::new();
        for slot in slots[..3].iter().chain([&out]) {
            arg.push('\n');
            arg.push_str(&self.slot_line(*slot));
        }
        let new = self
            .sync_player_event(Event::PrepareSmithing, uuid, || arg)
            .and_then(|r| r.strip_prefix("i ").and_then(|l| self.parse_line(l)))
            .unwrap_or(out);
        self.remember(key, &slots[..3], "", new, 0);
        new
    }

    /// `InventoryCreativeEvent`: `None` — отменено, иначе стопка для слота.
    pub(super) fn creative_event(&self, uuid: Uuid, slot: i16, stack: Slot) -> Option<Slot> {
        let line = || self.slot_line(stack);
        match self.sync_player_event(Event::InventoryCreative, uuid, || {
            format!("{slot}\n{}", line())
        }) {
            Some(r) if r == "c" => None,
            Some(r) => Some(
                r.strip_prefix("i ")
                    .and_then(|l| self.parse_line(l))
                    .unwrap_or(stack),
            ),
            None => Some(stack),
        }
    }
}
