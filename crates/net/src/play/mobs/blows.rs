//! Что моб делает с целью сверх урона (`doHurtTarget` видов): отбрасывание,
//! бросок хоглина, подбрасывание голема, эффекты и поджог.

use super::combat::ray_aabb;
use super::*;
use crate::play::session::MELEE;

/// Последствия удара, прошедшего по цели.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Aftermath {
    id: i32,
    /// `LivingEntity.getKnockback`: `(attack_knockback + чары) / 2`.
    knock: f64,
    /// `causeExtraKnockback`: синус и минус косинус поворота бьющего.
    side: [f64; 2],
    /// Пчела бьёт один раз: жало остаётся в цели.
    stings: bool,
    /// `IronGolem.doHurtTarget`: цель подлетает на 0.4.
    lift: bool,
    /// `HoglinBase.throwTarget`: сила `attack_knockback` взрослого хоглина.
    throw: f64,
    effect: Option<(&'static str, i32)>,
    /// Поджог в тиках.
    ignite: u32,
    sound: Option<&'static str>,
}

/// Сколько тиков яда даёт укус: `[обычная, сложная]` в секундах.
fn poison(difficulty: u8, [normal, hard]: [i32; 2]) -> Option<(&'static str, i32)> {
    let seconds = match difficulty {
        2 => normal,
        3 => hard,
        _ => return None,
    };
    Some(("minecraft:poison", seconds * 20))
}

/// Эффект удара вида; `regional` — `(int)getEffectiveDifficulty()`.
fn strike_effect(
    species: Species,
    difficulty: u8,
    regional: i32,
    empty_hand: bool,
) -> Option<(&'static str, i32)> {
    match species {
        Species::WitherSkeleton => Some(("minecraft:wither", 200)),
        Species::Husk if empty_hand && regional > 0 => Some(("minecraft:hunger", 140 * regional)),
        Species::Frostbite => Some(("minecraft:freezing", 60)),
        Species::CaveSpider => poison(difficulty, [7, 15]),
        Species::Bee => poison(difficulty, [10, 18]),
        _ => None,
    }
}

#[own_unit]
impl Aftermath {
    /// Скорость цели после удара. `away` — от бьющего к цели, `rolls` —
    /// `nextInt(21)` и два `nextFloat()` броска хоглина.
    fn fling(
        &self,
        mut vel: [f64; 3],
        on_ground: bool,
        resistance: f64,
        away: [f64; 2],
        rolls: (i32, f32, f32),
    ) -> [f64; 3] {
        let power = self.knock * (1.0 - resistance);
        if power > 0.0 {
            vel[0] = vel[0] / 2.0 - self.side[0] * power;
            vel[2] = vel[2] / 2.0 - self.side[1] * power;
            if on_ground {
                vel[1] = (vel[1] / 2.0 + power).min(0.4);
            }
        }
        if self.lift {
            vel[1] += f64::from(0.4f32) * (1.0 - resistance).max(0.0);
        }
        let throw = self.throw - resistance;
        if throw > 0.0 {
            let len = away[0].hypot(away[1]);
            let [x, z] = if len < 1.0e-5 {
                [0.0; 2]
            } else {
                away.map(|d| d / len * throw * f64::from(rolls.1 * 0.5 + 0.2))
            };
            // Угол броска ваниль берёт в радианах: `yRot(nextInt(21) − 10)`.
            let (sin, cos) = f64::from(rolls.0 - 10).sin_cos();
            vel[0] += x * cos + z * sin;
            vel[1] += throw * f64::from(rolls.2) * 0.5;
            vel[2] += z * cos - x * sin;
        }
        vel
    }

    fn moves(&self) -> bool {
        self.knock > 0.0 || self.lift || self.throw > 0.0
    }
}

fn rolls() -> (i32, f32, f32) {
    (
        (rand::random::<u32>() % 21) as i32,
        rand::random(),
        rand::random(),
    )
}

