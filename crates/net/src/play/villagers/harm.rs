//! Урон и смерть жителя.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `Villager.hurt`: урон жителю, слухи о нападавшем и смерть.
    pub(in crate::play) fn hurt_villager(
        &self,
        id: i32,
        amount: f32,
        attacker: Option<Uuid>,
    ) -> bool {
        self.hurt_villager_inner(id, amount, attacker, None, None)
    }

    /// Удар зомби: при смерти с шансом сложности житель превращается в
    /// `ZombieVillager` (`Villager.die`).
    pub(in crate::play) fn hurt_villager_by_mob(
        &self,
        id: i32,
        amount: f32,
        attacker: Uuid,
        species: crate::mobs::Species,
        from: [f64; 3],
    ) -> bool {
        self.hurt_villager_inner(id, amount, None, Some((attacker, species, from)), None)
    }

    pub(super) fn hurt_villager_inner(
        &self,
        id: i32,
        amount: f32,
        attacker: Option<Uuid>,
        mob: Option<(Uuid, crate::mobs::Species, [f64; 3])>,
        source: Option<&str>,
    ) -> bool {
        let mut amount = amount;
        let blame = survival::Blame::owner(attacker.or(mob.map(|m| m.0)).map(|u| u.as_u128()));
        let cause = match blame.by {
            Some(_) if mob.is_some() => "ENTITY_ATTACK minecraft:mob_attack",
            Some(_) => "ENTITY_ATTACK minecraft:player_attack",
            None if amount == f32::MAX => "KILL minecraft:generic_kill",
            None => source.unwrap_or("CUSTOM minecraft:generic"),
        };
        // `Entity.isInvulnerableTo`: неуязвимого берут только `/kill` и игрок в
        // творческом.
        if amount != f32::MAX
            && self.is_immune(id)
            && !attacker.is_some_and(|a| self.is_creative(a))
        {
            return false;
        }
        let reply = self.sync_event(crate::live::Event::MobDamage, || {
            entity_events::damage_arg(
                &self.event_entity(id),
                cause,
                amount,
                &format!("0\n{}", self.blame_tokens(blame)),
            )
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => return false,
            Some(r) => {
                if let Some(a) = r.strip_prefix("d ").and_then(|a| a.parse().ok()) {
                    amount = a;
                }
            }
            None => {}
        }
        let (pos, died, pitch, infected) = {
            let mut villagers = self.sim().villagers.lock().unwrap();
            let Some(v) = villagers.get_mut(&id) else {
                return false;
            };
            if v.health <= 0.0 {
                return false;
            }
            v.health = (v.health - amount.max(0.0)).max(0.0);
            // `LivingEntity.hurt`: `hurtTime = hurtDuration` (10 тиков) и
            // `lastDamageStamp = gameTime` (для `HurtBySensor`, окно 40).
            if amount > 0.0 {
                let now = self.game_time();
                v.hurt_time = now + 10;
                v.last_hurt_at = Some(now);
            }
            if let Some(player) = attacker {
                // `Villager.setLastHurtByMob` -> `VILLAGER_HURT`.
                v.add_gossip(player.as_u128(), GossipType::MinorNegative, 25);
                v.last_hurt_entity = Some(player.as_u128());
            }
            // `HURT_BY_ENTITY` запишет скан `HurtBySensor`.
            if let Some((uuid, _, from)) = mob {
                v.last_hurt_entity = Some(uuid.as_u128());
                v.hurt_from = Some(from);
            }
            // `Mob.playHurtSound` -> `resetAmbientSoundTime`.
            v.ambient_timer = -80;
            let died = v.health <= 0.0;
            let chance = zombie_infection_chance(self.difficulty().id());
            let infect = died
                && v.trader == TraderKind::Villager
                && v.age >= 0
                && chance > 0.0
                && mob.is_some_and(|(_, species, _)| {
                    matches!(
                        species,
                        crate::mobs::Species::Zombie | crate::mobs::Species::Drowned
                    )
                })
                && (chance >= 1.0 || rand::random::<f64>() < chance);
            let infected = infect.then(|| v.clone());
            (v.pos, died, villager_voice_pitch(v), infected)
        };
        if attacker.is_some() {
            // `Villager.setLastHurtByMob`: event 13 (дым) при ударе игроком.
            self.hub
                .send(None, inv::entity_event(self.ids.entity_event, id, 13));
        }
        if let Some(player) = attacker {
            let live = self.live.lock().unwrap().get(&player).map(|l| l.pos);
            let pos = live.or_else(|| {
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.values()
                    .find(|e| e.mob.uuid == player.as_u128())
                    .map(|e| e.mob.pos)
            });
            if let Some(pos) = pos {
                let mut villagers = self.sim().villagers.lock().unwrap();
                if let Some(v) = villagers.get_mut(&id) {
                    v.hurt_from = Some(pos);
                }
            }
        }
        let infect = infected.is_some();
        self.play_sound(
            None,
            if infect {
                "minecraft:entity.zombie.infect"
            } else if died {
                "minecraft:entity.villager.death"
            } else {
                "minecraft:entity.villager.hurt"
            },
            crate::sounds::NEUTRAL,
            pos,
            1.0,
            pitch,
        );
        self.emit_vibration(pos, "minecraft:entity_damage");
        if !died {
            self.hub
                .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
            return true;
        }
        self.emit_vibration(pos, "minecraft:entity_die");
        // `tellWitnessesThatIWasMurdered`: VILLAGER_KILLED свидетелям.
        if let Some(player) = attacker {
            let mut villagers = self.sim().villagers.lock().unwrap();
            for (&other, v) in villagers.iter_mut() {
                if other != id && crate::mobs::dist2(v.pos, pos) <= 16.0 * 16.0 {
                    v.add_gossip(player.as_u128(), GossipType::MajorNegative, 25);
                }
            }
        }
        if !infect {
            self.hub
                .send_about(id, inv::entity_event(self.ids.entity_event, id, 3));
        }
        self.remove_entity(id);
        self.hub
            .send(None, play::remove_entities(self.ids.remove_entities, &[id]));
        if let Some(v) = infected {
            self.infect_villager(&v);
        }
        true
    }

    /// `Villager.die` → `ConversionParams`: профессия/тип/уровень/опыт
    /// переносятся в `ZombieVillager`, UUID сохраняется.
    pub(super) fn infect_villager(&self, v: &Villager) {
        // `ConversionParams`: переносим не только VillagerData/Xp, но и
        // `Offers`/`Gossips`, чтобы после лечения сохранились сделки и слухи.
        let nbt = self.villager_to_nbt(v);
        self.spawn_mob_nbt(crate::mobs::Species::ZombieVillager, v.pos, v.yaw, &nbt);
    }
}
