//! ТНТ и взрывы.

use super::*;

/// `1 / radius`, когда правило decay включено. Выключенное правило и нулевая
/// мощность оставляют лут целиком (`yield` 1).
pub(super) fn blast_drop_chance(decay: bool, power: f32) -> f32 {
    if decay && power > 0.0 {
        1.0 / power
    } else {
        1.0
    }
}

/// `max-tnt-per-tick` из `spigot.yml`, раздел `world-settings.default`.
/// Сервер Paper по умолчанию тикает сотню динамита за тик, `0` и меньше — весь.
pub(super) fn tnt_limit(text: &str) -> usize {
    let mut path: Vec<(usize, &str)> = Vec::new();
    for line in text.lines() {
        let body = line.trim_start();
        let Some((key, value)) = body.split_once(':').filter(|_| !body.starts_with('#')) else {
            continue;
        };
        let depth = line.len() - body.len();
        path.retain(|&(d, _)| d < depth);
        path.push((depth, key.trim()));
        let keys: Vec<&str> = path.iter().map(|p| p.1).collect();
        if keys == ["world-settings", "default", "max-tnt-per-tick"] {
            let value = value.split('#').next().unwrap_or("").trim();
            return match value.parse::<i64>() {
                Ok(n) if n > 0 => n as usize,
                Ok(_) => usize::MAX,
                Err(_) => TNT_PER_TICK,
            };
        }
    }
    TNT_PER_TICK
}

/// `SpigotWorldConfig.maxTntTicksPerTick`.
pub(super) const TNT_PER_TICK: usize = 100;

/// Радиус порыва от заряда вихря (`BreezeWindCharge.explode`).
pub(super) const BREEZE_WIND_RADIUS: f32 = 3.0;

#[own_unit]
impl PlayPlan {
    /// Снимает блок ТНТ и создаёт сущность с фитилём. Вызывающий пересчитывает
    /// соседние сигналы после правки мира.
    pub(super) fn prime_tnt(
        &self,
        pos: [i32; 3],
        fuse: i32,
        cause: &str,
        by: Option<u128>,
        from: Option<[i32; 3]>,
    ) -> bool {
        if !self.rule_flag("tnt_explodes") {
            return false;
        }
        let Some(state) = self.block(pos) else {
            return false;
        };
        if self.state_name(state) != "minecraft:tnt"
            || self.tnt_prime_cancelled(pos, cause, by, from)
        {
            return false;
        }
        self.set_block(pos, AIR);
        self.spawn_primed_tnt(
            [pos[0] as f64 + 0.5, pos[1] as f64, pos[2] as f64 + 0.5],
            fuse,
            by,
        );
        true
    }

    /// `/summon minecraft:tnt`: подожжённый ТНТ без разброса (`SummonCommand`).
    pub(crate) fn summon_tnt(&self, pos: [f64; 3], fuse: i32) -> Option<i32> {
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        let tnt = crate::tnt::Primed {
            pos,
            vel: [0.0; 3],
            fuse: fuse.max(1),
            no_gravity: false,
            power: crate::tnt::POWER,
            incendiary: false,
            source: None,
        };
        self.index_tnt(id, tnt.pos);
        self.sim().tnt.lock().unwrap().insert(id, tnt);
        self.mark_work();
        if let Some(packets) = self.tnt_spawn(id) {
            let range = self.tracking_range(self.survival.tnt_entity_type);
            self.hub.spawn_tracked(Tracked { id, pos, range }, packets);
        }
        Some(id)
    }

    pub(super) fn spawn_primed_tnt(&self, origin: [f64; 3], fuse: i32, source: Option<u128>) {
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        let angle = rand::random::<f64>() * std::f64::consts::TAU;
        let mut tnt = crate::tnt::Primed::new(origin, angle, fuse);
        tnt.source = source;
        self.index_tnt(id, tnt.pos);
        self.sim().tnt.lock().unwrap().insert(id, tnt);
        self.mark_work();
        if let Some(packets) = self.tnt_spawn(id) {
            let range = self.tracking_range(self.survival.tnt_entity_type);
            self.hub.spawn_tracked(
                Tracked {
                    id,
                    pos: tnt.pos,
                    range,
                },
                packets,
            );
        }
        self.play_sound(
            None,
            "minecraft:entity.tnt.primed",
            crate::sounds::BLOCKS,
            origin,
            1.0,
            1.0,
        );
        self.emit_vibration(origin, "minecraft:prime_fuse");
    }

    /// `PrimedTnt.tick`: падение, отскок, фитиль; `true` — пора взрываться.
    fn tnt_physics(&self, t: &mut crate::tnt::Primed, w: &WorldView<'_>) -> bool {
        use crate::tnt;
        const SIZE: (f64, f64) = (tnt::WIDTH, tnt::WIDTH);
        if !t.no_gravity {
            t.vel[1] -= tnt::GRAVITY;
        }
        let body = entity_move::Body {
            size: SIZE,
            gravity: tnt::GRAVITY,
        };
        let step = self.move_body(w, body, &mut t.pos, &mut t.vel);
        t.vel = t.vel.map(|v| v * items::DRAG);
        if step.landed {
            t.vel = [t.vel[0] * 0.7, t.vel[1] * -0.5, t.vel[2] * 0.7];
        }
        let expired = t.burn();
        if !expired {
            self.fluid_push(w, t.pos, SIZE, &mut t.vel);
        }
        expired
    }

    pub(super) fn tick_tnt(&self) {
        if self.sim().tnt.lock().unwrap().is_empty() {
            return;
        }
        let now = self.game_time.load(Ordering::Relaxed);
        let border = self.border_at(now);
        let simulated = self.block_ticking_set();
        let mut moved = Vec::new();
        let mut due = Vec::new();
        let newborn = self.newborn();
        {
            let mut entities = self.sim().tnt.lock().unwrap();
            self.with_world(|w| {
                let mut turns = self.tnt_per_tick.load(Ordering::Relaxed);
                for (&id, entity) in entities.iter_mut() {
                    if id >= newborn {
                        break;
                    }
                    let chunk = (
                        entity.pos[0].floor() as i32 >> 4,
                        entity.pos[2].floor() as i32 >> 4,
                    );
                    if !simulated.is_empty() && !simulated.contains(&chunk) {
                        continue;
                    }
                    // Paper, `max-tnt-per-tick`: остальной динамит ждёт очереди.
                    if turns == 0 {
                        break;
                    }
                    turns -= 1;
                    let old_pos = entity.pos;
                    let expired = self.tnt_physics(entity, w);
                    let clipped = border.clip_movement(now, old_pos, entity.pos, crate::tnt::WIDTH);
                    for axis in [0, 2] {
                        if clipped[axis] != entity.pos[axis] {
                            entity.pos[axis] = clipped[axis];
                            entity.vel[axis] = 0.0;
                        }
                    }
                    moved.push((id, entity.pos, entity.vel));
                    if expired {
                        due.push((id, entity.pos));
                    }
                }
            });
        }
        let gone: FastSet<i32> = due.iter().map(|(id, _)| *id).collect();
        self.hub.send_many_about(
            moved
                .into_iter()
                .filter(|(id, _, _)| !gone.contains(id))
                .flat_map(|(id, pos, vel)| {
                    [
                        (
                            id,
                            play::entity_position_sync(
                                self.ids.entity_position_sync,
                                id,
                                pos,
                                0.0,
                                0.0,
                                false,
                            ),
                        ),
                        (
                            id,
                            play::set_entity_motion(self.ids.set_entity_motion, id, vel),
                        ),
                    ]
                }),
        );
        let explodes = self.rule_flag("tnt_explodes");
        if explodes && !due.is_empty() {
            let tnt = self.sim().tnt.lock().unwrap();
            if tnt.len() >= CELLS_FROM {
                let mut cells = Cells::default();
                tnt.iter().for_each(|(&id, t)| cells.add(id, t.pos));
                *self.sim().tnt_cells.lock().unwrap() = Some(cells);
            }
        }
        for &(id, pos) in &due {
            if explodes {
                self.explode_tnt(id, pos);
            }
            self.sim().tnt.lock().unwrap().remove(&id);
        }
        *self.sim().tnt_cells.lock().unwrap() = None;
        let ids: Vec<i32> = due.iter().map(|(id, _)| *id).collect();
        self.removal_cause(&ids, "EXPLODE");
        self.hub.remove_tracked(&ids);
    }

