//! Удар моба по игроку и касания.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Контакт архетипа серного куба (`contact_damage`).
    /// `attribute` — урон от куба, а не от среды: цель запоминает обидчика.
    pub(super) fn sulfur_contact_damage(
        &self,
        cube: u128,
        from: [f64; 3],
        target: u128,
        damage_type: &str,
        amount: f32,
        attribute: bool,
    ) {
        // `FloatProvider.sample`, без шкалы сложности: это не `attack_damage`.
        let mut damage = amount;
        if damage <= 0.0 {
            return;
        }
        let cause = Cause::from_damage_type(damage_type);
        let target_uuid = Uuid::from_u128(target);
        let player = self.hub.players.lock().unwrap().contains_key(&target_uuid);
        // Игроку источник — всегда куб; остальным — только если архетип просит.
        let attacker = (attribute || player).then_some(cube);
        let now = self.game_time.load(Ordering::Relaxed);
        {
            let mut hits = self.mob_hits.lock().unwrap();
            match hits.get(&target_uuid).copied() {
                Some((at, last)) if now.wrapping_sub(at) < 10 => {
                    if damage <= last {
                        return;
                    }
                    hits.insert(target_uuid, (at, damage));
                    damage -= last;
                }
                _ => {
                    hits.insert(target_uuid, (now, damage));
                }
            }
            if hits.len() > 256 {
                hits.retain(|_, (at, _)| now.wrapping_sub(*at) < 10);
            }
        }
        if player {
            if !self.client_loaded(target_uuid) {
                return;
            }
            if self.push_control(
                target_uuid,
                Control::Hurt(
                    damage,
                    cause,
                    Some(from),
                    0.0,
                    0,
                    survival::Blame::owner(attacker),
                ),
            ) && let Some(l) = self.live.lock().unwrap().get_mut(&target_uuid)
                && let Some(who) = attacker
            {
                l.last_hurt_by = Some(who);
                l.last_hurt_by_at = now;
            }
            return;
        }
        let mob_hit = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let mut found = None;
            for (&id, e) in mobs.iter_mut() {
                if e.mob.uuid == target && e.mob.alive() {
                    if let Some(dead) = crate::mobs::hurt(
                        &mut e.mob,
                        damage,
                        crate::mobs::Source::at(from, attacker).kind(cause.damage_type()),
                        0.4,
                    ) {
                        found = Some((id, e.mob.pos, dead, e.mob.synced_health()));
                    }
                    break;
                }
            }
            found
        };
        if let Some((id, pos, dead, health)) = mob_hit {
            self.hub
                .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
            self.hub.send_about(
                id,
                play::mob_data(self.ids.set_entity_data, id, health, None, None, None),
            );
            self.emit_vibration(
                pos,
                if dead {
                    "minecraft:entity_die"
                } else {
                    "minecraft:entity_damage"
                },
            );
            return;
        }
        let villager = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter()
            .find(|(_, v)| v.uuid == target_uuid && v.health > 0.0)
            .map(|(&id, _)| id);
        if let Some(id) = villager {
            self.hurt_villager(id, damage, attacker.map(Uuid::from_u128));
        }
    }

    /// `ChargeAttack.dealDamageToTarget` + `dealKnockBack`:
    /// `hurtServer(mobAttack, attack_damage)` и `causeExtraKnockback` с
    /// направлением по yaw атакующего и `power` из `dealKnockBack`.
    pub(super) fn nautilus_charge_hit(&self, hit: NautilusHit) {
        let NautilusHit {
            attacker,
            victim,
            species,
            from,
            yaw,
            attack,
            power,
        } = hit;
        let attacker_uuid = Uuid::from_u128(attacker);
        let victim_uuid = Uuid::from_u128(victim);
        let mut damage = survival::mob_damage_for(self.difficulty(), attack);
        if damage > 0.0 {
            let now = self.game_time.load(Ordering::Relaxed);
            let mut hits = self.mob_hits.lock().unwrap();
            match hits.get(&victim_uuid).copied() {
                Some((at, last)) if now.wrapping_sub(at) < 10 => {
                    if damage <= last {
                        damage = 0.0;
                    } else {
                        hits.insert(victim_uuid, (at, damage));
                        damage -= last;
                    }
                }
                _ => {
                    hits.insert(victim_uuid, (now, damage));
                }
            }
            if hits.len() > 256 {
                hits.retain(|_, (at, _)| now.wrapping_sub(*at) < 10);
            }
        }
        let yaw_rad = f64::from(yaw * 0.017453292f32);
        let xd = f64::from(chunkwake_worldgen::carver::sin(yaw_rad));
        let zd = -f64::from(chunkwake_worldgen::carver::cos(yaw_rad));
        let player = {
            let players = self.hub.players.lock().unwrap();
            players
                .get(&victim_uuid)
                .map(|p| (p.entity_id, p.pos, p.on_ground))
        };
        if let Some((entity, _pos, on_ground)) = player {
            if !self.client_loaded(victim_uuid) {
                return;
            }
            if damage > 0.0
                && self.push_control(
                    victim_uuid,
                    Control::Hurt(
                        damage,
                        Cause::Mob(species.name()),
                        Some(from),
                        0.0,
                        0,
                        survival::Blame::by(attacker),
                    ),
                )
                && let Some(l) = self.live.lock().unwrap().get_mut(&victim_uuid)
            {
                l.last_hurt_by = Some(attacker);
                l.last_hurt_by_at = self.game_time.load(Ordering::Relaxed);
            }
            if power > 0.0 {
                let len = (xd * xd + zd * zd).sqrt();
                if len > 1e-4 {
                    let p = f64::from(power);
                    let vel = [
                        -xd / len * p,
                        if on_ground { p.min(0.4) } else { 0.0 },
                        -zd / len * p,
                    ];
                    self.hub.send(
                        None,
                        play::set_entity_motion(self.ids.set_entity_motion, entity, vel),
                    );
                }
            }
            return;
        }
        let mut mob_hit = None;
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter_mut() {
                if e.mob.uuid != victim {
                    continue;
                }
                if damage > 0.0
                    && e.mob.alive()
                    && let Some(dead) = crate::mobs::hurt(
                        &mut e.mob,
                        damage,
                        crate::mobs::Source::at(from, Some(attacker)).kind("minecraft:mob_attack"),
                        0.0,
                    )
                {
                    mob_hit = Some((id, e.mob.pos, dead, e.mob.synced_health()));
                }
                if power > 0.0 {
                    mb::knockback(&mut e.mob, f64::from(power), xd, zd);
                }
                break;
            }
        }
        if let Some((id, pos, dead, health)) = mob_hit {
            self.hub
                .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
            self.hub.send_about(
                id,
                play::mob_data(self.ids.set_entity_data, id, health, None, None, None),
            );
            self.emit_vibration(
                pos,
                if dead {
                    "minecraft:entity_die"
                } else {
                    "minecraft:entity_damage"
                },
            );
            return;
        }
        let villager = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter()
            .find(|(_, v)| v.uuid == victim_uuid && v.health > 0.0)
            .map(|(&id, _)| id);
        if let Some(id) = villager
            && damage > 0.0
        {
            self.hurt_villager_by_mob(id, damage, attacker_uuid, species, from);
        }
    }

    pub(in crate::play) fn mob_strike(
        &self,
        species: Species,
        attacker: Uuid,
        target: Uuid,
        from: [f64; 3],
        attack: f32,
    ) {
        // `Creeper.doHurtTarget`: удар засчитан, урона нет — он взрывается.
        if species == Species::Creeper {
            return;
        }
        // `Warden.doHurtTarget`: событие 4, звук `attack_impact` (10/тон)
        // и `SonicBoom.setCooldown(40)` до проверки неуязвимости цели.
        if species == Species::Warden {
            let id = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                mobs.iter_mut()
                    .find(|(_, e)| e.mob.uuid == attacker.as_u128())
                    .map(|(&id, e)| {
                        e.mob.sonic_cooldown = 40;
                        id
                    })
            };
            if let Some(id) = id {
                self.hub
                    .send_about(id, inv::entity_event(self.ids.entity_event, id, 4));
            }
            self.play_sound(
                None,
                "minecraft:entity.warden.attack_impact",
                crate::sounds::HOSTILE,
                from,
                10.0,
                mob_pitch("minecraft:entity.warden.attack_impact", false),
            );
        }
        let difficulty = self.difficulty().id();
        // `Mob.doHurtTarget`: чары оружия (`EnchantmentHelper.modifyDamage`).
        let attack = attack + self.mob_weapon_bonus(attacker.as_u128(), target.as_u128());
        // `Player.hurtServer`: сложность меняет урон только игроку.
        let is_player = self.hub.players.lock().unwrap().contains_key(&target);
        let mut damage = if is_player {
            survival::mob_damage_for(self.difficulty(), attack)
        } else {
            attack
        };
        if damage <= 0.0 {
            return;
        }
        // У моба неуязвимость своя (`mobs::hurt`).
        let is_mob = !is_player && {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.values().any(|e| e.mob.uuid == target.as_u128())
        };
        // `LivingEntity.hurtServer`: 10 тиков после удара (`invulnerableTime`
        // > 10) проходит только превышение над прошлым ударом. Слизень бьёт
        // касанием каждый тик — без этого он наносил бы 20 ударов в секунду.
        if !is_mob {
            let now = self.game_time.load(Ordering::Relaxed);
            let mut hits = self.mob_hits.lock().unwrap();
            match hits.get(&target).copied() {
                Some((at, last)) if now.wrapping_sub(at) < 10 => {
                    if damage <= last {
                        return;
                    }
                    hits.insert(target, (at, damage));
                    damage -= last;
                }
                _ => {
                    hits.insert(target, (now, damage));
                }
            }
            if hits.len() > 256 {
                hits.retain(|_, (at, _)| now.wrapping_sub(*at) < 10);
            }
        }
        let player = {
            let players = self.hub.players.lock().unwrap();
            players
                .get(&target)
                .map(|p| (p.entity_id, p.pos, p.on_ground))
        };
        let Some((entity, pos, on_ground)) = player else {
            // Не игрок: моб или житель. Урон и анимация — как у обычного удара.
            let mob_hit = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                let mut found = None;
                for (&id, e) in mobs.iter_mut() {
                    if e.mob.uuid == target.as_u128() && e.mob.alive() {
                        if let Some(dead) = crate::mobs::hurt(
                            &mut e.mob,
                            damage,
                            crate::mobs::Source::at(from, Some(attacker.as_u128()))
                                .kind("minecraft:mob_attack"),
                            0.4,
                        ) {
                            found = Some((id, e.mob.pos, dead, e.mob.synced_health()));
                        }
                        break;
                    }
                }
                found
            };
            if let Some((id, pos, dead, health)) = mob_hit {
                self.hub
                    .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
                self.hub.send_about(
                    id,
                    play::mob_data(self.ids.set_entity_data, id, health, None, None, None),
                );
                self.emit_vibration(
                    pos,
                    if dead {
                        "minecraft:entity_die"
                    } else {
                        "minecraft:entity_damage"
                    },
                );
                return;
            }
            let villager = self
                .sim()
                .villagers
                .lock()
                .unwrap()
                .iter()
                .find(|(_, v)| v.uuid == target && v.health > 0.0)
                .map(|(&id, _)| id);
            if let Some(id) = villager {
                self.hurt_villager_by_mob(id, damage, attacker, species, from);
            }
            return;
        };
        // `isInvulnerableTo` раньше счёта неуязвимости: незагрузившегося
        // клиента удар не задевает и `lastHurt` не меняет.
        if !self.client_loaded(target) {
            return;
        }
        // Запоминаем удар раввагера: сессия защищающегося вызовет
        // `Ravager.blockedByItem`, если удар заблокирует щит.
        if species == Species::Ravager {
            let now = self.game_time.load(Ordering::Relaxed);
            self.mob_strikes
                .lock()
                .unwrap()
                .insert(target, (attacker.as_u128(), now));
        }
        if !self.push_control(
            target,
            Control::Hurt(
                damage,
                Cause::Mob(species.name()),
                Some(from),
                0.0,
                0,
                survival::Blame::by(attacker.as_u128()),
            ),
        ) {
            if species == Species::Ravager {
                self.mob_strikes.lock().unwrap().remove(&target);
            }
            return;
        }
        if let Some(l) = self.live.lock().unwrap().get_mut(&target) {
            l.last_hurt_by = Some(attacker.as_u128());
            l.last_hurt_by_at = self.game_time.load(Ordering::Relaxed);
        }
        // `WitherSkeleton.doHurtTarget`: иссушение на 10 секунд.
        if species == Species::WitherSkeleton
            && let Some(id) = self.survival.effects.get("minecraft:wither").copied()
        {
            let _ = self.push_control(
                target,
                Control::Effect {
                    effect: crate::survival::Effect::plain(id, 0, 200),
                    force: false,
                    command: false,
                },
            );
        }
        // `Husk.doHurtTarget`: голод на 140 тиков.
        if species == Species::Husk
            && let Some(id) = self.survival.effects.get("minecraft:hunger").copied()
        {
            let _ = self.push_control(
                target,
                Control::Effect {
                    effect: crate::survival::Effect::plain(id, 0, 140),
                    force: false,
                    command: false,
                },
            );
        }
        // `Frostbite.doHurtTarget`: заморозка на 60 тиков.
        if species == Species::Frostbite
            && let Some(id) = self.survival.effects.get("minecraft:freezing").copied()
        {
            let _ = self.push_control(
                target,
                Control::Effect {
                    effect: crate::survival::Effect::plain(id, 0, 60),
                    force: false,
                    command: false,
                },
            );
        }
        // `CaveSpider.doHurtTarget`: яд 7 с на обычной, 15 с на сложной.
        if species == Species::CaveSpider {
            let duration = match difficulty {
                2 => 140,
                3 => 300,
                _ => 0,
            };
            if duration > 0
                && let Some(id) = self.survival.effects.get("minecraft:poison").copied()
            {
                let _ = self.push_control(
                    target,
                    Control::Effect {
                        effect: crate::survival::Effect::plain(id, 0, duration),
                        force: false,
                        command: false,
                    },
                );
            }
        }
        // `MagmaCube.doHurtTarget`: поджигает цель на 5 секунд.
        if species == Species::MagmaCube {
            let _ = self.push_control(target, Control::Ignite(5));
        }
        // `AbstractCubeMob.dealDamage`: звук удара после прошедшего урона.
        if species.is_cube() {
            let pitch = (rand::random::<f32>() - rand::random::<f32>()) * 0.2 + 1.0;
            let sound = if species == Species::Slime {
                "minecraft:entity.slime.attack"
            } else {
                "minecraft:entity.magma_cube.squish"
            };
            self.play_sound(None, sound, crate::sounds::HOSTILE, from, 1.0, pitch);
        }
        let d = [from[0] - pos[0], from[2] - pos[2]];
        let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if len > 1e-4 {
            let power = mb::KNOCKBACK
                * (1.0 - self.player_attribute(target, "minecraft:knockback_resistance"));
            let vel = [
                -d[0] / len * power,
                if on_ground { power.min(0.4) } else { 0.0 },
                -d[1] / len * power,
            ];
            self.hub.send(
                None,
                play::set_entity_motion(self.ids.set_entity_motion, entity, vel),
            );
        }
    }
}
