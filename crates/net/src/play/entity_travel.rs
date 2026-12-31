//! Переходы сущностей: порталы Ада и Края, шлюзы и телепорт плагина в другой
//! мир (`Entity.handlePortal`, `Entity.teleportCrossDimension`).
//!
//! ID сущностей общие на все миры, поэтому запись переезжает целиком и под
//! тем же ID: метки, PDC, имя и обёртки плагинов остаются при ней.

use super::*;
use crate::live::Event;

/// `Entity.getDimensionChangingDelay` не-игрока.
const COOLDOWN: u64 = 300;
/// Раз во сколько тиков пересобирается список чанков с порталами.
const RESCAN: u64 = 10;

/// Чанки мира, в палитрах которых есть портал: остальные сущности не
/// спрашивают блок под собой вовсе.
#[derive(Default)]
pub(crate) struct PortalChunks {
    scanned: u64,
    chunks: FastSet<(i32, i32)>,
}

/// Кто стоит в портале.
struct InPortal {
    id: i32,
    pos: [f64; 3],
    size: (f64, f64),
}

/// `Vec3.yRot(-turn)`: скорость поворачивается вместе с сущностью.
fn turned(vel: [f64; 3], turn: f32) -> [f64; 3] {
    let (sin, cos) = f64::from(turn).to_radians().sin_cos();
    [
        vel[0] * cos - vel[2] * sin,
        vel[1],
        vel[2] * cos + vel[0] * sin,
    ]
}

#[own_unit]
impl PlayPlan {
    /// `(вид портала, это портал)` состояния.
    fn is_portal_state(&self, s: u32) -> bool {
        matches!(
            self.state_name(s),
            "minecraft:nether_portal" | "minecraft:end_portal" | "minecraft:end_gateway"
        )
    }

    fn portal_mask(&self) -> &[bool] {
        self.portal_states.get_or_init(|| {
            (0..self.survival.block_names.len() as u32)
                .map(|s| self.is_portal_state(s))
                .collect()
        })
    }

    /// Пересобирает чанки с порталами; `false` — порталов рядом нет.
    fn refresh_portal_chunks(&self) -> bool {
        let now = self.server_ticks.load(Ordering::Relaxed);
        let mut known = self.sim().portal_chunks.lock().unwrap();
        if known.scanned != 0 && now.saturating_sub(known.scanned) < RESCAN {
            return !known.chunks.is_empty();
        }
        known.scanned = now.max(1);
        known.chunks.clear();
        let mask = self.portal_mask();
        let is = |s: u32| mask.get(s as usize).copied().unwrap_or(false);
        let simulated = self.block_ticking_set();
        let world = self.dim_state().edited.read().unwrap();
        for pos in simulated.iter() {
            let portal = chunkwake_world::Mark::Portal;
            if world
                .get(pos)
                .is_some_and(|(c, _)| c.sections_with(portal, is).next().is_some())
            {
                known.chunks.insert(*pos);
            }
        }
        !known.chunks.is_empty()
    }

