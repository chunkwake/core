//! Движение, транспорт и состояние игрока.

use super::super::steps::Footing;
use super::*;

/// `Player.STANDING_DIMENSIONS`: ширина тела.
const PLAYER_WIDTH: f64 = 0.6;

type Pose = ([f64; 3], f32, f32);

/// Paper `lastPosX/Y/Z`, `lastYaw`, `lastPitch`: где игрок был при последнем
/// принятом `PlayerMoveEvent`. Мелкие шаги копятся от этого места, и по
/// сантиметру плагин не обойти.
#[derive(Default)]
pub(in crate::play) struct EventPose(Option<(i32, Pose)>);

#[own_unit]
impl EventPose {
    /// Место прошлого события; после телепорта (новый `teleport_id`) — `here`.
    fn last(&mut self, teleport_id: i32, here: Pose) -> Pose {
        match self.0 {
            Some((id, pose)) if id == teleport_id => pose,
            _ => {
                self.0 = Some((teleport_id, here));
                here
            }
        }
    }

    fn set(&mut self, teleport_id: i32, pose: Pose) {
        self.0 = Some((teleport_id, pose));
    }
}

/// Порог Paper: сдвиг больше 1/16 блока или суммарный поворот больше 10°.
fn moved_enough(from: Pose, to: Pose) -> bool {
    let d2: f64 = (0..3).map(|i| (to.0[i] - from.0[i]).powi(2)).sum();
    d2 > 1.0 / 256.0 || (to.1 - from.1).abs() + (to.2 - from.2).abs() > 10.0
}