    /// Огненный/ветряной заряд попал в сущность: урон, поджог или порыв.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn special_projectile_hit(
        &self,
        id: i32,
        kind: crate::arrows::ThrownKind,
        owner: Option<Uuid>,
        pos: [f64; 3],
        direct: Option<u128>,
        blast: Option<(f32, bool)>,
        vel: Option<[f64; 3]>,
        blue: bool,
    ) {
        use crate::arrows::ThrownKind as K;
        let owner_name = owner.and_then(|o| {
            self.hub
                .players
                .lock()
                .unwrap()
                .values()
                .find(|p| p.entry.uuid == o)
                .map(|p| crate::survival::intern_name(&p.entry.name))
        });
        // Лодка, стойка или рамка: урон им уже нанесён (`hurt_fixture`).
        let Some(target) = direct else {
            match kind {
                K::LargeFireball => self.explode_fireball(pos, blast),
                K::WitherSkull => self.explode_skull(id, pos, blast, blue),
                K::WindCharge => self.wind_burst(pos, blast),
                _ => {}
            }
            return;
        };
        // `Projectile.calculateHorizontalHurtKnockbackDirection`: по полёту.
        let from = |feet: [f64; 3]| match vel {
            Some(v) => [feet[0] - v[0], pos[1], feet[2] - v[2]],
            None => pos,
        };
        let shot = match kind {
            K::ShulkerBullet => "minecraft:shulker_bullet",
            K::LargeFireball => "minecraft:fireball",
            K::SmallFireball => "minecraft:small_fireball",
            K::WitherSkull => "minecraft:wither_skull",
            _ => "minecraft:wind_charge",
        };
        let blame = survival::Blame::owner(owner.map(|o| o.as_u128())).via(id, shot);
        let player = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .find(|p| p.entry.uuid.as_u128() == target)
            .map(|p| p.entry.uuid);
        if player.is_none()
            && let Some(villager) = self.villager_by_uuid(target)
        {
            let feet = self
                .sim()
                .villagers
                .lock()
                .unwrap()
                .get(&villager)
                .map(|v| v.pos);
            let at = from(feet.unwrap_or(pos));
            self.villager_shot(villager, kind, owner, at, blame.direct);
            match kind {
                K::LargeFireball => self.explode_fireball(pos, blast),
                K::WitherSkull => self.explode_skull(id, pos, blast, blue),
                K::WindCharge => self.wind_burst(pos, blast),
                _ => {}
            }
            return;
        }
        match kind {
            K::ShulkerBullet => {
                // `ShulkerBullet.onHitEntity`: 4 урона и левитация на 200 тиков.
                let levitation = self.survival.effects.get("minecraft:levitation").copied();
                if let Some(uuid) = player {
                    self.push_control(
                        uuid,
                        Control::Hurt(
                            4.0,
                            Cause::Typed("minecraft:mob_projectile"),
                            Some(pos),
                            0.0,
                            0,
                            blame,
                        ),
                    );
                    if let Some(id) = levitation {
                        self.push_control(
                            uuid,
                            Control::Effect {
                                effect: crate::survival::Effect::plain(id, 0, 200),
                                force: false,
                                command: false,
                            },
                        );
                    }
                } else {
                    let mut animation = None;
                    {
                        let mut mobs = self.sim().mobs.lock().unwrap();
                        if let Some(e) = mobs.values_mut().find(|e| e.mob.uuid == target) {
                            let (uuid, at) = (e.mob.uuid, from(e.mob.pos));
                            if crate::mobs::hurt(
                                &mut e.mob,
                                4.0,
                                crate::mobs::Source::at(at, owner.map(|u| u.as_u128()))
                                    .kind("minecraft:mob_projectile")
                                    .via(blame.direct),
                                f64::from(0.4f32),
                            )
                            .is_some()
                            {
                                if let Some(id) = levitation {
                                    e.mob.add_effect(crate::survival::Effect::plain(id, 0, 200));
                                }
                                animation = Some(uuid);
                            }
                        }
                    }
                    if let Some(uuid) = animation {
                        let id = self
                            .sim()
                            .mobs
                            .lock()
                            .unwrap()
                            .iter()
                            .find(|(_, e)| e.mob.uuid == uuid)
                            .map(|(&id, _)| id);
                        if let Some(id) = id {
                            self.show_hurt(id);
                        }
                    }
                }
            }
            K::LargeFireball => {
                // `LargeFireball.onHit`: 6 урона и 5 с огня цели, затем
                // взрыв мощностью 1 (`ExplosionInteraction.MOB`, с огнём).
                if let Some(uuid) = player {
                    self.push_control(
                        uuid,
                        Control::Hurt(6.0, Cause::Fireball, Some(pos), 0.0, 0, blame),
                    );
                    self.push_control(uuid, Control::Ignite(100));
                } else {
                    let mut animation = None;
                    {
                        let mut mobs = self.sim().mobs.lock().unwrap();
                        if let Some(e) = mobs.values_mut().find(|e| e.mob.uuid == target) {
                            let (uuid, at) = (e.mob.uuid, from(e.mob.pos));
                            if crate::mobs::hurt(
                                &mut e.mob,
                                6.0,
                                crate::mobs::Source::at(at, owner.map(|u| u.as_u128()))
                                    .kind("minecraft:fireball")
                                    .via(blame.direct),
                                f64::from(0.4f32),
                            )
                            .is_some()
                            {
                                e.environment.burning = e.environment.burning.max(100);
                                animation = Some(uuid);
                            }
                        }
                    }
                    if let Some(uuid) = animation {
                        let id = self
                            .sim()
                            .mobs
                            .lock()
                            .unwrap()
                            .iter()
                            .find(|(_, e)| e.mob.uuid == uuid)
                            .map(|(&id, _)| id);
                        if let Some(id) = id {
                            self.show_hurt(id);
                        }
                    }
                }
                self.explode_fireball(pos, blast);
            }
            K::WitherSkull => {
                self.wither_skull_hit(target, player, owner, from, blame);
                self.explode_skull(id, pos, blast, blue);
            }
            K::SmallFireball => {
                if let Some(uuid) = player {
                    self.push_control(
                        uuid,
                        Control::Hurt(5.0, Cause::Fireball, Some(pos), 0.0, 0, blame),
                    );
                    self.push_control(uuid, Control::Ignite(100));
                } else {
                    let mut animation = None;
                    {
                        let mut mobs = self.sim().mobs.lock().unwrap();
                        if let Some(e) = mobs.values_mut().find(|e| e.mob.uuid == target) {
                            let (id, at) = (e.mob.uuid, from(e.mob.pos));
                            let hit = crate::mobs::hurt(
                                &mut e.mob,
                                5.0,
                                crate::mobs::Source::at(at, owner.map(|u| u.as_u128()))
                                    .kind("minecraft:fireball")
                                    .via(blame.direct),
                                f64::from(0.4f32),
                            );
                            // `igniteForSeconds(5)`: при провалившемся ударе
                            // ваниль возвращает прежние тики горения.
                            if hit.is_some() {
                                e.environment.burning = e.environment.burning.max(100);
                                animation = Some(id);
                            }
                        }
                    }
                    if let Some(uuid) = animation {
                        let id = self
                            .sim()
                            .mobs
                            .lock()
                            .unwrap()
                            .iter()
                            .find(|(_, e)| e.mob.uuid == uuid)
                            .map(|(&id, _)| id);
                        if let Some(id) = id {
                            self.show_hurt(id);
                        }
                    }
                }
            }
            K::WindCharge => {
                if let Some(uuid) = player {
                    self.push_control(
                        uuid,
                        Control::Hurt(1.0, Cause::WindCharge(owner_name), Some(pos), 0.0, 0, blame),
                    );
                } else {
                    let mut animation = None;
                    {
                        let mut mobs = self.sim().mobs.lock().unwrap();
                        if let Some(e) = mobs.values_mut().find(|e| e.mob.uuid == target) {
                            let (uuid, at) = (e.mob.uuid, from(e.mob.pos));
                            if crate::mobs::hurt(
                                &mut e.mob,
                                1.0,
                                crate::mobs::Source::at(at, owner.map(|u| u.as_u128()))
                                    .kind("minecraft:wind_charge")
                                    .via(blame.direct),
                                f64::from(0.4f32),
                            )
                            .is_some()
                            {
                                animation = Some(uuid);
                            }
                        }
                    }
                    if let Some(uuid) = animation {
                        let id = self
                            .sim()
                            .mobs
                            .lock()
                            .unwrap()
                            .iter()
                            .find(|(_, e)| e.mob.uuid == uuid)
                            .map(|(&id, _)| id);
                        if let Some(id) = id {
                            self.show_hurt(id);
                        }
                    }
                }
                self.wind_burst(pos, blast);
            }
            _ => {}
        }
    }

    /// `WindCharge.explode`: порыв только толкает, блоки и здоровье не трогает.
    /// Заряд игрока — радиус 1.2 и множитель 1.22, вихря — радиус 3 и толчок
    /// как есть: его радиус приходит в `blast`.
    pub(super) fn wind_burst(&self, center: [f64; 3], blast: Option<(f32, bool)>) {
        const GUST: &str = "minecraft:gust_emitter_small";
        const GUST_LARGE: &str = "minecraft:gust_emitter_large";
        const WIND: &str = "minecraft:entity.wind_charge.wind_burst";
        const BREEZE: &str = "minecraft:entity.breeze.wind_burst";
        let radius = blast.map_or(1.2, |(radius, _)| radius);
        let breeze = radius == BREEZE_WIND_RADIUS;
        let force = if breeze { 1.0 } else { f64::from(1.22f32) };
        // `BlockInteraction.TRIGGER`: рычаги, кнопки, люки, калитки и свечи.
        self.trigger_blocks(center, f64::from(radius));
        let dim = self.active_dim();
        let players: Vec<(Uuid, [f64; 3])> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.dimension == dim && p.collects)
            .map(|p| (p.entry.uuid, p.pos))
            .collect();
        for (uuid, feet) in players {
            let hit = self.blast_hit(center, radius, feet, crate::mobs::PLAYER_SIZE, EYE_HEIGHT);
            if let Some((_, push)) = hit {
                self.blast_push(uuid, push.map(|v| v * force), None, !breeze);
            }
        }
        let mut mobs = self.sim().mobs.lock().unwrap();
        for e in mobs.values_mut() {
            let (pos, size) = (e.mob.pos, e.mob.size());
            let near = (0..3).all(|i| (pos[i] - center[i]).abs() <= f64::from(radius) * 2.0);
            if !near || !e.mob.alive() {
                continue;
            }
            let eye = e.mob.eye()[1] - pos[1];
            if let Some((_, push)) = self.blast_hit(center, radius, pos, size, eye) {
                for (vel, push) in e.mob.vel.iter_mut().zip(push) {
                    *vel += push * force;
                }
            }
        }
        drop(mobs);
        self.blast_villagers("minecraft:wind_charge", None, None, |feet, size, eye| {
            let (_, push) = self.blast_hit(center, radius, feet, size, eye)?;
            Some((0.0, push.map(|v| v * force)))
        });
        let flash = if radius < 2.0 { GUST } else { GUST_LARGE };
        self.show_blast(center, radius, 0, flash, if breeze { BREEZE } else { WIND });
        self.emit_vibration(center, "minecraft:explode");
    }

    pub(super) fn explode_tnt(&self, id: i32, pos: [f64; 3]) {
        let token = self.blast_token(|| self.object_token(id, "minecraft:tnt"));
        let (power, fire) = self
            .sim()
            .tnt
            .lock()
            .unwrap()
            .get(&id)
            .map_or((crate::tnt::POWER, false), |t| (t.power, t.incendiary));
        let Some((power, fire)) = self.prime_explosion(&token, power, fire) else {
            return;
        };
        entity_events::as_exploder(token, fire, || {
            // `getY(0.0625)`: доля роста, а не блока.
            let y = pos[1] + f64::from(0.98f32) * 0.0625;
            self.explode_with([pos[0], y, pos[2]], power, false, fire, None);
        });
    }

    /// `ServerLevel.explode` с взаимодействием TNT. `rails_safe` —
    /// `MinecartTNT` с фитилём: рельсы и блок под рельсом не рушатся
    /// (`shouldBlockExplode`) и лучи сквозь них не слабеют.
    pub(crate) fn explode(&self, center: [f64; 3], power: f32, rails_safe: bool) {
        self.explode_with(center, power, rails_safe, false, None);
    }

    /// Взрыв с огнём (`createFire`: треть пустых клеток над твёрдым) и
    /// клеткой, где сопротивление — как у воды (`RespawnAnchorBlock` у воды).
    pub(crate) fn explode_with(
        &self,
        center: [f64; 3],
        power: f32,
        rails_safe: bool,
        fire: bool,
        water_shield: Option<[i32; 3]>,
    ) {
        self.explode_full(
            center,
            power,
            rails_safe,
            fire,
            water_shield,
            None,
            None,
            true,
            None,
            None,
            None,
        );
    }

    /// Взрыв якоря/кровати не в том измерении: отдельный
    /// `minecraft:bad_respawn_point` для урона игрокам.
    pub(crate) fn explode_bad_respawn(
        &self,
        center: [f64; 3],
        power: f32,
        rails_safe: bool,
        fire: bool,
        water_shield: Option<[i32; 3]>,
    ) {
        self.explode_full(
            center,
            power,
            rails_safe,
            fire,
            water_shield,
            None,
            None,
            true,
            Some(Cause::BadRespawnPoint),
            None,
            None,
        );
    }

    /// Взрыв серного куба: огонь из архетипа, блоки — при `mob_griefing`.
    /// Последний флаг — ломать ли блоки (`ExplosionInteraction.MOB`).
    pub(crate) fn explode_at(&self, center: [f64; 3], power: f32, fire: bool, break_blocks: bool) {
        self.explode_full(
            center,
            power,
            false,
            fire,
            None,
            Some("minecraft:sulfur_cube"),
            None,
            break_blocks,
            None,
            None,
            None,
        );
    }

    /// `Creeper.explodeCreeper` и рождение визера: взрыв приписан мобу (UUID в
    /// источнике урона) и его самого не ранит; `powered` разрешает головы из
    /// `charged_creeper/*`.
    pub(crate) fn explode_self(
        &self,
        center: [f64; 3],
        power: f32,
        kind: &'static str,
        uuid: u128,
        powered: bool,
    ) {
        self.explode_full(
            center,
            power,
            false,
            false,
            None,
            Some(kind),
            Some((uuid, powered)),
            true,
            None,
            None,
            None,
        );
    }

    /// `LargeFireball`: взрыв мощностью 1 с огнём; блоки — только при
    /// `mob_griefing` (`ExplosionInteraction.MOB`).
    pub(crate) fn explode_fireball(&self, center: [f64; 3], blast: Option<(f32, bool)>) {
        // Снаряд уже убран из мира: у обёртки есть только вид.
        let token = self.blast_token(|| self.object_token(0, "minecraft:fireball"));
        let (power, fire) = blast.unwrap_or((1.0, true));
        let Some((power, fire)) = self.prime_explosion(&token, power, fire) else {
            return;
        };
        entity_events::as_exploder(token, fire, || {
            self.explode_full(
                center,
                power,
                false,
                true,
                None,
                Some("minecraft:fireball"),
                None,
                true,
                None,
                None,
                None,
            );
        });
    }

    /// `WitherSkull.onHit`: взрыв мощностью 1 без огня.
    pub(super) fn explode_skull(
        &self,
        id: i32,
        center: [f64; 3],
        blast: Option<(f32, bool)>,
        blue: bool,
    ) {
        let name = "minecraft:wither_skull";
        let token = self.blast_token(|| self.object_token(id, name));
        let (power, fire) = blast.unwrap_or((1.0, false));
        let Some((power, fire)) = self.prime_explosion(&token, power, fire) else {
            return;
        };
        let cells = blue.then(|| self.blast_cells(center, power, false, None, true));
        entity_events::as_exploder(token, fire, || {
            self.explode_full(
                center,
                power,
                false,
                false,
                None,
                Some(name),
                None,
                true,
                None,
                cells.as_deref(),
                None,
            );
        });
    }

    /// Клетки взрыва (`ServerExplosion.calculateExplodedPositions`) без правок
    /// мира: нужны Bukkit-событиям до применения.
    pub(crate) fn blast_blocks(
        &self,
        center: [f64; 3],
        power: f32,
        rails_safe: bool,
        water_shield: Option<[i32; 3]>,
    ) -> Vec<[i32; 3]> {
        self.blast_cells(center, power, rails_safe, water_shield, false)
    }

    /// `blue` — синий череп визера: прочность блоков ему почти не помеха.
    fn blast_cells(
        &self,
        center: [f64; 3],
        power: f32,
        rails_safe: bool,
        water_shield: Option<[i32; 3]>,
        blue: bool,
    ) -> Vec<[i32; 3]> {
        let is_rail = |p: [i32; 3]| {
            self.block(p)
                .is_some_and(|s| self.state_name(s).ends_with("rail"))
        };
        // Замок мира берётся один раз на все лучи.
        let affected = self.with_world(|w| {
            crate::tnt::affected(
                center,
                power,
                |p| {
                    let Some(state) = w.block(p) else {
                        return Some(f32::INFINITY);
                    };
                    if water_shield == Some(p) {
                        return Some(100.0);
                    }
                    if state == AIR || self.state_name(state).ends_with("air") {
                        return None;
                    }
                    if rails_safe && (is_rail(p) || is_rail([p[0], p[1] + 1, p[2]])) {
                        // Сопротивление 0, но блок остаётся (отсев ниже).
                        return Some(0.0);
                    }
                    let own = self.step_table().resistance(state);
                    // `Math.max(block, fluid)`: вода и лава держат 100.
                    let wet = crate::fluids::state_fluid(&self.survival.placement, state);
                    let resistance = if wet.is_some() { own.max(100.0) } else { own };
                    // `WitherSkull.getBlockExplosionResistance`.
                    if blue && !self.state_tagged("minecraft:wither_immune", state) {
                        return Some(resistance.min(0.8));
                    }
                    Some(resistance)
                },
                rand::random,
            )
        });
        let mut blocks: Vec<_> = affected
            .into_iter()
            .filter(|&p| !(rails_safe && (is_rail(p) || is_rail([p[0], p[1] + 1, p[2]]))))
            .collect();
        blocks.sort_unstable();
        blocks
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn explode_full(
        &self,
        center: [f64; 3],
        power: f32,
        rails_safe: bool,
        fire: bool,
        water_shield: Option<[i32; 3]>,
        mob: Option<&'static str>,
        // Заряженный крипер-источник: UUID для зачёта убийства и признак
        // `powered` для голов и облака эффектов.
        creeper: Option<(u128, bool)>,
        break_blocks: bool,
        cause: Option<Cause>,
        selected: Option<&[[i32; 3]]>,
        drop: Option<f32>,
    ) {
        let exploder = entity_events::take_exploder();
        let fire = exploder.as_ref().map_or(fire, |e| e.1);
        let keep_blocks = !break_blocks || (mob.is_some() && !self.rule_flag("mob_griefing"));
        let cause = cause.unwrap_or_else(|| mob.map_or(Cause::Explosion, Cause::MobExplosion));
        // `ServerExplosion`: шанс дропа `1 / мощность`, если включено правило
        // этого вида взрыва, иначе блок роняет лут всегда. Явный `yield`
        // (событие плагина) важнее правила.
        let mut drop_chance = drop.unwrap_or_else(|| {
            let rule = match &cause {
                Cause::MobExplosion(_) => "mob_explosion_drop_decay",
                Cause::BadRespawnPoint => "block_explosion_drop_decay",
                _ => "tnt_explosion_drop_decay",
            };
            blast_drop_chance(self.rule_flag(rule), power)
        });
        let mut touched = Vec::new();
        let mut chain = Vec::new();
        let mut blocks = match selected {
            Some(list) => list.to_vec(),
            None => self.blast_blocks(center, power, rails_safe, water_shield),
        };
        let reached = blocks.len();
        if keep_blocks {
            blocks.clear();
        }
        let blame = exploder.as_ref().map_or_else(
            || survival::Blame::owner(creeper.map(|c| c.0)),
            |e| {
                let mut blame = self.blame_of(&e.0);
                blame.by = creeper.map(|c| c.0).or(blame.by);
                blame
            },
        );
        let frees_bees = match &cause {
            Cause::MobExplosion(kind) => kind.contains("creeper") || kind.contains("wither"),
            Cause::BadRespawnPoint => false,
            _ => !fire,
        };
        self.damage_tnt_targets(center, power, cause, creeper, blame);
        // `ServerExplosion.interactWithBlocks`: событие только когда взрыв
        // вообще трогает блоки; отмена не отменяет огонь.
        let mut cancelled = false;
        if let Some((token, _)) = &exploder
            && !keep_blocks
            && self.wants(Event::EntityExplode)
        {
            (cancelled, drop_chance, blocks) =
                self.entity_explode(token, center, drop_chance, blocks);
        }
        let fire_at: Vec<[i32; 3]> = if fire { blocks.clone() } else { Vec::new() };
        if cancelled {
            blocks.clear();
        }
        for block in blocks {
            let Some(state) = self.block(block) else {
                continue;
            };
            if state == AIR {
                continue;
            }
            if self.state_name(state) == "minecraft:tnt" {
                chain.push(block);
                continue;
            }
            let hive = self.is_hive(state);
            if hive {
                self.store_hive(block);
                // `BeehiveBlock.getDrops`: динамит, крипер и визер выгоняют
                // пчёл, прочие взрывы губят их вместе с ульем.
                if frees_bees {
                    self.empty_hive(block, state, None, true);
                }
            }
            let be = self.block_entity(block);
            if be.is_some() {
                self.jukebox_removed(block, state);
                if self.rule_flag("block_drops") && !self.state_name(state).ends_with("shulker_box")
                {
                    for stack in self.container_items(block).into_iter().flatten() {
                        self.drop_contents(block, stack);
                    }
                }
                self.set_block_entity(block, None);
            }
            self.wake_bed(block);
            self.set_block(block, AIR);
            self.unlink_chest(block, state);
            touched.extend(self.update_connections(block));
            self.wake_into(&mut touched, block, state);
            if hive {
                self.anger_bees_near(block);
            }
            if rand::random::<f32>() < drop_chance {
                let loot = self.dress_container_loot(
                    be.as_ref(),
                    self.state_name(state),
                    self.block_loot_at(
                        state,
                        None,
                        be.as_ref().map(|b| &b.nbt),
                        Some(block),
                        false,
                    ),
                );
                for stack in self.dress_banner_loot(be.as_ref(), loot) {
                    self.pop_resource(block, stack);
                }
            }
        }
        for block in chain {
            if self.prime_tnt(
                block,
                10 + rand::random::<u8>() as i32 % 20,
                "EXPLOSION",
                None,
                None,
            ) {
                touched.extend_from_slice(&crate::redstone::near(block));
            }
        }
        // `ServerExplosion.createFire`: `nextInt(3) == 0`, пусто и под ним
        // твёрдый блок.
        for p in fire_at {
            if !rand::random::<u32>().is_multiple_of(3) || self.block(p) != Some(AIR) {
                continue;
            }
            let below = [p[0], p[1] - 1, p[2]];
            if !self
                .block(below)
                .is_some_and(|s| chunkwake_world::has_flag(s, chunkwake_world::flags::SOLID))
            {
                continue;
            }
            // `BaseFireBlock.onPlace` в рамке портала зажигает портал.
            self.ignite_at(p, 0);
        }
        self.redstone_update(&touched);
        self.emit_vibration(center, "minecraft:explode");
        // `isSmall`: слабый взрыв и взрыв, не трогающий блоков, — без облака.
        let flash = if power < 2.0 || keep_blocks {
            "minecraft:explosion"
        } else {
            "minecraft:explosion_emitter"
        };
        let sound = "minecraft:entity.generic.explode";
        self.show_blast(center, power, reached, flash, sound);
    }

    /// Взрыв клиентам ближе 64 блоков (`ServerLevel.explode`): вспышку, дым и
    /// звук они рисуют сами. `reached` — сколько блоков задели лучи.
    pub(super) fn show_blast(
        &self,
        center: [f64; 3],
        radius: f32,
        reached: usize,
        flash: &str,
        sound: &str,
    ) {
        let kind = |name: &str| self.particle_types.lock().unwrap().get(name).copied();
        // `Level.DEFAULT_EXPLOSION_BLOCK_PARTICLES`.
        let smoke: Vec<_> = [("minecraft:poof", 0.5), ("minecraft:smoke", 1.0)]
            .into_iter()
            .filter_map(|(name, scaling)| Some((kind(name)?, scaling, 1.0, 1)))
            .collect();
        let packet = play::explode(
            self.ids.explode,
            &play::Explode {
                center,
                radius,
                blocks: reached as i32,
                particle: kind(flash),
                sound: self.survival.sounds.get(sound).copied(),
                block_particles: &smoke,
            },
        );
        let dim = self.active_dim();
        let near = |p: [f64; 3]| (0..3).map(|i| (p[i] - center[i]).powi(2)).sum::<f64>() < 4096.0;
        let viewers: Vec<Uuid> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.dimension == dim && near(p.pos))
            .map(|p| p.entry.uuid)
            .collect();
        for uuid in viewers {
            self.send_to(uuid, packet.clone());
        }
    }

    /// Толчок игрока взрывом (`ServerExplosion.hurtEntities`): клиент прибавит
    /// его к своей скорости. Летающего в творческом и едущего верхом не толкает.
    /// `wind` — порыв заряда ветра: после него падение считается от места толчка.
    pub(super) fn blast_push(&self, uuid: Uuid, push: [f64; 3], by: Option<u128>, wind: bool) {
        let (mode, entity) = match self.hub.players.lock().unwrap().get(&uuid) {
            Some(p) => (p.entry.game_mode, p.entity_id),
            None => return,
        };
        if mode == 3 || (mode == 1 && self.abilities(uuid).flying) {
            return;
        }
        if self.vehicle_of(uuid).is_some() {
            return;
        }
        let yields = 1.0 - self.player_attribute(uuid, "minecraft:explosion_knockback_resistance");
        let mut push = push.map(|v| v * yields);
        if self.wants(Event::EntityKnockback) {
            let token = self.event_entity(entity);
            let by = by.map_or_else(|| "-".into(), |u| self.token_of(u));
            match self.knockback_event(&token, "EXPLOSION", &by, push, [0.0; 3]) {
                Some(new) => push = new,
                None => return,
            }
        }
        self.push_control(uuid, Control::Impulse(push, wind));
    }

    /// Урон взрыва. Тип `explosion` и `player_explosion` масштабируется
    /// сложностью всегда (`scaling: always`); `mob` — вид-источник.
    pub(super) fn damage_tnt_targets(
        &self,
        center: [f64; 3],
        power: f32,
        cause: Cause,
        creeper: Option<(u128, bool)>,
        blame: survival::Blame,
    ) {
        let difficulty = self.difficulty();
        let attacker = creeper.map(|(uuid, _)| uuid);
        // Взрыв задевает только игроков своего измерения.
        let dim = self.active_dim();
        let players: Vec<_> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.dimension == dim)
            .map(|p| (p.entry.uuid, p.pos, p.collects))
            .collect();
        for (uuid, player, alive) in players {
            if !alive {
                continue;
            }
            let hit = self.blast_hit(center, power, player, crate::mobs::PLAYER_SIZE, EYE_HEIGHT);
            let damage = hit.map_or(0.0, |(d, _)| survival::mob_damage_for(difficulty, d));
            if damage > 0.0 {
                self.push_control(
                    uuid,
                    Control::Hurt(damage, cause, Some(center), 0.0, 0, blame),
                );
            }
            if let Some((_, push)) = hit {
                self.blast_push(uuid, push, attacker.or(blame.by), false);
            }
        }
        let mut mobs = self.sim().mobs.lock().unwrap();
        let mut damaged = Vec::new();
        // `Creeper.droppedSkulls`: за один взрыв голова достаётся только
        // первому убитому виду из `charged_creeper/*`.
        let mut skull_dropped = false;
        for (&id, entry) in mobs.iter_mut() {
            // Взрывающийся крипер сам себя не бьёт (он ещё в мире).
            if attacker == Some(entry.mob.uuid) {
                continue;
            }
            let mpos = entry.mob.pos;
            let (size, eye) = (entry.mob.size(), entry.mob.eye_height());
            let Some((damage, push)) = self.blast_hit(center, power, mpos, size, eye) else {
                continue;
            };
            let hit = crate::mobs::hurt(
                &mut entry.mob,
                damage,
                crate::mobs::Source {
                    attacker: attacker.or(blame.by),
                    ..crate::mobs::Source::at(center, attacker)
                }
                .kind(cause.damage_type())
                .via(blame.direct),
                0.0,
            );
            // `#no_knockback`: от взрыва толкает только он сам.
            let yields = 1.0
                - entry
                    .mob
                    .attr("minecraft:explosion_knockback_resistance", 0.0);
            for (vel, add) in entry.mob.vel.iter_mut().zip(push) {
                *vel += add * yields;
            }
            if let Some(died) = hit {
                if died
                    && creeper.is_some_and(|(_, powered)| powered)
                    && !skull_dropped
                    && crate::mobs::charged_creeper_head(entry.mob.species).is_some()
                {
                    entry.charged_creeper_kill = true;
                    skull_dropped = true;
                }
                damaged.push((id, mpos));
            }
        }
        drop(mobs);
        for (id, pos) in damaged {
            self.show_hurt(id);
            self.emit_vibration(pos, "minecraft:entity_damage");
        }
        self.blast_villagers(
            cause.damage_type(),
            attacker.or(blame.by),
            blame.direct,
            |feet, size, eye| self.blast_hit(center, power, feet, size, eye),
        );
        self.blast_objects(
            center,
            power,
            cause.damage_type().trim_start_matches("minecraft:"),
        );
        self.explode_minecarts(center, power);
        self.explode_item_frames(center, power);
        self.explode_paintings(center, power);
        // `Explosion.shouldAffectBlocklikeEntities`: без `mob_griefing` взрывы
        // мобов подушек и узлов не трогают, как и всё, что рвётся в воде.
        let wet = self
            .block(center.map(|v| v.floor() as i32))
            .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
            .is_some_and(|f| f.kind == crate::fluids::Kind::Water);
        if !wet && (creeper.is_none() || self.rule_flag("mob_griefing")) {
            self.explode_attached(center, power);
        }
        self.explode_armor_stands(center, power);
    }

    /// `ServerExplosion.getSeenPercent`: какая доля точек рамки видна из
    /// центра. `feet` — низ рамки, `size` — ширина и высота.
    pub(super) fn explosion_exposure(
        &self,
        center: [f64; 3],
        feet: [f64; 3],
        size: (f64, f64),
    ) -> f64 {
        self.with_world(|w| seen_part(feet, size, |p| self.clear_line(w, p, center)))
    }
}

