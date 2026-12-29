//! Пакеты, метаданные и слежение за мобами.

use super::*;

/// `Mob.DATA_MOB_FLAGS_ID`: без ИИ, левша, в атаке. Кристалл Края и манекен —
/// не `Mob`: у одного поля 15 нет, у другого там рука, и клиент отключился бы.
pub(super) fn mob_flags(m: &Mob, aggressive: bool) -> u8 {
    if matches!(m.species, Species::EndCrystal | Species::Mannequin) {
        return 0;
    }
    u8::from(m.no_ai) | (u8::from(m.left_handed) * 2) | (u8::from(aggressive) * 4)
}

/// Звук, место, громкость, детёныш ли и канал.
pub(super) type Voice = (String, [f64; 3], f32, bool, i32);

/// `LivingEntity.hurtServer`: `getDeathSound` у добитого, иначе `getHurtSound`.
fn hurt_voice(m: &Mob) -> Voice {
    (
        m.sound(if m.health <= 0.0 { "death" } else { "hurt" }),
        m.pos,
        m.volume(),
        m.is_baby(),
        sound_source(m.species),
    )
}

#[own_unit]
impl PlayPlan {
    pub(super) fn mob_type(&self, s: Species) -> i32 {
        // Собран при старте по `Species::ALL`; без него (тесты) — по имени.
        self.survival
            .mob_entity_types
            .get(s as usize)
            .or_else(|| self.survival.entity_types.get(s.name()))
            .copied()
            .unwrap_or_default()
    }

