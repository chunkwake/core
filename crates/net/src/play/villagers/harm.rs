//! Урон и смерть жителя.

use super::*;

/// Удар по жителю (`DamageSource` с величиной).
#[derive(Clone, Copy, Default)]
pub(in crate::play) struct Blow<'a> {
    pub amount: f32,
    /// Вид урона из `damage_type`; пусто — по виновнику.
    pub kind: Option<&'a str>,
    /// Виновник-игрок: слухи и свидетели.
    pub player: Option<Uuid>,
    /// Виновник-моб; вид известен, когда он бил сам.
    pub mob: Option<(Uuid, Option<crate::mobs::Species>)>,
    /// Откуда отталкивает; пусто — не отталкивает.
    pub from: Option<[f64; 3]>,
    /// Снаряд, которым попали.
    pub direct: Option<(i32, &'static str)>,
    /// Случился до того, как истёк тик неуязвимости (`baseTick`).
    pub early: bool,
}

#[own_unit]
impl PlayPlan {
    fn villager_hurt(&self, id: i32, kind: &str, blame: crate::survival::Blame) -> Vec<u8> {
        let cause = self.blamed_entity(blame);
        self.damage_packet(id, kind, cause, blame.direct.map(|d| d.0))
    }

    /// Id сущности-виновника.
    pub(in crate::play) fn blamed_entity(&self, blame: crate::survival::Blame) -> Option<i32> {
        let by = blame.by?;
        let player = {
            let players = self.hub.players.lock().unwrap();
            players.get(&Uuid::from_u128(by)).map(|p| p.entity_id)
        };
        player.or_else(|| {
            let mobs = self.sim().mobs.lock().unwrap();
            let mob = mobs.iter().find(|(_, e)| e.mob.uuid == by);
            mob.map(|(&id, _)| id)
        })
    }

    /// Виновник `by` — игрок или моб.
    pub(in crate::play) fn blow_by<'a>(&self, by: Option<u128>) -> Blow<'a> {
        let by = by.map(Uuid::from_u128);
        let player = by.filter(|u| self.live.lock().unwrap().contains_key(u));
        // Вид нужен заражению: `Villager.die` смотрит на самого убийцу.
        let species = |u: Uuid| {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.values()
                .find(|e| e.mob.uuid == u.as_u128())
                .map(|e| e.mob.species)
        };
        Blow {
            player,
            mob: by.filter(|_| player.is_none()).map(|u| (u, species(u))),
            ..Blow::default()
        }
    }

    /// `Villager.hurt`: урон жителю, слухи о нападавшем и смерть.
    pub(in crate::play) fn hurt_villager(
        &self,
        id: i32,
        amount: f32,
        attacker: Option<Uuid>,
    ) -> bool {
        let blow = Blow {
            amount,
            player: attacker,
            from: attacker.and_then(|a| self.living_pos(a)),
            ..Blow::default()
        };
        self.strike_villager(id, blow)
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
        let blow = Blow {
            amount,
            mob: Some((attacker, Some(species))),
            from: Some(from),
            ..Blow::default()
        };
        self.strike_villager(id, blow)
    }