/// Доля точек рамки, для которых `visible` истинно.
fn seen_part(feet: [f64; 3], size: (f64, f64), visible: impl Fn([f64; 3]) -> bool) -> f64 {
    let (width, height) = size;
    let low = [feet[0] - width / 2.0, feet[1], feet[2] - width / 2.0];
    let step = [width, height, width].map(|v| 1.0 / (v * 2.0 + 1.0));
    let inset = step.map(|s| (1.0 - (1.0 / s).floor() * s) / 2.0);
    let points = |axis: usize| {
        let mut at = 0.0;
        std::iter::from_fn(move || {
            let now = at;
            at += step[axis];
            (now <= 1.0).then_some(now)
        })
    };
    let (mut seen, mut all) = (0u32, 0u32);
    for x in points(0) {
        for y in points(1) {
            for z in points(2) {
                let p = [
                    low[0] + width * x + inset[0],
                    low[1] + height * y,
                    low[2] + width * z + inset[2],
                ];
                seen += u32::from(visible(p));
                all += 1;
            }
        }
    }
    f64::from(seen as f32 / all.max(1) as f32)
}

/// С какого числа зарядов взрывы ищут соседей по клеткам.
const CELLS_FROM: usize = 256;

/// Сторона клетки указателя: два радиуса обычного TNT.
const CELL: f64 = 8.0;

