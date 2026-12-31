//! Личные настройки игрока: способности (полёт и скорости), своё время и
//! погода, имя и порядок в таб-листе. Плагины правят их через мост:
//! `player <uuid> flyspeed|walkspeed|time|weather|tabname|taborder|listed …`.

use super::{FastMap, Online, PlayPlan};
pub use crate::abilities::Abilities;
use chunkwake_protocol::play;
use chunkwake_units::own_unit;
use std::sync::atomic::Ordering;
use uuid::Uuid;

/// Настройки, живущие до выхода игрока, и его способности.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Prefs {
    abilities: Abilities,
    /// `ServerPlayer.timeOffset` и `relativeTime`; `None` — время мира.
    time: Option<(i64, bool)>,
    /// Своя погода (`setPlayerWeather`): `true` — дождь.
    rain: Option<bool>,
    /// `gameModeForPlayer` до последней смены.
    previous_mode: Option<u8>,
    /// Клавиши из `ServerboundPlayerInputPacket`.
    input: u8,
    /// `Player.setAffectsSpawning(false)`: мобы вокруг не появляются.
    pub(super) no_spawn: bool,
}

/// `ServerPlayer.getPlayerTime`.
pub(super) fn player_time(day_time: i64, own: Option<(i64, bool)>) -> i64 {
    match own {
        None => day_time,
        Some((offset, true)) => day_time + offset,
        Some((offset, false)) => day_time - day_time % 24_000 + offset,
    }
}

/// Пакеты, тело которых собирает Java: имена проверяются по этому списку.
pub(super) const RAW_PACKETS: [&str; 7] = [
    "block_destruction",
    "custom_chat_completions",
    "store_cookie",
    "player_look_at",
    "player_rotation",
    "server_links",
    "cookie_request",
];

#[own_unit]
impl PlayPlan {
    pub(super) fn prefs(&self, uuid: Uuid) -> Prefs {
        self.prefs
            .lock()
            .unwrap()
            .get(&uuid)
            .copied()
            .unwrap_or_default()
    }

    pub(super) fn edit_prefs<T>(&self, uuid: Uuid, f: impl FnOnce(&mut Prefs) -> T) -> T {
        f(self.prefs.lock().unwrap().entry(uuid).or_default())
    }

    pub(super) fn abilities(&self, uuid: Uuid) -> Abilities {
        self.prefs(uuid).abilities
    }

    /// Вход: скорости и полёт из файла, права — по режиму (`loadGameTypes`).
    pub(super) fn load_abilities(&self, uuid: Uuid, saved: Option<Abilities>, mode: u8) {
        let mut abilities = saved.unwrap_or_default();
        abilities.set_mode(mode);
        self.edit_prefs(uuid, |p| p.abilities = abilities);
    }

    pub(super) fn forget_prefs(&self, uuid: Uuid) {
        self.prefs.lock().unwrap().remove(&uuid);
    }

    pub(super) fn set_mode_abilities(&self, uuid: Uuid, old: u8, mode: u8) {
        // `ServerPlayerGameMode.changeGameModeForPlayer`: у самой земли полёт
        // наблюдателя кончается.
        let land = old != mode && mode != 3 && self.near_ground(uuid);
        self.edit_prefs(uuid, |p| {
            p.abilities.set_mode(mode);
            p.abilities.flying &= !land;
            if old != mode {
                p.previous_mode = Some(old);
            }
        });
        self.mirror_flight(uuid);
    }

    /// `ServerPlayerGameMode.isInRangeOfGround`: игрок ни во что не упёрся, а
    /// опора меньше чем в блоке под ногами.
    fn near_ground(&self, uuid: Uuid) -> bool {
        let Some((feet, _, _)) = self.player_at(uuid) else {
            return false;
        };
        let hits = |low: f64, high: f64| {
            let cell = |v: f64| v.floor() as i32;
            let (x, z) = (
                [feet[0] - 0.3, feet[0] + 0.3],
                [feet[2] - 0.3, feet[2] + 0.3],
            );
            let mut cells = (cell(x[0])..=cell(x[1])).flat_map(|bx| {
                (cell(z[0])..=cell(z[1]))
                    .flat_map(move |bz| (cell(low) - 1..=cell(high)).map(move |by| [bx, by, bz]))
            });
            cells.any(|at| {
                let boxes = self.block(at).map(|state| self.collision_boxes(state));
                boxes.into_iter().flatten().any(|b| {
                    let edge = |axis: usize, side: usize| f64::from(at[axis]) + b[axis + side];
                    let over = |axis: usize, span: [f64; 2]| {
                        edge(axis, 0) < span[1] - 1e-7 && edge(axis, 3) > span[0] + 1e-7
                    };
                    over(0, x) && over(2, z) && over(1, [low, high])
                })
            })
        };
        !hits(feet[1], feet[1] + 1.8) && hits(feet[1] - 1.0, feet[1])
    }