    /// `LivingEntity.hurtServer` жителя; `true` — урон прошёл.
    pub(in crate::play) fn strike_villager(&self, id: i32, blow: Blow<'_>) -> bool {
        let Blow {
            mut amount,
            player: attacker,
            mob,
            from,
            early,
            ..
        } = blow;
        let mut blame = survival::Blame::owner(attacker.or(mob.map(|m| m.0)).map(|u| u.as_u128()));
        if let Some((shot, name)) = blow.direct {
            blame = blame.via(shot, name);
        }
        let kind = blow.kind.unwrap_or(match blame.by {
            Some(_) if mob.is_some() => "minecraft:mob_attack",
            Some(_) => "minecraft:player_attack",
            None if amount == f32::MAX => "minecraft:generic_kill",
            None => "minecraft:generic",
        });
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
                &format!(
                    "{} {kind}",
                    crate::cause::bukkit_cause(kind, blame.by.is_some())
                ),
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
        let (pos, died, pitch, infected, health, trader) = {
            let mut villagers = self.sim().villagers.lock().unwrap();
            let Some(v) = villagers.get_mut(&id) else {
                return false;
            };
            if v.health <= 0.0 {
                return false;
            }
            // `invulnerableTime`: сразу после удара проходит только разница.
            let Some(dealt) = v.body.take_hit(amount, early) else {
                return false;
            };
            v.health = (v.health - dealt.max(0.0)).max(0.0);
            if let Some(from) = from {
                let (dx, dz) = (from[0] - v.pos[0], from[2] - v.pos[2]);
                let power = 0.4 * (1.0 - v.attr("minecraft:knockback_resistance"));
                if power > 0.0 {
                    v.body.knock(power, dx, dz);
                }
            }
            // `LivingEntity.hurt`: `hurtTime = hurtDuration` (10 тиков) и
            // `lastDamageStamp = gameTime` (для `HurtBySensor`, окно 40).
            if amount > 0.0 {
                let now = self.game_time();
                v.hurt_time = now + if early { 10 } else { 11 };
                v.last_hurt_at = Some(now);
            }
            if let Some(player) = attacker {
                // `Villager.setLastHurtByMob` -> `VILLAGER_HURT`.
                v.add_gossip(player.as_u128(), GossipType::MinorNegative, 25);
                v.last_hurt_entity = Some(player.as_u128());
            }
            // `HURT_BY_ENTITY` запишет скан `HurtBySensor`.
            if let Some((uuid, _)) = mob {
                v.last_hurt_entity = Some(uuid.as_u128());
                v.hurt_from = from.or(v.hurt_from);
            }
            // `Mob.playHurtSound` -> `resetAmbientSoundTime`.
            v.ambient_timer = -80;
            let died = v.health <= 0.0;
            let chance = zombie_infection_chance(self.difficulty().id());
            let infect = died
                && v.trader == TraderKind::Villager
                && chance > 0.0
                && mob.is_some_and(|(_, species)| {
                    matches!(
                        species,
                        Some(
                            crate::mobs::Species::Zombie
                                | crate::mobs::Species::Husk
                                | crate::mobs::Species::Frostbite
                                | crate::mobs::Species::Drowned
                                | crate::mobs::Species::ZombieVillager
                                | crate::mobs::Species::ZombifiedPiglin
                        )
                    )
                })
                && (chance >= 1.0 || rand::random::<f64>() < chance);
            let infected = infect.then(|| v.clone());
            if died {
                // `tickDeath` идёт и в том же `baseTick`, что нанёс урон.
                v.body.death_time = u8::from(early);
                if early && v.age < 0 {
                    // Умерший в `baseTick` до `AgeableMob.aiStep` не дошёл.
                    v.age -= 1;
                }
                v.move_target = None;
                v.body.drive = None;
            }
            let pitch = villager_voice_pitch(v);
            (v.pos, died, pitch, infected, v.health, v.trader)
        };
        if attacker.is_some() && trader == TraderKind::Villager {
            // `Villager.setLastHurtByMob`: event 13 (дым) при ударе игроком.
            self.hub
                .send(None, inv::entity_event(self.ids.entity_event, id, 13));
        }
        if attacker.is_some()
            && let Some(pos) = from
        {
            let mut villagers = self.sim().villagers.lock().unwrap();
            if let Some(v) = villagers.get_mut(&id) {
                v.hurt_from = Some(pos);
            }
        }
        let infect = infected.is_some();
        // `Entity.isSilent`: немой житель не кричит.
        let voice = if infect || !self.shared_of(id).silent {
            1.0
        } else {
            0.0
        };
        self.play_sound(
            None,
            if infect {
                "minecraft:entity.zombie.infect"
            } else if died {
                match trader {
                    TraderKind::Villager => "minecraft:entity.villager.death",
                    TraderKind::Wandering => "minecraft:entity.wandering_trader.death",
                }
            } else {
                match trader {
                    TraderKind::Villager => "minecraft:entity.villager.hurt",
                    TraderKind::Wandering => "minecraft:entity.wandering_trader.hurt",
                }
            },
            crate::sounds::NEUTRAL,
            pos,
            voice,
            pitch,
        );
        self.emit_vibration(pos, "minecraft:entity_damage");
        self.hub.send_about(id, self.villager_hurt(id, kind, blame));
        self.hub.send_about(
            id,
            play::mob_data(self.ids.set_entity_data, id, Some(health), None, None, None),
        );
        if !died {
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
        self.villager_dies(id);
        if let Some(v) = infected {
            self.remove_entity(id);
            self.infect_villager(&v);
        } else {
            // Упал и лежит: из мира его уберёт `tickDeath` через 20 тиков.
            self.hub
                .send_about(id, inv::entity_event(self.ids.entity_event, id, 3));
            let pose = [(6, play::Meta::Pose(crate::mobs::POSE_DYING))];
            self.hub
                .send_about(id, play::entity_meta(self.ids.set_entity_data, id, &pose));
        }
        true
    }

    /// Где игрок или моб `uuid` этого измерения.
    fn living_pos(&self, uuid: Uuid) -> Option<[f64; 3]> {
        let live = self.live.lock().unwrap().get(&uuid).map(|l| l.pos);
        live.or_else(|| {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.values()
                .find(|e| e.mob.uuid == uuid.as_u128())
                .map(|e| e.mob.pos)
        })
    }

    /// `Villager.die` → `releaseAllPois` и `LivingEntity.die` → `stopSleeping`:
    /// точки и кровать свободны сразу, не дожидаясь исчезновения.
    fn villager_dies(&self, id: i32) {
        let (pois, bed) = {
            let mut villagers = self.sim().villagers.lock().unwrap();
            let Some(v) = villagers.get_mut(&id) else {
                return;
            };
            let pois = [
                v.home.take(),
                v.job_site.take(),
                v.potential_job_site.take(),
                v.meeting_point.take(),
            ];
            v.pose = 0;
            (pois, v.sleeping.take())
        };
        for poi in pois.into_iter().flatten() {
            self.release_poi(poi);
        }
        if let Some(bed) = bed {
            self.set_bed_occupied(bed, false);
            self.hub.send(
                None,
                chunkwake_protocol::inventory::set_entity_sleeping(
                    self.ids.set_entity_data,
                    id,
                    None,
                ),
            );
        }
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