/// Динамит по клеткам. В большом кубе зажжены десятки тысяч зарядов, и
/// перебирать их все на каждый взрыв нельзя.
#[derive(Default)]
pub(super) struct Cells(FastMap<[i32; 3], Vec<i32>>);

#[own_unit]
impl Cells {
    fn add(&mut self, id: i32, pos: [f64; 3]) {
        let cell = pos.map(|v| (v / CELL).floor() as i32);
        self.0.entry(cell).or_default().push(id);
    }

    /// Кто может быть не дальше `reach`, по возрастанию ID.
    fn around(&self, center: [f64; 3], reach: f64) -> Vec<i32> {
        let low = center.map(|v| ((v - reach) / CELL).floor() as i32);
        let high = center.map(|v| ((v + reach) / CELL).floor() as i32);
        let mut out = Vec::new();
        for x in low[0]..=high[0] {
            for y in low[1]..=high[1] {
                for z in low[2]..=high[2] {
                    out.extend(self.0.get(&[x, y, z]).into_iter().flatten());
                }
            }
        }
        out.sort_unstable();
        out
    }
}

#[own_unit]
impl PlayPlan {
    /// Заряд, зажжённый взрывом, виден следующим взрывам того же тика.
    fn index_tnt(&self, id: i32, pos: [f64; 3]) {
        if let Some(cells) = self.sim().tnt_cells.lock().unwrap().as_mut() {
            cells.add(id, pos);
        }
    }
}

