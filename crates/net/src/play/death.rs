//! Смерть и возрождение.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Смерть (`ServerPlayer.die`): `PlayerDeathEvent`, выпадение инвентаря, сообщение.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn die(
        &self,
        conn: &mut Connection,
        me: &Online,
        inv: &mut Inventory,
        xp: &mut crate::xp::Experience,
        cause: Cause,
        blame: survival::Blame,
        fallen: f64,
    ) -> Result<(), NetError> {
        // Зеркало видит смерть до тика жемчуга: `ThrownEnderpearl` смотрит
        // `isAlive`, а не только пакет респауна.
        if let Some(live) = self.live.lock().unwrap().get_mut(&me.entry.uuid) {
            live.health = 0.0;
        }
        self.wake_player(me.entry.uuid);
        // `markClientUnloadedAfterDeath`: неуязвим до респауна.
        if let Some((pos, dim)) = {
            let players = self.hub.players.lock().unwrap();
            players.get(&me.entry.uuid).map(|p| (p.pos, p.dimension))
        } {
            // `Player.die`: `GlobalPos.of(level.dimension(), blockPosition())`.
            let at = (dim.key().to_owned(), pos.map(|c| c.floor() as i32));
            self.last_deaths.lock().unwrap().insert(me.entry.uuid, at);
        }
        self.award_stat(me.entry.uuid, "minecraft:custom", "minecraft:deaths", 1);
        self.reset_stat(
            me.entry.uuid,
            "minecraft:custom",
            "minecraft:time_since_death",
        );
        self.reset_stat(
            me.entry.uuid,
            "minecraft:custom",
            "minecraft:time_since_rest",
        );
        if let Cause::Player(attacker) = cause
            && let Some(killer) = self.player_uuid_by_name(attacker)
        {
            self.award_stat(killer, "minecraft:custom", "minecraft:player_kills", 1);
        }
        match cause {
            Cause::Mob(kind) | Cause::MobArrow(kind) | Cause::MobExplosion(kind) => {
                self.award_stat(me.entry.uuid, "minecraft:killed_by", kind, 1);
                self.advancement_trigger(
                    me.entry.uuid,
                    "minecraft:entity_killed_player",
                    Some(kind),
                );
            }
            Cause::Player(_) => {
                self.award_stat(me.entry.uuid, "minecraft:killed_by", "minecraft:player", 1);
            }
            _ => {}
        }
        self.set_client_loading(me.entry.uuid, Some(i64::MAX));
        self.leave_vehicles(me.entry.uuid);
        self.release_shoulders(me.entry.uuid);
        if let Some((pos, _, _)) = self.player_at(me.entry.uuid) {
            self.emit_vibration_from(pos, "minecraft:entity_die", me.entry.uuid);
            self.forgive_the_dead(me.entry.uuid, pos);
            self.piglins_rejoice(me.entry.uuid.as_u128(), false, pos);
        }
        {
            self.hub.send(
                Some(me.entry.uuid),
                chunkwake_protocol::inventory::entity_event(
                    self.ids.entity_event,
                    me.entity_id,
                    chunkwake_protocol::inventory::ENTITY_EVENT_DEATH,
                ),
            );
            let keep_rule = self.rule_flag("keep_inventory");
            let mut drops: Vec<Stack> = if keep_rule {
                Vec::new()
            } else {
                inv.slots
                    .iter()
                    .chain(std::iter::once(&inv.carried))
                    .flatten()
                    .copied()
                    // `destroyVanishingCursedItems`: Проклятие утраты.
                    .filter(|s| !self.vanishes(s))
                    .collect()
            };
            let msg = self.death_message(me, cause, blame, fallen);
            let mut message = Some(msg.to_string());
            let mut keep = keep_rule;
            // `getBaseExperienceReward`: уровень × 7, не больше 100 (keepInventory — 0).
            let mut dropped_xp = if keep_rule {
                0
            } else {
                (xp.level * 7).min(100)
            };
            let mut keep_level = keep_rule;
            let mut new = (0, 0, 0);
            let reply = self
                .plugin_event(Event::Death, me.entry.uuid, || {
                    let mut arg = format!("{} {dropped_xp}\n{msg}", cause.damage_type());
                    for s in &drops {
                        arg += "\n";
                        arg += &crate::stack_nbt::to_line(*s, self.item_name(s.item));
                    }
                    arg
                })
                .await;
            if let Some(reply) = reply {
                let mut lines = reply.lines();
                let head: Vec<i32> = lines
                    .next()
                    .unwrap_or("")
                    .split(' ')
                    .map(|f| f.parse().unwrap_or(0))
                    .collect();
                let f = |i: usize| head.get(i).copied().unwrap_or(0);
                keep = f(0) == 1;
                keep_level = f(1) == 1;
                dropped_xp = f(2).max(0);
                new = (f(3).max(0), f(4).max(0), f(5).max(0));
                message = lines.next().filter(|m| !m.is_empty()).map(str::to_owned);
                drops = live::parse_stacks(lines, |n| self.item_id(n));
            }
            // Без keepInventory инвентарь очищается; выпадает список из события.
            if !keep {
                inv.slots.fill(None);
                inv.carried = None;
                self.send_inventory(conn, inv).await?;
            }
            if let Some((feet, _, _)) = self.player_at(me.entry.uuid) {
                if dropped_xp > 0 {
                    let killer = match &cause {
                        Cause::Player(name) => self.player_uuid_by_name(name),
                        _ => None,
                    };
                    self.spawn_orbs_with(
                        feet,
                        dropped_xp,
                        crate::orbs::REASON_PLAYER_DEATH,
                        Some(me.entry.uuid),
                        killer,
                    );
                }
                for s in drops {
                    let vel = items::scatter_velocity(rand::random(), rand::random());
                    self.drop_item(items::throw_origin(feet), vel, s, items::THROW_DELAY);
                }
            }
            // Без keepLevel опыт сменится на newLevel/newExp/newTotalExp (`ServerPlayer.reset`);
            // клиенту — при возрождении.
            if !keep_level {
                let mut next = crate::xp::Experience {
                    seed: xp.seed,
                    level: new.0,
                    ..Default::default()
                };
                next.add_points(new.1);
                next.total = new.2;
                next.score = 0;
                *xp = next;
            }
            tracing::info!("{} died ({})", me.entry.name, cause.death_key());
            // `ServerPlayer.die`: текст экрана смерти; без правила он пуст.
            let shown = message
                .as_deref()
                .filter(|_| self.rule_flag("show_death_messages"))
                .and_then(|m| serde_json::from_str(m).ok())
                .unwrap_or_else(|| serde_json::json!({"text": ""}));
            conn.send(&play::player_combat_kill(
                self.ids.player_combat_kill,
                me.entity_id,
                &shown,
            ))
            .await?;
            if self.rule_flag("show_death_messages")
                && let Some(m) = message
            {
                let packet = text::system_chat_json(self.ids.system_chat, &m, false);
                for uuid in self.death_message_audience(&me.entry.name) {
                    self.send_to(uuid, packet.clone());
                }
            }
        }
        Ok(())
    }

    /// Респаун после смерти: новый игрок у клиента в точке спавна, полное
    /// здоровье; инвентарь сохраняется. Возвращает новый центр чанков.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn respawn(
        &self,
        conn: &mut Connection,
        me: &Online,
        login: &Login,
        v: &mut Vitals,
        inv: &mut Inventory,
        stream: &mut stream::ChunkStream,
        teleport_id: i32,
        client_dim: &mut Dimension,
    ) -> Result<(i32, i32), NetError> {
        self.clear_body(me.entity_id);
        let lingering: Vec<i32> = v.effects.iter().map(|e| e.id).collect();
        let mut motion = 0u8;
        for id in lingering {
            let pkt = chunkwake_protocol::inventory::remove_mob_effect(
                self.ids.remove_mob_effect,
                me.entity_id,
                id,
            );
            conn.send(&pkt).await?;
            self.hub.send(Some(me.entry.uuid), pkt);
            motion |= self.motion_mask(id);
        }
        let uuid = me.entry.uuid;
        self.respawn_attributes(uuid);
        v.respawn();
        v.max_health = self.session_attribute(uuid, "minecraft:max_health", inv, &[]) as f32;
        v.health = v.max_health;
        if let Some(live) = self.live.lock().unwrap().get_mut(&uuid) {
            live.health = v.health;
            live.extra.max_health = v.max_health;
        }
        // `restartClientLoadTimerAfterRespawn`.
        self.set_client_loading(uuid, Some(CLIENT_LOADED_TIMEOUT));
        // `PlayerList.respawn`: точка игрока (кровать, якорь в Аду, команда)
        // в своём измерении; пропавший блок — спавн мира, точка стирается.
        let mut at = self.respawn_target(uuid, true);
        self.respawn_event(uuid, &mut at, "DEATH");
        let spawn = at.pos;
        let (yaw, pitch) = at.look;
        v.reset_fall(spawn);
        if at.missing {
            self.spawn_points.lock().unwrap().insert(uuid, None);
            conn.send(&play::game_event(
                self.ids.game_event,
                game_event::NO_RESPAWN_BLOCK_AVAILABLE,
                0.0,
            ))
            .await?;
        }
        let dim = at.dim;
        let mut info = self.dimension_spawn(uuid, dim, login);
        let mut from = dim;
        if let Some(p) = self.hub.players.lock().unwrap().get_mut(&uuid) {
            info.game_mode = p.entry.game_mode as u8;
            from = p.dimension;
            p.dimension = dim;
        }
        self.changed_world(uuid, from, dim);
        if let Some(l) = self.live.lock().unwrap().get_mut(&uuid) {
            l.dimension = dim;
        }
        let changed = *client_dim != dim;
        if changed {
            *client_dim = dim;
            let _ = SESSION_DIM.try_with(|c| c.set(dim));
            self.active.store(dim.slot(), Ordering::Release);
        }
        conn.send(&chunkwake_protocol::inventory::respawn(
            self.ids.respawn,
            &info,
            0,
        ))
        .await?;
        self.send_map_markers(conn).await?;
        self.send_sky_state(conn, uuid, me.entity_id).await?;
        for packet in self.joined_packets(uuid) {
            conn.send(&packet).await?;
        }
        let spawn_chunk = (
            (spawn[0].floor() as i32) >> 4,
            (spawn[2].floor() as i32) >> 4,
        );
        // `PlayerList.respawn`: место раньше `sendLevelInfo`.
        conn.send(&play::player_position(
            self.ids.player_position,
            teleport_id,
            spawn,
            yaw,
            pitch,
        ))
        .await?;
        conn.send(&play::game_event(
            self.ids.game_event,
            game_event::LEVEL_CHUNKS_LOAD_START,
            0.0,
        ))
        .await?;
        if changed {
            stream.restart(spawn_chunk);
            conn.send(&play::set_chunk_cache_center(
                self.ids.set_chunk_cache_center,
                spawn_chunk.0,
                spawn_chunk.1,
            ))
            .await?;
            self.stream_start(conn, stream).await?;
        } else if spawn_chunk != stream.center() {
            self.stream_move(conn, stream, spawn_chunk).await?;
        }
        if let Some(model) = self.own_model(uuid) {
            conn.send(&model).await?;
        }
        if let Some(parrots) = self.shoulder_packet(uuid, me.entity_id) {
            conn.send(&parrots).await?;
        }
        self.send_health(conn, v).await?;
        self.send_inventory(conn, inv).await?;
        // Клиент сам не сбрасывает прыжок и гравитацию вместе с эффектом.
        self.sync_motion(conn, me.entry.uuid, me.entity_id, v, motion)
            .await?;
        // Остальные: убрать тело и показать игрока заново в точке спавна.
        self.hub.send_entity(
            Some(me.entry.uuid),
            play::remove_entities(self.ids.remove_entities, &[me.entity_id]),
            Some(EntityEvent::Gone(me.entity_id)),
        );
        self.moved(
            me.entry.uuid,
            Move {
                pos: Some(spawn),
                rot: Some((yaw, pitch)),
                on_ground: true,
            },
        );
        // Звук разрядки якоря слышит только сам игрок, в углу блока.
        if let Some(anchor) = self.anchor_at_spawn(uuid)
            && let Some(&id) = self
                .survival
                .sounds
                .get("minecraft:block.respawn_anchor.deplete")
        {
            conn.send(&play::sound(
                self.ids.sound,
                id,
                crate::sounds::BLOCKS,
                anchor.map(f64::from),
                1.0,
                1.0,
                rand::random(),
            ))
            .await?;
        }
        self.notify_event(Event::PlayerPostRespawn, uuid, || {
            let [x, y, z] = spawn;
            format!(
                "{x} {y} {z} {yaw} {pitch} {} {} {} DEATH",
                u8::from(at.bed),
                u8::from(at.anchor),
                u8::from(at.missing)
            )
        });
        tracing::info!("{} respawned", me.entry.name);
        Ok(spawn_chunk)
    }
}