    /// `ServerLevel.broadcastDamageEvent`: моб краснеет, а клиент узнаёт вид
    /// урона и виновника; следом — крик боли или смерти. Без нового удара
    /// молчит.
    pub(in crate::play) fn show_hurt(&self, id: i32) {
        let (src, cause, voice) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some((src, voice)) = mobs.get_mut(&id).and_then(|e| {
                let src = e.mob.impact.take()?;
                e.mob.synced_health()?;
                Some((src, hurt_voice(&e.mob)))
            }) else {
                return;
            };
            let cause = src.attacker.and_then(|by| {
                let mob = mobs.iter().find(|(_, e)| e.mob.uuid == by);
                mob.map(|(&id, _)| id)
            });
            (src, cause, voice)
        };
        self.hub.send_about(id, self.hurt_event(id, &src, cause));
        let (sound, pos, volume, baby, source) = voice;
        self.play_sound(None, &sound, source, pos, volume, mob_pitch(&sound, baby));
        // `LivingEntity.playSecondaryHurtSound`.
        if src.kind == "minecraft:thorns" {
            self.play_sound(
                None,
                "minecraft:enchant.thorns.hit",
                crate::sounds::HOSTILE,
                pos,
                1.0,
                1.0,
            );
        }
    }

    /// То же под замком мобов: виновник ищется только среди игроков.
    pub(in crate::play) fn hurt_packet(
        &self,
        id: i32,
        m: &mut Mob,
        voices: &mut Vec<Voice>,
    ) -> Option<(i32, Vec<u8>)> {
        let src = m.impact.take()?;
        // Кристалл Края не живой: ни крика, ни красной вспышки.
        m.synced_health()?;
        voices.push(hurt_voice(m));
        Some((id, self.hurt_event(id, &src, None)))
    }

    fn hurt_event(&self, id: i32, src: &crate::mobs::Source, cause: Option<i32>) -> Vec<u8> {
        let cause = cause.or_else(|| {
            let players = self.hub.players.lock().unwrap();
            let by = players.get(&Uuid::from_u128(src.attacker?));
            by.map(|p| p.entity_id)
        });
        let direct = src.direct.map(|d| d.0);
        self.damage_packet(id, src.kind, cause, direct)
    }

    /// `ClientboundDamageEventPacket`. Прямая причина без снаряда — сам виновник.
    pub(in crate::play) fn damage_packet(
        &self,
        id: i32,
        kind: &str,
        cause: Option<i32>,
        direct: Option<i32>,
    ) -> Vec<u8> {
        // Свои подвиды нужны только событиям плагинов.
        let kind = match kind {
            "" => "minecraft:generic",
            "poison" => "minecraft:magic",
            "melting" => "minecraft:on_fire",
            "sweep" => "minecraft:player_attack",
            kind => kind,
        };
        // `DamageSources.arrow`, `trident`, `fallingBlock`: без стрелка виновен
        // сам снаряд.
        let own = matches!(
            kind,
            "minecraft:arrow"
                | "minecraft:trident"
                | "minecraft:falling_block"
                | "minecraft:falling_anvil"
                | "minecraft:falling_stalactite"
        );
        let cause = cause.or(direct.filter(|_| own));
        let damage_type = self.survival.damage_ids.get(kind).copied();
        chunkwake_protocol::inventory::damage_event(
            self.ids.damage_event,
            id,
            damage_type.unwrap_or_default(),
            cause,
            direct.or(cause),
        )
    }

    pub(in crate::play) fn mob_packets(&self, id: i32, m: &Mob) -> Vec<Vec<u8>> {
        let basics = Basics::of(m);
        let name = basics.name.map(|n| serde_json::json!({ "text": n }));
        let mut out = vec![
            play::add_entity_moving(
                self.ids.add_entity,
                id,
                Uuid::from_u128(m.uuid),
                self.mob_type(m.species),
                m.pos,
                m.vel,
                m.yaw,
                m.pitch,
                // `Warden.getAddEntityPacket`: 1 — выбирается из земли.
                i32::from(m.warden_emerge > 0),
            ),
            play::rotate_head(self.ids.rotate_head, id, m.head_yaw),
            play::mob_data(
                self.ids.set_entity_data,
                id,
                basics.health,
                basics.baby,
                basics.wool,
                name.as_ref(),
            ),
        ];
        let mut meta = MobMeta::of(m).fields(
            m.species,
            Some(MobMeta {
                swell_dir: -1,
                ..MobMeta::default()
            }),
        );
        meta.extend(self.villager_data_fields(m));
        meta.extend(mb::mannequin_fields(m));
        if !meta.is_empty() {
            out.push(play::entity_meta(self.ids.set_entity_data, id, &meta));
        }
        // У кристалла Края остальных полей нет: чужой номер клиент не прочтёт.
        if m.synced_health().is_none() {
            return out;
        }
        // `Mob.DATA_MOB_FLAGS_ID`; «в атаке» знает только `MobEntry`.
        let flags = mob_flags(m, false);
        if flags != 0 {
            out.push(play::mob_flags(self.ids.set_entity_data, id, flags));
        }
        // Умирающего видно лежащим и тому, кто подошёл позже.
        if m.health <= 0.0 && m.species != Species::EnderDragon {
            out.push(play::entity_meta(
                self.ids.set_entity_data,
                id,
                &[(6, play::Meta::Pose(crate::mobs::POSE_DYING))],
            ));
        }
        // `ClientboundUpdateMobEffectPacket` для активных эффектов моба.
        for fx in &m.effects {
            out.push(chunkwake_protocol::inventory::update_mob_effect(
                self.ids.update_mob_effect,
                id,
                fx.id,
                fx.amplifier as i32,
                fx.duration,
                fx.flags(),
            ));
        }
        out.extend(self.mob_attribute_packets(id, m));
        // `DATA_EFFECT_PARTICLES`/`DATA_EFFECT_AMBIENCE_ID`: клиент рисует
        // частицы эффектов сам по метаданным.
        let (list, ambient) = self.effect_particles(&m.effects);
        if !list.is_empty() {
            out.push(play::entity_meta(
                self.ids.set_entity_data,
                id,
                &[
                    (10, play::Meta::Particles(list)),
                    (11, play::Meta::Bool(ambient)),
                ],
            ));
        }
        // `EntityEquipment`: все надетые предметы (`set_equipment`).
        let mut worn: Vec<(u8, Slot)> = mb::EQUIPMENT_SLOTS
            .iter()
            .enumerate()
            .filter_map(|(i, (_, id))| m.item(i).map(|s| (*id, Some(s))))
            .collect();
        if let Some(armor) = m.body_armor {
            worn.push((6, Some(armor)));
        }
        // `CopperGolem.EQUIPMENT_SLOT_ANTENNA` (`EquipmentSlot.SADDLE`).
        if let Some(antenna) = m.antenna {
            worn.push((7, Some(antenna)));
        }
        if m.horse_saddle
            && let Some(saddle) = self.item_id("minecraft:saddle")
        {
            worn.push((7, Some(Stack::new(saddle, 1))));
        }
        if !worn.is_empty() {
            out.push(play::set_equipment(self.ids.set_equipment, id, &worn));
        }
        out
    }

    pub(in crate::play) fn removed_mob_passengers(
        &self,
        id: i32,
        entry: &MobEntry,
    ) -> Option<Vec<i32>> {
        let mut mobs = self.sim().mobs.lock().unwrap();
        if matches!(entry.mob.species, Species::CamelHusk | Species::HappyGhast) {
            detach_riders(&mut mobs, id);
        }
        let v = entry.vehicle?;
        mobs.contains_key(&v).then(|| reseat(&mut mobs, v))
    }

    /// Слежение за мобами: ID, позиция и дальность вида.
    pub(in crate::play) fn track_mobs(
        &self,
        out: &mut Vec<Tracked>,
        jockeys: &mut Vec<super::tracking::Jockey>,
    ) {
        use super::tracking::Jockey;
        let mobs = self.sim().mobs.lock().unwrap();
        for (&id, e) in mobs.iter() {
            if let Some(vehicle) = e.vehicle
                && mobs.contains_key(&vehicle)
            {
                jockeys.push(Jockey {
                    vehicle,
                    rider: id,
                    seat: e.vehicle_seat,
                    player: false,
                });
            }
            if matches!(e.mob.species, Species::CamelHusk | Species::HappyGhast) {
                for (seat, (_, player)) in e.players().enumerate() {
                    jockeys.push(Jockey {
                        vehicle: id,
                        rider: player,
                        seat: seat as u8,
                        player: true,
                    });
                }
            }
            out.push(Tracked {
                id,
                pos: e.mob.pos,
                range: self.tracking_range(self.mob_type(e.mob.species)),
            });
        }
        jockeys.sort_unstable_by_key(|j| (j.vehicle, j.order()));
    }

    /// Пакеты спавна моба для нового зрителя (`ServerEntity.sendPairingData`).
    pub(in crate::play) fn mob_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let mut mobs = self.sim().mobs.lock().unwrap();
        let e = mobs.get_mut(&id)?;
        // Зритель получил место со снимка, а в его очереди ещё могут лежать
        // дельты до него: следующий тик скажет всем точную позицию.
        e.sent = play::UNSENT;
        let mut out = self.mob_packets(id, &e.mob);
        // `add_entity` не говорит, стоит ли моб на земле, а стоячий моб
        // молчит: без этого курица машет крыльями, пока не шагнёт.
        if e.mob.on_ground {
            let (yaw, pitch) = (e.mob.yaw, e.mob.pitch);
            out.push(play::move_entity_rot(
                self.ids.move_entity_rot,
                id,
                yaw,
                pitch,
                true,
            ));
        }
        let flags = mob_flags(&e.mob, e.aggressive);
        if e.aggressive && flags != 0 {
            out.push(play::mob_flags(self.ids.set_entity_data, id, flags));
        }
        Some(out)
    }

    pub(in crate::play) fn mob_tracked(&self, id: i32, m: &Mob) -> Tracked {
        Tracked {
            id,
            pos: m.pos,
            range: self.tracking_range(self.mob_type(m.species)),
        }
    }

    /// Тик мобов: ИИ, физика, рассылка движений, звуки, исчезновение мёртвых.
    /// `EntityTargetEvent`/`EntityTargetLivingEntityEvent` пачкой после
    /// ИИ мобов: строка на смену цели `id вид ЦЕЛЬ` (`P uuid`, `M id вид`,
    /// `-` — забыл цель). Ответ — строка на каждую: `c` возвращает прежнюю
    /// цель. Цель меняется внутри шага ИИ, поэтому отмена действует со
    /// следующего тика (у Paper — до смены).
    pub(super) fn target_events(&self, changes: Vec<(i32, Species, Option<u128>, Option<u128>)>) {
        let players: std::collections::HashSet<u128> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .map(|p| p.entry.uuid.as_u128())
            .collect();
        let mob_of: HashMap<u128, (i32, Species)> = {
            let mobs = self.sim().mobs.lock().unwrap();
            changes
                .iter()
                .filter_map(|c| c.3)
                .filter(|t| !players.contains(t))
                .filter_map(|t| {
                    mobs.iter()
                        .find(|(_, e)| e.mob.uuid == t)
                        .map(|(&id, e)| (t, (id, e.mob.species)))
                })
                .collect()
        };
        let mut arg = String::new();
        for (id, species, _, new) in &changes {
            if !arg.is_empty() {
                arg.push('\n');
            }
            let target = match new {
                None => "-".to_owned(),
                Some(t) if players.contains(t) => format!("P {}", Uuid::from_u128(*t)),
                Some(t) => match mob_of.get(t) {
                    Some((tid, ts)) => format!("M {tid} {}", ts.short()),
                    None => "-".to_owned(),
                },
            };
            arg.push_str(&format!("{id} {} {target}", species.short()));
        }
        let Some(reply) = self.sync_event(Event::EntityTarget, || arg) else {
            return;
        };
        let mut mobs = self.sim().mobs.lock().unwrap();
        for ((id, _, old, _), line) in changes.iter().zip(reply.split('\n')) {
            if line.trim() == "c"
                && let Some(e) = mobs.get_mut(id)
            {
                e.mob.target = *old;
            }
        }
    }
}