#[own_unit]
impl PlayPlan {
    /// `ServerGamePacketListenerImpl.handleMovePlayer`.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn on_move(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
        has_pos: bool,
        has_rot: bool,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let mut m = play::read_move(r, has_pos, has_rot)?;
        // `ServerGamePacketListenerImpl.containsInvalidValues`: NaN и
        // бесконечность в позиции или повороте — кик. Иначе NaN попадал
        // в позицию игрока, рассылался остальным и сохранялся на диск.
        let finite = m.pos.is_none_or(|p| p.iter().all(|v| v.is_finite()))
            && m.rot
                .is_none_or(|(yaw, pitch)| yaw.is_finite() && pitch.is_finite());
        if !finite {
            conn.send(&text::disconnect_json(
                ids.disconnect,
                r#"{"translate":"multiplayer.disconnect.invalid_player_movement"}"#,
            ))
            .await?;
            conn.flush().await?;
            return Ok(Flow::Close);
        }
        if state.vitals.dead {
            return Ok(Flow::Done);
        }
        // `clampHorizontal`/`clampVertical`: ±3·10⁷ по X/Z, ±2·10⁷ по Y.
        if let Some(p) = m.pos.as_mut() {
            p[0] = p[0].clamp(-3.0e7, 3.0e7);
            p[1] = p[1].clamp(-2.0e7, 2.0e7);
            p[2] = p[2].clamp(-3.0e7, 3.0e7);
        }
        // Лодку могли разбить, а из вагонетки — высадить: сверяемся с миром.
        sess.in_boat = sess.in_boat && self.boat_of_rider(uuid).is_some();
        sess.in_cart = sess.in_cart
            && (self.cart_of_rider(uuid).is_some()
                || self.cushion_of_rider(uuid).is_some()
                || self.loose_vehicle(uuid).is_some());
        // `handlePlayerPositionChange`, пассажир: только поворот. Позицию
        // клиент шлёт, пока не узнал о посадке, и она ничего не значит:
        // место пассажира задаёт транспорт, а сходит он по шифту.
        let riding = sess.in_boat || sess.in_cart || sess.in_horse.is_some();
        if riding {
            m.pos = None;
        }
        // `handleMovePlayer`: `moved − expected > 100` (300 в полёте на
        // элитрах) — «moved too quickly», игрок возвращается на место.
        // Правила `player_movement_check` и `elytra_movement_check`.
        if let Some(to) = m.pos
            && self.rule_flag("player_movement_check")
            && (!sess.gliding || self.rule_flag("elytra_movement_check"))
            && let Some((from, fyaw, fpitch)) = self.player_at(uuid)
        {
            let moved: f64 = (0..3).map(|i| (to[i] - from[i]).powi(2)).sum();
            let limit = if sess.gliding { 300.0 } else { 100.0 };
            // `PlayerFailMoveEvent`: плагин может пропустить сдвиг или убрать предупреждение.
            let (mut allowed, mut log) = (false, true);
            if moved - sess.impulse2 > limit
                && let Some(reply) = self
                    .plugin_event(Event::FailMove, uuid, || {
                        let (tyaw, tpitch) = m.rot.unwrap_or((fyaw, fpitch));
                        format!(
                            "{} {} {} {fyaw} {fpitch} {} {} {} {tyaw} {tpitch} MOVED_TOO_QUICKLY 1",
                            from[0], from[1], from[2], to[0], to[1], to[2]
                        )
                    })
                    .await
                && let Some((a, l)) = reply.trim().split_once(' ')
            {
                (allowed, log) = (a == "1", l == "1");
            }
            if moved - sess.impulse2 > limit && !allowed {
                if log {
                    tracing::warn!(
                        "{} moved too quickly! {},{},{}",
                        me.entry.name,
                        to[0] - from[0],
                        to[1] - from[1],
                        to[2] - from[2]
                    );
                }
                sess.teleport_id += 1;
                sess.center = self
                    .teleport(
                        conn,
                        uuid,
                        from,
                        fyaw,
                        fpitch,
                        sess.teleport_id,
                        &mut sess.stream,
                    )
                    .await?;
                return Ok(Flow::Done);
            }
        }
        // Позицию седока ведёт тик или водитель, чанки за ней — `tick_view`.
        if riding && let Some((at, _, _)) = self.player_at(uuid) {
            state.vitals.reset_fall(at);
        }
        if riding {
            self.moved(uuid, m);
            return Ok(Flow::Done);
        }
        // `isEntityCollidingWithAnythingNew` и «moved wrongly»: в блок и сквозь
        // стену сервер не пускает и возвращает на прежнее место.
        if let Some(to) = m.pos
            && let Some((from, fyaw, fpitch)) = self.player_at(uuid)
            && let Some(refusal) = self.refuse_step(uuid, from, to, sess.impulse2 > 0.01)
        {
            let (tyaw, tpitch) = m.rot.unwrap_or((fyaw, fpitch));
            let wrongly = refusal == movement_check::Refusal::Wrongly;
            let (mut allowed, mut log) = (false, wrongly);
            if let Some(reply) = self
                .plugin_event(Event::FailMove, uuid, || {
                    format!(
                        "{} {} {} {fyaw} {fpitch} {} {} {} {tyaw} {tpitch} {} {}",
                        from[0],
                        from[1],
                        from[2],
                        to[0],
                        to[1],
                        to[2],
                        refusal.reason(),
                        u8::from(wrongly)
                    )
                })
                .await
                && let Some((a, l)) = reply.trim().split_once(' ')
            {
                (allowed, log) = (a == "1", l == "1");
            }
            if !allowed {
                if log {
                    tracing::warn!("{} moved wrongly!", me.entry.name);
                }
                sess.teleport_id += 1;
                sess.center = self
                    .teleport(
                        conn,
                        uuid,
                        from,
                        tyaw,
                        tpitch,
                        sess.teleport_id,
                        &mut sess.stream,
                    )
                    .await?;
                return Ok(Flow::Done);
            }
        }
        // `PlayerMoveEvent` (как Paper: сдвиг > 1/16 блока или поворот > 10°
        // от места прошлого события, а не от прошлого пакета).
        if let Some(here) = self.player_at(uuid)
            && self.hooks().is_some_and(|h| h.listens(Event::Move))
        {
            let last = sess.event_pose.last(sess.teleport_id, here);
            let (from, fyaw, fpitch) = last;
            let to = m.pos.unwrap_or(here.0);
            let (tyaw, tpitch) = m.rot.unwrap_or((here.1, here.2));
            if moved_enough(last, (to, tyaw, tpitch)) {
                let reply = self
                    .player_move_event(uuid, || {
                        format!(
                            "{} {} {} {fyaw} {fpitch} {} {} {} {tyaw} {tpitch}",
                            from[0], from[1], from[2], to[0], to[1], to[2]
                        )
                    })
                    .await;
                // Paper `justTeleported`: обработчик перенёс игрока сам, шаг
                // от прежнего места уже ничего не значит.
                if self.shift_pending(uuid) {
                    return Ok(Flow::Done);
                }
                let target = match reply.trim() {
                    "c" => Some(last),
                    r => event_pose(r),
                };
                if let Some((pos, yaw, pitch)) = target {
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
                    state.vitals.reset_fall(pos);
                    return Ok(Flow::Done);
                }
                sess.event_pose.set(sess.teleport_id, (to, tyaw, tpitch));
            }
        }
        // `PlayerJumpEvent` (Paper `handleMovePlayer`): стоял на земле,
        // пакет — в воздухе и выше прежнего места.
        if let Some(to) = m.pos
            && !m.on_ground
            && let Some((from, fyaw, fpitch)) = self.player_at(uuid)
            && to[1] > from[1]
            && self.hooks().is_some_and(|h| h.listens(Event::PlayerJump))
            && self
                .hub
                .players
                .lock()
                .unwrap()
                .get(&uuid)
                .is_some_and(|p| p.on_ground)
        {
            let (tyaw, tpitch) = m.rot.unwrap_or((fyaw, fpitch));
            let reply = self
                .plugin_event(Event::PlayerJump, uuid, || {
                    format!(
                        "{} {} {} {fyaw} {fpitch} {} {} {} {tyaw} {tpitch}",
                        from[0], from[1], from[2], to[0], to[1], to[2]
                    )
                })
                .await
                .unwrap_or_default();
            if let Some((pos, yaw, pitch)) = event_pose(reply.trim()) {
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
                state.vitals.reset_fall(pos);
                return Ok(Flow::Done);
            }
        }
        if let Some(to) = m.pos
            && let Some((from, fyaw, fpitch)) = self.player_at(uuid)
        {
            let now = self.game_time.load(Ordering::Relaxed);
            let clipped = self
                .border_at(now)
                .clip_movement(now, from, to, PLAYER_WIDTH);
            if clipped != to {
                let (yaw, pitch) = m.rot.unwrap_or((fyaw, fpitch));
                sess.teleport_id += 1;
                sess.center = self
                    .teleport(
                        conn,
                        uuid,
                        clipped,
                        yaw,
                        pitch,
                        sess.teleport_id,
                        &mut sess.stream,
                    )
                    .await?;
                state.vitals.reset_fall(clipped);
                return Ok(Flow::Done);
            }
        }
        let y = m.pos.map(|p| p[1]);
        let slow = self
            .effect_amp(&state.vitals, "minecraft:slow_falling")
            .is_some();
        let jump_safe = self
            .effect_amp(&state.vitals, "minecraft:jump_boost")
            .map_or(0.0, |a| f64::from(a) + 1.0);
        state.vitals.safe_fall = jump_safe
            + self.session_attribute(uuid, "minecraft:safe_fall_distance", &state.inv, &[]);
        let feet = m
            .pos
            .or_else(|| self.player_at(uuid).map(|(pos, _, _)| pos));
        // `updateFallDistanceAndCheckFallDamageForClientControlledEntity`:
        // сначала сброс от задетых блоков, затем высота этого шага.
        let (breaks, sink) = match (self.player_at(uuid), m.pos) {
            (Some((from, _, _)), Some(to)) if to[1] < from[1] => {
                (self.fall_breaks(from, to), from[1] - to[1])
            }
            _ => (FallBreaks::default(), 0.0),
        };
        let abilities = self.abilities(uuid);
        // `Player.aiStep` в полёте; медленное падение и левитация — в
        // `LivingEntity.aiStep`.
        let floats = sess.flying
            || slow
            || self
                .effect_amp(&state.vitals, "minecraft:levitation")
                .is_some();
        if breaks.reset || floats {
            state.vitals.clear_fall();
        } else if sess.gliding && sink < 0.5 {
            // `checkFallDistanceAccumulation`: полого планируя, высоту не копят.
            let fall = state.vitals.fall_distance().min(1.0);
            state.vitals.set_fall(fall);
        }
        let in_water = breaks.water || feet.is_some_and(|p| self.standing_in_water(p));
        // Лава вдвое гасит и накопленное, и высоту этого шага.
        let soften = |fall: f64| if breaks.lava { fall * 0.5 } else { fall };
        let landing = state.vitals.landing_fall(m.pos, m.on_ground).map(soften);
        if let Some(fall) = landing
            && fall >= 2.0
            && !in_water
            && !sess.gliding
            && !abilities.may_fly
        {
            self.award_stat(
                uuid,
                "minecraft:custom",
                "minecraft:fall_one_cm",
                (fall * 100.0).round() as i32,
            );
        }
        let mut harm = 0;
        if let Some(fall) = state
            .vitals
            .on_move(m.pos, m.on_ground, sess.survival, slow)
            .filter(|_| !abilities.may_fly)
            .map(soften)
        {
            let fall = match feet {
                Some(p) => state.vitals.eased_fall(fall, p[1]),
                None => fall,
            };
            let on = feet.map_or(crate::mobs::Landing::HARD, |p| self.landing_at(p));
            let amount = if in_water {
                0.0
            } else {
                crate::mobs::fall_damage(fall, state.vitals.safe_fall as f32, on)
            };
            harm = amount.floor() as i32;
            if amount > 0.0 && self.rule_flag("fall_damage") {
                state.vitals.fallen = landing.unwrap_or(0.0);
                self.hurt_at(
                    conn,
                    me,
                    &mut state.vitals,
                    &mut state.inv,
                    &mut state.xp,
                    amount,
                    if on.spike {
                        Cause::Typed(on.damage_type())
                    } else {
                        Cause::Fall
                    },
                    feet,
                    0.0,
                    0,
                    survival::Blame::NONE,
                )
                .await?;
            }
        }
        if m.on_ground || in_water || sess.gliding || feet.is_some_and(|p| self.on_ladder(p)) {
            state.vitals.settle_impulse();
        }
        // `Entity.move` с `noPhysics`: наблюдатель не ступает и не падает.
        let solid = sess.login.spawn.game_mode != 3;
        if !in_water
            && solid
            && let Some(fall) = landing.filter(|&fall| fall > 0.0)
            && let Some(feet) = feet
        {
            let under = [feet[0], feet[1] - 0.2, feet[2]].map(|v| v.floor() as i32);
            // `HoneyBlock.fallOn`: липкие брызги видят все, и сам игрок.
            if self
                .block(under)
                .is_some_and(|s| self.state_name(s) == "minecraft:honey_block")
            {
                let splat = chunkwake_protocol::inventory::entity_event(
                    self.ids.entity_event,
                    me.entity_id,
                    54,
                );
                self.hub.send_about(me.entity_id, splat.clone());
                conn.send(&splat).await?;
            }
            let voice = [
                "minecraft:entity.player.small_fall",
                "minecraft:entity.player.big_fall",
            ];
            // `Player.causeFallDamage`: летающий падает беззвучно.
            let heard = if abilities.may_fly {
                Vec::new()
            } else {
                self.step_table()
                    .fall_sounds(self.block(under), fall, harm, Some(voice))
            };
            for (name, volume, pitch) in heard {
                let source = crate::sounds::PLAYERS;
                self.play_sound(Some(uuid), &name, source, feet, volume, pitch);
            }
            if !self.with_world(|w| self.muffles(w, feet, PLAYER_WIDTH)) {
                self.emit_vibration_from(feet, "minecraft:hit_ground", uuid);
            }
        }
        if solid
            && !sess.flying
            && !(m.on_ground && sess.sneaking)
            && let Some(to) = m.pos
            && let Some((from, _, _)) = self.player_at(uuid)
        {
            let eyes = [to[0], to[1] + 1.62, to[2]];
            let footing = Footing {
                pos: to,
                moved: std::array::from_fn(|i| to[i] - from[i]),
                width: PLAYER_WIDTH,
                grounded: m.on_ground,
                crouching: sess.sneaking,
                swimming: in_water && state.vitals.sprinting && self.standing_in_water(eyes),
                in_water,
                in_lava: false,
            };
            self.player_tread(uuid, &mut sess.stride, &footing);
        }
        if in_water
            && landing.is_some_and(|fall| fall > 0.0)
            && let Some(feet) = feet
        {
            self.emit_vibration_from(feet, "minecraft:splash", uuid);
        }
        if in_water {
            state.vitals.clear_fall();
        } else if breaks.lava {
            state.vitals.set_fall(soften(state.vitals.fall_distance()));
        }
        if sess.survival
            && let (Some(fall), Some(feet)) = (landing, m.pos)
            && rand::random::<f64>() < crate::soil::trample_chance(fall)
            && !self.trample_cancelled(uuid, feet)
        {
            self.trample_farmland(feet);
        }
        let void = y.and_then(|y| {
            let (limit, damage) = self.dim_state().api_rules.void_damage(self.min_y())?;
            (y < limit).then_some(damage)
        });
        if sess.survival
            && let Some(void_damage) = void
            && sess
                .last_void
                .is_none_or(|t| t.elapsed() >= TICK * survival::VOID_INTERVAL_TICKS as u32)
        {
            sess.last_void = Some(Instant::now());
            self.hurt_at(
                conn,
                me,
                &mut state.vitals,
                &mut state.inv,
                &mut state.xp,
                void_damage,
                Cause::Void,
                m.pos,
                0.0,
                0,
                survival::Blame::NONE,
            )
            .await?;
        }
        if let Some([x, _, z]) = m.pos {
            let now = ((x.floor() as i32) >> 4, (z.floor() as i32) >> 4);
            if now != sess.center {
                self.stream_move(conn, &mut sess.stream, now).await?;
                sess.center = now;
                sess.out.clear();
                self.refresh_visible(uuid, &sess.stream, &mut sess.visible, &mut sess.out);
                if !sess.out.is_empty() {
                    conn.send_frames(&sess.out).await?;
                }
            }
        }
        let landed = m.on_ground;
        self.movement_stats(
            uuid,
            m.pos,
            m.on_ground,
            state.vitals.sprinting,
            sess.sneaking,
            sess.gliding,
        );
        self.moved(uuid, m);
        if sess.gliding && landed {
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
        Ok(Flow::Done)
    }

