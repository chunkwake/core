//! Время, погода и правила мира.

use super::*;

/// `Level.isRaining`: дождь идёт, когда его сила больше 0.2.
pub(super) fn raining(level: f32) -> bool {
    level > 0.2
}

#[own_unit]
impl PlayPlan {
    /// Плюс тик игрового времени. Часы клиента идут сами (скорость 1);
    /// сверка — раз в секунду, как `MinecraftServer.tickChildren`.
    pub(super) fn advance_time(&self) {
        let now = self.game_time.fetch_add(1, Ordering::Relaxed) + 1;
        self.settle_borders(now);
        for home in self.sky_homes() {
            with_dim(home, || self.advance_sky(home, now));
        }
    }

    /// Погода и часы одного мира.
    fn advance_sky(&self, home: Dimension, now: i64) {
        let old_weather = self.weather();
        if let Some(mut weather) = self.vars.tick_weather(home)
            && self.weather_events(old_weather, &mut weather, "NATURAL")
        {
            self.vars
                .set_weather_flags(home, weather.rain, weather.thunder);
        }
        self.tick_weather_levels();
        // `advance_time` выключено: часы стоят. Игровое время всё равно идёт.
        if self.rule_flag("advance_time") {
            self.tick_clocks();
        }
        if now % 20 == 0 {
            self.sync_game_time();
        }
    }

    /// Правило текущего мира (`Level.getGameRules`).
    pub(crate) fn rule_flag(&self, name: &str) -> bool {
        self.vars.flag(self.active_dim(), name)
    }

    pub(crate) fn rule_number(&self, name: &str) -> i64 {
        self.vars.number(self.active_dim(), name)
    }

    pub(crate) fn rule(&self, name: &str) -> Option<commands::state::RuleValue> {
        self.vars.rule(self.active_dim(), name)
    }

    pub(crate) fn set_rule(
        &self,
        name: &str,
        value: commands::state::RuleValue,
    ) -> Option<commands::state::RuleValue> {
        self.vars.set_rule(self.active_dim(), name, value)
    }

    /// Погода текущего мира.
    pub(crate) fn weather(&self) -> commands::state::Weather {
        self.vars.weather(self.active_dim())
    }

    pub(crate) fn set_weather(&self, weather: commands::state::Weather) {
        self.vars.set_weather(self.active_dim(), weather);
    }

    /// Нынешняя сила дождя и грозы.
    pub(super) fn weather_level(&self) -> (f32, f32) {
        let levels = self.weather_levels.lock().unwrap();
        levels.get(&self.sky_home()).copied().unwrap_or_default()
    }

    /// `PlayerList.sendLevelInfo`: дождь; о ясной погоде клиент не слышит.
    pub(super) async fn send_rain(&self, conn: &mut Connection) -> Result<(), NetError> {
        let (rain, thunder) = self.weather_level();
        if raining(rain) {
            for (kind, value) in [(1, 0.0), (7, rain), (8, thunder)] {
                conn.send(&play::game_event(self.ids.game_event, kind, value))
                    .await?;
            }
        }
        Ok(())
    }

    /// Часы, дождь и правила мира, куда игрок попал (`sendLevelInfo`,
    /// `sendAllPlayerInfo`): у мира плагина они свои.
    pub(super) async fn send_sky_state(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        entity: i32,
    ) -> Result<(), NetError> {
        use chunkwake_protocol::inventory;
        conn.send(&self.time_packet_for(uuid)).await?;
        self.send_rain(conn).await?;
        let debug = if self.rule_flag("reduced_debug_info") {
            inventory::ENTITY_EVENT_REDUCE_DEBUG
        } else {
            inventory::ENTITY_EVENT_FULL_DEBUG
        };
        conn.send(&inventory::entity_event(
            self.ids.entity_event,
            entity,
            debug,
        ))
        .await?;
        let respawn = f32::from(u8::from(self.rule_flag("immediate_respawn")));
        conn.send(&play::game_event(
            self.ids.game_event,
            game_event::IMMEDIATE_RESPAWN,
            respawn,
        ))
        .await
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

    /// Плавная сила дождя и грозы (`rainLevel`, `thunderLevel`).
    pub(super) fn tick_weather_levels(&self) {
        let weather = self.weather();
        let mut worlds = self.weather_levels.lock().unwrap();
        let levels = worlds.entry(self.sky_home()).or_default();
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
        let was = raining(levels.0);
        let mut rain = fade(&mut levels.0, weather.rain);
        let mut thunder = fade(&mut levels.1, weather.thunder);
        let now = raining(levels.0);
        // `ServerLevel.advanceWeatherCycle`: начало и конец дождя клиент
        // слышит, когда сила пройдёт 0.2, и следом — обе силы заново: само
        // событие ставит ему крайнюю.
        let turn = (was != now).then_some(0.0);
        if turn.is_some() {
            (rain, thunder) = (Some(levels.0), Some(levels.1));
        }
        drop(worlds);
        for (kind, value) in [(if now { 1 } else { 2 }, turn), (7, rain), (8, thunder)] {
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
                let param = if self.rule_flag("immediate_respawn") {
                    1.0
                } else {
                    0.0
                };
                self.hub.send_in(
                    self.active_dim(),
                    play::game_event(self.ids.game_event, game_event::IMMEDIATE_RESPAWN, param),
                );
            }
            "limited_crafting" => {
                let param = if self.rule_flag("limited_crafting") {
                    1.0
                } else {
                    0.0
                };
                self.hub.send_in(
                    self.active_dim(),
                    play::game_event(self.ids.game_event, game_event::LIMITED_CRAFTING, param),
                );
            }
            "reduced_debug_info" => self.push_reduced_debug(self.rule_flag("reduced_debug_info")),
            "advance_time" => self.broadcast_time(),
            "locator_bar" => self.sync_locator_bar(self.rule_flag("locator_bar")),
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
        let here = self.active_dim();
        let players: Vec<(Uuid, i32)> = self
            .hub
            .players
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, player)| player.dimension == here)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// `Level.isRaining`: строго больше 0.2.
    #[test]
    fn rain_starts_above_a_fifth() {
        assert!(!raining(0.2));
        assert!(raining(0.21));
    }
}