/// Препятствия вокруг взрыва. Когда рядом сотни сущностей, лучи к каждой
/// дороги: таблица сумм сразу говорит, что между ними и центром пусто, а
/// лучам — какие клетки не смотреть.
struct Shade<'a> {
    plan: &'a PlayPlan,
    world: ViewSeed<'a>,
    center: [f64; 3],
    low: [i32; 3],
    side: i32,
    /// Состояния клеток; у клетки без формы — воздух.
    states: Vec<u32>,
    /// Сколько клеток с формой в углу `[0; x) × [0; y) × [0; z)`.
    sums: Vec<u32>,
}

/// С какого числа целей таблица окупается.
const SHADE_FROM: usize = 6;

/// С какого числа целей их считают несколько ядер.
const SHADE_PARALLEL: usize = 32;

impl<'a> Shade<'a> {
    fn new(plan: &'a PlayPlan, world: ViewSeed<'a>, center: [f64; 3], power: f32) -> Self {
        // Дальняя точка рамки цели — на её рост дальше радиуса.
        let reach = (f64::from(power) * 2.0).ceil().min(64.0) as i32 + 2;
        let low = center.map(|v| v.floor() as i32 - reach);
        let side = reach * 2 + 1;
        let row = side as usize + 1;
        let mut sums = vec![0u32; row * row * row];
        let mut states = vec![AIR; (row - 1).pow(3)];
        let bottom = world.min_y;
        let top = bottom + world.template.height() as i32;
        for x in 0..side {
            for z in 0..side {
                let (cx, cz) = (low[0] + x, low[2] + z);
                // Столбец ищется один раз на всю высоту.
                let column = world.columns.get(&(cx >> 4, cz >> 4)).map(|c| &c.0);
                let mut line = 0;
                for y in 0..side {
                    let cy = low[1] + y;
                    let state = match column {
                        Some(c) if (bottom..top).contains(&cy) => c.block(
                            (cx & 15) as usize,
                            (cy - bottom) as usize,
                            (cz & 15) as usize,
                        ),
                        _ => world.view().block([cx, cy, cz]).unwrap_or(AIR),
                    };
                    let [x, y, z] = [x, y, z].map(|v| v as usize);
                    if state != AIR && !plan.shape_at(Some(state), low).is_empty() {
                        states[(x * (row - 1) + z) * (row - 1) + y] = state;
                        line += 1;
                    }
                    let i = |x: usize, y: usize, z: usize| (x * row + z) * row + y;
                    sums[i(x + 1, y + 1, z + 1)] =
                        line + sums[i(x, y + 1, z + 1)] + sums[i(x + 1, y + 1, z)]
                            - sums[i(x, y + 1, z)];
                }
            }
        }
        Self {
            plan,
            world,
            center,
            low,
            side,
            states,
            sums,
        }
    }