    /// Наблюдатель переносится к сущности.
    pub(super) fn on_teleport_to_entity(
        &self,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        // `ServerboundTeleportToEntityPacket`: только наблюдатель,
        // UUID ищется по загруженным сущностям всех измерений.
        let target = r.uuid()?;
        if sess.login.spawn.game_mode == 3
            && !state.vitals.dead
            && let Some((dim, pos, yaw, pitch)) = self.spectator_target(target)
        {
            if dim == self.player_dim(uuid) {
                self.teleport_player(uuid, pos, yaw, pitch);
            } else {
                self.switch_player_dimension_look(uuid, dim, pos, (yaw, pitch));
            }
        }
        Ok(Flow::Done)
    }

    /// Клавиши игрока: присед, прыжок, посадка.
    pub(super) async fn on_player_input(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let input = r.u8()?;
        if sess.watch.input.replace(input) != Some(input) {
            self.set_input(uuid, input);
            self.notify_event(Event::PlayerInput, uuid, || input.to_string());
        }
        let shift = input & INPUT_SHIFT != 0;
        // Paper: `PlayerToggleSneakEvent` при смене шифта; отмена —
        // флаг приседа остаётся прежним, ввод транспорта идёт как есть.
        if shift != sess.sneaking
            && !self
                .sync_player_event(Event::ToggleSneak, uuid, || u8::from(shift).to_string())
                .is_some_and(|r| r.trim() == "c")
        {
            sess.sneaking = shift;
        }
        if sess.in_cart {
            self.minecart_input(uuid, input);
        }
        if shift && sess.in_cart && !self.exit_cancelled(uuid) {
            sess.in_cart = false;
            let vehicle = self.vehicle_id(uuid);
            let spot = self.leave_minecart(uuid);
            let spot = spot
                .or_else(|| self.leave_cushion(uuid))
                .or_else(|| self.leave_loose(uuid));
            if let Some(spot) = spot {
                self.send_step_off(conn, vehicle).await?;
                sess.teleport_id += 1;
                sess.center = self
                    .dismounted(conn, uuid, spot, sess.teleport_id, &mut sess.stream)
                    .await?;
                state.vitals.reset_fall(spot);
            }
        }
        // Плагины видят присед сразу, без ожидания тика.
        self.set_sneaking(uuid, sess.sneaking);
        // `Player.rideTick`: шифт снимает с транспорта (`wantsToStopRiding`).
        if shift && sess.in_boat && !self.exit_cancelled(uuid) {
            sess.in_boat = false;
            let yaw = self.player_at(uuid).map_or(0.0, |p| p.1);
            let vehicle = self.vehicle_id(uuid);
            if let Some(spot) = self.leave_boat(uuid, yaw) {
                self.send_step_off(conn, vehicle).await?;
                sess.teleport_id += 1;
                sess.center = self
                    .dismounted(conn, uuid, spot, sess.teleport_id, &mut sess.stream)
                    .await?;
                state.vitals.reset_fall(spot);
            }
        }
        if shift && sess.in_horse.is_some() && !self.exit_cancelled(uuid) {
            sess.in_horse = None;
            let vehicle = self.vehicle_id(uuid);
            if let Some(spot) = self.leave_horse(uuid) {
                self.send_step_off(conn, vehicle).await?;
                sess.teleport_id += 1;
                sess.center = self
                    .dismounted(conn, uuid, spot, sess.teleport_id, &mut sess.stream)
                    .await?;
                state.vitals.reset_fall(spot);
            }
        }
        // Прыжок верхом: `handleStartJump` на нажатие и
        // `handleStopJump` на отпускание (у верблюда — DASH).
        if let Some(mount) = sess.in_horse {
            self.ride_input(uuid, mount, input);
            // `AbstractHorse.tickRidden`: без «вперёд» галоп сбивается.
            if input & 3 != 1 {
                self.break_gallop(mount);
            }
        }
        let jump = input & 0x10 != 0;
        if jump != sess.jumping {
            if sess.in_horse.is_some() && !jump {
                self.camel_stop_jump(uuid);
            }
            sess.jumping = jump;
        }
        Ok(Flow::Done)
    }

