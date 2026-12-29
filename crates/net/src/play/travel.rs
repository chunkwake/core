//! Телепорты и смена измерения.

use super::*;

/// Новая точка из ответа события: `t x y z yaw pitch`.
pub(super) fn event_pose(reply: &str) -> Option<([f64; 3], f32, f32)> {
    let v: Vec<f64> = reply
        .strip_prefix("t ")?
        .split(' ')
        .filter_map(|s| s.parse().ok())
        .collect();
    (v.len() == 5 && v.iter().all(|x| x.is_finite()))
        .then(|| ([v[0], v[1], v[2]], v[3] as f32, v[4] as f32))
}

#[own_unit]
impl PlayPlan {
    /// `PlayerTeleportEvent` телепорта сервером (`COMMAND`, `ENDER_PEARL`):
    /// `None` — отменено, иначе цель (плагин мог её сменить). Без слушателей —
    /// цель как есть.
    pub(super) fn teleport_event(
        &self,
        uuid: Uuid,
        cause: &str,
        to: ([f64; 3], f32, f32, Dimension),
    ) -> Option<([f64; 3], f32, f32, Dimension)> {
        let Some(from) = self.player_at(uuid) else {
            return Some(to);
        };
        let from_dim = self.player_dim(uuid);
        let reply = self.sync_player_event(Event::Teleport, uuid, || {
            let [fx, fy, fz] = from.0;
            let [tx, ty, tz] = to.0;
            format!(
                "{cause} {fx} {fy} {fz} {} {} {tx} {ty} {tz} {} {} {} {}",
                from.1,
                from.2,
                to.1,
                to.2,
                from_dim.key(),
                to.3.key()
            )
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            Some(r) if r.starts_with("t ") => {
                let mut it = r[2..].split(' ');
                let f: Vec<f64> = it.by_ref().take(5).filter_map(|v| v.parse().ok()).collect();
                let dim = it
                    .next()
                    .and_then(Dimension::from_key)
                    .filter(|d| self.dims.contains_key(d))
                    .unwrap_or(to.3);
                Some(match f[..] {
                    [x, y, z, yaw, pitch] => ([x, y, z], yaw as f32, pitch as f32, dim),
                    _ => to,
                })
            }
            _ => Some(to),
        }
    }

    /// `PlayerPortalEvent` (Paper `Entity.callPortalEvent`): шлётся до поиска
    /// портала с примерной точкой выхода. `None` — отменено; иначе цель
    /// (плагин мог её сменить), радиус поиска и можно ли строить портал.
    /// Ответ Java: пусто, `c` или `p x y z yaw pitch мир поиск 1|0`.
    pub(super) fn portal_event(
        &self,
        uuid: Uuid,
        cause: &str,
        to: ([f64; 3], f32, f32, Dimension),
        search: i32,
    ) -> Option<PortalExit> {
        let exit = PortalExit {
            pos: to.0,
            look: (to.1, to.2),
            dim: to.3,
            search,
            create: true,
        };
        let Some(from) = self.player_at(uuid) else {
            return Some(exit);
        };
        let from_dim = self.player_dim(uuid);
        let reply = self.sync_player_event(Event::Teleport, uuid, || {
            let [fx, fy, fz] = from.0;
            let [tx, ty, tz] = to.0;
            format!(
                "{cause} {fx} {fy} {fz} {} {} {tx} {ty} {tz} {} {} {} {} {search}",
                from.1,
                from.2,
                to.1,
                to.2,
                from_dim.key(),
                to.3.key()
            )
        });
        self.portal_reply(exit, reply.as_deref())
    }

    /// Ответ `PlayerPortalEvent`/`EntityPortalEvent`: пусто, `c` или
    /// `p x y z yaw pitch мир поиск 1|0`.
    pub(super) fn portal_reply(
        &self,
        mut exit: PortalExit,
        reply: Option<&str>,
    ) -> Option<PortalExit> {
        match reply.map(str::trim) {
            Some("c") => return None,
            Some(r) if r.starts_with("p ") => {
                let f: Vec<&str> = r[2..].split(' ').collect();
                let num = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok());
                if let (Some(x), Some(y), Some(z), Some(yaw), Some(pitch)) =
                    (num(0), num(1), num(2), num(3), num(4))
                    && [x, y, z].iter().all(|v| v.is_finite())
                {
                    exit.pos = [x, y, z];
                    exit.look = (yaw as f32, pitch as f32);
                }
                if let Some(d) = f
                    .get(5)
                    .and_then(|k| Dimension::from_key(k))
                    .filter(|d| self.dims.contains_key(d))
                {
                    exit.dim = d;
                }
                if let Some(r) = f.get(6).and_then(|v| v.parse::<i32>().ok()) {
                    exit.search = r.clamp(0, 1024);
                }
                exit.create = f.get(7) != Some(&"0");
            }
            _ => {}
        }
        Some(exit)
    }