    /// Полёт от плагина или клиента; снимок для геттеров — сразу.
    pub(super) fn set_flight(&self, uuid: Uuid, may_fly: Option<bool>, flying: Option<bool>) {
        self.edit_prefs(uuid, |p| {
            let a = &mut p.abilities;
            if let Some(v) = may_fly {
                a.may_fly = v;
                a.flying &= v;
            }
            if let Some(v) = flying {
                a.flying = v && a.may_fly;
            }
        });
        self.mirror_flight(uuid);
    }

    fn mirror_flight(&self, uuid: Uuid) {
        let bits = self.abilities(uuid).flight_bits();
        if let Some(live) = self.live.lock().unwrap().get_mut(&uuid) {
            live.extra.flags = live.extra.flags & !crate::live::FLIGHT_FLAGS | bits;
        }
        self.state_cache.lock().unwrap().remove(&uuid);
    }

    /// `ClientboundPlayerAbilitiesPacket` по нынешнему состоянию игрока.
    pub(super) fn abilities_packet(&self, uuid: Uuid, mode: u8) -> Vec<u8> {
        let a = self.abilities(uuid);
        play::player_abilities(
            self.ids.player_abilities,
            mode,
            a.may_fly,
            a.flying,
            a.fly,
            a.walk,
        )
    }

    /// `ClientboundSetTimePacket` с личным временем игрока. Остановленное
    /// время (`setPlayerTime(…, false)`) клиент не докручивает сам.
    /// Все часы: вход, смена измерения, своё время игрока.
    pub(super) fn time_packet(&self, own: Option<(i64, bool)>) -> Vec<u8> {
        self.clock_packet(&[super::clocks::OVERWORLD, super::clocks::THE_END], own)
    }

    pub(super) fn time_packet_for(&self, uuid: Uuid) -> Vec<u8> {
        self.time_packet(self.prefs(uuid).time)
    }