    /// Форма клетки: из таблицы, а за её краем — из мира.
    fn shape(&self, cell: [i32; 3]) -> &'a [[f64; 6]] {
        let at: [i32; 3] = std::array::from_fn(|i| cell[i] - self.low[i]);
        if at.iter().any(|v| !(0..self.side).contains(v)) {
            return self.plan.shape_at(self.world.view().block(cell), cell);
        }
        match self.states[((at[0] * self.side + at[2]) * self.side + at[1]) as usize] {
            AIR => &[],
            state => self.plan.shape_at(Some(state), cell),
        }
    }

    /// Пусто ли в клетках от `a` до `b`; `None` — вышли за таблицу.
    fn empty(&self, a: [i32; 3], b: [i32; 3]) -> Option<bool> {
        let a: [i32; 3] = std::array::from_fn(|i| a[i] - self.low[i]);
        let b: [i32; 3] = std::array::from_fn(|i| b[i] - self.low[i] + 1);
        if a.iter().any(|&v| v < 0) || b.iter().any(|&v| v > self.side) {
            return None;
        }
        let row = self.side as usize + 1;
        let s = |x: i32, y: i32, z: i32| {
            i64::from(self.sums[(x as usize * row + z as usize) * row + y as usize])
        };
        let count =
            s(b[0], b[1], b[2]) - s(a[0], b[1], b[2]) - s(b[0], a[1], b[2]) - s(b[0], b[1], a[2])
                + s(a[0], a[1], b[2])
                + s(a[0], b[1], a[2])
                + s(b[0], a[1], a[2])
                - s(a[0], a[1], a[2]);
        Some(count == 0)
    }

    fn exposure(&self, feet: [f64; 3], size: (f64, f64)) -> f64 {
        let half = size.0 / 2.0;
        let low = [feet[0] - half, feet[1], feet[2] - half];
        let high = [feet[0] + half, feet[1] + size.1, feet[2] + half];
        let a = std::array::from_fn(|i| low[i].min(self.center[i]).floor() as i32);
        let b = std::array::from_fn(|i| high[i].max(self.center[i]).floor() as i32);
        if self.empty(a, b) == Some(true) {
            return 1.0;
        }
        seen_part(feet, size, |p| {
            mobs::clear_way(p, self.center, |cell| self.shape(cell))
        })
    }
}