    /// Транспорт, который ведёт клиент.
    pub(super) async fn on_move_vehicle(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let (pos, yaw, _pitch, on_ground) = play::read_move_vehicle(r)?;
        if sess.in_horse.is_some() {
            if let Some(at) = self.drive_horse(uuid, pos, yaw, on_ground) {
                self.moved(
                    uuid,
                    Move {
                        pos: Some(at),
                        rot: None,
                        on_ground: true,
                    },
                );
                state.vitals.reset_fall(at);
            }
            return Ok(Flow::Done);
        }
        if sess.in_boat
            && let Some(at) = self.drive_boat(uuid, pos, yaw)
        {
            // Игрок едет с лодкой: за ним идут чанки и трекинг.
            let now = ((at[0].floor() as i32) >> 4, (at[2].floor() as i32) >> 4);
            if now != sess.center {
                self.stream_move(conn, &mut sess.stream, now).await?;
                sess.center = now;
                sess.out.clear();
                self.refresh_visible(uuid, &sess.stream, &mut sess.visible, &mut sess.out);
                if !sess.out.is_empty() {
                    conn.send_frames(&sess.out).await?;
                }
            }
            self.moved(
                uuid,
                Move {
                    pos: Some(at),
                    rot: None,
                    on_ground: true,
                },
            );
            state.vitals.reset_fall(at);
        }
        Ok(Flow::Done)
    }