    /// Шлёт пакет игрокам активного мира; `own` вправе заменить или скрыть его
    /// тем, у кого своя настройка. Без настроек это один общий пакет.
    pub(super) fn send_with_prefs(
        &self,
        packet: Vec<u8>,
        custom: impl Fn(&Prefs) -> bool,
        own: impl Fn(&Prefs) -> Option<Vec<u8>>,
    ) {
        let special: FastMap<Uuid, Prefs> = self
            .prefs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, p)| custom(p))
            .map(|(u, p)| (*u, *p))
            .collect();
        if special.is_empty() {
            self.send_sky(packet);
            return;
        }
        let home = self.sky_home();
        let here: Vec<Uuid> = self
            .hub
            .players
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, p)| p.dimension.sky_home() == home)
            .map(|(u, _)| *u)
            .collect();
        for uuid in here {
            match special.get(&uuid) {
                Some(p) => {
                    if let Some(packet) = own(p) {
                        self.send_to(uuid, packet);
                    }
                }
                None => self.send_to(uuid, packet.clone()),
            }
        }
    }

    pub(super) fn set_input(&self, uuid: Uuid, input: u8) {
        self.edit_prefs(uuid, |p| p.input = input);
    }

    /// Клавиши игрока сейчас (`getLastClientInput`).
    pub(super) fn input_of(&self, uuid: Uuid) -> u8 {
        self.prefs.lock().unwrap().get(&uuid).map_or(0, |p| p.input)
    }

    pub(super) fn has_own_time(p: &Prefs) -> bool {
        p.time.is_some()
    }

    pub(super) fn own_time(p: &Prefs) -> Option<(i64, bool)> {
        p.time
    }

    pub(super) fn own_rain(p: &Prefs) -> Option<bool> {
        p.rain
    }

    /// `CraftPlayer.setPlayerWeather`: клиент по `STOP_RAINING` ставит уровень
    /// дождя 1, по `START_RAINING` — 0, поэтому события «наоборот».
    fn send_own_weather(&self, uuid: Uuid, rain: bool) {
        let kind = if rain { 2 } else { 1 };
        self.send_to(uuid, play::game_event(self.ids.game_event, kind, 0.0));
        let level = f32::from(u8::from(rain));
        self.send_to(uuid, play::game_event(self.ids.game_event, 7, level));
        let thunder = if rain { self.weather_level().1 } else { 0.0 };
        self.send_to(uuid, play::game_event(self.ids.game_event, 8, thunder));
    }

    fn edit_entry(&self, uuid: Uuid, f: impl FnOnce(&mut Online)) -> bool {
        self.hub
            .players
            .lock()
            .unwrap()
            .get_mut(&uuid)
            .map(f)
            .is_some()
    }

    /// `None` — строка не про настройки игрока; `Some(ответ)` — обработана.
    pub(super) fn player_pref_request(&self, uuid: Uuid, command: &str) -> Option<String> {
        let ok = |done: bool| Some(if done { "1" } else { "0" }.to_owned());
        let (verb, rest) = command.split_once(' ').unwrap_or((command, ""));
        // Часы и погода — мира, где стоит игрок.
        let dim = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| p.dimension);
        let _here = dim.map(super::enter_dim);
        match verb {
            "prefs" => {
                let p = self.prefs(uuid);
                let day = self.day_time();
                let (offset, relative) = p.time.unwrap_or((0, true));
                let from = self
                    .live
                    .lock()
                    .unwrap()
                    .get(&uuid)
                    .map_or(0, |l| l.extra.attack_from);
                Some(format!(
                    "{} {} {} {offset} {} {} {} {} {}",
                    p.abilities.walk,
                    p.abilities.fly,
                    player_time(day, p.time),
                    u8::from(relative),
                    p.rain.map_or(-1, i32::from),
                    p.previous_mode.map_or(-1, i32::from),
                    p.input,
                    self.game_time.load(Ordering::Relaxed) - from,
                ))
            }
            "walkspeed" | "flyspeed" => {
                let Some(speed) = rest.parse::<f32>().ok().filter(|v| v.is_finite()) else {
                    return ok(false);
                };
                self.edit_prefs(uuid, |p| {
                    if verb == "walkspeed" {
                        p.abilities.walk = speed;
                    } else {
                        p.abilities.fly = speed;
                    }
                });
                let mode = self
                    .hub
                    .players
                    .lock()
                    .unwrap()
                    .get(&uuid)
                    .map(|p| p.entry.game_mode as u8);
                if let Some(mode) = mode {
                    self.send_to(uuid, self.abilities_packet(uuid, mode));
                }
                ok(mode.is_some())
            }
            "time" => {
                let time = if rest == "reset" {
                    None
                } else {
                    let (offset, relative) = rest.split_once(' ')?;
                    let Ok(offset) = offset.parse::<i64>() else {
                        return ok(false);
                    };
                    Some((offset, relative == "1"))
                };
                self.edit_prefs(uuid, |p| p.time = time);
                self.send_to(uuid, self.time_packet(time));
                ok(true)
            }
            "weather" => {
                let rain = match rest {
                    "rain" => Some(true),
                    "clear" => Some(false),
                    _ => None,
                };
                self.edit_prefs(uuid, |p| p.rain = rain);
                let shown = rain.unwrap_or_else(|| self.weather().rain);
                self.send_own_weather(uuid, shown);
                ok(true)
            }
            "tabname" => {
                let name = match rest {
                    "-" => None,
                    hex => match super::player_effects::hex_component(hex) {
                        Some(name) => Some(name),
                        None => return ok(false),
                    },
                };
                let known = self.edit_entry(uuid, |p| p.entry.display_name = name.clone());
                if known {
                    self.hub.send_global(play::player_info_display_name(
                        self.ids.player_info_update,
                        uuid,
                        name.as_ref(),
                    ));
                }
                ok(known)
            }
            "taborder" => {
                let Ok(order) = rest.parse::<i32>() else {
                    return ok(false);
                };
                let known = self.edit_entry(uuid, |p| p.entry.list_order = order);
                if known {
                    self.hub.send_global(play::player_info_order(
                        self.ids.player_info_update,
                        uuid,
                        order,
                    ));
                }
                ok(known)
            }
            "listed" => {
                let (target, listed) = rest.split_once(' ')?;
                let Ok(target) = Uuid::parse_str(target) else {
                    return ok(false);
                };
                self.send_to(
                    uuid,
                    play::player_info_listed(self.ids.player_info_update, target, listed == "1"),
                );
                ok(true)
            }
            "camera" => {
                let Ok(entity) = rest.parse::<i32>() else {
                    return ok(false);
                };
                self.send_to(uuid, play::set_camera(self.ids.set_camera, entity));
                ok(true)
            }
            "oplevel" => {
                let Ok(level) = rest.parse::<i32>() else {
                    return ok(false);
                };
                let entity = self
                    .hub
                    .players
                    .lock()
                    .unwrap()
                    .get(&uuid)
                    .map(|p| p.entity_id);
                if let Some(entity) = entity {
                    self.send_to(
                        uuid,
                        super::permission_event(self.ids.entity_event, entity, level),
                    );
                }
                ok(entity.is_some())
            }
            "entevent" => {
                let (entity, event) = rest.split_once(' ')?;
                let (Ok(entity), Ok(event)) = (entity.parse::<i32>(), event.parse::<i8>()) else {
                    return ok(false);
                };
                self.send_to(
                    uuid,
                    chunkwake_protocol::inventory::entity_event(
                        self.ids.entity_event,
                        entity,
                        event as u8,
                    ),
                );
                ok(true)
            }
            // `sign x y z <цвет> <свечение>` и четыре строки hex-JSON.
            "sign" => {
                let mut it = rest.split(' ');
                let mut n = || it.next()?.parse::<i32>().ok();
                let pos = [n()?, n()?, n()?];
                let (color, glow) = (it.next()?, it.next()? == "1");
                let lines: Vec<serde_json::Value> = it
                    .map(|l| {
                        super::player_effects::hex_component(l)
                            .unwrap_or_else(|| serde_json::json!({"text": ""}))
                    })
                    .collect();
                let packet = self.fake_sign_packet(pos, color, glow, &lines);
                let known = packet.is_some();
                if let Some(packet) = packet {
                    self.send_to(uuid, packet);
                }
                ok(known)
            }
            "commands" => {
                self.send_to(uuid, self.commands_packet(uuid, self.op_level(uuid)));
                ok(true)
            }
            // `potion <сущность> <эффект> <усиление> <тики> <флаги>`.
            "potion" | "unpotion" => {
                let mut it = rest.split(' ');
                let entity = it.next()?.parse::<i32>().ok()?;
                let effect = self.survival.effects.get(it.next()?).copied();
                let Some(effect) = effect else {
                    return ok(false);
                };
                use chunkwake_protocol::inventory::{remove_mob_effect, update_mob_effect};
                let packet = if verb == "unpotion" {
                    remove_mob_effect(self.ids.remove_mob_effect, entity, effect)
                } else {
                    update_mob_effect(
                        self.ids.update_mob_effect,
                        entity,
                        effect,
                        it.next()?.parse().ok()?,
                        it.next()?.parse().ok()?,
                        it.next()?.parse().ok()?,
                    )
                };
                self.send_to(uuid, packet);
                ok(true)
            }
            // `equip <сущность>` и строки `<слот> <стопка>`.
            "equip" => {
                let (entity, lines) = rest.split_once('\n')?;
                let entity = entity.trim().parse::<i32>().ok()?;
                let slots: Vec<_> = lines
                    .lines()
                    .filter_map(|l| {
                        let (slot, stack) = l.split_once(' ')?;
                        let stack = crate::stack_nbt::from_line(stack, |n| self.item_id_named(n));
                        Some((slot.parse::<u8>().ok()?, stack))
                    })
                    .collect();
                if !slots.is_empty() {
                    self.send_to(
                        uuid,
                        play::set_equipment(self.ids.set_equipment, entity, &slots),
                    );
                }
                ok(!slots.is_empty())
            }
            // `packet <имя> <hex>`: тело уже собрано, номер пакета — наш.
            "packet" => {
                let (name, body) = rest.split_once(' ').unwrap_or((rest, ""));
                let id = RAW_PACKETS
                    .iter()
                    .position(|n| *n == name)
                    .map(|i| self.raw_packets[i]);
                let (Some(id), Some(body)) = (id, super::player_effects::hex_bytes(body)) else {
                    return ok(false);
                };
                let mut w = chunkwake_protocol::codec::Writer::new();
                w.var_int(id);
                w.buf.extend_from_slice(&body);
                self.send_to(uuid, w.buf);
                ok(true)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_change_rewrites_flight() {
        let mut a = Abilities {
            walk: 0.2,
            ..Default::default()
        };
        a.set_mode(1);
        assert!(a.may_fly && !a.flying);
        a.set_mode(3);
        assert!(a.may_fly && a.flying);
        // Из наблюдателя в креатив игрок продолжает лететь.
        a.set_mode(1);
        assert!(a.flying);
        a.set_mode(0);
        assert!(!a.may_fly && !a.flying);
        assert_eq!(a.walk, 0.2);
    }

    #[test]
    fn personal_time_is_fixed_or_shifted() {
        assert_eq!(player_time(50_000, None), 50_000);
        assert_eq!(player_time(50_000, Some((6_000, true))), 56_000);
        assert_eq!(player_time(50_000, Some((6_000, false))), 54_000);
    }
}