#[own_unit]
impl PlayPlan {
    /// [`Self::blast_hit`] для множества целей одного вида.
    pub(super) fn blast_hits(
        &self,
        center: [f64; 3],
        power: f32,
        feet: &[[f64; 3]],
        size: (f64, f64),
        aim: f64,
    ) -> Vec<Option<(f32, [f64; 3])>> {
        if feet.len() < SHADE_FROM {
            let hit = |&p: &[f64; 3]| self.blast_hit(center, power, p, size, aim);
            return feet.iter().map(hit).collect();
        }
        self.with_world(|w| {
            let shade = Shade::new(self, w.seed(), center, power);
            let hit = |&p: &[f64; 3]| {
                Self::blast_hit_by(center, power, p, aim, || shade.exposure(p, size))
            };
            if feet.len() < SHADE_PARALLEL {
                return feet.iter().map(hit).collect();
            }
            use rayon::prelude::*;
            feet.par_iter().with_min_len(16).map(hit).collect()
        })
    }

    /// `ServerExplosion.hurtEntities` для одной сущности: урон и толчок от
    /// центра к `aim` (глаза, у динамита — ноги). `None` — вне радиуса.
    pub(super) fn blast_hit(
        &self,
        center: [f64; 3],
        power: f32,
        feet: [f64; 3],
        size: (f64, f64),
        aim: f64,
    ) -> Option<(f32, [f64; 3])> {
        Self::blast_hit_by(center, power, feet, aim, || {
            self.explosion_exposure(center, feet, size)
        })
    }