    /// `PlayerChangedWorldEvent`, если мир сменился; ответа не ждём.
    pub(super) fn changed_world(&self, uuid: Uuid, from: Dimension, to: Dimension) {
        if from != to {
            self.advancement_changed_dimension(uuid, from.key(), to.key());
        }
        if from != to
            && let Some(h) = self.hooks().filter(|h| h.listens(Event::ChangedWorld))
        {
            let _ = h.event(Event::ChangedWorld, uuid, from.key().to_owned());
        }
    }

    /// `ServerPlayer.forceSetRotation`: только взгляд.
    pub(super) fn rotate_player(&self, uuid: Uuid, yaw: f32, pitch: f32) {
        if let Some(live) = self.live.lock().unwrap().get_mut(&uuid) {
            (live.yaw, live.pitch) = (yaw, pitch);
        }
        if let Some(player) = self.hub.players.lock().unwrap().get_mut(&uuid) {
            (player.yaw, player.pitch) = (yaw, pitch);
        }
        self.send_to(
            uuid,
            play::player_rotation(self.ids.player_rotation, yaw, pitch),
        );
    }

    /// Телепорт игрока (`Player.teleport`).
    pub(super) fn teleport_player(&self, uuid: Uuid, pos: [f64; 3], yaw: f32, pitch: f32) -> bool {
        self.push_control(uuid, Control::Teleport(pos, yaw, pitch))
    }

    /// `ServerLevel.getEntity(UUID)` по всем измерениям для наблюдателя:
    /// игроки, мобы, жители, лодки, вагонетки, рамки, картины и стойки.
    pub(super) fn spectator_target(&self, target: Uuid) -> Option<(Dimension, [f64; 3], f32, f32)> {
        {
            let players = self.hub.players.lock().unwrap();
            if let Some(p) = players.values().find(|p| p.entry.uuid == target) {
                return Some((p.dimension, p.pos, p.yaw, p.pitch));
            }
        }
        let mut dims: Vec<Dimension> = self.dims.keys().copied().collect();
        dims.sort();
        for dim in dims {
            let Some(state) = self.dims.get(&dim) else {
                continue;
            };
            if let Some(e) = state
                .sim
                .mobs
                .lock()
                .unwrap()
                .values()
                .find(|e| e.mob.uuid == target.as_u128())
            {
                return Some((dim, e.mob.pos, e.mob.yaw, e.mob.pitch));
            }
            if let Some(v) = state
                .sim
                .villagers
                .lock()
                .unwrap()
                .values()
                .find(|v| v.uuid == target)
            {
                return Some((dim, v.pos, v.yaw, 0.0));
            }
            if let Some(b) = state
                .sim
                .boats
                .lock()
                .unwrap()
                .values()
                .find(|b| b.uuid == target)
            {
                return Some((dim, b.pos, b.yaw, 0.0));
            }
            if let Some(c) = state
                .sim
                .minecarts
                .lock()
                .unwrap()
                .values()
                .find(|c| c.uuid() == target)
            {
                return Some((dim, c.cart.pos, c.cart.yaw, 0.0));
            }
            if let Some(f) = state
                .sim
                .item_frames
                .lock()
                .unwrap()
                .values()
                .find(|f| f.uuid == target)
            {
                return Some((
                    dim,
                    [
                        f.pos[0] as f64 + 0.5,
                        f.pos[1] as f64,
                        f.pos[2] as f64 + 0.5,
                    ],
                    0.0,
                    0.0,
                ));
            }
            if let Some(p) = state
                .sim
                .paintings
                .lock()
                .unwrap()
                .values()
                .find(|p| p.uuid == target)
            {
                return Some((
                    dim,
                    [
                        p.pos[0] as f64 + 0.5,
                        p.pos[1] as f64,
                        p.pos[2] as f64 + 0.5,
                    ],
                    0.0,
                    0.0,
                ));
            }
            if let Some(a) = state
                .sim
                .armor_stands
                .lock()
                .unwrap()
                .values()
                .find(|a| a.uuid == target)
            {
                return Some((dim, a.pos, a.yaw, 0.0));
            }
        }
        None
    }

