//! Бой с драконом Края и кристаллы.

use super::*;

/// Мини-состояние `EnderDragonFight`: нужен только путь возрождения
/// дракона (`summoned_entity` для `end/respawn_dragon`).
#[derive(Default)]
pub(super) struct DragonFight {
    /// `EnderDragonFight`: бой уже начинался (дракон появлялся).
    pub(super) started: bool,
    /// `dragonKilled`: без убитого дракона возрождение не начинается.
    pub(super) killed: bool,
    /// `hasPreviouslyKilledDragon`: драконье яйцо только за первое убийство.
    pub(super) has_previously_killed: bool,
    /// Кристаллы на портале: позиция блока над обсидианом и id сущности.
    pub(super) crystals: Vec<([i32; 3], i32)>,
    /// `DragonRespawnAnimation`: тик появления дракона.
    pub(super) respawn_at: Option<i64>,
    /// Точка появления во время анимации возрождения.
    pub(super) respawn_pos: Option<[f64; 3]>,
}

/// Кристаллы на десяти шипах Края (`EndSpikeFeature`): центр шипа +0.5,
/// высота шипа +1.
pub(super) fn end_crystal_positions(seed: i64) -> Vec<[f64; 3]> {
    chunkwake_worldgen::feature::end::spikes_for_seed(seed)
        .into_iter()
        .map(|spike| {
            [
                f64::from(spike.center_x) + 0.5,
                f64::from(spike.height + 1),
                f64::from(spike.center_z) + 0.5,
            ]
        })
        .collect()
}

/// Состояние боя в NBT (`EnderDragonFight` в `level.dat`).
pub(super) fn dragon_fight_nbt(started: bool, killed: bool, previously: bool) -> Compound {
    Compound::from([
        ("started".into(), Tag::Byte(started as i8)),
        ("killed".into(), Tag::Byte(killed as i8)),
        ("has_previously_killed".into(), Tag::Byte(previously as i8)),
    ])
}

pub(super) fn parse_dragon_fight(root: &Compound) -> (bool, bool, bool) {
    let flag = |key: &str| root.get(key).and_then(Tag::as_i64).is_some_and(|v| v != 0);
    (
        flag("started"),
        flag("killed"),
        flag("has_previously_killed"),
    )
}

#[own_unit]
impl PlayPlan {
    /// Пачка правок блоков (`/fill`, `/clone`): тот же итог, что
    /// [`Self::set_block`] по очереди, но один замок мира на всю пачку и
    /// один проход света. Последствия (наблюдатели, жидкости, огонь,
    /// листва) — после записи всей пачки, как у ванильного `/fill`, который
    /// ставит блоки флагом 2 и обновляет соседей в конце.
    ///
    /// Возвращает прежнее состояние каждой позиции (`None` — вне мира или
    /// чанка нет).
    pub(crate) fn summon_end_crystal(&self, pos: [f64; 3]) -> Option<i32> {
        let at = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        if self.active_dim() == Dimension::End {
            return self.spawn_end_crystal(at);
        }
        self.spawn_mob_with(
            crate::mobs::Species::EndCrystal,
            [pos[0], pos[1], pos[2]],
            0.0,
            false,
            Some("COMMAND"),
            |m| {
                m.no_gravity = true;
                m.no_ai = true;
                m.persistent = true;
            },
        )
    }

    /// `EndCrystalItem.useOn`: кристалл на обсидиан/бедрок. Когда в Крае
    /// вокруг центра стоят четыре кристалла, начинается возрождение дракона.
    pub(super) fn spawn_end_crystal(&self, pos: [i32; 3]) -> Option<i32> {
        let id = self.spawn_mob_with(
            crate::mobs::Species::EndCrystal,
            [
                f64::from(pos[0]) + 0.5,
                f64::from(pos[1]),
                f64::from(pos[2]) + 0.5,
            ],
            0.0,
            false,
            Some("TRIGGERED"),
            |m| {
                m.no_gravity = true;
                m.no_ai = true;
                m.persistent = true;
            },
        )?;
        // `serverLevel.getDragonFight()`: бой есть только в Крае.
        if self.active_dim() == Dimension::End {
            let mut fight = self.dragon_fight.lock().unwrap();
            fight.crystals.push((pos, id));
            drop(fight);
            self.try_respawn_dragon();
        }
        Some(id)
    }