    /// Вёсла лодки.
    pub(super) fn on_paddle_boat(
        &self,
        me: &Online,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let (left, right) = (r.bool()?, r.bool()?);
        if sess.in_boat {
            self.paddle_boat(uuid, left, right);
        }
        Ok(Flow::Done)
    }

    /// Действие наблюдателя.
    pub(super) fn on_spectator_action(
        &self,
        me: &Online,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        // `handleSpectatorAction`: `OptionalInt` (0 — пусто,
        // иначе id+1). Следить можно только в режиме
        // наблюдателя, за pickable-сущностью в своём
        // измерении, внутри границы мира и на расстоянии
        // `entity_interaction_range + 3`.
        let raw = r.var_int()?;
        if raw > 0 && sess.login.spawn.game_mode == 3 && self.client_loaded(uuid) {
            let target = raw - 1;
            if let Some((pos, [lo, hi])) = self.spectator_entity_target(target)
                && let Some((feet, _, _)) = self.player_at(uuid)
            {
                let now = self.game_time.load(Ordering::Relaxed);
                let block = [
                    pos[0].floor() as i32,
                    pos[1].floor() as i32,
                    pos[2].floor() as i32,
                ];
                if self.border_at(now).contains_block(now, block)
                    && within_pick_range(
                        eye_of(feet),
                        [lo, hi],
                        self.entity_interaction_range(uuid) + 3.0,
                    )
                {
                    self.set_camera(uuid, target);
                }
            }
        }
        Ok(Flow::Done)
    }