    /// Сколько столбцов мира прочитано с диска.
    pub(super) fn regions_loaded(&self) -> usize {
        self.dim_state().regions.lock().unwrap().len() * 1024
    }

    /// Телепорт игрока сервером: позиция клиенту, всем остальным и сдвиг чанков.
    /// Возвращает новый центр.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn teleport(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        pos: [f64; 3],
        yaw: f32,
        pitch: f32,
        teleport_id: i32,
        stream: &mut stream::ChunkStream,
    ) -> Result<(i32, i32), NetError> {
        self.teleport_by(
            conn,
            uuid,
            pos,
            yaw,
            pitch,
            0,
            None,
            false,
            teleport_id,
            stream,
        )
        .await
    }

    /// `ServerPlayer.dismountTo`: место — абсолютно, взгляд и скорость свои.
    pub(super) async fn dismounted(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        spot: [f64; 3],
        teleport_id: i32,
        stream: &mut stream::ChunkStream,
    ) -> Result<(i32, i32), NetError> {
        let (yaw, pitch) = self.player_at(uuid).map_or((0.0, 0.0), |p| (p.1, p.2));
        let keep = play::relative::KEEP_DELTA | play::relative::X_ROT | play::relative::Y_ROT;
        let from = Some((spot, yaw, pitch));
        self.teleport_by(
            conn,
            uuid,
            spot,
            yaw,
            pitch,
            keep,
            from,
            false,
            teleport_id,
            stream,
        )
        .await
    }

    /// То же, но `relatives` полей клиент прибавляет к своим.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn teleport_by(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        pos: [f64; 3],
        yaw: f32,
        pitch: f32,
        relatives: i32,
        from: Option<([f64; 3], f32, f32)>,
        facing: bool,
        teleport_id: i32,
        stream: &mut stream::ChunkStream,
    ) -> Result<(i32, i32), NetError> {
        let now = ((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4);
        if now != stream.center() {
            self.stream_move(conn, stream, now).await?;
        }
        // Перенос не трогает `onGround`: его сообщает только клиент.
        let on_ground = {
            let players = self.hub.players.lock().unwrap();
            players.get(&uuid).is_some_and(|p| p.on_ground)
        };
        // `TeleportCommand.performTeleport`: относительным полям — прибавка.
        let (mut at, mut turn) = (pos, (yaw, pitch));
        if relatives != 0
            && let Some((was, was_yaw, was_pitch)) = from
        {
            for axis in 0..3 {
                if relatives & (play::relative::X << axis) != 0 {
                    at[axis] -= was[axis];
                }
            }
            if relatives & play::relative::Y_ROT != 0 {
                turn.0 -= was_yaw;
            }
            if relatives & play::relative::X_ROT != 0 {
                turn.1 -= was_pitch;
            }
        }
        if facing {
            // Поворот придёт следом отдельным `player_look_at`.
            turn = (0.0, 0.0);
        }
        conn.send(&play::player_position_relative(
            self.ids.player_position,
            teleport_id,
            at,
            turn.0,
            turn.1,
            relatives,
        ))
        .await?;
        self.moved(
            uuid,
            Move {
                pos: Some(pos),
                rot: Some((yaw, pitch)),
                on_ground,
            },
        );
        Ok(now)
    }
}