#[own_unit]
impl PlayPlan {
    /// Последствия удара моба `attacker`; `None` — бьёт не моб или его нет.
    pub(super) fn aftermath(&self, species: Species, attacker: u128) -> Option<Aftermath> {
        let difficulty = self.difficulty().id();
        let regional = mb::phantom_effective_difficulty(difficulty, self.game_time());
        let mobs = self.sim().mobs.lock().unwrap();
        let (&id, e) = mobs.iter().find(|(_, e)| e.mob.uuid == attacker)?;
        let m = &e.mob;
        let base = m.attr_base("minecraft:attack_knockback").unwrap_or(0.0);
        let power = m.attr("minecraft:attack_knockback", base);
        let yaw = f64::from(m.yaw).to_radians();
        let mut after = Aftermath {
            id,
            side: [yaw.sin(), -yaw.cos()],
            effect: strike_effect(
                species,
                difficulty,
                regional as i32,
                m.equipment[0].is_none(),
            ),
            ..Aftermath::default()
        };
        match species {
            // Свой `doHurtTarget` без `causeExtraKnockback`.
            Species::IronGolem => after.lift = true,
            Species::Hoglin | Species::Zoglin => {
                after.throw = if m.is_baby() { 0.0 } else { power };
            }
            Species::Bee => {
                after.stings = true;
                after.sound = Some("minecraft:entity.bee.sting");
            }
            // `dealDamage` слизня: только урон.
            _ if species.is_cube() => after.sound = Some("minecraft:entity.slime.attack"),
            _ => {
                let level = m.equipment[0].filter(|s| s.extra != 0).map_or(0, |s| {
                    chunkwake_protocol::components::stack_level(s.extra, "minecraft:knockback")
                });
                after.knock = (power + f64::from(level)) / 2.0;
                after.sound = match species {
                    Species::Axolotl => Some("minecraft:entity.axolotl.attack"),
                    Species::Dolphin => Some("minecraft:entity.dolphin.attack"),
                    Species::Panda => Some("minecraft:entity.panda.bite"),
                    Species::Rabbit if m.killer_rabbit() => Some("minecraft:entity.rabbit.attack"),
                    _ => None,
                };
            }
        }
        // `Zombie.doHurtTarget`: горящий зомби с пустыми руками поджигает.
        if species.is_zombie_like()
            && m.equipment[0].is_none()
            && e.environment.burning > 0
            && rand::random::<f32>() < regional * 0.3
        {
            after.ignite = 2 * regional as u32 * 20;
        }
        Some(after)
    }

    /// Скорость, с которой удар отправит игрока: `dealDefaultKnockback`
    /// и последствия вида.
    pub(super) fn player_fling(
        &self,
        target: Uuid,
        after: Option<&Aftermath>,
        from: [f64; 3],
        pos: [f64; 3],
        on_ground: bool,
    ) -> Option<[f64; 3]> {
        let resistance = self.player_attribute(target, "minecraft:knockback_resistance");
        let away = [pos[0] - from[0], pos[2] - from[2]];
        let len = away[0].hypot(away[1]);
        let mut vel = [0.0; 3];
        if len > 1e-4 {
            let power = mb::KNOCKBACK * (1.0 - resistance);
            vel = [
                away[0] / len * power,
                if on_ground { power.min(0.4) } else { 0.0 },
                away[1] / len * power,
            ];
        }
        match after {
            Some(a) if a.moves() => Some(a.fling(vel, on_ground, resistance, away, rolls())),
            _ => (len > 1e-4).then_some(vel),
        }
    }