    /// `handlePortal` всех не-игроков мира: у них задержки перехода нет,
    /// после него — 300 тиков без порталов, и отсчёт не идёт, пока сущность
    /// стоит в портале.
    pub(super) fn scan_entity_portals(&self) {
        if !self.refresh_portal_chunks() {
            return;
        }
        let mut near = Vec::new();
        {
            let known = self.sim().portal_chunks.lock().unwrap();
            let mut add = |id: i32, pos: [f64; 3], size: (f64, f64)| {
                if known.chunks.contains(&shared::chunk_of(pos)) {
                    near.push(InPortal { id, pos, size });
                }
            };
            let sim = self.sim();
            for (&id, e) in sim.mobs.lock().unwrap().iter() {
                use crate::mobs::Species;
                // `canUsePortal`: пассажир едет со своим транспортом, боссы — никогда.
                if e.mob.alive()
                    && e.vehicle.is_none()
                    && !matches!(e.mob.species, Species::Wither | Species::EnderDragon)
                {
                    add(id, e.mob.pos, e.mob.size());
                }
            }
            for (&id, v) in sim.villagers.lock().unwrap().iter() {
                if v.health > 0.0 && v.sleeping.is_none() {
                    add(id, v.pos, v.size());
                }
            }
            for (&id, d) in sim.dropped.lock().unwrap().iter() {
                add(id, d.pos, (0.25, 0.25));
            }
            for (&id, a) in sim.arrows.lock().unwrap().iter() {
                add(id, a.pos, if a.thrown { (0.25, 0.25) } else { (0.5, 0.5) });
            }
            for (&id, o) in sim.orbs.lock().unwrap().iter() {
                add(id, o.pos, (0.5, 0.5));
            }
            for (&id, b) in sim.boats.lock().unwrap().iter() {
                add(id, b.pos, (1.375, 0.5625));
            }
            for (&id, c) in sim.minecarts.lock().unwrap().iter() {
                add(id, c.cart.pos, (0.98, 0.7));
            }
            for (&id, t) in sim.tnt.lock().unwrap().iter() {
                add(id, t.pos, (0.98, 0.98));
            }
            for (&id, f) in sim.falling_blocks.lock().unwrap().iter() {
                add(id, f.pos, (0.98, 0.98));
            }
            for (&id, s) in sim.armor_stands.lock().unwrap().iter() {
                if !s.marker {
                    add(id, s.pos, (0.5, 1.975));
                }
            }
        }
        if near.is_empty() {
            return;
        }
        // Порядок карт случаен, а ID — порядок появления, как в ванили.
        near.sort_unstable_by_key(|e| e.id);
        let mask = self.portal_mask();
        let inside: Vec<(InPortal, [i32; 3], u32)> = self.with_world(|w| {
            near.into_iter()
                .filter_map(|e| {
                    let feet = e.pos.map(|v| v.floor() as i32);
                    let top = (e.pos[1] + e.size.1 - 1.0e-5).floor() as i32;
                    let hit = (feet[1]..=top).find_map(|y| {
                        let p = [feet[0], y, feet[2]];
                        w.block(p)
                            .filter(|&s| mask.get(s as usize).copied().unwrap_or(false))
                            .map(|s| (p, s))
                    })?;
                    Some((e, hit.0, hit.1))
                })
                .collect()
        });
        for (e, at, state) in inside {
            self.entity_in_portal(&e, at, self.state_name(state));
        }
    }

    fn entity_in_portal(&self, e: &InPortal, at: [i32; 3], name: &str) {
        let uuid = self.portal_key(e.id);
        let now = self.game_time.load(Ordering::Relaxed) as u64;
        {
            let mut cd = self.portal_cooldown.lock().unwrap();
            // Записи ушедших сущностей: чистим, пока их немного.
            if cd.len() > 4096 {
                cd.retain(|_, until| *until > now);
            }
            if let Some(until) = cd.get_mut(&uuid).filter(|until| **until > now) {
                *until = now + COOLDOWN;
                return;
            }
        }
        if name == "minecraft:nether_portal"
            && !self.rule_flag("allow_entering_nether_using_portals")
        {
            return;
        }
        let token = self.event_entity(e.id);
        if token == "-" || self.portal_enter_cancelled(&token, name, at) {
            return;
        }
        self.portal_cooldown
            .lock()
            .unwrap()
            .insert(uuid, now + COOLDOWN);
        if self.carries_player(e.id) {
            return;
        }
        let from = self.active_dim();
        let Some((yaw, pitch, vel)) = self.entity_heading(e.id) else {
            return;
        };
        let exit = match name {
            "minecraft:end_gateway" => {
                let Some(exit) = self.gateway_exit(at) else {
                    return;
                };
                let Some(to) = self.gateway_allowed(&token, at, e.pos, exit) else {
                    return;
                };
                self.entity_portal_event(&token, "END_GATEWAY", (to, yaw, pitch, from), 0)
                    .map(|x| (x.pos, x.dim, x.look, vel))
            }
            "minecraft:end_portal" => self
                .entity_end_exit(from, yaw, pitch)
                .and_then(|to| self.entity_portal_event(&token, "ENDER", to, 0))
                .map(|x| (x.pos, x.dim, x.look, turned(vel, x.look.0 - yaw))),
            _ => self
                .nether_exit(e.pos, e.size, from, at, &token, |rough, to, search| {
                    self.entity_portal_event(&token, "NETHER", (rough, yaw, pitch, to), search)
                })
                .map(|(pos, dim, turn)| (pos, dim, (yaw + turn, pitch), turned(vel, turn))),
        };
        let Some((pos, dim, look, speed)) = exit else {
            return;
        };
        let Some((pos, dim, look, speed)) =
            self.entity_exit_events(&token, vel, (pos, dim, look, speed))
        else {
            return;
        };
        self.travel_entity(e.id, dim, pos, look, Some(speed));
    }

