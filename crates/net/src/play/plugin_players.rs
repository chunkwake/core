//! Состояние игрока для плагинов.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Игрок в таб-листе и зеркале без сокета: команды видят его как онлайн.
    pub fn present_player(&self, uuid: Uuid, name: &str) {
        let pos = self.spawn;
        let entity_id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        let me = Online {
            entry: PlayerEntry {
                uuid,
                name: name.to_owned(),
                properties: Vec::new(),
                game_mode: 0,
                latency_ms: 0,
                show_hat: false,
                display_name: None,
                list_order: 0,
            },
            entity_id,
            pos,
            known_from: pos,
            known_motion: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            base: play::quantize(pos),
            moves: 0,
            dirty: false,
            rotated: false,
            on_ground: true,
            plugin_flags: 0,
            shown: 0,
            pose: 0,
            gliding: false,
            burning: false,
            sleeping: None,
            sleep_timer: 0,
            model: [
                ClientInfo::DEFAULT.main_hand,
                ClientInfo::DEFAULT.skin_parts,
            ],
            view_distance: ClientInfo::DEFAULT.view_distance,
            text_filtering: false,
            locale: "en_us".into(),
            brand: String::new(),
            gear: Default::default(),
            riding: false,
            collects: true,
            dimension: Dimension::Overworld,
        };
        self.hub.players.lock().unwrap().insert(uuid, me);
        self.mark_work();
        self.announce_locator(uuid);
        self.live.lock().unwrap().insert(
            uuid,
            Live {
                health: 20.0,
                food: 20,
                saturation: 5.0,
                exhaustion: 0.0,
                game_mode: 0,
                selected: 0,
                slots: [None; survival::SLOTS],
                pos,
                yaw: 0.0,
                pitch: 0.0,
                effects: Vec::new(),
                xp: Default::default(),
                sneaking: false,
                sprinting: false,
                dimension: Dimension::Overworld,
                last_hurt_by: None,
                last_hurt_by_at: 0,
                last_hurt: None,
                extra: Default::default(),
            },
        );
    }

    /// `Player.setPlayerProfile`: заменить `textures` в записи таб-листа и
    /// разослать `player_info_remove` + `player_info_add`, чтобы клиенты
    /// перерисовали скин игрока (как `CraftPlayer.setPlayerProfile`).
    pub(super) fn set_player_profile(&self, rest: &str) -> String {
        let mut parts = rest.splitn(3, ' ');
        let Some(uuid) = parts.next().and_then(|s| Uuid::parse_str(s).ok()) else {
            return "0".into();
        };
        let value = parts.next().unwrap_or("");
        let signature = parts.next().unwrap_or("");
        let entry = {
            let mut players = self.hub.players.lock().unwrap();
            let Some(online) = players.get_mut(&uuid) else {
                return "0".into();
            };
            online.entry.properties.retain(|p| p.name != "textures");
            if !value.is_empty() {
                online
                    .entry
                    .properties
                    .push(chunkwake_protocol::packets::ProfileProperty {
                        name: "textures".to_owned(),
                        value: value.to_owned(),
                        signature: (!signature.is_empty()).then(|| signature.to_owned()),
                    });
            }
            online.entry.clone()
        };
        let remove = play::player_info_remove(self.ids.player_info_remove, &[uuid]);
        let add = play::player_info_add(self.ids.player_info_update, std::slice::from_ref(&entry));
        self.hub.send_global(remove);
        self.hub.send_global(add);
        "1".into()
    }

    /// Снимок игрока для плагинов (формат — [`Live::render`]); `None` — не онлайн.
    ///
    /// Текст кэшируется по [`Live::fingerprint`]: плагин, читающий несколько
    /// полей подряд, получает то же состояние, что и раньше, но без
    /// повторного рендера 41 строки инвентаря. Сверка идёт по самим полям
    /// зеркала, поэтому устаревший текст невозможен.
    pub fn player_state(&self, uuid: Uuid) -> Option<String> {
        self.player_state_shared(uuid)
            .map(|(_, text)| text.to_string())
    }

    /// Текст снимка как общий буфер: без копии для передачи в JVM.
    ///
    /// Возвращает отпечаток состояния и текст. Java сверяет отпечаток дешёвым
    /// вызовом и разбирает строку только когда он изменился.
    pub fn player_state_shared(&self, uuid: Uuid) -> Option<(u64, Arc<str>)> {
        let live = self.live.lock().unwrap().get(&uuid)?.clone();
        let key = live.fingerprint();
        if let Some((at, text)) = self.state_cache.lock().unwrap().get(&uuid)
            && *at == key
        {
            return Some((key, text.clone()));
        }
        let text: Arc<str> = Arc::from(
            live.render(|id| Some(self.item_name(id)), |id| self.effect_name(id))
                .as_str(),
        );
        let mut cache = self.state_cache.lock().unwrap();
        if cache.len() > 1024 {
            cache.clear();
        }
        cache.insert(uuid, (key, text.clone()));
        Some((key, text))
    }

    /// Отпечаток снимка игрока: `None` — игрока нет. Дешёвый вызов для Java.
    pub fn state_version(&self, uuid: Uuid) -> Option<u64> {
        let live = self.live.lock().unwrap();
        Some(live.get(&uuid)?.fingerprint())
    }

    /// Команда плагина сессии игрока (формат — [`Control::parse`]).
    /// Сырой пакет конкретному игроку (NMS-мост плагинов: DH/TAB).
    pub fn send_raw_packet(&self, uuid: Uuid, packet: &[u8]) -> bool {
        if packet.is_empty() {
            return false;
        }
        self.send_to(uuid, packet.to_vec());
        true
    }

    pub fn player_control(&self, uuid: Uuid, line: &str) -> bool {
        // `tp x y z yaw pitch <мир>`: телепорт плагина в другое измерение —
        // переход, как у `/tp` в `execute in`.
        if let Some(rest) = line.strip_prefix("tp ") {
            let f: Vec<&str> = rest.split(' ').collect();
            if let [x, y, z, yaw, pitch, key] = f[..]
                && let Some(dim) = Dimension::from_key(key).filter(|d| self.dims.contains_key(d))
                && dim != self.player_dim(uuid)
            {
                let n = |s: &str| s.parse::<f64>().ok().filter(|v| v.is_finite());
                let (Some(x), Some(y), Some(z), Some(yaw), Some(pitch)) =
                    (n(x), n(y), n(z), n(yaw), n(pitch))
                else {
                    return false;
                };
                if !self.controls.lock().unwrap().contains_key(&uuid) {
                    return false;
                }
                self.switch_player_dimension_look(uuid, dim, [x, y, z], (yaw as f32, pitch as f32));
                return true;
            }
        }
        // `opensign x y z FRONT|BACK`: `Player.openSign` (события уже вызвал плагин).
        if let Some(rest) = line.strip_prefix("opensign ") {
            let f: Vec<&str> = rest.split(' ').collect();
            let n = |s: &str| s.parse::<i32>().ok();
            if let [x, y, z, side] = f[..]
                && let (Some(x), Some(y), Some(z)) = (n(x), n(y), n(z))
            {
                return with_dim(self.player_dim(uuid), || {
                    self.sign_at([x, y, z]).is_some() && {
                        self.open_sign_now(uuid, [x, y, z], side == "FRONT");
                        true
                    }
                });
            }
            return false;
        }
        let Some(c) = Control::parse(
            line,
            |n| self.item_id(n),
            |n| self.survival.effects.get(n).copied(),
        ) else {
            return false;
        };
        self.push_control(uuid, c)
    }

    pub(super) fn effect_name(&self, id: i32) -> Option<&str> {
        self.survival
            .effects
            .iter()
            .find(|(_, v)| **v == id)
            .map(|(k, _)| k.as_str())
    }

    /// Присед меняется от пакета ввода, вне тика: снимок правится точечно.
    pub(super) fn set_sneaking(&self, uuid: Uuid, sneaking: bool) {
        if let Some(live) = self.live.lock().unwrap().get_mut(&uuid)
            && live.sneaking != sneaking
        {
            live.sneaking = sneaking;
            self.state_cache.lock().unwrap().remove(&uuid);
            self.mark_work();
        }
    }

    pub fn set_sprinting(&self, uuid: Uuid, sprinting: bool) {
        if let Some(live) = self.live.lock().unwrap().get_mut(&uuid)
            && live.sprinting != sprinting
        {
            live.sprinting = sprinting;
            self.state_cache.lock().unwrap().remove(&uuid);
            self.mark_work();
        }
    }

    /// Вторая половина снимка: физика из сессии, сон и полёт из `hub`.
    pub(super) fn live_extra(&self, uuid: Uuid, st: &PlayerState) -> crate::live::Extra {
        let v = &st.vitals;
        let (no_damage, last_damage) = v.no_damage();
        let mut x = crate::live::Extra {
            attack_from: self.game_time.load(Ordering::Relaxed) - i64::from(v.attack_ticks()),
            fire_ticks: v.fire_ticks,
            air: v.air,
            frozen: v.frozen,
            fall: v.fall_distance() as f32,
            absorption: v.absorption,
            no_damage,
            last_damage,
            flags: u8::from(v.immune) | self.abilities(uuid).flight_bits(),
            cursor: st.inv.carried,
            soul_speed: v.soul_speed,
            food_timer: v.food_timer(),
            ..Default::default()
        };
        let bed = self.sleepers.lock().unwrap().get(&uuid).copied();
        if let Some(p) = self.hub.players.lock().unwrap().get(&uuid) {
            x.on_ground = p.on_ground;
            x.gliding = p.gliding;
            x.pose = p.pose;
            x.view_distance = p.view_distance;
            x.entity_id = p.entity_id;
            x.flags |= p.plugin_flags;
            if let Some(bed) = bed {
                x.bed = bed;
                x.sleep_ticks = p.sleep_timer;
            }
        }
        x
    }

    /// Содержимое станка без своего хранилища: его видит только сессия, а
    /// плагин читает через `getOpenInventory()`.
    pub(super) fn publish_top(&self, uuid: Uuid, window: Option<&Window>) {
        if self.hooks().is_none() {
            return;
        }
        let station = window.filter(|w| {
            matches!(
                w.kind,
                Kind::Crafting
                    | Kind::Enchanting
                    | Kind::Anvil
                    | Kind::Grindstone
                    | Kind::Smithing
                    | Kind::Stonecutter
                    | Kind::Loom
                    | Kind::Cartography
                    | Kind::Merchant
            )
        });
        let mut tops = self.open_tops.lock().unwrap();
        match station {
            Some(w) if tops.get(&uuid).is_none_or(|t| *t != w.slots) => {
                tops.insert(uuid, w.slots.clone());
            }
            None if !tops.is_empty() => {
                tops.remove(&uuid);
            }
            _ => {}
        }
    }

    pub(super) fn publish_live(&self, uuid: Uuid, st: &PlayerState, game_mode: u8) {
        let (pos, yaw, pitch) = self.player_at(uuid).unwrap_or(([0.0; 3], 0.0, 0.0));
        let v = &st.vitals;
        let (last_hurt_by, last_hurt_by_at, last_hurt) = self
            .live
            .lock()
            .unwrap()
            .get(&uuid)
            .map_or((None, 0, None), |l| {
                (l.last_hurt_by, l.last_hurt_by_at, l.last_hurt)
            });
        let mut live = Live {
            health: v.health,
            food: v.food,
            saturation: v.saturation,
            exhaustion: v.exhaustion,
            game_mode,
            selected: st.inv.selected,
            slots: st.inv.slots,
            pos,
            yaw,
            pitch,
            effects: v.effects.clone(),
            xp: st.xp,
            sneaking: false,
            sprinting: v.sprinting,
            dimension: self.player_dim(uuid),
            last_hurt_by,
            last_hurt_by_at,
            last_hurt,
            extra: self.live_extra(uuid, st),
        };
        {
            // Присед ставит `player_input`, а не этот снимок: переносим текущее
            // значение, иначе каждое обновление инвентаря его сбрасывало бы.
            let mut live_map = self.live.lock().unwrap();
            if let Some(old) = live_map.get(&uuid) {
                live.sneaking = old.sneaking;
                // Максимум здоровья ставят правка атрибута и `sync_attributes`:
                // сессия узнаёт о правке плагина только на следующем тике.
                live.extra.max_health = old.extra.max_health;
            } else {
                live.extra.max_health = v.max_health;
            }
            if let Some(pending) = self.live_pending.lock().unwrap().get(&uuid) {
                for c in pending {
                    c.apply(&mut live);
                }
            }
            live_map.insert(uuid, live);
        }
    }
}