    /// Удар прошёл по мобу `victim` или жителю: толчок, эффект и поджог.
    pub(super) fn finish_blow(&self, after: &Aftermath, victim: i32, from: [f64; 3]) {
        let mut found = false;
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&victim) {
            found = true;
            let m = &mut e.mob;
            if after.moves() {
                let resistance = m.knockback_resistance();
                let away = [m.pos[0] - from[0], m.pos[2] - from[2]];
                let before = m.vel;
                m.vel = after.fling(before, m.on_ground, resistance, away, rolls());
                m.needs_sync = true;
                // Прибавку заберёт `EntityKnockbackEvent` после замка мобов.
                let held = m.knock.unwrap_or_default();
                m.knock = Some(std::array::from_fn(|i| held[i] + m.vel[i] - before[i]));
            }
            if after.ignite > 0 {
                let burning = &mut e.environment.burning;
                *burning = (*burning).max(after.ignite);
            }
        }
        if !found {
            if after.moves()
                && let Some(v) = self.sim().villagers.lock().unwrap().get_mut(&victim)
            {
                let away = [v.pos[0] - from[0], v.pos[2] - from[2]];
                v.body.vel = after.fling(v.body.vel, v.body.on_ground, 0.0, away, rolls());
            }
            if after.ignite > 0 {
                self.ignite_villager(victim, after.ignite);
            }
        }
        if let Some((name, ticks)) = after.effect
            && let Some(&effect) = self.survival.effects.get(name)
        {
            self.mob_potion_effect(
                victim,
                survival::Effect::plain(effect, 0, ticks),
                survival::instant_effect(name, 0),
                1.0,
                None,
                None,
            );
        }
        self.settle_blow(after, from);
    }

    /// То же для игрока; решает сессия, если удар прошёл (`Control::AfterShot`).
    pub(super) fn finish_player_blow(&self, after: &Aftermath, target: Uuid, from: [f64; 3]) {
        let then = |c| self.push_control(target, Control::AfterShot(MELEE, Box::new(c)));
        if let Some((name, ticks)) = after.effect
            && let Some(&effect) = self.survival.effects.get(name)
        {
            then(Control::Effect {
                effect: survival::Effect::plain(effect, 0, ticks),
                force: false,
                command: false,
            });
        }
        if after.ignite > 0 {
            then(Control::Ignite(after.ignite));
        }
        self.settle_blow(after, from);
    }

    /// `KineticWeapon.damageEntities` в руке моба: цели вдоль взгляда, чья
    /// скорость навстречу копью прошла порог.
    pub(super) fn mob_stab(&self, id: i32, used: i32) {
        let now = self.game_time() as u32;
        let (species, uuid, feet, eye, yaw, dir, item, mount, base, speed) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&id).filter(|e| e.mob.alive()) else {
                return;
            };
            let mount = e.vehicle;
            let m = &mut e.mob;
            let Some(stack) = m.equipment[0] else { return };
            let from = m.stab_from.replace(m.pos).unwrap_or(m.pos);
            let dir = crate::arrows::aim(f64::from(m.yaw), f64::from(m.pitch), 0.0);
            let speed: f64 = (0..3).map(|i| dir[i] * (m.pos[i] - from[i]) * 20.0).sum();
            let base = m.attr_base("minecraft:attack_damage").unwrap_or(0.0);
            (
                m.species,
                m.uuid,
                m.pos,
                m.eye(),
                m.yaw,
                dir,
                stack.item,
                mount,
                base,
                speed,
            )
        };
        let Some((weapon, range)) = self
            .survival
            .items
            .get(item as usize)
            .and_then(|i| Some((i.kinetic?, i.attack_range.unwrap_or_default())))
        else {
            return;
        };
        let ticks = used - weapon.delay_ticks;
        if ticks < 0 {
            return;
        }
        let margin = f64::from(range.hitbox_margin);
        let min = (f64::from(range.effective_min(false, true)) - margin).max(0.0);
        let max = f64::from(range.effective_max(false, true)) + margin;
        let blocked = self.ray_blocked(eye, dir, max).unwrap_or(f64::INFINITY);
        let reached = |pos, size| {
            ray_aabb(eye, dir, pos, size, margin)
                .is_some_and(|t| t >= min && t <= max && t <= blocked)
        };
        let along = |vel: [f64; 3]| (0..3).map(|i| dir[i] * vel[i] * 20.0).sum::<f64>();
        // `getKnownSpeed` цели: пройденное за тик; трение уже срезало скорость.
        let walked = |vel: [f64; 3], ground: bool| {
            let k = if ground { 1.0 / 0.546 } else { 1.0 };
            [vel[0] * k, 0.0, vel[2] * k]
        };
        let dim = self.active_dim();
        let mut met: Vec<(Uuid, f64)> = Vec::new();
        for p in self.hub.players.lock().unwrap().values() {
            if p.dimension == dim && p.collects && reached(p.pos, (0.6, 1.8)) {
                met.push((p.entry.uuid, along(p.known_motion)));
            }
        }
        for v in self.sim().villagers.lock().unwrap().values() {
            if v.alive() && reached(v.pos, (0.6, 1.95)) {
                met.push((v.uuid, along(walked(v.body.vel, v.body.on_ground))));
            }
        }
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&other, e) in mobs.iter() {
                let kin = other == id || Some(other) == mount || e.vehicle == Some(id);
                if !kin && e.mob.alive() && reached(e.mob.pos, e.mob.size()) {
                    let vel = walked(e.mob.vel, e.mob.on_ground);
                    met.push((Uuid::from_u128(e.mob.uuid), along(vel)));
                }
            }
            // `wasRecentlyStabbed`/`rememberStabbedEntity` — до проверки условий.
            let Some(e) = mobs.get_mut(&id) else { return };
            let cooldown = weapon.contact_cooldown_ticks.max(0) as u32;
            let seen = &mut e.mob.stabbed;
            seen.retain(|(_, at)| now.wrapping_sub(*at) < cooldown);
            met.retain(|(who, _)| {
                let who = who.as_u128();
                let fresh = seen.iter().all(|(u, _)| *u != who);
                if fresh {
                    seen.push((who, now));
                }
                fresh
            });
        }
        let mut affected = false;
        for (target, away) in met {
            let relative = (speed - away).max(0.0);
            // `actionFactor` моба — 0.2.
            let meets = |c: Option<chunkwake_data::world::KineticCondition>| {
                c.is_some_and(|c| c.test(ticks, speed, relative, f64::from(0.2f32)))
            };
            let (off, push) = (meets(weapon.dismount), meets(weapon.knockback));
            if meets(weapon.damage) {
                let dealt = base + (relative * f64::from(weapon.damage_multiplier)).floor();
                let after = push.then(|| {
                    let turn = f64::from(yaw).to_radians();
                    Aftermath {
                        id,
                        knock: f64::from(0.4f32),
                        side: [turn.sin(), -turn.cos()],
                        ..Aftermath::default()
                    }
                });
                let me = Uuid::from_u128(uuid);
                self.mob_strike_with(species, me, target, feet, dealt as f32, after);
                affected = true;
            }
            if off && let Some(rider) = self.command_target(target) {
                affected |= self.stop_riding(&rider);
            }
        }
        if affected {
            self.hub
                .send_about(id, inv::entity_event(self.ids.entity_event, id, 2));
        }
    }

    /// `playAttackSound` и отдача: `causeExtraKnockback` гасит ход бьющего.
    fn settle_blow(&self, after: &Aftermath, from: [f64; 3]) {
        if after.stings
            && let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&after.id)
        {
            e.mob.lose_sting();
        }
        if after.knock > 0.0
            && let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&after.id)
        {
            e.mob.vel[0] *= 0.6;
            e.mob.vel[2] *= 0.6;
        }
        if let Some(sound) = after.sound {
            let source = if sound.contains("slime") || sound.contains("rabbit") {
                crate::sounds::HOSTILE
            } else {
                crate::sounds::NEUTRAL
            };
            let pitch = (rand::random::<f32>() - rand::random::<f32>()) * 0.2 + 1.0;
            self.play_sound(None, sound, source, from, 1.0, pitch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strike_effects_follow_do_hurt_target() {
        let of = |s, d, r, hand| strike_effect(s, d, r, hand);
        assert_eq!(
            of(Species::Husk, 3, 2, true),
            Some(("minecraft:hunger", 280))
        );
        assert_eq!(of(Species::Husk, 3, 2, false), None);
        assert_eq!(of(Species::Husk, 1, 0, true), None);
        assert_eq!(of(Species::CaveSpider, 1, 0, true), None);
        assert_eq!(
            of(Species::CaveSpider, 3, 2, true),
            Some(("minecraft:poison", 300))
        );
        assert_eq!(
            of(Species::Bee, 2, 1, true),
            Some(("minecraft:poison", 200))
        );
        assert_eq!(of(Species::MagmaCube, 3, 2, true), None);
    }

    #[test]
    fn flings_match_vanilla_formulas() {
        // Разоритель смотрит на +Z: `knockback(0.75, sin 0, −cos 0)`.
        let ravager = Aftermath {
            knock: 0.75,
            side: [0.0, -1.0],
            ..Aftermath::default()
        };
        let v = ravager.fling([0.0, 0.4, 0.4], true, 0.0, [0.0, 1.0], (10, 0.0, 0.0));
        assert!(
            (v[2] - 0.95).abs() < 1e-9 && (v[1] - 0.4).abs() < 1e-9,
            "{v:?}"
        );
        // Голем поднимает сверх обычного толчка.
        let golem = Aftermath {
            lift: true,
            ..Aftermath::default()
        };
        let v = golem.fling([0.4, 0.4, 0.0], true, 0.0, [1.0, 0.0], (10, 0.0, 0.0));
        assert!((v[1] - 0.8).abs() < 1e-6, "{v:?}");
        // Хоглин: 0.2..0.7 вбок и до 0.5 вверх, стойкость вычитается.
        let hoglin = Aftermath {
            throw: 1.0,
            ..Aftermath::default()
        };
        let v = hoglin.fling([0.0; 3], true, 0.0, [2.0, 0.0], (10, 1.0, 1.0));
        assert!(
            (v[0] - 0.7).abs() < 1e-6 && (v[1] - 0.5).abs() < 1e-9,
            "{v:?}"
        );
        let v = hoglin.fling([0.0; 3], true, 1.0, [2.0, 0.0], (10, 1.0, 1.0));
        assert_eq!(v, [0.0; 3]);
    }
}