/// Категория звуков моба (`Mob.getSoundSource`): монстры — `HOSTILE`.
pub(in crate::play) fn sound_source(species: Species) -> i32 {
    // У нежити из скакунов голос животный: `getSoundSource` не переопределён.
    let steed = species.is_horse_like() || species.is_nautilus();
    if species.is_monster() && !steed {
        crate::sounds::HOSTILE
    } else {
        crate::sounds::NEUTRAL
    }
}

/// Звук моба: детёныш выше на 0.5 (`LivingEntity.getVoicePitch`).
/// `LivingEntity.getVoicePitch`; у счастливого гаста голос всегда ровный.
pub(super) fn mob_pitch(sound: &str, baby: bool) -> f32 {
    if sound.starts_with("minecraft:entity.happy_ghast.")
        || sound.starts_with("minecraft:entity.ghastling.")
    {
        return 1.0;
    }
    let r = (rand::random::<f32>() - rand::random::<f32>()) * 0.2;
    if baby { r + 1.5 } else { r + 1.0 }
}

#[own_unit]
impl PlayPlan {
    /// Разослать метаданные моба заново (стрижка, рост).
    pub(in crate::play) fn refresh_mob(&self, id: i32) {
        self.show_hurt(id);
        let (data, rich) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&id) else {
                return;
            };
            // Оформленное имя шлёт `send_shared`, и только когда оно менялось.
            let named = e.sent_basics.name != e.mob.custom_name;
            (
                e.basics_packet(self.ids.set_entity_data, id),
                named && e.shared.is_some(),
            )
        };
        if let Some(d) = data {
            self.hub.send_about(id, d);
        }
        // В `mob_data` имя простым текстом: оформление — следом.
        if rich {
            self.send_shared(id);
        }
    }

    /// `ZombieVillager.DATA_VILLAGER_DATA` (21) и `DATA_VILLAGER_DATA_FINALIZED`
    /// (22): по ним клиент рисует одежду профессии.
    pub(super) fn villager_data_fields(&self, m: &Mob) -> Vec<(u8, play::Meta)> {
        if m.species != Species::ZombieVillager {
            return Vec::new();
        }
        vec![
            (
                21,
                play::Meta::VillagerData {
                    kind: self.villager_type_id(&m.villager_kind),
                    profession: self.profession_id(&m.villager_profession),
                    level: m.villager_level,
                },
            ),
            (22, play::Meta::Bool(true)),
        ]
    }

    /// Синхронизируемые поля вида (`MobMeta`) после приручения/посадки.
    pub(in crate::play) fn refresh_mob_meta(&self, id: i32) {
        let fields = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            mobs.get_mut(&id).map(|e| {
                let meta = MobMeta::of(&e.mob);
                let mut fields = meta.fields(e.mob.species, Some(e.meta));
                e.meta = meta;
                fields.extend(self.villager_data_fields(&e.mob));
                fields
            })
        };
        if let Some(fields) = fields
            && !fields.is_empty()
        {
            self.hub
                .send_about(id, play::entity_meta(self.ids.set_entity_data, id, &fields));
        }
        self.refresh_mob(id);
    }

    /// `DATA_EFFECT_PARTICLES`/`DATA_EFFECT_AMBIENCE_ID` после правки эффектов.
    pub(in crate::play) fn refresh_mob_effects(&self, id: i32) {
        let effects = {
            let mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get(&id) else {
                return;
            };
            e.mob.effects.clone()
        };
        let (list, ambient) = self.effect_particles(&effects);
        self.hub.send_about(
            id,
            play::entity_meta(
                self.ids.set_entity_data,
                id,
                &[
                    (10, play::Meta::Particles(list)),
                    (11, play::Meta::Bool(ambient)),
                ],
            ),
        );
        self.refresh_mob(id);
    }
}