    /// `EndCrystal.hurtServer`: разбитый кристалл исчезает сразу и взрывается
    /// силой 6, если его разбил не взрыв. Дракона, которого он лечил, это
    /// ранит на 10 (`EnderDragon.onCrystalDestroyed`).
    pub(super) fn burst_crystals(&self) {
        let broken: Vec<_> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, e)| {
                e.mob.species == crate::mobs::Species::EndCrystal && e.mob.death_time > 0
            })
            .map(|(&id, e)| {
                let by = e.mob.last_hurt_by.map(|h| h.0);
                (id, e.mob.pos, e.mob.last_damage_kind, by)
            })
            .collect();
        for (id, pos, kind, by) in broken {
            let vandal = self.crystal_vandal(pos, by);
            self.remove_entity(id);
            self.dragon_fight
                .lock()
                .unwrap()
                .crystals
                .retain(|c| c.1 != id);
            {
                let mut mobs = self.sim().mobs.lock().unwrap();
                // `EnderDragon.onCrystalDestroyed`: больно только от того
                // кристалла, который его лечил.
                if let Some(d) = mobs
                    .values_mut()
                    .find(|d| d.mob.dragon_crystal == Some(id) && d.mob.alive())
                {
                    d.mob.dragon_head_hit = true;
                    let _ = crate::mobs::hurt(
                        &mut d.mob,
                        10.0,
                        crate::mobs::Source::at(pos, None).kind("minecraft:explosion"),
                        0.0,
                    );
                }
                // `DragonHoldingPatternPhase.onCrystalDestroyed`.
                for d in mobs.values_mut() {
                    if let Some(mind) = &mut d.mob.dragon {
                        mind.provoked = vandal;
                    }
                }
            }
            // `EndCrystal.kill` (`/kill`) убирает кристалл без взрыва.
            if kind.contains("explosion") || kind == "minecraft:generic_kill" {
                continue;
            }
            let token =
                self.blast_token(|| entity_events::mob_token(id, crate::mobs::Species::EndCrystal));
            if let Some((power, fire)) = self.prime_explosion(&token, 6.0, false) {
                entity_events::as_exploder(token, fire, || {
                    // `damageSources().explosion(кристалл, обидчик)`.
                    let kind = by.map(|_| Cause::Typed("minecraft:player_explosion"));
                    let who = by.map(|by| (by, false));
                    self.explode_full(
                        pos, power, false, fire, None, None, who, true, kind, None, None,
                    );
                });
            }
        }
    }

    /// `EnderDragonFight.tryRespawn`: после убийства дракона и четырёх
    /// кристаллов по сторонам центра (по 3 блока) дракон появляется снова.
    pub(super) fn try_respawn_dragon(&self) {
        if self.active_dim() != Dimension::End {
            return;
        }
        let (killed, crystals) = {
            let fight = self.dragon_fight.lock().unwrap();
            (fight.killed, fight.crystals.clone())
        };
        if !killed || crystals.len() < 4 {
            return;
        }
        let dirs = [[3, 0], [-3, 0], [0, 3], [0, -3]];
        let mut center = None;
        'outer: for &(pos, _) in &crystals {
            for d in dirs {
                let c = [pos[0] - d[0], pos[1], pos[2] - d[1]];
                let all = dirs.iter().all(|o| {
                    crystals
                        .iter()
                        .any(|(p, _)| *p == [c[0] + o[0], c[1], c[2] + o[1]])
                });
                if all {
                    center = Some(c);
                    break 'outer;
                }
            }
        }
        let Some(center) = center else {
            return;
        };
        let ids: Vec<i32> = crystals.iter().map(|(_, id)| *id).collect();
        let spawn = [
            f64::from(center[0]) + 0.5,
            128.0,
            f64::from(center[2]) + 0.5,
        ];
        {
            let mut fight = self.dragon_fight.lock().unwrap();
            fight.killed = false;
            fight.started = true;
            fight.crystals.clear();
            // `DragonRespawnAnimation`: 100 тиков лучей и взрывов кристаллов.
            fight.respawn_at = Some(self.game_time.load(Ordering::Relaxed) + 100);
            fight.respawn_pos = Some(spawn);
        }
        self.save_dragon_fight();
        for (pos, _) in &crystals {
            self.dragon_crystal_burst([
                f64::from(pos[0]) + 0.5,
                f64::from(pos[1]) + 0.5,
                f64::from(pos[2]) + 0.5,
            ]);
        }
        for id in ids {
            self.remove_entity(id);
        }
    }

    /// `DragonRespawnAnimation`: эффекты у кристалла при возрождении.
    pub(super) fn dragon_crystal_burst(&self, pos: [f64; 3]) {
        if let Some(&particle) = self
            .particle_types
            .lock()
            .unwrap()
            .get("minecraft:explosion_emitter")
        {
            self.hub.send(
                None,
                play::level_particles(
                    self.ids.level_particles,
                    particle,
                    false,
                    pos,
                    [0.0; 3],
                    0.0,
                    1,
                ),
            );
        }
        self.play_sound(
            None,
            "minecraft:block.end_portal.spawn",
            crate::sounds::BLOCKS,
            pos,
            1.0,
            1.0,
        );
    }

    /// Файл состояния боя (`started`/`killed`/`hasPreviouslyKilled`).
    pub(super) fn dragon_fight_path(&self) -> Option<std::path::PathBuf> {
        self.world_dir
            .as_deref()
            .map(|dir| dir.join("data").join("chunkwake_dragon_fight.dat"))
    }

    /// Сохранить состояние боя (`EnderDragonFight` в `level.dat`).
    pub(super) fn save_dragon_fight(&self) {
        let Some(path) = self.dragon_fight_path() else {
            return;
        };
        let (started, killed, previously) = {
            let fight = self.dragon_fight.lock().unwrap();
            (fight.started, fight.killed, fight.has_previously_killed)
        };
        let root = dragon_fight_nbt(started, killed, previously);
        if let Some(parent) = path.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            tracing::warn!("dragon fight {}: {error}", parent.display());
            return;
        }
        if let Err(error) = chunkwake_world::nbt::write_gzip_file(&path, &root) {
            tracing::warn!("dragon fight state: {error}");
        }
    }

    /// Прочитать состояние боя при старте сервера.
    pub(super) fn load_dragon_fight(&self, world_dir: &std::path::Path) {
        let path = world_dir.join("data").join("chunkwake_dragon_fight.dat");
        let Ok(Some(root)) = chunkwake_world::nbt::read_gzip_file(&path) else {
            return;
        };
        let (started, killed, previously) = parse_dragon_fight(&root);
        let mut fight = self.dragon_fight.lock().unwrap();
        fight.started = started;
        fight.killed = killed;
        fight.has_previously_killed = previously;
    }

    /// Появление дракона с активным боем (`EnderDragonFight.updateDragon`).
    pub(super) fn spawn_fight_dragon(&self, pos: [f64; 3]) -> Option<i32> {
        let id = self.spawn_mob(
            crate::mobs::Species::EnderDragon,
            pos,
            0.0,
            false,
            Some("TRIGGERED"),
        )?;
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            e.mob.dragon_phase = crate::mobs::DRAGON_HOLDING;
        }
        self.trigger_summoned_entity(pos, crate::mobs::Species::EnderDragon, 192.0);
        Some(id)
    }

    /// `EnderDragonFight.findOrCreateDragon`: первый тик Края поднимает бой —
    /// дракон в `(0, 128, 0)` и кристаллы на десяти шипах.
    pub(super) fn start_natural_end_fight(&self) {
        let has_crystals = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .values()
            .any(|e| e.mob.alive() && e.mob.species == crate::mobs::Species::EndCrystal);
        {
            let mut fight = self.dragon_fight.lock().unwrap();
            if fight.killed {
                return;
            }
            fight.started = true;
        }
        self.save_dragon_fight();
        if self.spawn_fight_dragon([0.5, 128.0, 0.5]).is_none() || has_crystals {
            return;
        }
        for pos in end_crystal_positions(self.seed) {
            let _ = self.spawn_mob_with(
                crate::mobs::Species::EndCrystal,
                pos,
                0.0,
                false,
                Some("STRUCTURE"),
                |m| {
                    m.no_gravity = true;
                    m.no_ai = true;
                    m.persistent = true;
                },
            );
        }
    }

    /// Тик анимации возрождения дракона (`EnderDragonFight.tick`).
    pub(super) fn tick_dragon_fight(&self) {
        if self.active_dim() != Dimension::End {
            return;
        }
        let now = self.game_time.load(Ordering::Relaxed);
        let (at, spawn, killed) = {
            let fight = self.dragon_fight.lock().unwrap();
            (fight.respawn_at, fight.respawn_pos, fight.killed)
        };
        if let (Some(at), Some(spawn)) = (at, spawn) {
            if now % 10 == 0 {
                if let Some(&particle) =
                    self.particle_types.lock().unwrap().get("minecraft:end_rod")
                {
                    self.hub.send(
                        None,
                        play::level_particles(
                            self.ids.level_particles,
                            particle,
                            false,
                            spawn,
                            [0.5; 3],
                            0.1,
                            8,
                        ),
                    );
                }
                self.play_sound(
                    None,
                    "minecraft:entity.ender_dragon.growl",
                    crate::sounds::HOSTILE,
                    spawn,
                    1.0,
                    0.8,
                );
            }
            if now >= at {
                {
                    let mut fight = self.dragon_fight.lock().unwrap();
                    fight.respawn_at = None;
                    fight.respawn_pos = None;
                    fight.started = true;
                }
                self.save_dragon_fight();
                self.spawn_fight_dragon(spawn);
            }
        }
        // `findOrCreateDragon`: в Крае без дракона бой поднимается снова
        // (например, дракон не сохранился при перезапуске).
        if !killed && at.is_none() {
            let occupied = self
                .sim()
                .mobs
                .lock()
                .unwrap()
                .values()
                .any(|e| e.mob.alive() && e.mob.species == crate::mobs::Species::EnderDragon);
            if !occupied {
                self.start_natural_end_fight();
            }
        }
    }
}