    /// `handlePlayerAbilities`: полёт.
    pub(super) async fn on_player_abilities(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let flags = r.u8()?;
        let want = self.abilities(uuid).may_fly && flags & ABILITY_FLYING != 0;
        if want != sess.flying
            && self.veto(Event::PlayerToggleFlight, uuid, || {
                u8::from(want).to_string()
            })
        {
            conn.send(&self.abilities_packet(uuid, sess.login.spawn.game_mode))
                .await?;
            return Ok(Flow::Done);
        }
        if sess.flying != want {
            sess.flying = want;
            self.set_flight(uuid, None, Some(want));
        }
        if sess.flying {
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
        Ok(Flow::Done)
    }

    /// `handlePlayerCommand`: бег, элитры, прыжок верхом, выход из кровати.
    pub(super) async fn on_player_command(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let _entity = r.var_int()?;
        let action = r.var_int()?;
        self.wake_player(uuid);
        match action {
            play::STOP_SLEEPING => {}
            play::START_RIDING_JUMP => {
                let power = r.var_int()?;
                if let Some(mount) = sess.in_horse {
                    self.nautilus_jump(uuid, mount, power);
                    self.horse_jump(uuid, power);
                }
            }
            play::OPEN_INVENTORY => {
                self.open_vehicle_inventory(conn, uuid, state, sess).await?;
            }
            play::START_SPRINTING | play::STOP_SPRINTING => {
                // Paper: `PlayerToggleSprintEvent` при смене; отмена — без смены.
                let on = action == play::START_SPRINTING;
                if on != state.vitals.sprinting
                    && !self
                        .sync_player_event(Event::ToggleSprint, uuid, || u8::from(on).to_string())
                        .is_some_and(|r| r.trim() == "c")
                {
                    state.vitals.sprinting = on;
                    self.set_sprinting(uuid, on);
                }
            }
            play::START_FALL_FLYING => {
                // `canGlide` ложен при креативном полёте: иначе клиент
                // планирует (множитель 0.99) и остановка тянется, как в воде.
                let want = !sess.flying && self.wearing_elytra(&state.inv) && !state.vitals.dead;
                if want != sess.gliding
                    && !self.veto(Event::EntityToggleGlide, uuid, || {
                        u8::from(want).to_string()
                    })
                {
                    sess.gliding = want;
                }
                if sess.gliding
                    && let Some((feet, _, _)) = self.player_at(uuid)
                {
                    self.emit_vibration_from(feet, "minecraft:elytra_glide", uuid);
                }
                self.mark_gliding(uuid, sess.gliding);
                self.send_pose(
                    conn,
                    me,
                    player_flags(
                        sess.sneaking,
                        state.vitals.sprinting,
                        sess.gliding,
                        sess.burning_visual,
                    ),
                )
                .await?;
            }
            _ => {}
        }
        // Клиент не пересчитывает Скорость/Замедление сам: бег меняет тот же пакет.
        if state.vitals.effects.iter().any(|e| self.moves_speed(e.id)) {
            self.send_speed(conn, uuid, me.entity_id, &state.vitals)
                .await?;
        }
        Ok(Flow::Done)
    }

    /// Клиент загрузил мир.
    pub(super) fn on_player_loaded(&self, me: &Online, state: &mut PlayerState) -> Handled {
        let uuid = me.entry.uuid;
        // `handleAcceptPlayerLoad` → `markClientLoaded`.
        if !state.vitals.dead {
            if !self.client_loaded(uuid) {
                self.notify_event(Event::PlayerClientLoadedWorld, uuid, || "0".into());
            }
            self.set_client_loading(uuid, None);
        }
        Ok(Flow::Done)
    }

    /// Возрождение, статистика, правила.
    pub(super) async fn on_client_command(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        r: &mut Reader<'_>,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let command = r.var_int()?;
        if command == chunkwake_protocol::inventory::REQUEST_STATS {
            conn.send(&self.stats_packet(uuid)).await?;
            return Ok(Flow::Done);
        }
        // Редактор правил: права мастера игры, как у `/gamerule`.
        if command == chunkwake_protocol::inventory::REQUEST_GAMERULE_VALUES {
            if self.op_level(uuid) >= 2 {
                conn.send(&self.game_rule_values_packet()).await?;
            }
            return Ok(Flow::Done);
        }
        // После титров Края клиент просит респаун живым:
        // `ServerPlayer` возвращается на точку возрождения.
        if command == chunkwake_protocol::inventory::PERFORM_RESPAWN
            && !state.vitals.dead
            && self.won_game.lock().unwrap().remove(&uuid)
        {
            let mut at = self.respawn_target(uuid, false);
            self.respawn_event(uuid, &mut at, "END_PORTAL");
            if at.missing {
                self.spawn_points.lock().unwrap().insert(uuid, None);
            }
            self.switch_player_dimension_look(uuid, at.dim, at.pos, at.look);
            self.set_client_loading(uuid, Some(CLIENT_LOADED_TIMEOUT));
            return Ok(Flow::Done);
        }
        if command == chunkwake_protocol::inventory::PERFORM_RESPAWN && state.vitals.dead {
            sess.teleport_id += 1;
            sess.center = self
                .respawn(
                    conn,
                    me,
                    &sess.login,
                    &mut state.vitals,
                    &mut state.inv,
                    &mut sess.stream,
                    sess.teleport_id,
                    &mut sess.client_dim,
                )
                .await?;
            // Опыт после смерти выставлен в `die`.
            self.send_xp(conn, me.entity_id, &state.xp).await?;
            sess.out.clear();
            self.refresh_visible(uuid, &sess.stream, &mut sess.visible, &mut sess.out);
            if !sess.out.is_empty() {
                conn.send_frames(&sess.out).await?;
            }
        }
        Ok(Flow::Done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Шаги по 0,05 блока: каждый меньше порога, но событие приходит на
    /// каждом втором, а не никогда.
    #[test]
    fn small_steps_add_up() {
        let mut pose = EventPose::default();
        let mut events = 0;
        let mut x = 0.0;
        for _ in 0..20 {
            let here = ([x, 65.0, 0.0], 0.0, 0.0);
            let from = pose.last(1, here);
            x += 0.05;
            let to = ([x, 65.0, 0.0], 0.0, 0.0);
            if moved_enough(from, to) {
                events += 1;
                pose.set(1, to);
            }
        }
        assert_eq!(events, 10);
    }

    #[test]
    fn teleport_starts_anew() {
        let mut pose = EventPose::default();
        pose.set(1, ([0.0; 3], 0.0, 0.0));
        let there = ([100.0, 65.0, 0.0], 90.0, 0.0);
        assert_eq!(pose.last(2, there), there);
        assert_eq!(pose.last(2, ([0.0; 3], 0.0, 0.0)), there);
    }

    #[test]
    fn turns_are_summed() {
        let from = ([0.0; 3], 0.0, 0.0);
        assert!(!moved_enough(from, ([0.0; 3], 6.0, 4.0)));
        assert!(moved_enough(from, ([0.0; 3], 6.0, 5.0)));
    }
}