    /// [`Self::blast_hit`] с готовым ответом, какая доля цели видна.
    fn blast_hit_by(
        center: [f64; 3],
        power: f32,
        feet: [f64; 3],
        aim: f64,
        exposure: impl FnOnce() -> f64,
    ) -> Option<(f32, [f64; 3])> {
        let reach = f64::from(power * 2.0);
        let far = |p: [f64; 3]| {
            let d: [f64; 3] = std::array::from_fn(|i| p[i] - center[i]);
            (d, d.iter().map(|v| v * v).sum::<f64>().sqrt())
        };
        let dist = far(feet).1;
        if power < 1.0e-5 || dist > reach {
            return None;
        }
        let exposure = exposure();
        let damage = crate::tnt::damage(dist, exposure, power);
        let (way, len) = far([feet[0], feet[1] + aim, feet[2]]);
        let k = (1.0 - dist / reach) * exposure / len.max(1.0e-9);
        Some((damage, way.map(|v| v * k)))
    }

    /// Взрыв и неживое: предметы гибнут и летят, динамит, падающие блоки и
    /// стрелы только летят.
    fn blast_objects(&self, center: [f64; 3], power: f32, kind: &str) {
        let add = |vel: &mut [f64; 3], push: [f64; 3]| {
            for i in 0..3 {
                vel[i] += push[i];
            }
        };
        let near = |p: [f64; 3]| {
            let reach = f64::from(power) * 2.0 + 1.0;
            (0..3).all(|i| (p[i] - center[i]).abs() <= reach)
        };
        let sim = self.sim();
        let mut gone = Vec::new();
        let mut spill = Vec::new();
        let mut items = sim.dropped.lock().unwrap();
        let mut close: Vec<_> = items.iter_mut().filter(|(_, d)| near(d.pos)).collect();
        let feet: Vec<_> = close.iter().map(|(_, d)| d.pos).collect();
        // `getEyeHeight` предмета — 0.85 его роста.
        let hits = self.blast_hits(center, power, &feet, (0.25, 0.25), 0.2125);
        for ((id, d), hit) in close.iter_mut().zip(hits) {
            let id = **id;
            let Some((damage, push)) = hit else { continue };
            if !self.item_resists(d.stack, kind) && d.hurt(damage) {
                gone.push(id);
                spill.extend(bundles::contents(&d.stack).into_iter().map(|s| (d.pos, s)));
                continue;
            }
            add(&mut d.vel, push);
            d.on_ground = false;
        }
        drop(close);
        drop(items);
        if !gone.is_empty() {
            let mut dropped = sim.dropped.lock().unwrap();
            for id in &gone {
                dropped.remove(id);
            }
            drop(dropped);
            self.rebuild_drop_index();
            self.hub.remove_tracked(&gone);
        }
        for (pos, stack) in spill {
            self.drop_item(pos, [0.0, 0.05, 0.0], stack, Duration::from_millis(10));
        }
        {
            let mut tnt = sim.tnt.lock().unwrap();
            // Указатель ведёт только взрывы своего тика; без него — перебор.
            let close: Vec<(i32, [f64; 3])> = match sim.tnt_cells.lock().unwrap().as_ref() {
                Some(cells) => cells
                    .around(center, f64::from(power) * 2.0)
                    .into_iter()
                    .filter_map(|id| Some((id, tnt.get(&id)?.pos)))
                    .filter(|(_, pos)| near(*pos))
                    .collect(),
                None => tnt
                    .iter()
                    .filter(|(_, t)| near(t.pos))
                    .map(|(&id, t)| (id, t.pos))
                    .collect(),
            };
            let feet: Vec<_> = close.iter().map(|c| c.1).collect();
            let hits = self.blast_hits(center, power, &feet, (0.98, 0.98), 0.0);
            for ((id, _), hit) in close.iter().zip(hits) {
                if let Some((_, push)) = hit
                    && let Some(t) = tnt.get_mut(id)
                {
                    add(&mut t.vel, push);
                }
            }
        }
        for f in sim
            .falling_blocks
            .lock()
            .unwrap()
            .values_mut()
            .filter(|f| near(f.pos))
        {
            if let Some((_, push)) = self.blast_hit(center, power, f.pos, (0.98, 0.98), 0.833) {
                add(&mut f.vel, push);
            }
        }
        for a in sim
            .arrows
            .lock()
            .unwrap()
            .values_mut()
            .filter(|a| near(a.pos) && !a.held)
        {
            if let Some((_, push)) = self.blast_hit(center, power, a.pos, (0.5, 0.5), 0.13) {
                add(&mut a.vel, push);
            }
        }
    }
}

#[cfg(test)]
mod blast_drop_tests {
    use super::{Cells, blast_drop_chance, tnt_limit};

    #[test]
    fn cells_return_everyone_within_reach() {
        let spots: Vec<[f64; 3]> = (0..4000)
            .map(|i| [i % 23, i / 7 % 29 - 14, i / 3 % 31 - 15].map(|v| f64::from(v) * 1.3))
            .collect();
        let mut cells = Cells::default();
        for (id, pos) in spots.iter().enumerate() {
            cells.add(id as i32, *pos);
        }
        for center in [[0.0, 0.0, 0.0], [-7.9, 3.0, 8.0], [15.5, -16.0, -0.1]] {
            let near = |p: &[f64; 3]| {
                let d: f64 = (0..3).map(|i| (p[i] - center[i]).powi(2)).sum();
                d <= 64.0
            };
            let mut found = cells.around(center, 8.0);
            found.retain(|&id| near(&spots[id as usize]));
            let all: Vec<i32> = (0..4000).filter(|&i| near(&spots[i as usize])).collect();
            assert_eq!(found, all);
        }
    }

    #[test]
    fn tnt_limit_reads_only_the_default_world_section() {
        let yml = "settings:\n  max-tnt-per-tick: 5\nworld-settings:\n  default:\n    # x: 1\n    max-tnt-per-tick: 250\n";
        assert_eq!(tnt_limit(yml), 250);
        assert_eq!(tnt_limit(&yml.replace("250", "0")), usize::MAX);
        assert_eq!(tnt_limit("settings:\n  max-tnt-per-tick: 5\n"), 100);
        assert_eq!(tnt_limit(""), 100);
    }

    #[test]
    fn decay_uses_inverse_power_and_off_keeps_the_loot() {
        assert!((blast_drop_chance(true, 4.0) - 0.25).abs() < 1e-6);
        assert!((blast_drop_chance(true, 5.0) - 0.2).abs() < 1e-6);
        assert_eq!(blast_drop_chance(false, 4.0), 1.0);
        assert_eq!(blast_drop_chance(true, 0.0), 1.0);
    }
}
