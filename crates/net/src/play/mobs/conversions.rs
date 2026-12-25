//! Превращения мобов и лечение.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `ZombieVillager.tick` → `finishConversion`: обращённый зомби-житель
    /// становится жителем с сохранённой профессией и скидкой у лечившего.
    pub(super) fn tick_zombie_villager_cures(&self) {
        let mut cured = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let ids: Vec<i32> = mobs
                .iter()
                .filter(|(_, e)| {
                    e.mob.species == Species::ZombieVillager
                        && e.mob.alive()
                        && e.mob.conversion_time > 0
                })
                .map(|(&id, _)| id)
                .collect();
            for id in ids {
                let Some(e) = mobs.get_mut(&id) else {
                    continue;
                };
                e.mob.conversion_time -= 1;
                if e.mob.conversion_time <= 0
                    && let Some(e) = mobs.remove(&id)
                {
                    cured.push((id, e.mob, e.tags));
                }
            }
        }
        for (id, m, tags) in cured {
            self.finish_zombie_villager_conversion(id, &m, tags);
        }
    }

    /// Ближайший блок `#minecraft:hoglin_repellents` в кубе ±8/±3.
    pub(super) fn nearest_hoglin_repellent(
        &self,
        w: &WorldView<'_>,
        pos: [f64; 3],
    ) -> Option<[f64; 3]> {
        let tag = self
            .survival
            .block_tags
            .get("minecraft:hoglin_repellents")?;
        let base = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        let mut best: Option<([f64; 3], f64)> = None;
        for dx in -8..=8 {
            for dy in -3..=3 {
                for dz in -8..=8 {
                    let p = [base[0] + dx, base[1] + dy, base[2] + dz];
                    let Some(state) = w.block(p) else {
                        continue;
                    };
                    if !tag.contains(self.state_name(state)) {
                        continue;
                    }
                    let at = [
                        f64::from(p[0]) + 0.5,
                        f64::from(p[1]) + 0.5,
                        f64::from(p[2]) + 0.5,
                    ];
                    let d = mb::dist2(at, pos);
                    if best.is_none_or(|(_, bd)| d < bd) {
                        best = Some((at, d));
                    }
                }
            }
        }
        best.map(|(at, _)| at)
    }

    /// `Hoglin`/`AbstractPiglin.customServerAiStep` → `finishConversion`: вне
    /// `piglin_safe` измерения `timeInOverworld` растёт каждый тик, и на 301-м
    /// хоглин становится зоглином, пиглин и грубый пиглин — зомбифицированным
    /// пиглином. Невосприимчивые (`IsImmuneToZombification`) и без ИИ не
    /// превращаются, счётчик у них обнуляется.
    pub(super) fn tick_hoglin_zombification(&self) {
        let nether = self.active_dim().environment() == DynamicEnvironment::Nether;
        let mut converted = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter_mut() {
                let (target, sound) = match e.mob.species {
                    Species::Hoglin => (
                        Species::Zoglin,
                        "minecraft:entity.hoglin.converted_to_zombified",
                    ),
                    Species::Piglin => (
                        Species::ZombifiedPiglin,
                        "minecraft:entity.piglin.converted_to_zombified",
                    ),
                    Species::PiglinBrute => (
                        Species::ZombifiedPiglin,
                        "minecraft:entity.piglin_brute.converted_to_zombified",
                    ),
                    _ => continue,
                };
                if !e.mob.alive() {
                    continue;
                }
                if nether || e.mob.immune_to_zombification || e.mob.no_ai {
                    e.mob.hoglin_overworld_time = 0;
                    continue;
                }
                e.mob.hoglin_overworld_time = e.mob.hoglin_overworld_time.saturating_add(1);
                if e.mob.hoglin_overworld_time > 300 {
                    converted.push((id, target, sound));
                }
            }
        }
        let nausea = self.survival.effects.get("minecraft:nausea").copied();
        for (id, target, sound) in converted {
            let Some(entry) = self.sim().mobs.lock().unwrap().remove(&id) else {
                continue;
            };
            let at = entry.mob.pos;
            self.play_sound(None, sound, crate::sounds::HOSTILE, at, 1.0, 1.0);
            // `ConversionType.SINGLE`: имя, постоянство, `NoAI`, детёныш,
            // снаряжение с шансами выпадения; `addEffect(NAUSEA, 200)`.
            self.transform(id, entry, "PIGLIN_ZOMBIFIED", |old| {
                self.spawn_mob_final(
                    target,
                    old.pos,
                    old.yaw,
                    old.age < 0,
                    Some("CONVERSION"),
                    false,
                    |m| {
                        copy_conversion(old, m);
                        if target == Species::ZombifiedPiglin {
                            m.equipment = old.equipment;
                            m.drop_chances = old.drop_chances;
                        }
                        if let Some(nausea) = nausea {
                            m.add_effect(crate::survival::Effect::plain(nausea, 0, 200));
                        }
                    },
                )
            });
        }
    }

    /// `ConversionTracker.tick` (26.x): зомби и кадавр превращаются, держа
    /// глаза в воде (`InWaterTime` 600 тиков, затем `DrownedConversionTime`
    /// 300), скелет — стоя в рыхлом снегу (`FreezingTime` 140, затем
    /// `StrayConversionTime` 300). Вне беды счётчик беды −1 и превращение
    /// снимается; во время превращения таймер убывает и на −1 (301-й тик) моб
    /// сменяется (`convertTo` с `ConversionParams.single(this, true, true)`).
    pub(super) fn tick_husk_conversion(&self) {
        let mut converts = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter_mut() {
                let m = &mut e.mob;
                let (afflicted, total, target, sound) = match m.species {
                    Species::Zombie => (
                        m.eye_in_water,
                        600,
                        Species::Drowned,
                        "minecraft:entity.zombie.converted_to_drowned",
                    ),
                    Species::Husk => (
                        m.eye_in_water,
                        600,
                        Species::Zombie,
                        "minecraft:entity.husk.converted_to_zombie",
                    ),
                    Species::Skeleton => (
                        m.was_in_powder_snow,
                        140,
                        Species::Stray,
                        "minecraft:entity.skeleton.converted_to_stray",
                    ),
                    _ => continue,
                };
                if !m.alive() || m.no_ai {
                    continue;
                }
                if !afflicted {
                    m.husk_water_time = -1;
                    m.husk_conversion_time = -1;
                } else if m.husk_conversion_time >= 0 {
                    m.husk_conversion_time -= 1;
                    if m.husk_conversion_time < 0 {
                        converts.push((id, target, sound));
                    }
                } else {
                    m.husk_water_time = m.husk_water_time.saturating_add(1);
                    if m.husk_water_time >= total {
                        m.husk_conversion_time = 300;
                    }
                }
            }
        }
        for (id, target, sound) in converts {
            let Some(entry) = self.sim().mobs.lock().unwrap().remove(&id) else {
                continue;
            };
            let at = entry.mob.pos;
            let reason = match target {
                Species::Stray => "FROZEN",
                _ => "DROWNED",
            };
            self.transform(id, entry, reason, |old| {
                self.spawn_mob_final(
                    target,
                    old.pos,
                    old.yaw,
                    old.age < 0,
                    Some("CONVERSION"),
                    false,
                    |m| {
                        copy_conversion(old, m);
                        m.equipment = old.equipment;
                        m.drop_chances = old.drop_chances;
                    },
                )
            });
            // `levelEvent` 1040/1041/1048: громкость 2, высота 1 ± 0.2.
            let pitch = 1.0 + (rand::random::<f32>() - rand::random::<f32>()) * 0.2;
            self.play_sound(None, sound, crate::sounds::HOSTILE, at, 2.0, pitch);
        }
    }

    /// `InfestedBlock.infestedStateByHost`: заражённый вариант блока-хозяина
    /// с переносом `axis` (у deepslate).
    pub(super) fn infested_state_for(&self, host_state: u32) -> Option<u32> {
        let host = match self.state_name(host_state) {
            "minecraft:stone" => "minecraft:infested_stone",
            "minecraft:cobblestone" => "minecraft:infested_cobblestone",
            "minecraft:stone_bricks" => "minecraft:infested_stone_bricks",
            "minecraft:mossy_stone_bricks" => "minecraft:infested_mossy_stone_bricks",
            "minecraft:cracked_stone_bricks" => "minecraft:infested_cracked_stone_bricks",
            "minecraft:chiseled_stone_bricks" => "minecraft:infested_chiseled_stone_bricks",
            "minecraft:deepslate" => "minecraft:infested_deepslate",
            _ => return None,
        };
        let mut state = *self.survival.block_defaults.get(host)?;
        if let Some(axis) = self.survival.placement.prop(host_state, "axis")
            && let Some(next) = self.survival.placement.with_prop(state, "axis", axis)
        {
            state = next;
        }
        Some(state)
    }

    /// `InfestedBlock.hostStateByInfested`: обычный блок вместо заражённого.
    pub(super) fn host_state_for(&self, infested_state: u32) -> Option<u32> {
        let host = match self.state_name(infested_state) {
            "minecraft:infested_stone" => "minecraft:stone",
            "minecraft:infested_cobblestone" => "minecraft:cobblestone",
            "minecraft:infested_stone_bricks" => "minecraft:stone_bricks",
            "minecraft:infested_mossy_stone_bricks" => "minecraft:mossy_stone_bricks",
            "minecraft:infested_cracked_stone_bricks" => "minecraft:cracked_stone_bricks",
            "minecraft:infested_chiseled_stone_bricks" => "minecraft:chiseled_stone_bricks",
            "minecraft:infested_deepslate" => "minecraft:deepslate",
            _ => return None,
        };
        let mut state = *self.survival.block_defaults.get(host)?;
        if let Some(axis) = self.survival.placement.prop(infested_state, "axis")
            && let Some(next) = self.survival.placement.with_prop(state, "axis", axis)
        {
            state = next;
        }
        Some(state)
    }

    /// `SilverfishWakeUpFriendsGoal`: через 20 тиков после удара чешуйница
    /// ломает заражённые блоки вокруг (до 10), выпуская сородичей; без
    /// `mob_griefing` блоки просто теряют заражение.
    pub(super) fn tick_silverfish_wake(&self) {
        let mut wakes = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for e in mobs.values_mut() {
                if e.mob.species == Species::Silverfish && e.mob.silverfish_wake_ready {
                    e.mob.silverfish_wake_ready = false;
                    wakes.push(e.mob.pos);
                }
            }
        }
        if wakes.is_empty() {
            return;
        }
        let griefing = self.vars.flag("mob_griefing");
        let mut edits = Vec::new();
        let mut spawns = Vec::new();
        self.with_world(|w| {
            for pos in wakes {
                let base = [
                    pos[0].floor() as i32,
                    pos[1].floor() as i32,
                    pos[2].floor() as i32,
                ];
                let mut broken = 0;
                'scan: for dy in -5..=5 {
                    for dx in -10..=10 {
                        for dz in -10..=10 {
                            if broken >= 10 {
                                break 'scan;
                            }
                            let p = [base[0] + dx, base[1] + dy, base[2] + dz];
                            let Some(state) = w.block(p) else {
                                continue;
                            };
                            let Some(host) = self.host_state_for(state) else {
                                continue;
                            };
                            if griefing {
                                edits.push((p, AIR));
                                spawns.push([
                                    f64::from(p[0]) + 0.5,
                                    f64::from(p[1]),
                                    f64::from(p[2]) + 0.5,
                                ]);
                            } else {
                                edits.push((p, host));
                            }
                            broken += 1;
                            if rand::random::<bool>() {
                                break 'scan;
                            }
                        }
                    }
                }
            }
        });
        for (p, state) in edits {
            self.set_block(p, state);
        }
        for pos in spawns {
            self.spawn_mob(
                Species::Silverfish,
                pos,
                0.0,
                false,
                Some("SILVERFISH_WAKE"),
            );
        }
    }

    pub(super) fn finish_zombie_villager_conversion(&self, id: i32, m: &Mob, tags: Vec<String>) {
        let pos = [
            m.pos[0].floor() as i32,
            m.pos[1].floor() as i32,
            m.pos[2].floor() as i32,
        ];
        self.hub.remove_tracked(&[id]);
        let data = Compound::from([
            ("type".into(), Tag::String(m.villager_kind.clone())),
            (
                "profession".into(),
                Tag::String(m.villager_profession.clone()),
            ),
            ("level".into(), Tag::Int(m.villager_level)),
        ]);
        let mut nbt = Compound::from([
            ("VillagerData".into(), Tag::Compound(data)),
            ("Xp".into(), Tag::Int(m.villager_xp)),
            (
                "UUID".into(),
                Tag::IntArray(
                    (0..4)
                        .rev()
                        .map(|i| (m.uuid >> (32 * i)) as u32 as i32)
                        .collect(),
                ),
            ),
        ]);
        if m.is_baby() {
            // Жители тикают после мобов в том же тике, а новая сущность ванили —
            // только со следующего.
            nbt.insert("Age".into(), Tag::Int(mb::BABY_AGE - 1));
        }
        if let Some(offers) = &m.villager_offers_nbt {
            nbt.insert("Offers".into(), offers.clone());
        }
        if let Some(gossips) = &m.villager_gossips_nbt {
            nbt.insert("Gossips".into(), gossips.clone());
        }
        if let Some(villager) = self.summon_villager(m.pos, Some(&nbt)) {
            // `ConversionType.convertCommon`: метки переходят к жителю.
            if !tags.is_empty() {
                self.entity_tags
                    .lock()
                    .unwrap()
                    .insert(entity_uuid(villager), tags);
            }
            if let Some(starter) = m.conversion_starter
                && let Some(v) = self.sim().villagers.lock().unwrap().get_mut(&villager)
            {
                v.cured_by(starter);
            }
            self.play_sound(
                None,
                "minecraft:entity.zombie_villager.converted",
                crate::sounds::HOSTILE,
                m.pos,
                1.0,
                1.0,
            );
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, 1027, pos, 0, false),
            );
        }
    }

    /// `Witch.performRangedAttack` по союзному разбойнику: бросок зелья
    /// лечения (`instant_health` при HP ≤ 4, иначе `regeneration`).
    pub(in crate::play) fn tick_witch_heals(&self) {
        let raids: Vec<[f64; 3]> = self
            .raids
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.center)
            .collect();
        if raids.is_empty() {
            return;
        }
        let mut throws: Vec<([f64; 3], [f64; 3], bool)> = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for entry in mobs.values_mut() {
                if entry.mob.species == Species::Witch && entry.mob.alive() {
                    entry.mob.witch_heal_cooldown = entry.mob.witch_heal_cooldown.saturating_sub(1);
                }
            }
            let raiders: Vec<(i32, [f64; 3], f32, f32)> = mobs
                .iter()
                .filter(|(_, e)| {
                    e.mob.alive() && e.mob.species.is_raider() && e.mob.species != Species::Witch
                })
                .map(|(&id, e)| (id, e.mob.pos, e.mob.health, e.mob.max_health()))
                .collect();
            let ready: Vec<(i32, [f64; 3])> = mobs
                .iter()
                .filter(|(_, e)| {
                    e.mob.species == Species::Witch
                        && e.mob.alive()
                        && e.mob.witch_heal_cooldown == 0
                        && raids
                            .iter()
                            .any(|c| mb::dist2(*c, e.mob.pos) <= 96.0 * 96.0)
                })
                .map(|(&id, e)| (id, e.mob.pos))
                .collect();
            for (witch, wpos) in ready {
                let Some(target) = raiders
                    .iter()
                    .filter(|(_, pos, health, max)| {
                        health < max && mb::dist2(*pos, wpos) <= 10.0 * 10.0
                    })
                    .min_by(|a, b| mb::dist2(a.1, wpos).total_cmp(&mb::dist2(b.1, wpos)))
                else {
                    continue;
                };
                if let Some(entry) = mobs.get_mut(&witch) {
                    entry.mob.witch_heal_cooldown = 60;
                }
                throws.push((wpos, target.1, target.2 <= 4.0));
            }
        }
        for (wpos, tpos, instant) in throws {
            // Радиус splash-зелья — 4 блока, сила падает с расстоянием.
            let allies: Vec<(i32, f64)> = {
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.iter()
                    .filter(|(_, e)| e.mob.alive() && e.mob.species.is_raider())
                    .filter_map(|(&id, e)| {
                        let d = mb::dist2(e.mob.pos, tpos).sqrt();
                        (d <= 4.0).then(|| (id, (1.0 - d / 4.0).clamp(0.0, 1.0)))
                    })
                    .collect()
            };
            for (id, strength) in allies {
                if instant {
                    if let Some(&effect_id) = self.survival.effects.get("minecraft:instant_health")
                    {
                        self.mob_potion_effect(
                            id,
                            survival::Effect::plain(effect_id, 0, 1),
                            survival::instant_effect("minecraft:instant_health", 0),
                            strength,
                            None,
                            None,
                        );
                    }
                } else if let Some(&effect_id) = self.survival.effects.get("minecraft:regeneration")
                {
                    let duration = (900.0 * strength).floor() as i32;
                    self.mob_potion_effect(
                        id,
                        survival::Effect::plain(effect_id, 0, duration.max(1)),
                        survival::instant_effect("minecraft:regeneration", 0),
                        strength,
                        None,
                        None,
                    );
                }
            }
            self.play_sound(
                None,
                "minecraft:entity.witch.throw",
                crate::sounds::HOSTILE,
                wpos,
                1.0,
                1.0,
            );
        }
    }
}
