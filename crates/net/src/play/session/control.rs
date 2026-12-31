//! Поручения сессии: команды, плагины, тик мира.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Поле `LivingEntity`, которое выставил плагин.
    pub(super) async fn control_var(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        var: crate::live::Var,
        v: f32,
    ) -> Result<(), NetError> {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        use crate::live::Var;
        let vitals = &mut state.vitals;
        match var {
            Var::Fire => vitals.fire_ticks = v.max(0.0) as u32,
            Var::Air => {
                sess.environment.air = v as i32;
                vitals.air = sess.environment.air;
                let packet = chunkwake_protocol::inventory::set_entity_air(
                    ids.set_entity_data,
                    me.entity_id,
                    sess.environment.air,
                );
                conn.send(&packet).await?;
                self.hub.send(Some(uuid), packet);
            }
            Var::Freeze => {
                sess.environment.frozen = v.max(0.0) as u32;
                vitals.frozen = sess.environment.frozen;
                let packet = chunkwake_protocol::inventory::set_entity_frozen(
                    ids.set_entity_data,
                    me.entity_id,
                    sess.environment.frozen as i32,
                );
                conn.send(&packet).await?;
                self.hub.send(Some(uuid), packet);
            }
            Var::Fall => vitals.set_fall(f64::from(v)),
            Var::Absorption => {
                vitals.absorption = v.clamp(0.0, 2048.0);
                self.send_absorption(conn, me, vitals).await?;
            }
            Var::NoDamage => vitals.set_no_damage_ticks(v.clamp(0.0, 255.0) as u8),
            Var::LastDamage => vitals.set_last_damage(v),
            Var::Invulnerable => vitals.immune = v != 0.0,
            // `LivingEntity.setGliding`: без элитр следующий тик снимет.
            Var::Gliding => {
                sess.gliding = v != 0.0;
                self.mark_gliding(uuid, sess.gliding);
                self.send_pose(
                    conn,
                    me,
                    player_flags(
                        sess.sneaking,
                        vitals.sprinting,
                        sess.gliding,
                        sess.burning_visual,
                    ),
                )
                .await?;
            }
            Var::Glowing | Var::Invisible | Var::Swimming | Var::VisualFire => {
                let mask = match var {
                    Var::Glowing => 0x40,
                    Var::Invisible => 0x20,
                    Var::Swimming => 0x10,
                    _ => 0x01,
                };
                if let Some(p) = self.hub.players.lock().unwrap().get_mut(&uuid) {
                    p.plugin_flags = if v != 0.0 {
                        p.plugin_flags | mask
                    } else {
                        p.plugin_flags & !mask
                    };
                }
                self.send_pose(
                    conn,
                    me,
                    player_flags(
                        sess.sneaking,
                        vitals.sprinting,
                        sess.gliding,
                        sess.burning_visual,
                    ),
                )
                .await?;
            }
            Var::MaxAir => sess.environment.max_air = v as i32,
            Var::FreezeLock => sess.environment.freeze_locked = v != 0.0,
            Var::MaxNoDamage => vitals.invulnerable_duration = v as i32,
            Var::SaturatedRate => vitals.saturated_regen_rate = v.max(0.0) as u32,
            Var::UnsaturatedRate => vitals.unsaturated_regen_rate = v.max(0.0) as u32,
            Var::StarvationRate => vitals.starvation_rate = v.max(0.0) as u32,
            Var::ExpCooldown => {
                let ticks = v.max(0.0) as u32;
                sess.xp_delay = self
                    .sync_player_event(Event::PlayerExpCooldownChange, uuid, || {
                        format!("{ticks} PLUGIN")
                    })
                    .and_then(|r| r.trim().parse().ok())
                    .unwrap_or(ticks);
                vitals.xp_ready_at =
                    self.game_time.load(Ordering::Relaxed) + i64::from(sess.xp_delay);
            }
            Var::NoPickup => vitals.no_pickup = v != 0.0,
            // Флаг без таймера: держится, пока плагин не снимет (не дольше 255 тиков).
            Var::Riptiding => vitals.spin = if v != 0.0 { u8::MAX } else { 0 },
            Var::Pose => sess.fixed_pose = (v >= 0.0).then_some(v as u8),
            Var::ClearUse => {
                sess.eating = None;
                sess.drinking = None;
                sess.drawing = None;
                vitals.stop_blocking();
                self.using.lock().unwrap().remove(&uuid);
                // Та же стопка заново: клиент перестаёт её использовать.
                let held = state.inv.held_slot();
                self.send_slots(conn, &mut state.inv, &[held, survival::OFFHAND])
                    .await?;
            }
            Var::UseRemaining => {
                let done =
                    Instant::now() + std::time::Duration::from_millis(v.max(0.0) as u64 * 50);
                if let Some(d) = sess.drinking.as_mut() {
                    d.3 = done;
                }
                if let Some(e) = sess.eating.as_mut() {
                    e.4 = done;
                }
            }
        }
        Ok(())
    }

    /// Инвентарь плагина.
    pub(super) async fn control_open_plugin(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        pid: i32,
        title: String,
    ) -> Result<(), NetError> {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let menu = self
            .plugin_invs
            .lock()
            .unwrap()
            .get(&pid)
            .map(|p| (p.slots.len(), p.menu));
        if let Some((size, menu)) = menu.filter(|_| !state.vitals.dead) {
            if let Some(w) = sess.window.as_ref() {
                conn.send(&chunkwake_protocol::inventory::container_close(
                    ids.container_close,
                    w.id,
                ))
                .await?;
            }
            self.close_with_event(
                &mut state.inv,
                &mut state.ender,
                &mut sess.window,
                uuid,
                "OPEN_NEW",
            )
            .await;
            sess.next_window = sess.next_window % 100 + 1;
            let pos = plugin_pos(pid);
            let mut w = Window {
                id: sess.next_window,
                kind: Kind::Chest(size),
                pos,
                second: None,
                slots: Vec::new(),
                data: [0; 4],
                enchant: [i32::MIN; 10],
                offer: None,
                stone_selection: None,
                loom_selection: None,
                anvil_name: None,
                anvil_cost: 0,
                anvil_materials: 0,
                anvil_only_renaming: false,
                crafter: [i32::MIN; 10],
                merchant: None,
                revision: 0,
                forced: false,
            };
            w.slots = self.window_slots(&w);
            let title = serde_json::from_str(&title)
                .unwrap_or_else(|_| serde_json::json!({"translate": "container.chest"}));
            conn.send(&chunkwake_protocol::inventory::open_screen(
                ids.open_screen,
                w.id,
                menu,
                &title,
            ))
            .await?;
            self.send_window(conn, &mut state.inv, Some(&w), w.id)
                .await?;
            sess.window = Some(w);
            self.container_viewers(uuid, &[pos], true);
        }
        Ok(())
    }

    /// Окно станка или контейнера из мира по просьбе плагина.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn control_open_station(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        id: i32,
        kind: String,
        pos: [i32; 3],
        title: String,
    ) -> Result<(), NetError> {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        if let Some((kind, pos, second, menu)) = self
            .station_window(&kind, pos)
            .filter(|_| !state.vitals.dead)
        {
            if let Some(w) = sess.window.as_ref() {
                conn.send(&chunkwake_protocol::inventory::container_close(
                    ids.container_close,
                    w.id,
                ))
                .await?;
            }
            self.close_with_event(
                &mut state.inv,
                &mut state.ender,
                &mut sess.window,
                uuid,
                "OPEN_NEW",
            )
            .await;
            let mut w = Window::new(id, kind, pos);
            w.second = second;
            w.forced = true;
            if matches!(kind, Kind::Chest(27)) && menu == self.survival.menu_jukebox {
                w.data[jukebox::PLAYLIST_WINDOW] = 1;
            }
            if kind == Kind::EnderChest {
                state.ender.resize(survival::ENDER_SLOTS, None);
                w.slots = state.ender.clone();
            } else {
                w.slots = self.window_slots(&w);
            }
            let title = serde_json::from_str(&title).unwrap_or_default();
            conn.send(&chunkwake_protocol::inventory::open_screen(
                ids.open_screen,
                w.id,
                menu,
                &title,
            ))
            .await?;
            self.send_window(conn, &mut state.inv, Some(&w), w.id)
                .await?;
            self.send_window_data(conn, &mut w, state.xp.seed, uuid)
                .await?;
            let positions = w.positions();
            sess.window = Some(w);
            if matches!(kind, Kind::Chest(_) | Kind::EnderChest) {
                for (pos, n) in self.container_viewers(uuid, &positions, true) {
                    self.show_container(pos, n, true);
                }
            }
        }
        Ok(())
    }

    /// Окно торговли по просьбе плагина.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn control_open_merchant(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        id: i32,
        merchant: i32,
        level: i32,
        title: String,
    ) -> Result<(), NetError> {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        if !state.vitals.dead && self.is_villager(merchant) {
            if let Some(w) = sess.window.as_ref() {
                conn.send(&chunkwake_protocol::inventory::container_close(
                    ids.container_close,
                    w.id,
                ))
                .await?;
            }
            self.close_with_event(
                &mut state.inv,
                &mut state.ender,
                &mut sess.window,
                uuid,
                "OPEN_NEW",
            )
            .await;
            let mut w = Window::new(id, Kind::Merchant, me.pos.map(|c| c.floor() as i32));
            w.slots = vec![None; 3];
            w.merchant = Some(villagers::MerchantWindow {
                villager: merchant,
                selected: None,
            });
            w.forced = true;
            let title = serde_json::from_str(&title).unwrap_or_default();
            conn.send(&chunkwake_protocol::inventory::open_screen(
                ids.open_screen,
                w.id,
                self.survival.menu_merchant,
                &title,
            ))
            .await?;
            self.send_window(conn, &mut state.inv, Some(&w), w.id)
                .await?;
            let _ = level;
            if let Some(p) = self.villager_offers_packet(w.id, merchant, uuid) {
                conn.send(&p).await?;
            }
            self.set_villager_trading(merchant, Some(uuid));
            sess.window = Some(w);
        }
        Ok(())
    }

    /// Контейнер изменили снаружи: окно догоняет блок.
    pub(super) async fn control_container_changed(
        &self,
        conn: &mut Connection,
        state: &mut PlayerState,
        sess: &mut Session,
        pos: [i32; 3],
    ) -> Result<(), NetError> {
        let ids = &self.ids;
        if let Some(w) = sess
            .window
            .as_mut()
            .filter(|w| w.positions().contains(&pos))
        {
            if matches!(w.kind, Kind::Crafter(_)) {
                w.kind = Kind::Crafter(self.crafter_disabled(pos));
                let data = self.crafter_data(pos);
                for (i, (&v, old)) in data.iter().zip(w.crafter.iter_mut()).enumerate() {
                    if v != *old {
                        *old = v;
                        conn.send(&chunkwake_protocol::inventory::container_set_data(
                            ids.container_set_data,
                            w.id,
                            i as i16,
                            v as i16,
                        ))
                        .await?;
                    }
                }
            }
            let slots = self.window_slots(w);
            // Крафтер: только данные (слот вкл/выкл, `triggered`) —
            // у ванили `broadcastChanges` шлёт лишь изменившееся.
            let same = matches!(w.kind, Kind::Crafter(_)) && slots == w.slots;
            w.slots = slots;
            if !same {
                self.send_window(conn, &mut state.inv, Some(w), w.id)
                    .await?;
            }
            if w.data[jukebox::PLAYLIST_WINDOW] != 0 && matches!(w.kind, Kind::Chest(_)) {
                let slot = self.playlist_position([w.pos[0], w.pos[1] - 1, w.pos[2]]);
                if slot != w.data[0] {
                    w.data[0] = slot;
                    conn.send(&chunkwake_protocol::inventory::container_set_data(
                        ids.container_set_data,
                        w.id,
                        0,
                        slot as i16,
                    ))
                    .await?;
                }
            }
            if w.kind == Kind::Lectern {
                let (_, page, _) = self.lectern_page_state(pos);
                if page != w.data[0] {
                    w.data[0] = page;
                    conn.send(&chunkwake_protocol::inventory::container_set_data(
                        ids.container_set_data,
                        w.id,
                        0,
                        page as i16,
                    ))
                    .await?;
                }
            }
        }
        Ok(())
    }

    /// Переход в другое измерение: клиент получает `respawn` с новым `SpawnInfo`.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn control_change_dimension(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        dim: Dimension,
        pos: [f64; 3],
        (yaw, pitch): (f32, f32),
    ) -> Result<(), NetError> {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        self.wake_player(uuid);
        // Пока сессия ещё в прежнем мире: транспорт остаётся там.
        let vehicle = self.vehicle_id(uuid);
        if self.leave_vehicles(uuid) {
            self.send_step_off(conn, vehicle).await?;
            (sess.in_boat, sess.in_cart, sess.in_horse) = (false, false, None);
        }
        let mut spawn = self.dimension_spawn(uuid, dim, &sess.login);
        // Режим нынешний, а не со входа: `respawn` его выставляет.
        let mode = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map_or(spawn.game_mode, |p| p.entry.game_mode as u8);
        spawn.game_mode = mode;
        // Сравнивается с измерением, где клиент сейчас, а не
        // со входом: иначе возврат из Ада шёл без `respawn`.
        if dim != sess.client_dim {
            sess.client_dim = dim;
            let _ = SESSION_DIM.try_with(|c| c.set(dim));
            // `ServerPlayer.teleport`: `KEEP_ALL_DATA` (3),
            // сложность, права, способности и `sendLevelInfo`,
            // который кончается `LEVEL_CHUNKS_LOAD_START`, —
            // без него клиент не снимает экран загрузки.
            conn.send(&chunkwake_protocol::inventory::respawn(
                ids.respawn,
                &spawn,
                3,
            ))
            .await?;
            conn.send(&play::change_difficulty(
                ids.change_difficulty,
                self.difficulty().id(),
                self.survival.difficulty_locked.load(Ordering::Relaxed),
            ))
            .await?;
            let level = self.op_level(uuid);
            conn.send(&permission_event(ids.entity_event, me.entity_id, level))
                .await?;
            conn.send(&self.abilities_packet(uuid, mode)).await?;
            sess.visible.clear();
            sess.out.clear();
            // После `respawn` клиент выбросил все чанки: поток
            // начинается заново, иначе общие с прежним центром
            // не пришли бы.
            let chunk = ((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4);
            sess.stream.restart(chunk);
            if !sess.forced_view {
                sess.r_view = self.player_view(uuid, me.view_distance);
                self.view_radius.fetch_max(sess.r_view, Ordering::Relaxed);
                sess.stream.set_radius(sess.r_view);
            }
            conn.send(&play::set_chunk_cache_center(
                ids.set_chunk_cache_center,
                chunk.0,
                chunk.1,
            ))
            .await?;
            // `ServerPlayer.teleport`: место раньше `sendLevelInfo`. Иначе
            // клиент ждёт чанк у прежней точки, снимает экран загрузки до
            // прихода настоящих чанков и падает сквозь пол.
            sess.teleport_id += 1;
            sess.center = self
                .teleport(
                    conn,
                    uuid,
                    pos,
                    yaw,
                    pitch,
                    sess.teleport_id,
                    &mut sess.stream,
                )
                .await?;
            conn.send(&play::game_event(
                ids.game_event,
                game_event::LEVEL_CHUNKS_LOAD_START,
                0.0,
            ))
            .await?;
            self.stream_start(conn, &mut sess.stream).await?;
            self.send_map_markers(conn).await?;
            self.send_sky_state(conn, uuid, me.entity_id).await?;
            for packet in self.joined_packets(uuid) {
                conn.send(&packet).await?;
            }
            // `PlayerList.sendAllPlayerInfo`: новый `LocalPlayer`
            // клиента пуст — инвентарь, ячейка, здоровье, опыт
            // и эффекты приходят заново.
            self.send_inventory(conn, &mut state.inv).await?;
            conn.send(&chunkwake_protocol::inventory::set_held_slot(
                ids.set_held_slot,
                state.inv.selected as i32,
            ))
            .await?;
            self.send_health(conn, &state.vitals).await?;
            self.send_xp(conn, me.entity_id, &state.xp).await?;
            for e in &state.vitals.effects {
                conn.send(&chunkwake_protocol::inventory::update_mob_effect(
                    ids.update_mob_effect,
                    me.entity_id,
                    e.id,
                    e.amplifier as i32,
                    e.duration,
                    e.flags(),
                ))
                .await?;
            }
        } else {
            sess.teleport_id += 1;
            sess.center = self
                .teleport(
                    conn,
                    uuid,
                    pos,
                    yaw,
                    pitch,
                    sess.teleport_id,
                    &mut sess.stream,
                )
                .await?;
        }
        state.vitals.reset_fall(pos);
        sess.out.clear();
        self.refresh_visible(uuid, &sess.stream, &mut sess.visible, &mut sess.out);
        if !sess.out.is_empty() {
            conn.send_frames(&sess.out).await?;
        }
        Ok(())
    }

    /// Поручение сессии от команды, тика или плагина.
    pub(super) async fn on_control(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        c: Control,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        self.control_taken(uuid, &c);
        let c = match c {
            Control::AfterShot(shot, _) if sess.wounded_by != Some(shot) => {
                return Ok(Flow::Done);
            }
            Control::AfterShot(_, then) => *then,
            c => c,
        };
        match c {
            Control::AfterShot(..) => {}
            Control::Shutdown => return Ok(Flow::Close),
            Control::Wake if self.leaving_for_configuration(me.entry.uuid) => {
                return Ok(Flow::Close);
            }
            Control::Wake => {}
            Control::Kick(reason) => {
                // `ServerCommonPacketListenerImpl.disconnect`: причина клиенту.
                conn.send(&text::disconnect_json(ids.disconnect, &reason))
                    .await?;
                conn.flush().await?;
                return Ok(Flow::Close);
            }
            Control::Transfer(host, port) => {
                conn.send(&play::transfer(ids.transfer, &host, port))
                    .await?;
                conn.flush().await?;
                return Ok(Flow::Close);
            }
            Control::Give {
                item,
                count,
                extra,
                damage,
                max,
                shown,
            } => {
                let (changed, left) = state.inv.add_components(item, count, max, extra, damage);
                self.send_slots(conn, &mut state.inv, &changed).await?;
                if shown {
                    // `Inventory.add`: у творческого лишнее просто исчезает.
                    let creative = sess.login.spawn.game_mode == 1;
                    let left = if creative { 0 } else { left };
                    let stack = Stack {
                        item,
                        count,
                        damage,
                        extra,
                    };
                    self.show_given(uuid, stack, left, max);
                }
            }
            Control::Hurt(d, cause, origin, disable, breach, blame) => {
                sess.wounded_by = None;
                if !state.vitals.dead && matches!(sess.login.spawn.game_mode, 0 | 2) {
                    let before = state.vitals.health + state.vitals.absorption;
                    self.hurt_at(
                        conn,
                        me,
                        &mut state.vitals,
                        &mut state.inv,
                        &mut state.xp,
                        d,
                        cause,
                        origin,
                        disable,
                        breach,
                        blame,
                    )
                    .await?;
                    let hurt = state.vitals.health + state.vitals.absorption < before;
                    if hurt {
                        sess.wounded_by = blame.direct.map_or(Some(MELEE), |(id, _)| Some(id));
                    }
                    if let Some(sound) = blame.flight.and_then(|f| f.sound)
                        && let Some(at) = origin
                        && (hurt || sound == "minecraft:item.trident.hit")
                    {
                        self.arrow_sound(sound, at);
                        // `PLAY_ARROW_HIT_SOUND`: стрелок слышит своё попадание.
                        if let Some(owner) = blame.by.map(Uuid::from_u128)
                            && owner != uuid
                            && !matches!(cause, Cause::Typed(_))
                        {
                            self.send_to(owner, play::game_event(self.ids.game_event, 6, 0.0));
                        }
                    }
                    // `AbstractArrow.onHitEntity`: застряла, если ранила.
                    if hurt
                        && !state.vitals.dead
                        && matches!(cause, Cause::Arrow | Cause::MobArrow(_))
                        && !blame.direct.is_some_and(|(id, _)| self.arrow_pierces(id))
                    {
                        self.arrow_stuck(me.entity_id);
                    }
                    if matches!(cause, Cause::Mob("minecraft:bee"))
                        && state.vitals.health + state.vitals.absorption < before
                    {
                        self.sting_stuck(me.entity_id);
                    }
                }
                // Удар раввагера обработан (в том числе щитом);
                // не оставляем след для следующих попаданий.
                if matches!(cause, Cause::Mob("minecraft:ravager")) {
                    self.mob_strikes.lock().unwrap().remove(&uuid);
                }
            }
            Control::Var(var, v) => self.control_var(conn, me, state, sess, var, v).await?,

            Control::Ignite(ticks) => {
                if !state.vitals.dead {
                    state.vitals.fire_ticks = state.vitals.fire_ticks.max(ticks);
                }
            }
            Control::Heal(amount) => {
                let amount = self.regain_event(uuid, amount, "CUSTOM");
                if !state.vitals.dead {
                    state.vitals.heal(amount);
                    self.send_health(conn, &state.vitals).await?;
                }
            }
            Control::Health(h) => {
                if !state.vitals.dead {
                    state.vitals.max_health = self.session_attribute(
                        uuid,
                        "minecraft:max_health",
                        &state.inv,
                        &state.vitals.effects,
                    ) as f32;
                    state.vitals.health = h.min(state.vitals.max_health);
                    self.send_health(conn, &state.vitals).await?;
                    if h <= 0.0 && state.vitals.damage(0.0) {
                        self.die(
                            conn,
                            me,
                            &mut state.inv,
                            &mut state.xp,
                            Cause::Generic,
                            survival::Blame::NONE,
                            0.0,
                        )
                        .await?;
                    }
                }
            }
            Control::Kill => {
                let cause = Cause::Typed("minecraft:generic_kill");
                if state.vitals.damage(f32::MAX) {
                    self.hub.send(
                        None,
                        self.damage_packet(me.entity_id, cause.damage_type(), None, None),
                    );
                    self.player_cry(uuid, crate::play::combat::PLAYER_DEATH);
                    self.send_health(conn, &state.vitals).await?;
                    self.die(
                        conn,
                        me,
                        &mut state.inv,
                        &mut state.xp,
                        cause,
                        survival::Blame::NONE,
                        0.0,
                    )
                    .await?;
                }
            }
            Control::Food(f) => {
                state.vitals.food = f;
                self.send_health(conn, &state.vitals).await?;
            }
            Control::Saturation(s) => {
                state.vitals.saturation = s;
                self.send_health(conn, &state.vitals).await?;
            }
            Control::Exhaustion(e) => state.vitals.exhaustion = e,
            Control::GameMode(mode) => {
                if mode == 3 {
                    self.wake_player(uuid);
                }
                sess.login.spawn.game_mode = mode;
                state.game_mode = Some(mode);
                sess.survival = matches!(mode, 0 | 2);
                if let Some((feet, _, _)) = self.player_at(uuid) {
                    state.vitals.reset_fall(feet);
                }
                self.set_game_mode(conn, uuid, mode, false).await?;
                sess.flying = self.abilities(uuid).flying;
                self.refresh_glide(
                    conn,
                    me,
                    state,
                    sess.sneaking,
                    sess.flying,
                    &mut sess.gliding,
                )
                .await?;
            }
            Control::Slot(w, s) => {
                state.inv.slots[w] = s;
                self.send_slots(conn, &mut state.inv, &[w]).await?;
                self.refresh_glide(
                    conn,
                    me,
                    state,
                    sess.sneaking,
                    sess.flying,
                    &mut sess.gliding,
                )
                .await?;
            }
            Control::OpenPlugin(pid, title) => {
                self.control_open_plugin(conn, me, state, sess, pid, title)
                    .await?
            }

            Control::OpenStation {
                id,
                kind,
                pos,
                title,
            } => {
                self.control_open_station(conn, me, state, sess, id, kind, pos, title)
                    .await?
            }

            Control::OpenMerchant {
                id,
                merchant,
                level,
                title,
            } => {
                self.control_open_merchant(conn, me, state, sess, id, merchant, level, title)
                    .await?
            }

            Control::Payload(channel, data) => {
                conn.send(&crate::payload::custom_payload(
                    ids.custom_payload,
                    &channel,
                    &data,
                ))
                .await?;
            }
            Control::CloseWindow => {
                if let Some(w) = sess.window.as_ref() {
                    conn.send(&chunkwake_protocol::inventory::container_close(
                        ids.container_close,
                        w.id,
                    ))
                    .await?;
                    self.close_with_event(
                        &mut state.inv,
                        &mut state.ender,
                        &mut sess.window,
                        uuid,
                        "PLUGIN",
                    )
                    .await;
                    self.send_inventory(conn, &mut state.inv).await?;
                }
            }
            Control::Clear => {
                state.inv.slots = [None; survival::SLOTS];
                state.inv.carried = None;
                if let Some(w) = sess.window.as_ref() {
                    self.send_window(conn, &mut state.inv, Some(w), w.id)
                        .await?;
                } else {
                    self.send_inventory(conn, &mut state.inv).await?;
                }
                self.refresh_glide(
                    conn,
                    me,
                    state,
                    sess.sneaking,
                    sess.flying,
                    &mut sess.gliding,
                )
                .await?;
            }
            Control::ClearItem { wanted, max, .. } => {
                let test = wanted
                    .as_deref()
                    .and_then(|text| crate::play::commands::item_predicate::read(self, text).ok());
                state.inv.take_selected(
                    &|stack| {
                        test.as_ref()
                            .is_none_or(|(test, _)| test.matches(self, stack))
                    },
                    max,
                );
                if let Some(w) = sess.window.as_ref() {
                    self.send_window(conn, &mut state.inv, Some(w), w.id)
                        .await?;
                } else {
                    self.send_inventory(conn, &mut state.inv).await?;
                }
                self.refresh_glide(
                    conn,
                    me,
                    state,
                    sess.sneaking,
                    sess.flying,
                    &mut sess.gliding,
                )
                .await?;
            }
            Control::Selected(s) => {
                state.inv.selected = s;
                sess.eating = None;
                conn.send(&chunkwake_protocol::inventory::set_held_slot(
                    ids.set_held_slot,
                    s as i32,
                ))
                .await?;
            }
            Control::EnchantSeed(seed) => state.xp.seed = seed,
            Control::CookieRequest(key) => {
                let Some(index) = player_prefs::RAW_PACKETS
                    .iter()
                    .position(|n| *n == "cookie_request")
                else {
                    return Ok(Flow::Done);
                };
                let mut w = chunkwake_protocol::codec::Writer::new();
                w.var_int(self.raw_packets[index]).string(&key);
                sess.cookies_asked.push(key);
                conn.send(&w.buf).await?;
            }
            Control::SaveData => {
                self.snapshot(uuid, state);
                if let Some(source) = self.players_source.get() {
                    source.schedule_save();
                }
            }
            Control::Top(i, stack) => {
                if let Some(w) = sess.window.as_mut()
                    && let Some(slot) = w.slots.get_mut(i)
                {
                    *slot = stack;
                    if let Some(m) = w.merchant.filter(|_| i < 2) {
                        w.slots[2] = self.merchant_result(m, &w.slots[..2]);
                    }
                    let wid = w.id;
                    self.send_window(conn, &mut state.inv, Some(&*w), wid)
                        .await?;
                } else if sess.window.is_none() && i < 5 {
                    state.inv.slots[i] = stack;
                    self.send_slots(conn, &mut state.inv, &[i]).await?;
                }
            }
            Control::Cursor(s) => {
                state.inv.carried = s;
                if let Some(w) = sess.window.as_ref() {
                    self.send_window(conn, &mut state.inv, Some(w), w.id)
                        .await?;
                } else {
                    self.send_inventory(conn, &mut state.inv).await?;
                }
            }
            Control::Inventory => {
                if let Some(w) = sess.window.as_ref() {
                    self.send_window(conn, &mut state.inv, Some(w), w.id)
                        .await?;
                } else {
                    self.send_inventory(conn, &mut state.inv).await?;
                }
            }
            Control::Attack(target) => {
                if !state.vitals.dead {
                    let how = AttackPose {
                        mode: sess.login.spawn.game_mode,
                        riding: sess.in_boat || sess.in_cart,
                        gliding: sess.gliding,
                        sneaking: sess.sneaking,
                        burning: sess.burning_visual,
                        far: true,
                    };
                    self.player_attacks(conn, me, state, target, how).await?;
                }
            }
            Control::Velocity(mut v) => {
                if let Some(reply) = self.sync_player_event(Event::PlayerVelocity, uuid, || {
                    format!("{} {} {}", v[0], v[1], v[2])
                }) {
                    if reply == "c" {
                        return Ok(Flow::Done);
                    }
                    let mut f = reply.split(' ').filter_map(|p| p.parse::<f64>().ok());
                    if let (Some(x), Some(y), Some(z)) = (f.next(), f.next(), f.next()) {
                        v = [x, y, z];
                    }
                }
                sess.allow_impulse(v);
                conn.send(&play::set_entity_motion(
                    ids.set_entity_motion,
                    me.entity_id,
                    v,
                ))
                .await?;
            }
            Control::Impulse(v, wind) => {
                sess.allow_impulse(v);
                let at = self.player_at(uuid).map(|(pos, _, _)| pos[1]);
                state.vitals.wind_impulse(at.filter(|_| wind));
                conn.send(&play::add_entity_motion(
                    ids.add_entity_motion,
                    me.entity_id,
                    v,
                ))
                .await?;
            }
            Control::AllowFlight(v) => {
                self.set_flight(uuid, Some(v), None);
                sess.flying = self.abilities(uuid).flying;
                conn.send(&self.abilities_packet(uuid, sess.login.spawn.game_mode))
                    .await?;
                self.refresh_glide(
                    conn,
                    me,
                    state,
                    sess.sneaking,
                    sess.flying,
                    &mut sess.gliding,
                )
                .await?;
            }
            Control::Flying(v) => {
                self.set_flight(uuid, None, Some(v));
                sess.flying = self.abilities(uuid).flying;
                conn.send(&self.abilities_packet(uuid, sess.login.spawn.game_mode))
                    .await?;
                self.refresh_glide(
                    conn,
                    me,
                    state,
                    sess.sneaking,
                    sess.flying,
                    &mut sess.gliding,
                )
                .await?;
            }
            Control::Sneaking(v) => {
                sess.sneaking = v;
                self.set_sneaking(uuid, v);
            }
            Control::Sprinting(v) => {
                state.vitals.sprinting = v;
                self.set_sprinting(uuid, v);
            }
            Control::HealthScale(scale) => {
                state.vitals.health_scale = scale;
                sess.attribute_seen = u64::MAX;
                if scale.is_none() {
                    // Настоящий максимум вернёт следующая сверка атрибутов.
                    self.send_max_health(conn, me.entity_id, f64::from(state.vitals.max_health))
                        .await?;
                }
                self.send_health(conn, &state.vitals).await?;
            }
            Control::ResetAttack => state.vitals.reset_attack(),
            Control::Visibility {
                id,
                on,
                hide,
                seq,
                player,
            } => {
                if let Some(packet) = self.settle_visibility(uuid, id, on, hide, seq, player)
                    && let Some(frame) = self.frame_for(uuid, &packet)
                {
                    conn.send_frames(&frame).await?;
                }
                if !hide {
                    sess.stream.introduced.insert(id);
                }
            }
            Control::BreakBlock(pos) => {
                let block = self.block(pos).unwrap_or(AIR);
                if block != AIR && sess.login.spawn.game_mode == 1 {
                    self.break_block(conn, uuid, pos, None, 0).await?;
                } else if block != AIR {
                    self.mine(conn, uuid, pos, block, state).await?;
                }
            }
            Control::ViewDistance(n) => {
                let want = n.map_or_else(
                    || self.player_view(uuid, me.view_distance),
                    |n| i32::from(n).clamp(2, 32),
                );
                sess.forced_view = n.is_some();
                if want != sess.r_view {
                    sess.r_view = want;
                    self.view_radius.fetch_max(sess.r_view, Ordering::Relaxed);
                    self.stream_resize(conn, &mut sess.stream, sess.r_view)
                        .await?;
                }
            }
            Control::Chat(text) => self.say(uuid, &me.entry.name, &text).await,
            Control::Furnace(pos, data, items) => {
                if let Some(w) = sess.window.as_mut().filter(|w| w.pos == pos) {
                    for (i, (&v, old)) in data.iter().zip(w.data.iter_mut()).enumerate() {
                        if v != *old {
                            *old = v;
                            conn.send(&chunkwake_protocol::inventory::container_set_data(
                                ids.container_set_data,
                                w.id,
                                i as i16,
                                v as i16,
                            ))
                            .await?;
                        }
                    }
                    if items {
                        w.slots = self.window_slots(w);
                        self.send_window(
                            conn,
                            &mut state.inv,
                            sess.window.as_ref(),
                            sess.window.as_ref().map_or(0, |w| w.id),
                        )
                        .await?;
                    }
                }
            }
            Control::Brewing(pos, data, items) => {
                if let Some(w) = sess
                    .window
                    .as_mut()
                    .filter(|w| w.pos == pos && w.kind == Kind::Brewing)
                {
                    for (i, &v) in data.iter().enumerate() {
                        if v != w.data[i] {
                            w.data[i] = v;
                            conn.send(&chunkwake_protocol::inventory::container_set_data(
                                ids.container_set_data,
                                w.id,
                                i as i16,
                                v as i16,
                            ))
                            .await?;
                        }
                    }
                    if items {
                        w.slots = self.window_slots(w);
                        self.send_window(conn, &mut state.inv, Some(w), w.id)
                            .await?;
                    }
                }
            }
            Control::ContainerChanged(pos) => {
                self.control_container_changed(conn, state, sess, pos)
                    .await?
            }

            Control::Effect {
                effect: e,
                force,
                command,
            } => {
                self.grant_effect(
                    conn,
                    me,
                    &mut state.vitals,
                    &mut state.inv,
                    &mut state.xp,
                    sess.survival,
                    e,
                    force,
                    command,
                )
                .await?;
            }
            Control::ClearEffect { id, command } => {
                self.revoke_effects(conn, me, &mut state.vitals, id, command)
                    .await?;
            }
            Control::Xp(change) => {
                let old = state.xp.level;
                if state.xp.apply(change) {
                    self.send_xp(conn, me.entity_id, &state.xp).await?;
                    self.xp_sounds(me.entry.uuid, old, &state.xp);
                    if let Some(w) = sess.window.as_mut().filter(|w| w.kind == Kind::Enchanting) {
                        self.refresh_enchant(conn, w, state.xp.seed, uuid).await?;
                    }
                }
            }
            // Раньше места: сидящий клиент `player_position` пропускает.
            Control::StepOff(vehicle) => {
                self.send_step_off(conn, Some(vehicle)).await?;
                (sess.in_boat, sess.in_cart, sess.in_horse) = (false, false, None);
            }
            Control::Aboard(vehicle) => {
                sess.in_boat = self.boat_of_rider(uuid).is_some();
                let mob = self.sim().mobs.lock().unwrap().contains_key(&vehicle);
                sess.in_horse = mob.then_some(vehicle);
                sess.in_cart = !sess.in_boat && !mob;
            }
            Control::Teleport(..) | Control::Shift(_) => {
                let shift = match c {
                    Control::Teleport(pos, yaw, pitch) => crate::live::Shift {
                        pos,
                        yaw,
                        pitch,
                        relatives: 0,
                        from: None,
                        look: None,
                    },
                    Control::Shift(shift) => shift,
                    _ => return Ok(Flow::Pass),
                };
                let crate::live::Shift {
                    pos, yaw, pitch, ..
                } = shift;
                self.wake_player(uuid);
                let vehicle = self.vehicle_id(uuid);
                if self.leave_vehicles(uuid) {
                    self.send_step_off(conn, vehicle).await?;
                    (sess.in_boat, sess.in_cart, sess.in_horse) = (false, false, None);
                }
                sess.teleport_id += 1;
                sess.center = self
                    .teleport_by(
                        conn,
                        uuid,
                        pos,
                        yaw,
                        pitch,
                        shift.relatives,
                        shift.from,
                        shift.look.is_some(),
                        sess.teleport_id,
                        &mut sess.stream,
                    )
                    .await?;
                if let Some((at, entity)) = shift.look {
                    conn.send(&play::player_look_at(ids.player_look_at, false, at, entity))
                        .await?;
                }
                state.vitals.reset_fall(pos);
                sess.out.clear();
                self.refresh_visible(uuid, &sess.stream, &mut sess.visible, &mut sess.out);
                if !sess.out.is_empty() {
                    conn.send_frames(&sess.out).await?;
                }
            }
            // Переход в другое измерение: клиент получает `respawn`
            // с новым `SpawnInfo`, чанки старого мира забываются.
            Control::Credits => {
                // `GameEvent.WIN_GAME`, 1 — показать титры.
                conn.send(&play::game_event(ids.game_event, game_event::WIN_GAME, 1.0))
                    .await?;
            }
            Control::DimensionChange(dim, pos, (yaw, pitch)) => {
                self.control_change_dimension(conn, me, state, sess, dim, pos, (yaw, pitch))
                    .await?
            }
        }
        self.publish_live(uuid, state, sess.login.spawn.game_mode);
        Ok(Flow::Pass)
    }
}