    /// Ключ кулдауна портала: собственный UUID сущности.
    fn portal_key(&self, id: i32) -> Uuid {
        let mob = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.uuid);
        mob.map_or_else(|| self.native_uuid(id), Uuid::from_u128)
    }

    /// `Entity.setPortalCooldown`.
    pub(super) fn set_portal_cooldown(&self, id: i32) {
        let key = self.portal_key(id);
        let now = self.game_time.load(Ordering::Relaxed) as u64;
        self.portal_cooldown
            .lock()
            .unwrap()
            .insert(key, now + COOLDOWN);
    }

    fn entity_heading(&self, id: i32) -> Option<(f32, f32, [f64; 3])> {
        if let Some(e) = self.sim().mobs.lock().unwrap().get(&id) {
            return Some((e.mob.yaw, e.mob.pitch, e.mob.vel));
        }
        let e = self.plugin_entity(id)?;
        let vel = self.plugin_velocity(id).unwrap_or_default();
        Some((e.yaw, e.pitch, vel))
    }

    /// `EndPortalBlock.getPortalDestination` не-игрока: в Край — на
    /// площадку лицом на запад, из Края — на поверхность у точки появления.
    fn entity_end_exit(
        &self,
        from: Dimension,
        yaw: f32,
        pitch: f32,
    ) -> Option<([f64; 3], f32, f32, Dimension)> {
        if from != Dimension::End {
            if !self.has_dimension(Dimension::End) {
                return None;
            }
            self.end_platform([100, 49, 0]);
            return Some(([100.5, 50.0, 0.5], 90.0, pitch, Dimension::End));
        }
        let to = Dimension::Overworld;
        let spawn = self.vars.world_spawn(to.key()).unwrap_or(self.spawn);
        let (x, z) = (spawn[0].floor() as i32, spawn[2].floor() as i32);
        let y = with_dim(to, || {
            self.load_chunk(x >> 4, z >> 4, true);
            self.with_world(|w| {
                w.top_matching(x, z, |s| {
                    self.heightmap_counts("MOTION_BLOCKING_NO_LEAVES", s)
                })
            })
        });
        Some((
            [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
            yaw,
            pitch,
            to,
        ))
    }

    /// `EntityPortalEvent` (323); ответ как у `portal_event`.
    fn entity_portal_event(
        &self,
        token: &str,
        kind: &str,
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
        let reply = self.sync_event(Event::EntityPortal, || {
            let [x, y, z] = to.0;
            format!(
                "{token} {kind} {x} {y} {z} {} {} {} {search}",
                to.1,
                to.2,
                to.3.key()
            )
        });
        self.portal_reply(exit, reply.as_deref())
    }

    /// `EntityPortalReadyEvent`: `None` — отменено или мира нет.
    pub(super) fn portal_ready(&self, token: &str, to: Dimension) -> Option<Dimension> {
        let reply = self.sync_event(Event::EntityPortalReady, || {
            format!("{token} NETHER {}", to.key())
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            Some("") | None => Some(to),
            Some(key) => Dimension::from_key(key).filter(|d| self.has_dimension(*d)),
        }
    }

    /// `EntityTeleportEvent` и `EntityPortalExitEvent` одним запросом (324).
    #[allow(clippy::type_complexity)]
    fn entity_exit_events(
        &self,
        token: &str,
        before: [f64; 3],
        to: ([f64; 3], Dimension, (f32, f32), [f64; 3]),
    ) -> Option<([f64; 3], Dimension, (f32, f32), [f64; 3])> {
        let reply = self.sync_event(Event::EntityPortalExit, || {
            let (p, a) = (to.0, to.3);
            format!(
                "{token} {} {} {} {} {} {} {} {} {} {} {} {}",
                p[0],
                p[1],
                p[2],
                to.2.0,
                to.2.1,
                to.1.key(),
                before[0],
                before[1],
                before[2],
                a[0],
                a[1],
                a[2]
            )
        });
        let Some(r) = reply.as_deref().map(str::trim).filter(|r| !r.is_empty()) else {
            return Some(to);
        };
        if r == "c" {
            return None;
        }
        // `x y z yaw pitch мир vx vy vz`.
        let f: Vec<&str> = r.split(' ').collect();
        let num = |i: usize| {
            f.get(i)
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite())
        };
        let triple = |i: usize| Some([num(i)?, num(i + 1)?, num(i + 2)?]);
        Some((
            triple(0)?,
            f.get(5)
                .and_then(|k| Dimension::from_key(k))
                .filter(|d| self.has_dimension(*d))
                .unwrap_or(to.1),
            (num(3)? as f32, num(4)? as f32),
            triple(6)?,
        ))
    }

    /// Мобы и прочие пассажиры сущности вместе с ней самой, от транспорта вверх.
    fn riding_group(&self, id: i32) -> Vec<i32> {
        let mut group = vec![id];
        let mobs = self.sim().mobs.lock().unwrap();
        let mut at = 0;
        while at < group.len() {
            let vehicle = group[at];
            let mut next: Vec<i32> = mobs
                .iter()
                .filter(|(i, e)| e.vehicle == Some(vehicle) && !group.contains(i))
                .map(|(&i, _)| i)
                .collect();
            next.sort_unstable();
            group.extend(next);
            at += 1;
        }
        drop(mobs);
        let extra: Vec<i32> = self
            .sim()
            .boats
            .lock()
            .unwrap()
            .get(&id)
            .map(boats::Boat::rider_ids)
            .unwrap_or_default();
        for r in extra {
            if !group.contains(&r) {
                group.push(r);
            }
        }
        group
    }

    /// Среди пассажиров есть игрок: такой транспорт сам по себе не уходит.
    fn carries_player(&self, id: i32) -> bool {
        let uuid = self.portal_key(id);
        let riders = self.passengers_of(self.core_uuid(uuid));
        let players = self.hub.players.lock().unwrap();
        riders.iter().any(|r| players.contains_key(r))
    }

    /// Сущность с пассажирами — в точку мира `to` (может быть и её же мир).
    /// Поводок рвётся, цели и путь мобов забываются.
    pub(crate) fn travel_entity(
        &self,
        id: i32,
        to: Dimension,
        pos: [f64; 3],
        look: (f32, f32),
        vel: Option<[f64; 3]>,
    ) -> bool {
        if !pos.iter().all(|v| v.is_finite()) || !self.has_dimension(to) {
            return false;
        }
        let from = self.active_dim();
        let Some(start) = self.travel_origin(id) else {
            return false;
        };
        let group = self.riding_group(id);
        let shift = [pos[0] - start[0], pos[1] - start[1], pos[2] - start[2]];
        if from != to {
            with_dim(to, || {
                let c = shared::chunk_of(pos);
                self.load_chunk(c.0, c.1, true);
            });
        }
        let target = &self.dims[&to].sim;
        let source = self.sim();
        let mut moved = Vec::new();
        for &id in &group {
            let own = (id == group[0]).then_some(look);
            if self.move_entity(source, target, id, shift, own, vel) {
                moved.push(id);
            }
        }
        if moved.is_empty() {
            return false;
        }
        let gone = play::remove_entities(self.ids.remove_entities, &moved);
        for (i, &id) in moved.iter().enumerate() {
            self.hub.life.cause(id, "TRAVEL");
            self.hub.send_entity(
                None,
                if i == 0 { gone.clone() } else { Vec::new() },
                Some(EntityEvent::Gone(id)),
            );
        }
        if from != to {
            self.travelled.store(true, Ordering::Release);
            let _ = self.sync_event(Event::EntityMoved, || {
                let ids: Vec<String> = moved.iter().map(i32::to_string).collect();
                format!("{} {}", to.key(), ids.join(" "))
            });
        }
        with_dim(to, || {
            self.mark_work();
            for &id in &moved {
                if let (Some(packets), Some((pos, range))) =
                    (self.tracked_spawn(id), self.entity_range(id))
                {
                    self.hub.spawn_tracked(Tracked { id, pos, range }, packets);
                }
            }
        });
        true
    }

    /// Мир, где сущность сейчас; свой проверяется первым.
    pub(crate) fn entity_dim(&self, id: i32) -> Option<Dimension> {
        let here = self.active_dim();
        std::iter::once(here)
            .chain(self.dims.keys().copied().filter(|&d| d != here))
            .find(|&d| with_dim(d, || self.travel_origin(id).is_some()))
    }

    fn travel_origin(&self, id: i32) -> Option<[f64; 3]> {
        if let Some(e) = self.sim().mobs.lock().unwrap().get(&id) {
            return Some(e.mob.pos);
        }
        self.plugin_entity(id).map(|e| e.pos)
    }

    /// Положение и радиус отслеживания по типу сущности.
    fn entity_range(&self, id: i32) -> Option<([f64; 3], i32)> {
        if let Some(e) = self.sim().mobs.lock().unwrap().get(&id) {
            let t = self.mob_tracked(id, &e.mob);
            return Some((t.pos, t.range));
        }
        let e = self.plugin_entity(id)?;
        let range = self
            .survival
            .entity_types
            .get(&e.kind)
            .map_or(DEFAULT_TRACKING_RANGE, |&t| self.tracking_range(t));
        Some((e.pos, range))
    }

    /// Запись одной сущности из карт одного мира в карты другого.
    fn move_entity(
        &self,
        from: &DimSim,
        to: &DimSim,
        id: i32,
        shift: [f64; 3],
        look: Option<(f32, f32)>,
        vel: Option<[f64; 3]>,
    ) -> bool {
        let shifted = |p: [f64; 3]| [p[0] + shift[0], p[1] + shift[1], p[2] + shift[2]];
        let taken = from.mobs.lock().unwrap().remove(&id);
        if let Some(e) = taken {
            // `restoreFrom`: моб проходит через NBT и забывает цели и путь.
            let mut e = self.reborn_mob(e);
            e.mob.pos = shifted(e.mob.pos);
            if let Some((yaw, pitch)) = look {
                (e.mob.yaw, e.mob.pitch, e.mob.head_yaw) = (yaw, pitch, yaw);
            }
            if let Some(v) = vel {
                e.mob.vel = v;
            }
            e.mob.leash = None;
            to.mobs.lock().unwrap().insert(id, e);
            return true;
        }
        let taken = from.villagers.lock().unwrap().remove(&id);
        if let Some(mut v) = taken {
            for poi in [
                v.home.take(),
                v.job_site.take(),
                v.potential_job_site.take(),
                v.meeting_point.take(),
            ]
            .into_iter()
            .flatten()
            {
                self.release_poi(poi);
            }
            v.pos = shifted(v.pos);
            if let Some((yaw, _)) = look {
                v.yaw = yaw;
            }
            to.villagers.lock().unwrap().insert(id, v);
            return true;
        }
        macro_rules! carry {
            ($map:ident, |$e:ident| $edit:block) => {{
                let taken = from.$map.lock().unwrap().remove(&id);
                if let Some(mut $e) = taken {
                    $edit
                    to.$map.lock().unwrap().insert(id, $e);
                    return true;
                }
            }};
        }
        carry!(dropped, |d| {
            d.pos = shifted(d.pos);
            d.vel = vel.unwrap_or(d.vel);
            d.on_ground = false;
        });
        carry!(arrows, |a| {
            a.pos = shifted(a.pos);
            a.vel = vel.unwrap_or(a.vel);
            a.stuck = false;
        });
        carry!(orbs, |o| {
            o.pos = shifted(o.pos);
            o.vel = vel.unwrap_or(o.vel);
        });
        carry!(tnt, |t| {
            t.pos = shifted(t.pos);
            t.vel = vel.unwrap_or(t.vel);
        });
        carry!(falling_blocks, |f| {
            f.pos = shifted(f.pos);
            f.vel = vel.unwrap_or(f.vel);
        });
        carry!(boats, |b| {
            b.pos = shifted(b.pos);
            b.vel = vel.unwrap_or(b.vel);
            b.leash = None;
            if let Some((yaw, _)) = look {
                b.yaw = yaw;
            }
        });
        carry!(minecarts, |c| {
            c.cart.pos = shifted(c.cart.pos);
            c.cart.vel = vel.unwrap_or(c.cart.vel);
            if let Some((yaw, _)) = look {
                c.cart.yaw = yaw;
            }
        });
        carry!(armor_stands, |s| {
            s.pos = shifted(s.pos);
            if let Some((yaw, _)) = look {
                s.yaw = yaw;
            }
        });
        carry!(displays, |d| {
            d.pos = shifted(d.pos);
            if let Some((yaw, pitch)) = look {
                (d.yaw, d.pitch) = (yaw, pitch);
            }
        });
        carry!(props, |p| {
            p.pos = shifted(p.pos);
            if let Some((yaw, pitch)) = look {
                (p.yaw, p.pitch) = (yaw, pitch);
            }
        });
        carry!(eyes, |e| {
            e.pos = shifted(e.pos);
        });
        carry!(clouds, |c| {
            c.pos = shifted(c.pos);
        });
        false
    }

    /// Мир сущности, если она ушла из активного: обёртка плагина помнит
    /// мир, в котором её создали.
    pub(super) fn moved_dimension(&self, id: i32) -> Option<Dimension> {
        if !self.travelled.load(Ordering::Acquire) || self.holds_entity(self.sim(), id) {
            return None;
        }
        self.dims
            .iter()
            .find(|(_, state)| self.holds_entity(&state.sim, id))
            .map(|(dim, _)| *dim)
    }

    fn holds_entity(&self, sim: &DimSim, id: i32) -> bool {
        macro_rules! any {
            ($($map:ident),*) => { $(sim.$map.lock().unwrap().contains_key(&id))||* };
        }
        any!(
            mobs,
            villagers,
            dropped,
            arrows,
            orbs,
            tnt,
            falling_blocks,
            boats,
            minecarts,
            armor_stands,
            displays,
            props,
            knots,
            eyes,
            clouds,
            item_frames,
            paintings,
            fish
        )
    }

    /// `NetherPortalBlock.randomTick`: зомбифицированный пиглин из портала.
    pub(super) fn portal_piglin(&self, pos: [i32; 3]) {
        if self.active_dim() != Dimension::Overworld
            || !self.rule_flag("spawn_monsters")
            || !self.rule_flag("spawn_mobs")
        {
            return;
        }
        let level = self.difficulty().id();
        if level == 0 || rand::random::<u32>() % 2000 >= u32::from(level) {
            return;
        }
        let near = self.hub.players.lock().unwrap().values().any(|p| {
            let (dx, dz) = (
                p.pos[0] - f64::from((pos[0] >> 4) * 16 + 8),
                p.pos[2] - f64::from((pos[2] >> 4) * 16 + 8),
            );
            p.dimension == Dimension::Overworld
                && p.entry.game_mode != 3
                && dx * dx + dz * dz < 16384.0
        });
        if !near {
            return;
        }
        let mut floor = pos;
        while self
            .block(floor)
            .is_some_and(|s| self.state_name(s) == "minecraft:nether_portal")
        {
            floor[1] -= 1;
        }
        let Some(state) = self.block(floor) else {
            return;
        };
        if !self.survival.placement.sturdy(state, 1) {
            return;
        }
        let at = [
            f64::from(floor[0]) + 0.5,
            f64::from(floor[1] + 1),
            f64::from(floor[2]) + 0.5,
        ];
        if let Some(id) = self.spawn_mob(
            crate::mobs::Species::ZombifiedPiglin,
            at,
            rand::random::<f32>() * 360.0,
            false,
            Some("NETHER_PORTAL"),
        ) {
            // Иначе он тут же ушёл бы в Ад.
            self.set_portal_cooldown(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::turned;

    #[test]
    fn velocity_turns_with_the_portal() {
        let v = turned([1.0, 0.5, 0.0], 90.0);
        assert!((v[0]).abs() < 1e-9 && (v[2] - 1.0).abs() < 1e-9 && v[1] == 0.5);
        let same = turned([0.3, 0.0, -0.2], 0.0);
        assert_eq!(same, [0.3, 0.0, -0.2]);
    }
}
