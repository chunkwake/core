//! Время, погода и правила мира.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Плюс тик игрового времени. Часы клиента идут сами (скорость 1);
    /// сверка — раз в секунду, как `MinecraftServer.tickChildren`.
    pub(super) fn advance_time(&self) {
        let now = self.game_time.fetch_add(1, Ordering::Relaxed) + 1;
        self.settle_borders(now);
        let old_weather = self.vars.weather();
        if let Some(mut weather) = self.vars.tick_weather() {
            if self.weather_events(old_weather, &mut weather, "NATURAL") {
                self.vars.set_weather_flags(weather.rain, weather.thunder);
            }
            if old_weather.rain != weather.rain {
                self.broadcast_weather(weather);
            }
        }
        self.tick_weather_levels();
        // `advance_time` выключено: часы стоят. Игровое время всё равно идёт.
        if self.vars.flag("advance_time") {
            self.tick_clocks();
        }
        if now % 20 == 0 {
            self.sync_game_time();
        }
    }

    /// `WeatherChangeEvent`/`ThunderChangeEvent` (как `CraftWorld.setStorm`/
    /// `setThundering` в Paper): отменённая смена возвращает прежнее
    /// значение в `new`. `true` — что-то отменили.
    pub(super) fn weather_events(
        &self,
        old: commands::state::Weather,
        new: &mut commands::state::Weather,
        cause: &str,
    ) -> bool {
        let mut reverted = false;
        if old.rain != new.rain
            && self
                .sync_event(Event::WeatherChange, || {
                    format!("{} {cause}", u8::from(new.rain))
                })
                .is_some_and(|r| r.trim() == "c")
        {
            new.rain = old.rain;
            reverted = true;
        }
        if old.thunder != new.thunder
            && self
                .sync_event(Event::ThunderChange, || {
                    format!("{} {cause}", u8::from(new.thunder))
                })
                .is_some_and(|r| r.trim() == "c")
        {
            new.thunder = old.thunder;
            reverted = true;
        }
        reverted
    }

    pub(super) fn tick_weather_levels(&self) {
        let weather = self.vars.weather();
        let mut levels = self.weather_levels.lock().unwrap();
        let fade = |value: &mut f32, active: bool| -> Option<f32> {
            let target = if active { 1.0 } else { 0.0 };
            let next = if *value < target {
                (*value + 0.01).min(target)
            } else {
                (*value - 0.01).max(target)
            };
            if next != *value {
                *value = next;
                Some(next)
            } else {
                None
            }
        };
        let rain = fade(&mut levels.0, weather.rain);
        let thunder = fade(&mut levels.1, weather.thunder);
        drop(levels);
        for (kind, value) in [(7, rain), (8, thunder)] {
            if let Some(value) = value {
                // Своя погода: уровень дождя мира не видна, гроза — только в дождь.
                self.send_with_prefs(
                    play::game_event(self.ids.game_event, kind, value),
                    |p| Self::own_rain(p).is_some(),
                    |p| {
                        (kind == 8 && Self::own_rain(p) == Some(true))
                            .then(|| play::game_event(self.ids.game_event, kind, value))
                    },
                );
            }
        }
    }

    /// `MinecraftServer.onGameRuleChanged`: пять правил клиент слышит сам.
    pub(super) fn on_gamerule_changed(&self, name: &str) {
        match name {
            "immediate_respawn" => {
                let param = if self.vars.flag("immediate_respawn") {
                    1.0
                } else {
                    0.0
                };
                self.hub.send(
                    None,
                    play::game_event(self.ids.game_event, game_event::IMMEDIATE_RESPAWN, param),
                );
            }
            "limited_crafting" => {
                let param = if self.vars.flag("limited_crafting") {
                    1.0
                } else {
                    0.0
                };
                self.hub.send(
                    None,
                    play::game_event(self.ids.game_event, game_event::LIMITED_CRAFTING, param),
                );
            }
            "reduced_debug_info" => self.push_reduced_debug(self.vars.flag("reduced_debug_info")),
            "advance_time" => self.broadcast_time(),
            "locator_bar" => self.sync_locator_bar(self.vars.flag("locator_bar")),
            _ => {}
        }
    }

    /// Каждому игроку — событие сущности о его собственном F3.
    pub(super) fn push_reduced_debug(&self, reduced: bool) {
        let event = if reduced {
            chunkwake_protocol::inventory::ENTITY_EVENT_REDUCE_DEBUG
        } else {
            chunkwake_protocol::inventory::ENTITY_EVENT_FULL_DEBUG
        };
        let players: Vec<(Uuid, i32)> = self
            .hub
            .players
            .lock()
            .unwrap()
            .iter()
            .map(|(uuid, player)| (*uuid, player.entity_id))
            .collect();
        for (uuid, entity) in players {
            self.send_to(
                uuid,
                chunkwake_protocol::inventory::entity_event(self.ids.entity_event, entity, event),
            );
        }
    }

    /// `sendGameRuleValues`: все правила строками, как в редакторе.
    pub(super) fn game_rule_values_packet(&self) -> Vec<u8> {
        let mut rules = self.gamerules();
        rules.sort_by(|a, b| a.0.cmp(&b.0));
        let pairs: Vec<(String, String)> = rules
            .into_iter()
            .map(|(name, value)| (name, value.render()))
            .collect();
        let borrowed: Vec<(&str, &str)> = pairs
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        play::game_rule_values(self.ids.game_rule_values, &borrowed)
    }

    /// Дерево команд для клиента по уровню прав: встроенные и команды плагинов.
    pub(super) fn commands_packet(&self, uuid: Uuid, level: i32) -> Vec<u8> {
        crate::play::commands::commands_packet(self, level, |names| {
            let reply =
                self.sync_player_event(Event::PlayerCommandSend, uuid, || names.join(" "))?;
            Some(reply.split(' ').map(str::to_owned).collect())
        })
    }
}
