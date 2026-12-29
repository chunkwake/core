//! Способности мобов: снаряды, луч, рёв, подарки.

use super::*;

/// Свободен ли отрезок: `shape` отдаёт коробки клетки.
pub(in crate::play) fn clear_way<'a>(
    from: [f64; 3],
    to: [f64; 3],
    shape: impl Fn([i32; 3]) -> &'a [[f64; 6]],
) -> bool {
    // `BlockGetter.traverseBlocks`: каждая клетка на пути ровно раз.
    let d: [f64; 3] = std::array::from_fn(|i| to[i] - from[i]);
    let mut cell = from.map(chunkwake_mechanics::tnt::floor);
    let last = to.map(chunkwake_mechanics::tnt::floor);
    let step = d.map(|v| if v > 0.0 { 1 } else { -1 });
    let mut next: [f64; 3] = std::array::from_fn(|i| {
        let edge = f64::from(cell[i] + i32::from(step[i] > 0));
        if d[i] == 0.0 {
            f64::INFINITY
        } else {
            (edge - from[i]) / d[i]
        }
    });
    loop {
        let blocked = shape(cell).iter().any(|b| {
            // Отрезок против коробки: общий промежуток по трём осям.
            let (mut enter, mut leave) = (0.0f64, 1.0f64);
            for i in 0..3 {
                let (lo, hi) = (f64::from(cell[i]) + b[i], f64::from(cell[i]) + b[i + 3]);
                if d[i] == 0.0 {
                    if from[i] <= lo || from[i] >= hi {
                        return false;
                    }
                    continue;
                }
                let (t1, t2) = ((lo - from[i]) / d[i], (hi - from[i]) / d[i]);
                enter = enter.max(t1.min(t2));
                leave = leave.min(t1.max(t2));
            }
            enter < leave
        });
        if blocked {
            return false;
        }
        if cell == last {
            return true;
        }
        let axis = (0..3)
            .min_by(|&a, &b| next[a].total_cmp(&next[b]))
            .unwrap_or(0);
        if next[axis] > 1.0 {
            return true;
        }
        cell[axis] += step[axis];
        next[axis] += 1.0 / d[axis].abs();
    }
}

#[own_unit]
impl PlayPlan {
    /// Прямая видимость (`ClipContext.Block.COLLIDER`): точки отрезка через
    /// каждые 0.2 блока не попадают в коробки коллизии. Стекло видимость
    /// закрывает, трава и цветы — нет.
    /// `ProjectileUtil.getEntityHitResult` для `PlayerPredicate.lookingAt`:
    /// имя сущности, на которую смотрит игрок (до 100 блоков, с проверкой
    /// линии видимости).
    pub(in crate::play) fn looking_at_entity(&self, uuid: Uuid) -> Option<&'static str> {
        let (feet, yaw, pitch) = self.player_at(uuid)?;
        let eye = eye_of(feet);
        let dir = crate::arrows::aim(f64::from(yaw), f64::from(pitch), 0.0);
        type LookMob = (i32, [f64; 3], (f64, f64), &'static str);
        let mobs: Vec<LookMob> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, e)| e.mob.alive())
            .map(|(&id, e)| (id, e.mob.pos, e.mob.size(), e.mob.species.name()))
            .collect();
        let mut best: Option<(f64, &'static str, [f64; 3], f64)> = None;
        for (_id, pos, size, name) in mobs {
            if let Some(t) = ray_aabb(eye, dir, pos, size, 1.0)
                && t <= 100.0
                && best.as_ref().is_none_or(|(bt, _, _, _)| t < *bt)
            {
                best = Some((t, name, pos, size.1));
            }
        }
        let (_, name, pos, height) = best?;
        let target = [pos[0], pos[1] + height * 0.85, pos[2]];
        self.with_world(|w| self.clear_line(w, eye, target))
            .then_some(name)
    }

    pub(in crate::play) fn clear_line(
        &self,
        w: &WorldView<'_>,
        from: [f64; 3],
        to: [f64; 3],
    ) -> bool {
        clear_way(from, to, |cell| self.shape_at(w.block(cell), cell))
    }

    /// `Entity.thunderHit` для мобов: 5 урона, огонь на 8 секунд,
    /// крипер заряжается. Область — `AABB(pos).inflate(3)` вверх до `y + 9`.
    pub(in crate::play) fn lightning_mobs(&self, at: [f64; 3], bolt: i32) {
        // `LightningBolt`: AABB x±3, y−3…+9, z±3.
        let lo = [at[0] - 3.0, at[1] - 3.0, at[2] - 3.0];
        let hi = [at[0] + 3.0, at[1] + 9.0, at[2] + 3.0];
        let touches = |pos: [f64; 3], (w, h): (f64, f64)| {
            let mlo = [pos[0] - w / 2.0, pos[1], pos[2] - w / 2.0];
            let mhi = [pos[0] + w / 2.0, pos[1] + h, pos[2] + w / 2.0];
            !(0..3).any(|k| mlo[k] >= hi[k] || mhi[k] <= lo[k])
        };
        let peaceful = self.difficulty().id() == 0;
        // Ответы плагинов — до замка: поджог и заряд крипера.
        let uncharged = self.lightning_replies(touches);
        let mut hits = Vec::new();
        let mut pigs = Vec::new();
        let mut conversions = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter_mut() {
                if !e.mob.alive() {
                    continue;
                }
                let mpos = e.mob.pos;
                if !touches(mpos, e.mob.size()) {
                    continue;
                }
                // `Pig.thunderHit`: вне мирной сложности — зомби-пиглин
                // вместо урона.
                if e.mob.species == Species::Pig && !peaceful {
                    pigs.push(id);
                    continue;
                }
                // `CopperGolem.thunderHit`: молния откатывает окисление на
                // одну стадию (кроме unaffected), один раз на молнию;
                // следующий таймер окисления сбрасывается.
                if e.mob.species == Species::CopperGolem && e.mob.golem_last_lightning != Some(bolt)
                {
                    e.mob.golem_last_lightning = Some(bolt);
                    if e.mob.weather_state != crate::mobs::WeatherState::Unaffected {
                        e.mob.weather_state = e.mob.weather_state.previous();
                        e.mob.next_weather_age = -1;
                    }
                }
                // `MushroomCow.thunderHit`: красный <-> бурый, раз на молнию.
                if e.mob.species == Species::Mooshroom
                    && e.mob.mooshroom_last_lightning != Some(bolt)
                {
                    e.mob.mooshroom_brown = !e.mob.mooshroom_brown;
                    e.mob.mooshroom_last_lightning = Some(bolt);
                    conversions.push((id, e.mob.pos));
                }
                if e.mob.species == Species::Mooshroom {
                    continue;
                }
                // `Turtle.thunderHit`: молния убивает черепаху без огня.
                let turtle = e.mob.species == Species::Turtle;
                let damage = if turtle { f32::MAX } else { 5.0 };
                let died = mb::hurt(
                    &mut e.mob,
                    damage,
                    mb::Source::of("minecraft:lightning_bolt"),
                    0.0,
                ) == Some(true);
                if !turtle {
                    // `Entity.thunderHit`: счётчик огня +1; на 8 секунд моба
                    // это не поджигает — `getFireImmuneTicks` у него 0.
                    e.environment.burning += 1;
                }
                if e.mob.species == Species::Creeper && !uncharged.contains(&id) {
                    e.mob.powered = true;
                }
                hits.push((id, mpos, died));
            }
        }
        for (id, pos) in conversions {
            self.play_sound(
                None,
                "minecraft:entity.mooshroom.convert",
                crate::sounds::NEUTRAL,
                pos,
                2.0,
                1.0,
            );
            self.refresh_mob_meta(id);
        }
        for (id, pos, died) in hits {
            self.show_hurt(id);
            self.refresh_mob(id);
            self.emit_vibration(pos, "minecraft:entity_damage");
            if died {
                self.emit_vibration(pos, "minecraft:entity_die");
            }
        }
        for id in pigs {
            self.lightning_pig(id);
        }
        // `Villager.thunderHit`: вне мирной — ведьма; в мирной и у
        // странствующего торговца — обычный `Entity.thunderHit` (5 урона).
        let struck: Vec<(i32, bool)> = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, v)| v.alive() && touches(v.pos, v.size()))
            .map(|(&id, v)| {
                (
                    id,
                    !peaceful && v.trader == super::villagers::TraderKind::Villager,
                )
            })
            .collect();
        for (id, convert) in struck {
            if convert {
                self.lightning_villager(id);
            } else {
                let blow = crate::play::villagers::Blow {
                    amount: 5.0,
                    kind: Some("minecraft:lightning_bolt"),
                    ..Default::default()
                };
                self.strike_villager(id, blow);
                self.ignite_villager(id, 160);
            }
        }
    }

    /// `Pig.thunderHit` → `convertTo(ZOMBIFIED_PIGLIN, single(this, false,
    /// true))`: без снаряжения свиньи, своё оружие
    /// (`populateDefaultEquipmentSlots`) и `setPersistenceRequired`.
    pub(super) fn lightning_pig(&self, id: i32) {
        if !self.zap_allowed(id, Species::ZombifiedPiglin) {
            return;
        }
        let Some(entry) = self.sim().mobs.lock().unwrap().remove(&id) else {
            return;
        };
        let mut rng = || rand::random::<f32>();
        let weapon = mb::random_equipment(Species::ZombifiedPiglin, 0, 0.0, &mut rng)
            .into_iter()
            .find_map(|(slot, name)| Some((slot, self.item_id(name)?)));
        self.transform(id, entry, "LIGHTNING", |old| {
            self.spawn_mob_final(
                Species::ZombifiedPiglin,
                old.pos,
                old.yaw,
                old.age < 0,
                Some("LIGHTNING"),
                false,
                |m| {
                    copy_conversion(old, m);
                    if let Some((slot, item)) = weapon {
                        m.set_item(slot, Some(Stack::new(item, 1)));
                    }
                    m.persistent = true;
                },
            )
        });
    }

    /// `Villager.thunderHit` → ведьма (`single(this, false, false)`),
    /// `finalizeSpawn(CONVERSION)`, `setPersistenceRequired`,
    /// `releaseAllPois` (его делает [`Self::remove_entity`]).
    pub(super) fn lightning_villager(&self, id: i32) {
        let Some((pos, yaw, name, no_ai)) = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .get(&id)
            .map(|v| (v.pos, v.yaw, v.custom_name.clone(), v.no_ai))
        else {
            return;
        };
        if !self.zap_allowed(id, Species::Witch) || !self.remove_entity(id) {
            return;
        }
        self.spawn_mob_final(
            Species::Witch,
            pos,
            yaw,
            false,
            Some("LIGHTNING"),
            false,
            |m| {
                m.custom_name = name;
                m.persistent = true;
                m.no_ai = no_ai;
                m.raider_can_join = true;
            },
        );
    }

    /// Удар моба по игроку (`Mob.doHurtTarget`): атрибут `attack_damage` со
    /// сложностью, затем отбрасывание 0.4 от моба (`LivingEntity.knockback`).
    /// Броню, сопротивление и событие урона плагинам считает сессия игрока.
    /// `AbstractSkeleton.performRangedAttack`: стрела от глаз (−0.1) в треть
    /// роста цели с поправкой на дальность, сила 1.6, разброс `14 − 4 × сложность`,
    /// урон `2 × сила лука + triangle(0.11 × сложность, 0.57425)`.
    ///
    /// `crossbow` — `CrossbowAttackMob.shootCrossbowProjectile`: тот же прицел
    /// и разброс, но урон стрелы обычный (2) и звук `item.crossbow.shoot`.
    pub(super) fn mob_shoot(&self, id: i32, target: Uuid, power: f32, crossbow: bool) {
        let Some((eye, pos, species, weapon)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.eye(), e.mob.pos, e.mob.species, e.mob.equipment[0]))
        else {
            return;
        };
        let Some((feet, height)) = self.shot_target(target) else {
            return;
        };
        // `CrossbowItem.performShooting`: без вложенного снаряда выстрела нет.
        let level = |name| {
            weapon.map_or(0, |w| {
                chunkwake_protocol::components::stack_level(w.extra, name)
            })
        };
        if crossbow && !self.set_mob_charge(id, None) {
            return;
        }
        let turns: &[f64] = if crossbow && level("minecraft:multishot") > 0 {
            &[0.0, 10.0, -10.0]
        } else {
            &[0.0]
        };
        let from = [eye[0], eye[1] - 0.1, eye[2]];
        let dx = feet[0] - from[0];
        let dy = feet[1] + height / 3.0 - from[1];
        let dz = feet[2] - from[2];
        let d = (dx * dx + dz * dz).sqrt();
        let difficulty = self.difficulty().id();
        let spread = f64::from(14 - i32::from(difficulty) * 4);
        let mut worn = 0;
        for (i, &turn) in turns.iter().enumerate() {
            let vel = crate::arrows::shoot(
                fan_out([dx, dy + d * 0.2, dz], turn),
                1.6,
                spread,
                rand::random(),
            );
            let mut arrow = crate::arrows::Arrow::flight(from, vel, false);
            let uuid = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.uuid);
            arrow.owner = uuid.map(Uuid::from_u128);
            arrow.left_owner = false;
            let triangle = f64::from(difficulty) * 0.11
                + 0.57425 * (rand::random::<f64>() - rand::random::<f64>());
            arrow.base_damage = if crossbow {
                2.0
            } else {
                f64::from(power) * 2.0 + triangle
            };
            // `Stray.getArrow`/`Bogged.getArrow`: замедление 30 с или яд 5 с.
            let tipped = match species {
                Species::Stray => Some(("minecraft:slowness", 600)),
                Species::Bogged => Some(("minecraft:poison", 100)),
                Species::Parched => Some(("minecraft:weakness", 600)),
                _ => None,
            };
            if let Some((name, duration)) = tipped {
                if let Some(effect) = self.survival.effects.get(name).copied() {
                    arrow.arrow_effect = Some((effect, 0, duration));
                }
                arrow.entity = Some("minecraft:tipped_arrow");
            }
            // `Pickup.DISALLOWED`: стрелу моба не подобрать.
            arrow.creative_only = true;
            arrow.weapon = weapon;
            if crossbow {
                arrow.pierce = level("minecraft:piercing");
                worn += 1;
            }
            if species == Species::WitherSkeleton
                || weapon.is_some_and(|w| {
                    chunkwake_protocol::components::stack_level(w.extra, "minecraft:flame") > 0
                })
            {
                arrow.fire_ticks = crate::arrows::FLAME_FIRE_TICKS;
            }
            let shot = self.hold_shot(arrow);
            if self.shoot_bow_cancelled(id, species, power, weapon, shot) {
                self.drop_shot(shot);
                break;
            }
            self.release_shot(shot, self.survival.arrow_entity_type);
            self.play_sound(
                None,
                match species {
                    _ if crossbow => "minecraft:item.crossbow.shoot",
                    _ => "minecraft:entity.skeleton.shoot",
                },
                crate::sounds::HOSTILE,
                pos,
                1.0,
                if crossbow {
                    crate::play::ranged::crossbow_pitch(i)
                } else {
                    1.0 / (rand::random::<f32>() * 0.4 + 0.8)
                },
            );
        }
        if worn > 0 {
            self.wear_mob(id, 0, worn);
        }
    }

    /// `ShootTongue`: звук едет вместе с лягушкой.
    pub(super) fn frog_sound(&self, id: i32, name: &str) {
        self.play_entity_sound(id, name, crate::sounds::NEUTRAL, 2.0, 1.0);
    }

    /// `FrogVariants.selectVariantToSpawn` по биому точки.
    pub(super) fn frog_variant_at(&self, pos: [f64; 3]) -> u8 {
        let biome = self.biome_name_at(pos.map(|v| v.floor() as i32));
        let tag = |name: &str| {
            let set = self.survival.biome_tags.get(name);
            biome
                .as_ref()
                .is_some_and(|b| set.is_some_and(|s| s.contains(b.as_str())))
        };
        mb::frog_variant_for_biome(
            tag("minecraft:spawns_cold_variant_frogs"),
            tag("minecraft:spawns_warm_variant_frogs"),
        )
    }

    /// Вложить снаряд в арбалет моба или вынуть его; `false` — вынимать
    /// нечего. Клиенту уходит новый предмет: по нему он рисует тетиву.
    fn set_mob_charge(&self, id: i32, load: Option<Stack>) -> bool {
        let shown = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(bow) = mobs.get_mut(&id).and_then(|e| e.mob.equipment[0].as_mut()) else {
                return false;
            };
            let empty = chunkwake_protocol::components::get(bow.extra)
                .charged
                .is_empty();
            if empty != load.is_some() {
                return false;
            }
            bow.extra =
                crate::play::item_info::charged_extra(bow.extra, load.into_iter().collect());
            *bow
        };
        self.hub.send_about(
            id,
            play::set_equipment(self.ids.set_equipment, id, &[(0, Some(shown))]),
        );
        true
    }

    /// `CrossbowItem.onUseTick` у моба: щелчки тетивы и готовый заряд.
    pub(super) fn mob_crossbow(&self, id: i32, pull: mb::goals::CrossbowPull) {
        let Some((pos, species, bow)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .and_then(|e| Some((e.mob.pos, e.mob.species, e.mob.equipment[0]?)))
        else {
            return;
        };
        if pull == mb::goals::CrossbowPull::Loaded {
            let Some(arrow) = self.item_id("minecraft:arrow") else {
                return;
            };
            let token = super::super::entity_events::mob_token(id, species);
            if self.crossbow_load(&token, "HAND", bow).is_none()
                || !self.set_mob_charge(id, Some(Stack::new(arrow, 1)))
            {
                return;
            }
        }
        self.crossbow_sound(pos, bow, pull, crate::sounds::HOSTILE);
    }

    /// `Llama.spit`: `LlamaSpit` из пасти (смещение по `yaw`), скорость
    /// `(dx, dy + d·0.2, dz)` с силой 1.5 и разбросом 10, звук `entity.llama.spit`.
    pub(super) fn mob_llama_spit(&self, id: i32, target: Uuid) {
        let data = self.sim().mobs.lock().unwrap().get(&id).map(|e| {
            let m = &e.mob;
            (m.pos, m.eye(), m.yaw, m.uuid, m.size().0)
        });
        let Some((pos, eye, yaw, uuid, width)) = data else {
            return;
        };
        let target_pos = if let Some(p) = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&target)
            .map(|p| (p.pos, mb::PLAYER_SIZE.1))
        {
            Some(p)
        } else {
            self.sim()
                .mobs
                .lock()
                .unwrap()
                .values()
                .find(|e| e.mob.uuid == target.as_u128())
                .map(|e| (e.mob.pos, e.mob.size().1))
        };
        let Some((feet, height)) = target_pos else {
            return;
        };
        let yaw = f64::from(yaw * 0.017453292f32);
        let (sin, cos) = (
            f64::from(chunkwake_worldgen::carver::sin(yaw)),
            f64::from(chunkwake_worldgen::carver::cos(yaw)),
        );
        let from = [
            pos[0] - (width + 1.0) * 0.5 * sin,
            eye[1] - 0.1,
            pos[2] + (width + 1.0) * 0.5 * cos,
        ];
        let dx = feet[0] - from[0];
        let dy = feet[1] + height / 3.0 - from[1];
        let dz = feet[2] - from[2];
        let d = (dx * dx + dz * dz).sqrt();
        let vel = crate::arrows::shoot([dx, dy + d * 0.2, dz], 1.5, 10.0, rand::random());
        let mut arrow = crate::arrows::Arrow::flight(from, vel, true);
        arrow.thrown_kind = Some(crate::arrows::ThrownKind::LlamaSpit);
        arrow.owner = Some(Uuid::from_u128(uuid));
        arrow.left_owner = false;
        let ty = self
            .survival
            .entity_types
            .get("minecraft:llama_spit")
            .copied()
            .unwrap_or(self.survival.arrow_entity_type);
        self.launch(ty, arrow);
        self.play_sound(
            None,
            "minecraft:entity.llama.spit",
            crate::sounds::NEUTRAL,
            from,
            1.0,
            1.0,
        );
    }

    /// `AbstractSchoolingFish.addFollowers`: свободные рыбы встают за вожаком.
    pub(super) fn join_school(&self, leader: i32, joined: &[i32]) {
        let mut mobs = self.sim().mobs.lock().unwrap();
        // Вожак сам за кем-то поплыл или исчез в этом же тике.
        if mobs
            .get(&leader)
            .is_none_or(|e| e.mob.school_leader.is_some_and(|l| mobs.contains_key(&l)))
        {
            for id in joined {
                if let Some(e) = mobs.get_mut(id)
                    && e.mob.school_leader == Some(leader)
                {
                    e.mob.school_leader = None;
                }
            }
            return;
        }
        for id in joined {
            let free = mobs.get(id).is_some_and(|e| {
                e.mob
                    .school_leader
                    .is_none_or(|l| l == leader || !mobs.contains_key(&l))
            });
            if free && let Some(e) = mobs.get_mut(id) {
                e.mob.school_leader = Some(leader);
            }
        }
        let size = mobs
            .values()
            .filter(|e| e.mob.school_leader == Some(leader))
            .count() as i32;
        if let Some(e) = mobs.get_mut(&leader) {
            e.mob.school_size = 1 + size;
        }
    }

    /// `DolphinSwimToTreasureGoal.start`: ближайшие руины или корабль в 50
    /// чанках. Не нашлось — дельфин забывает про рыбу.
    pub(super) fn dolphin_treasure(&self, id: i32) {
        let at = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
        let Some(at) = at.map(|p| p.map(|v| v.floor() as i32)) else {
            return;
        };
        let found = ["#minecraft:ocean_ruin", "#minecraft:shipwreck"]
            .iter()
            .filter_map(|tag| self.locate_structure(tag, at))
            .filter(|p| (p[0] - at[0]).abs().max((p[2] - at[2]).abs()) <= 50 * 16)
            .min_by_key(|p| {
                let d = |i: usize| i64::from(p[i] - at[i]);
                d(0) * d(0) + d(2) * d(2)
            });
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            e.mob.treasure = found;
            e.mob.got_fish = found.is_some();
        }
        if found.is_some() {
            self.hub
                .send_about(id, inv::entity_event(self.ids.entity_event, id, 38));
        }
    }

    /// `Llama.joinCaravan`: у головы каравана появляется хвост, у ламы — голова.
    pub(in crate::play) fn llama_join_caravan(&self, id: i32, head: i32) {
        let mut mobs = self.sim().mobs.lock().unwrap();
        if !mobs.contains_key(&id) || !mobs.contains_key(&head) {
            return;
        }
        if let Some(e) = mobs.get_mut(&id) {
            e.mob.caravan_head = Some(head);
        }
        if let Some(e) = mobs.get_mut(&head) {
            e.mob.caravan_tail = Some(id);
        }
    }

    /// `Mob.aiStep` → `pickUpItem`: взять предмет из рамки и надеть, если он
    /// лучше текущего. Стек из нескольких предметов не трогаем.
    /// `SulfurCube.pickUpItem`: один проглатываемый предмет в слот тела.
    pub(super) fn sulfur_swallow_drop(
        &self,
        id: i32,
        item_id: i32,
        stack: Stack,
        item_name: &str,
    ) -> bool {
        let ready = self.sim().mobs.lock().unwrap().get(&id).is_some_and(|e| {
            e.mob.sulfur_can_pick_up()
                && e.mob.sulfur.pickup_timer <= 0
                && mb::sulfur::can_swallow(item_name, &self.survival.item_tags)
        });
        if !ready {
            return false;
        }
        let taken = {
            let mut dropped = self.sim().dropped.lock().unwrap();
            let Some(d) = dropped.get_mut(&item_id) else {
                return false;
            };
            if !d.free_for_mobs() || d.stack.item != stack.item || d.stack.count < 1 {
                return false;
            }
            let one = Stack {
                count: 1,
                ..d.stack
            };
            if d.stack.count > 1 {
                d.stack.count -= 1;
                let rest = d.stack;
                self.hub.send_about(
                    item_id,
                    chunkwake_protocol::inventory::set_entity_item(
                        self.ids.set_entity_data,
                        item_id,
                        Some(rest),
                    ),
                );
            } else {
                dropped.remove(&item_id);
                self.hub.remove_tracked(&[item_id]);
            }
            one
        };
        let pos = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&id) else {
                return false;
            };
            e.mob.body_armor = Some(taken);
            self.sulfur_refresh(&mut e.mob, Some(item_name));
            e.mob.pos
        };
        self.hub.send_about(
            item_id,
            chunkwake_protocol::inventory::take_item_entity(
                self.ids.take_item_entity,
                item_id,
                id,
                1,
            ),
        );
        self.play_sound(
            None,
            mb::sulfur::SULFUR_SOUND_ABSORB,
            crate::sounds::NEUTRAL,
            pos,
            1.0,
            1.0,
        );
        self.sulfur_sync_body(id);
        self.mark_drops_dirty();
        self.mark_work();
        true
    }

    pub(super) fn mob_pickup(&self, id: i32, item_id: i32) {
        let Some((stack, delay)) = self
            .sim()
            .dropped
            .lock()
            .unwrap()
            .get(&item_id)
            .map(|d| (d.stack, u32::from(!d.free_for_mobs())))
        else {
            return;
        };
        if delay > 0 {
            return;
        }
        let item_name = self.item_name(stack.item).to_owned();
        let piglin = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .is_some_and(|e| e.mob.piglin_wants_item(&item_name));
        if piglin {
            // `PiglinAi.pickUpItem`: слиток берётся по одному, кладётся в
            // левую руку и запускает любование (119 тиков до бартера).
            if !self.vars.flag("mob_griefing") {
                return;
            }
            if self.mob_pickup_cancelled(id, item_id, stack.count - 1) {
                return;
            }
            let taken_owner = {
                let mut dropped = self.sim().dropped.lock().unwrap();
                let Some(d) = dropped.get_mut(&item_id) else {
                    return;
                };
                if !d.free_for_mobs() {
                    return;
                }
                let owner = d.owner;
                if d.stack.count > 1 {
                    d.stack.count -= 1;
                    let rest = d.stack;
                    self.hub.send_about(
                        item_id,
                        chunkwake_protocol::inventory::set_entity_item(
                            self.ids.set_entity_data,
                            item_id,
                            Some(rest),
                        ),
                    );
                } else {
                    dropped.remove(&item_id);
                    self.hub.remove_tracked(&[item_id]);
                }
                owner
            };
            let pos = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id) else {
                    return;
                };
                e.mob.set_item(1, Some(Stack { count: 1, ..stack }));
                e.mob.piglin_admiring = crate::mobs::PIGLIN_ADMIRE_TICKS;
                e.mob.nav.stop();
                e.mob.target = None;
                e.mob.pos
            };
            let one = Stack { count: 1, ..stack };
            self.hub.send_about(
                item_id,
                chunkwake_protocol::inventory::take_item_entity(
                    self.ids.take_item_entity,
                    item_id,
                    id,
                    1,
                ),
            );
            self.hub.send_about(
                id,
                play::set_equipment(self.ids.set_equipment, id, &[(5, Some(one))]),
            );
            self.play_sound(
                None,
                "minecraft:entity.piglin.admiring_item",
                crate::sounds::NEUTRAL,
                pos,
                1.0,
                1.0,
            );
            self.refresh_mob(id);
            self.mark_drops_dirty();
            self.mark_work();
            if let Some(owner) = taken_owner {
                self.advancement_thrown_item_picked_up_by_entity(
                    Uuid::from_u128(owner),
                    "minecraft:piglin",
                    false,
                    Some(&item_name),
                );
            }
            return;
        }
        if self.sulfur_swallow_drop(id, item_id, stack, &item_name) {
            return;
        }
        let tagged = |tag: &str| {
            self.survival
                .item_tags
                .get(tag)
                .is_some_and(|t| t.contains(item_name.as_str()))
        };
        let Some((species, baby, riding, worn, chances, mob_pos)) =
            self.sim().mobs.lock().unwrap().get(&id).map(|e| {
                (
                    e.mob.species,
                    e.mob.is_baby(),
                    e.vehicle.is_some(),
                    e.mob.equipment,
                    e.mob.drop_chances,
                    e.mob.pos,
                )
            })
        else {
            return;
        };
        // `wantsToPickUp` и `canHoldItem` видов.
        let zombie = matches!(
            species,
            Species::Zombie
                | Species::Husk
                | Species::Drowned
                | Species::ZombieVillager
                | Species::Frostbite
        );
        let skeleton = matches!(
            species,
            Species::Skeleton
                | Species::Stray
                | Species::Bogged
                | Species::Parched
                | Species::WitherSkeleton
        );
        if zombie && item_name == "minecraft:glow_ink_sac"
            || (skeleton || species == Species::Drowned) && tagged("minecraft:spears")
            || zombie && baby && riding && tagged("minecraft:eggs")
        {
            return;
        }
        let favourite = match species {
            Species::Drowned => "minecraft:drowned_preferred_weapons",
            Species::Frostbite => "minecraft:frostbite_preferred_weapons",
            Species::Pillager => "minecraft:pillager_preferred_weapons",
            Species::Piglin if !baby => "minecraft:piglin_preferred_weapons",
            _ if skeleton => "minecraft:skeleton_preferred_weapons",
            _ => "",
        };
        let gear = |s: &Stack| {
            let info = self.survival.items.get(s.item as usize);
            let name = self.item_name(s.item);
            let extra = chunkwake_protocol::components::get(s.extra);
            Gear {
                preferred: self
                    .survival
                    .item_tags
                    .get(favourite)
                    .is_some_and(|t| t.contains(name)),
                attack: info.map_or(0.0, |i| i.attack),
                armor: info.map_or(0.0, |i| i.armor),
                toughness: info.map_or(0.0, |i| i.toughness),
                enchantments: extra.enchantments.len(),
                damage: s.damage,
                named: extra.custom_name.is_some(),
                bound: chunkwake_protocol::components::stack_level(
                    s.extra,
                    "minecraft:binding_curse",
                ) > 0,
            }
        };
        let Some(info) = self.survival.items.get(stack.item as usize) else {
            return;
        };
        let Some(mut slot) = pickup_slot(info.equip) else {
            return;
        };
        if !pickup_better(slot, gear(&stack), worn[slot].as_ref().map(gear)) {
            // Негодную броню моб возьмёт в пустую руку.
            if slot < 2 || worn[0].is_some() {
                return;
            }
            slot = 0;
        }
        // `EquipmentSlot.limit`: на тело — одна штука, в руку — вся стопка.
        let taken = Stack {
            count: if slot < 2 { stack.count } else { 1 },
            ..stack
        };
        let rest = stack.count - taken.count;
        if self.mob_pickup_cancelled(id, item_id, rest) {
            return;
        }
        {
            let mut dropped = self.sim().dropped.lock().unwrap();
            let Some(d) = dropped.get_mut(&item_id) else {
                return;
            };
            if rest > 0 {
                d.stack.count = rest;
                let left = d.stack;
                self.hub.send_about(
                    item_id,
                    chunkwake_protocol::inventory::set_entity_item(
                        self.ids.set_entity_data,
                        item_id,
                        Some(left),
                    ),
                );
            } else {
                dropped.remove(&item_id);
            }
        }
        // Прежний предмет падает по своему шансу.
        if let Some(old) = worn[slot]
            && (rand::random::<f32>() - 0.1).max(0.0) < chances[slot]
        {
            self.drop_item(mob_pos, popped(), old, items::BLOCK_DELAY);
        }
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            e.mob.equipment[slot] = Some(taken);
            // `setItemSlotAndDropWhenKilled`: подобранное выпадает всегда.
            e.mob.drop_chances[slot] = 2.0;
            e.mob.persistent = true;
        }
        self.hub.send_about(
            item_id,
            chunkwake_protocol::inventory::take_item_entity(
                self.ids.take_item_entity,
                item_id,
                id,
                taken.count,
            ),
        );
        let network = mb::EQUIPMENT_SLOTS[slot].1;
        self.hub.send_about(
            id,
            play::set_equipment(self.ids.set_equipment, id, &[(network, Some(taken))]),
        );
        if rest == 0 {
            self.hub.remove_tracked(&[item_id]);
        }
        self.mark_drops_dirty();
        self.mark_work();
    }

    /// `Zombie.hurtServer`: на сложной сложности зовёт одно подкрепление
    /// в 7..40 блоках, не ближе 7 блоков к игроку.
    pub(super) fn zombie_reinforcements(&self, id: i32, attacker: Uuid) {
        if self.difficulty() != Difficulty::Hard || !self.vars.flag("spawn_monsters") {
            return;
        }
        let Some((species, base, caller_chance)) =
            self.sim().mobs.lock().unwrap().get(&id).map(|e| {
                (
                    e.mob.species,
                    e.mob.pos.map(|v| v.floor() as i32),
                    e.mob.reinforcement_chance,
                )
            })
        else {
            return;
        };
        let mut spawned = false;
        for _ in 0..50 {
            let pos = [
                base[0] + reinforcement_offset(rand::random(), rand::random()),
                base[1] + reinforcement_offset(rand::random(), rand::random()),
                base[2] + reinforcement_offset(rand::random(), rand::random()),
            ];
            if !self.place_fits(species, pos) {
                continue;
            }
            let origin = [
                f64::from(pos[0]) + 0.5,
                f64::from(pos[1]),
                f64::from(pos[2]) + 0.5,
            ];
            let near_player = self.hub.players.lock().unwrap().values().any(|p| {
                let d = [
                    p.pos[0] - origin[0],
                    p.pos[1] - origin[1],
                    p.pos[2] - origin[2],
                ];
                d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < 49.0
            });
            if near_player {
                continue;
            }
            let Some(_) =
                self.spawn_mob_with(species, origin, 0.0, false, Some("REINFORCEMENT"), |m| {
                    m.target = Some(attacker.as_u128());
                    m.reinforcement_chance =
                        reinforcement_chance_after_spawn(m.reinforcement_chance);
                })
            else {
                continue;
            };
            spawned = true;
            break;
        }
        if spawned && let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            e.mob.reinforcement_chance = reinforcement_chance_after_spawn(caller_chance);
        }
    }

    /// `Llama.leaveCaravan`: снять связи, если хвост всё ещё указывает на ламу.
    pub(in crate::play) fn llama_leave_caravan(&self, id: i32, head: i32) {
        let mut mobs = self.sim().mobs.lock().unwrap();
        if let Some(e) = mobs.get_mut(&id)
            && e.mob.caravan_head == Some(head)
        {
            e.mob.caravan_head = None;
        }
        if let Some(e) = mobs.get_mut(&head)
            && e.mob.caravan_tail == Some(id)
        {
            e.mob.caravan_tail = None;
        }
    }

    /// `Blaze.BlazeAttackGoal`: `SmallFireball` в цель со случайным
    /// отклонением `triangle(2.297 · sqrt(distance) / 2)`, стартовая скорость
    /// `0.1`, событие `1018`; урон 5 и поджог 5 с обрабатывает снаряд.
    pub(super) fn mob_blaze_fireball(&self, id: i32, target: Uuid) {
        let Some((from, uuid)) = self.sim().mobs.lock().unwrap().get(&id).map(|e| {
            let m = &e.mob;
            (
                [m.pos[0], m.pos[1] + m.size().1 / 2.0 + 0.5, m.pos[2]],
                m.uuid,
            )
        }) else {
            return;
        };
        let Some(feet) = self.hub.players.lock().unwrap().get(&target).map(|p| p.pos) else {
            return;
        };
        let dx = feet[0] - from[0];
        let dy = feet[1] + mb::PLAYER_SIZE.1 / 2.0 - from[1];
        let dz = feet[2] - from[2];
        let d2 = dx * dx + dy * dy + dz * dz;
        let spread = 2.297 * d2.sqrt().sqrt() * 0.5;
        let noise = || (rand::random::<f64>() - rand::random::<f64>()) * spread;
        let dir = [dx + noise(), dy, dz + noise()];
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2])
            .max(1e-9)
            .sqrt();
        let vel = [dir[0] / len * 0.1, dir[1] / len * 0.1, dir[2] / len * 0.1];
        let mut arrow = crate::arrows::Arrow::flight(from, vel, false);
        arrow.thrown_kind = Some(crate::arrows::ThrownKind::SmallFireball);
        arrow.owner = Some(Uuid::from_u128(uuid));
        arrow.creative_only = true;
        arrow.base_damage = 5.0;
        let ty = self
            .survival
            .entity_types
            .get("minecraft:small_fireball")
            .copied()
            .unwrap_or(self.survival.arrow_entity_type);
        self.launch(ty, arrow);
        let at = [
            from[0].floor() as i32,
            from[1].floor() as i32,
            from[2].floor() as i32,
        ];
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 1018, at, 0, false),
        );
    }

    /// `Ghast.GhastShootFireballGoal`: большой огненный шар из точки
    /// `ghast + view · 4` по направлению к середине цели, событие `1016`.
    pub(super) fn mob_ghast_fireball(&self, id: i32, target: Uuid) {
        let Some((yaw, pitch, uuid, pos, height)) =
            self.sim().mobs.lock().unwrap().get(&id).map(|e| {
                let m = &e.mob;
                (m.yaw, m.pitch, m.uuid, m.pos, m.size().1)
            })
        else {
            return;
        };
        let Some(feet) = self.hub.players.lock().unwrap().get(&target).map(|p| p.pos) else {
            return;
        };
        let view = crate::arrows::aim(f64::from(yaw), f64::from(pitch), 0.0);
        let from = [
            pos[0] + view[0] * 4.0,
            pos[1] + height * 0.5 + 0.5,
            pos[2] + view[2] * 4.0,
        ];
        let dx = feet[0] - from[0];
        let dy = feet[1] + mb::PLAYER_SIZE.1 / 2.0 - from[1];
        let dz = feet[2] - from[2];
        let len = (dx * dx + dy * dy + dz * dz).max(1e-9).sqrt();
        let vel = [dx / len * 0.1, dy / len * 0.1, dz / len * 0.1];
        let mut arrow = crate::arrows::Arrow::flight(from, vel, false);
        arrow.thrown_kind = Some(crate::arrows::ThrownKind::LargeFireball);
        arrow.owner = Some(Uuid::from_u128(uuid));
        arrow.creative_only = true;
        let ty = self
            .survival
            .entity_types
            .get("minecraft:fireball")
            .copied()
            .unwrap_or(self.survival.arrow_entity_type);
        self.launch(ty, arrow);
        let at = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 1016, at, 0, false),
        );
    }

    /// `Shulker.ShulkerAttackGoal`: снаряд из центра рамки, звук выстрела.
    pub(super) fn mob_shulker_bullet(&self, id: i32, target: Uuid) {
        let Some((from, uuid, pos, attach)) = self.sim().mobs.lock().unwrap().get(&id).map(|e| {
            let m = &e.mob;
            (
                [m.pos[0], m.pos[1] + m.size().1 / 2.0, m.pos[2]],
                m.uuid,
                m.pos,
                m.shulker_attach,
            )
        }) else {
            return;
        };
        let target_pos =
            if let Some(pos) = self.hub.players.lock().unwrap().get(&target).map(|p| p.pos) {
                Some((pos, mb::PLAYER_SIZE.1))
            } else {
                self.sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .values()
                    .find(|e| e.mob.uuid == target.as_u128() && e.mob.alive())
                    .map(|e| (e.mob.pos, e.mob.size().1))
            };
        let Some((feet, height)) = target_pos else {
            return;
        };
        let goal = [feet[0], feet[1] + height / 2.0, feet[2]];
        let mut arrow = crate::arrows::Arrow::flight(from, [0.0; 3], true);
        arrow.thrown_kind = Some(crate::arrows::ThrownKind::ShulkerBullet);
        arrow.homing = Some(target);
        // `selectNextMoveDirection`: ось крепления шалкера задаёт первую ось.
        arrow.move_axis = match attach {
            0 | 1 => 1,
            2 | 3 => 2,
            _ => 0,
        };
        let d = [goal[0] - from[0], goal[1] - from[1], goal[2] - from[2]];
        let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).max(1e-9).sqrt();
        arrow.target_delta = [d[0] / l * 0.15, d[1] / l * 0.15, d[2] / l * 0.15];
        arrow.flight_steps = 10 + rand::random::<i32>().rem_euclid(5) * 10;
        // Снаряд рождается в рамке шалкера: владельца не задевает.
        arrow.left_owner = false;
        arrow.owner = Some(Uuid::from_u128(uuid));
        arrow.creative_only = true;
        let ty = self
            .survival
            .entity_types
            .get("minecraft:shulker_bullet")
            .copied()
            .unwrap_or(self.survival.arrow_entity_type);
        self.launch(ty, arrow);
        self.play_sound(
            None,
            "minecraft:entity.shulker.shoot",
            crate::sounds::HOSTILE,
            pos,
            1.0,
            1.0,
        );
    }

    /// `Level.addParticle(BlockParticleOption(BLOCK, state), …)`: облако
    /// частиц блока в точке `pos` с разбросом/скоростью `delta`.
    pub(super) fn breeze_block_particles(
        &self,
        at: [i32; 3],
        pos: [f64; 3],
        delta: [f32; 3],
        count: i32,
    ) {
        let Some(state) = self.block_state_at(at) else {
            return;
        };
        let name = self.state_name(state);
        if name.ends_with(":air")
            || matches!(
                name,
                "minecraft:barrier" | "minecraft:light" | "minecraft:structure_void"
            )
        {
            return;
        }
        let Some(particle) = self.particle_id("minecraft:block") else {
            return;
        };
        let mut body = chunkwake_protocol::Writer::new();
        body.var_int(state as i32);
        self.hub.send(
            None,
            play::level_particles_with(
                self.ids.level_particles,
                particle,
                Some(&body.buf),
                false,
                pos,
                delta,
                0.0,
                count,
            ),
        );
    }

    /// `Breeze.emitGroundParticles`: частицы блока под ногами (пассажир — нет).
    pub(super) fn breeze_ground_particles(&self, id: i32, count: i32) {
        let info = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.pos, e.vehicle.is_none()));
        let Some((pos, free)) = info else {
            return;
        };
        if !free {
            return;
        }
        let at = [
            pos[0].floor() as i32,
            (pos[1] - 0.1).floor() as i32,
            pos[2].floor() as i32,
        ];
        self.breeze_block_particles(at, pos, [0.0; 3], count);
    }

    /// `Breeze.emitJumpTrailParticles`: 3 частицы блока в точке
    /// `pos + delta + (0, 0.1, 0)` со скоростью прыжка.
    pub(super) fn breeze_jump_trail(&self, id: i32) {
        let info = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.pos, e.mob.vel, e.vehicle.is_none()));
        let Some((pos, vel, free)) = info else {
            return;
        };
        if !free {
            return;
        }
        let at = [
            pos[0].floor() as i32,
            (pos[1] - 0.1).floor() as i32,
            pos[2].floor() as i32,
        ];
        let delta = [vel[0] as f32, vel[1] as f32, vel[2] as f32];
        self.breeze_block_particles(
            at,
            [pos[0] + vel[0], pos[1] + vel[1] + 0.1, pos[2] + vel[2]],
            delta,
            3,
        );
    }

    /// `Breeze.playWhirlSound`: привязанный к сущности звук для следящих.
    pub(super) fn breeze_whirl(&self, id: i32) {
        self.play_entity_sound(
            id,
            "minecraft:entity.breeze.whirl",
            crate::sounds::HOSTILE,
            0.2 + rand::random::<f32>() * 0.8,
            0.4 + rand::random::<f32>() * 0.7,
        );
    }

    /// `Breeze.Shoot`: ветряной заряд из глаз в цель.
    pub(super) fn mob_breeze_wind_charge(&self, id: i32, target: Uuid) {
        let Some((from, uuid, pos)) = self.sim().mobs.lock().unwrap().get(&id).map(|e| {
            let m = &e.mob;
            (m.eye(), m.uuid, m.pos)
        }) else {
            return;
        };
        let Some(feet) = self.hub.players.lock().unwrap().get(&target).map(|p| p.pos) else {
            return;
        };
        let dx = feet[0] - from[0];
        let dy = feet[1] + mb::PLAYER_SIZE.1 / 2.0 - from[1];
        let dz = feet[2] - from[2];
        let len = (dx * dx + dy * dy + dz * dz).max(1e-9).sqrt();
        let vel = [dx / len, dy / len, dz / len];
        let mut arrow = crate::arrows::Arrow::flight(from, vel, true);
        arrow.thrown_kind = Some(crate::arrows::ThrownKind::WindCharge);
        arrow.owner = Some(Uuid::from_u128(uuid));
        arrow.creative_only = true;
        arrow.entity = Some("minecraft:breeze_wind_charge");
        arrow.blast = Some((crate::play::explosions::BREEZE_WIND_RADIUS, false));
        let ty = self
            .survival
            .entity_types
            .get("minecraft:breeze_wind_charge")
            .copied()
            .unwrap_or(self.survival.arrow_entity_type);
        self.launch(ty, arrow);
        self.play_sound(
            None,
            "minecraft:entity.breeze.shoot",
            crate::sounds::HOSTILE,
            pos,
            1.0,
            1.0,
        );
    }

    /// `Guardian.setActiveAttackTarget`: id цели в метаданных 17 и событие
    /// `21` (звук луча) при включении.
    pub(super) fn mob_guardian_target(&self, id: i32, target: Option<Uuid>) {
        let target_id = target
            .and_then(|u| {
                self.hub
                    .players
                    .lock()
                    .unwrap()
                    .get(&u)
                    .map(|p| p.entity_id)
            })
            .unwrap_or(0);
        let changed = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get_mut(&id)
            .is_some_and(|e| {
                let changed = e.mob.guardian_target_id != target_id;
                e.mob.guardian_target_id = target_id;
                changed
            });
        if !changed {
            return;
        }
        self.refresh_mob(id);
        if target_id != 0 {
            self.hub
                .send_about(id, inv::entity_event(self.ids.entity_event, id, 21));
        }
    }

    /// `SnowGolem.performRangedAttack`: снежок из глаз со скоростью 1.6 и
    /// разбросом 12; звук `entity.snow_golem.shoot`.
    pub(super) fn mob_snowball(&self, id: i32, target: Uuid) {
        let Some((eye, uuid)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.eye(), e.mob.uuid))
        else {
            return;
        };
        let target_eye = {
            let players = self.hub.players.lock().unwrap();
            if let Some(p) = players.get(&target) {
                [p.pos[0], p.pos[1] + mb::PLAYER_EYE, p.pos[2]]
            } else {
                drop(players);
                match self
                    .sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .values()
                    .find(|e| e.mob.uuid == target.as_u128())
                {
                    Some(e) => e.mob.eye(),
                    None => return,
                }
            }
        };
        let from = [eye[0], eye[1] - 0.1, eye[2]];
        let dir = [
            target_eye[0] - from[0],
            target_eye[1] - 1.1 - from[1],
            target_eye[2] - from[2],
        ];
        let vel = crate::arrows::shoot(
            dir,
            1.6,
            12.0,
            [rand::random(), rand::random(), rand::random()],
        );
        let mut snowball = crate::arrows::Arrow::flight(from, vel, true);
        snowball.thrown_kind = Some(crate::arrows::ThrownKind::Snowball);
        snowball.owner = Some(Uuid::from_u128(uuid));
        self.launch(self.survival.snowball_entity_type, snowball);
        self.play_sound(
            None,
            "minecraft:entity.snow_golem.shoot",
            crate::sounds::NEUTRAL,
            eye,
            1.0,
            0.4 / (rand::random::<f32>() * 0.4 + 0.8),
        );
    }

    /// `RangedZombie.performRangedAttack` обмороженного: шар из-под глаз в
    /// треть роста цели, сила 1.6, разброс `14 − 4 × сложность`, взмах рукой.
    pub(super) fn mob_ice_ball(&self, id: i32, target: Uuid) {
        let Some((eye, uuid, held)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.eye(), e.mob.uuid, e.mob.equipment[0]))
        else {
            return;
        };
        let Some((feet, height)) = self.shot_target(target) else {
            return;
        };
        let from = [eye[0], eye[1] - 0.1, eye[2]];
        let dir = [
            feet[0] - from[0],
            feet[1] + height / 3.0 - from[1],
            feet[2] - from[2],
        ];
        let flat = dir[0].hypot(dir[2]);
        let spread = f64::from(14 - i32::from(self.difficulty().id()) * 4);
        let vel = crate::arrows::shoot(
            [dir[0], dir[1] + flat * 0.2, dir[2]],
            1.6,
            spread,
            rand::random(),
        );
        let mut ball = crate::arrows::Arrow::flight(from, vel, true);
        ball.thrown_kind = Some(crate::arrows::ThrownKind::IceBall);
        ball.owner = Some(Uuid::from_u128(uuid));
        ball.weapon = held;
        self.launch(self.ice_ball_type(), ball);
        self.play_sound(
            None,
            "minecraft:entity.frostbite.throw",
            crate::sounds::HOSTILE,
            eye,
            1.0,
            crate::sounds::pitch_throw(),
        );
        self.hub.send_about(
            id,
            play::swing_animation(self.ids.swing_animation, id, 0, 1, 6),
        );
    }

    /// `Drowned.performRangedAttack`: копия трезубца из руки летит в цель,
    /// сам он остаётся.
    pub(super) fn mob_throw_trident(&self, id: i32, target: Uuid) {
        let mobs = self.sim().mobs.lock().unwrap();
        let Some(m) = mobs.get(&id).map(|e| &e.mob) else {
            return;
        };
        let (eye, uuid, held) = (m.eye(), m.uuid, m.equipment[0]);
        drop(mobs);
        let (Some((feet, height)), Some(ty), Some(item)) = (
            self.shot_target(target),
            self.trident_type(),
            held.or_else(|| Some(Stack::new(self.item_id("minecraft:trident")?, 1))),
        ) else {
            return;
        };
        let from = [eye[0], eye[1] - 0.1, eye[2]];
        let (dx, dz) = (feet[0] - from[0], feet[2] - from[2]);
        let dy = feet[1] + height / 3.0 - from[1];
        let spread = f64::from(14 - i32::from(self.difficulty().id()) * 4);
        let up = dy + dx.hypot(dz) * f64::from(0.2f32);
        let vel = crate::arrows::shoot([dx, up, dz], 1.6, spread, rand::random());
        let mut trident = crate::arrows::Arrow::flight(from, vel, false);
        trident.owner = Some(Uuid::from_u128(uuid));
        trident.left_owner = false;
        trident.base_damage = 8.0;
        trident.trident = true;
        trident.trident_item = Some(item);
        // Поднять его нельзя: `AbstractArrow.Pickup.DISALLOWED` у мобов.
        trident.unclaimed = true;
        self.launch(ty, trident);
        self.play_sound(
            None,
            "minecraft:entity.drowned.shoot",
            crate::sounds::HOSTILE,
            eye,
            1.0,
            crate::sounds::pitch_throw() * 2.5,
        );
    }

    /// Ноги и рост цели выстрела: игрок, моб или житель.
    fn shot_target(&self, target: Uuid) -> Option<([f64; 3], f64)> {
        if let Some(p) = self.hub.players.lock().unwrap().get(&target) {
            return Some((p.pos, mb::PLAYER_SIZE.1));
        }
        if let Some(e) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .values()
            .find(|e| e.mob.uuid == target.as_u128() && e.mob.alive())
        {
            return Some((e.mob.pos, e.mob.size().1));
        }
        self.sim()
            .villagers
            .lock()
            .unwrap()
            .values()
            .find(|v| v.uuid == target && v.health > 0.0)
            .map(|v| (v.pos, v.size().1))
    }

    /// `Evoker.EvokerAttackSpellGoal`: спавн статичного клыка
    /// `minecraft:evoker_fangs`; урон и исчезновение ведёт `tick_arrows`.
    pub(super) fn mob_evoker_fang(&self, id: i32, pos: [f64; 3], warmup: u16) {
        let uuid = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.uuid);
        let Some(ty) = self
            .survival
            .entity_types
            .get("minecraft:evoker_fangs")
            .copied()
        else {
            return;
        };
        let mut shot = crate::arrows::Arrow::flight(pos, [0.0; 3], true);
        shot.thrown_kind = Some(crate::arrows::ThrownKind::Fangs);
        shot.entity = Some("minecraft:evoker_fangs");
        shot.life = warmup;
        shot.owner = uuid.map(Uuid::from_u128);
        shot.left_owner = false;
        self.launch(ty, shot);
    }

    /// `Evoker.EvokerWololoSpellGoal`: синяя овца становится красной.
    pub(super) fn mob_evoker_wololo(&self, target: u128) {
        let mob_id = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            mobs.iter_mut()
                .find(|(_, e)| {
                    e.mob.uuid == target
                        && e.mob.alive()
                        && e.mob.species == Species::Sheep
                        && e.mob.color == 11
                })
                .map(|(&id, e)| {
                    e.mob.color = 14;
                    id
                })
        };
        if let Some(id) = mob_id {
            self.refresh_mob(id);
        }
    }

    /// `Illusioner.IllusionerMirrorSpellGoal`: невидимость 1200 тиков.
    pub(super) fn mob_illusioner_mirror(&self, id: i32) {
        let Some(&effect) = self.survival.effects.get("minecraft:invisibility") else {
            return;
        };
        let mut mobs = self.sim().mobs.lock().unwrap();
        let Some(e) = mobs.get_mut(&id) else {
            return;
        };
        if e.mob.species == Species::Illusioner && e.mob.alive() {
            e.mob
                .add_effect(crate::survival::Effect::plain(effect, 0, 1200));
        }
    }

    /// `Illusioner.IllusionerBlindnessSpellGoal`: слепота на 400 тиков.
    pub(super) fn mob_illusioner_blindness(&self, target: u128) {
        let Some(&effect) = self.survival.effects.get("minecraft:blindness") else {
            return;
        };
        let uuid = Uuid::from_u128(target);
        if self.hub.players.lock().unwrap().contains_key(&uuid) {
            let _ = self.push_control(
                uuid,
                Control::Effect {
                    effect: crate::survival::Effect::plain(effect, 0, 400),
                    force: false,
                    command: false,
                },
            );
            return;
        }
        let mut mobs = self.sim().mobs.lock().unwrap();
        if let Some(e) = mobs
            .values_mut()
            .find(|e| e.mob.uuid == target && e.mob.alive())
        {
            e.mob
                .add_effect(crate::survival::Effect::plain(effect, 0, 400));
        }
    }

    /// `Ravager.stunEffect`: раз в 6 тиков частица `ENTITY_EFFECT` у головы.
    pub(super) fn mob_ravager_stun_particle(&self, id: i32) {
        let Some((pos, size)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .filter(|e| e.mob.species == Species::Ravager && e.mob.alive())
            .map(|e| (e.mob.pos, e.mob.size()))
        else {
            return;
        };
        let Some(particle) = self.particle_id("minecraft:entity_effect") else {
            return;
        };
        let mut body = chunkwake_protocol::Writer::new();
        body.i32(0xFF7F_8392u32 as i32).f32(1.0);
        let x = pos[0] + (rand::random::<f64>() - 0.5) * size.0 * 0.5;
        let z = pos[2] + (rand::random::<f64>() - 0.5) * size.0 * 0.5;
        let y = pos[1] + size.1 * 0.85;
        self.hub.send(
            None,
            play::level_particles_with(
                self.ids.level_particles,
                particle,
                Some(&body.buf),
                false,
                [x, y, z],
                [0.0; 3],
                0.0,
                1,
            ),
        );
    }

    /// `Ravager.roar`: живое в рамке, раздутой на 4, кроме раввагеров;
    /// не-иллагеры (кроме stand с выключенным griefing) получают 6 урона,
    /// все не-игроки — сильное отбрасывание; событие 69 и `ENTITY_ACTION`.
    pub(super) fn mob_ravager_roar(&self, id: i32) {
        let Some((ravager_uuid, rav_pos, rav_size)) =
            self.sim().mobs.lock().unwrap().get(&id).and_then(|e| {
                (e.mob.species == Species::Ravager && e.mob.alive())
                    .then(|| (e.mob.uuid, e.mob.pos, e.mob.size()))
            })
        else {
            return;
        };
        let dim = self.active_dim();
        let targets: Vec<Uuid> = {
            let players = self.hub.players.lock().unwrap();
            players
                .values()
                .filter(|p| {
                    p.dimension == dim
                        && p.collects
                        && mb::ravager_roar_hits(rav_pos, rav_size, p.pos, mb::PLAYER_SIZE)
                })
                .map(|p| p.entry.uuid)
                .collect()
        };
        for uuid in targets {
            let _ = self.push_control(
                uuid,
                Control::Hurt(
                    6.0,
                    Cause::Mob("minecraft:ravager"),
                    Some(rav_pos),
                    0.0,
                    0,
                    survival::Blame::by(ravager_uuid),
                ),
            );
        }
        let mut hurt_anims = Vec::new();
        let mut refreshes = Vec::new();
        let mut vibrations = Vec::new();
        let mut impulses = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&other, e) in mobs.iter_mut() {
                let m = &mut e.mob;
                if other == id
                    || m.uuid == ravager_uuid
                    || m.species == Species::Ravager
                    || !m.alive()
                {
                    continue;
                }
                if !mb::ravager_roar_hits(rav_pos, rav_size, m.pos, m.size()) {
                    continue;
                }
                if !mb::ravager_is_illager(m.species)
                    && let Some(died) = mb::hurt(
                        m,
                        6.0,
                        mb::Source::at(rav_pos, Some(ravager_uuid)).kind("minecraft:mob_attack"),
                        0.0,
                    )
                {
                    hurt_anims.push(other);
                    refreshes.push(other);
                    vibrations.push((
                        m.pos,
                        if died {
                            "minecraft:entity_die"
                        } else {
                            "minecraft:entity_damage"
                        },
                    ));
                }
                impulses.push((other, mb::ravager_strong_knockback(rav_pos, m.pos)));
            }
        }
        // `EntityPushedByEntityAttackEvent`: после замка, до добавки к скорости.
        for (other, impulse) in impulses {
            if let Some(v) = self.attack_push(other, id, impulse)
                && let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&other)
            {
                for (vel, add) in e.mob.vel.iter_mut().zip(v) {
                    *vel += add;
                }
            }
        }
        for id in hurt_anims {
            self.show_hurt(id);
        }
        for id in refreshes {
            self.refresh_mob(id);
        }
        for (pos, event) in vibrations {
            self.emit_vibration(pos, event);
        }
        self.hub
            .send_about(id, inv::entity_event(self.ids.entity_event, id, 69));
        self.emit_vibration(rav_pos, "minecraft:entity_action");
    }

    /// `Ravager.blockedByItem`: удар по поднятому щиту. Если `RoarTick == 0`,
    /// с шансом 1/2 оглушает на 40 тиков (звук, событие 39, толчок), иначе
    /// сильно отбрасывает защищающегося.
    pub(in crate::play) fn ravager_blocked_by_item(&self, defender: Uuid) {
        let now = self.game_time.load(Ordering::Relaxed);
        let Some((attacker, at)) = self.mob_strikes.lock().unwrap().remove(&defender) else {
            return;
        };
        if now.wrapping_sub(at) > 10 {
            return;
        }
        let (mob_id, pos, stunned) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some((&id, e)) = mobs.iter_mut().find(|(_, e)| {
                e.mob.species == Species::Ravager && e.mob.uuid == attacker && e.mob.alive()
            }) else {
                return;
            };
            if e.mob.ravager_roar_tick > 0 {
                return;
            }
            if rand::random::<f64>() < 0.5 {
                e.mob.ravager_stun_tick = 40;
                (id, e.mob.pos, true)
            } else {
                (id, e.mob.pos, false)
            }
        };
        let defender_info = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&defender)
            .map(|p| (p.entity_id, p.pos));
        if stunned {
            self.play_sound(
                None,
                "minecraft:entity.ravager.stunned",
                crate::sounds::HOSTILE,
                pos,
                1.0,
                1.0,
            );
            self.hub
                .send_about(mob_id, inv::entity_event(self.ids.entity_event, mob_id, 39));
            if let Some((entity, dpos)) = defender_info {
                let dx = dpos[0] - pos[0];
                let dz = dpos[2] - pos[2];
                let len = (dx * dx + dz * dz).sqrt();
                if len > 1e-4 {
                    // `defender.push(this)`: небольшой толчок от раввагера.
                    let vel = [dx / len * 0.05, 0.0, dz / len * 0.05];
                    self.hub.send(
                        None,
                        play::set_entity_motion(self.ids.set_entity_motion, entity, vel),
                    );
                }
            }
        } else if let Some((entity, dpos)) = defender_info {
            let impulse = mb::ravager_strong_knockback(pos, dpos);
            self.hub.send(
                None,
                play::set_entity_motion(self.ids.set_entity_motion, entity, impulse),
            );
        }
    }

    /// `Witch.performRangedAttack`: splash-зелье из глаз (`shoot` 0.75/8.0),
    /// звук `entity.witch.throw`.
    pub(super) fn mob_witch_throw(&self, id: i32, target: Uuid, potion_name: &'static str) {
        let Some((eye, uuid)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.eye(), e.mob.uuid))
        else {
            return;
        };
        let target_eye = {
            let players = self.hub.players.lock().unwrap();
            if let Some(p) = players.get(&target) {
                [p.pos[0], p.pos[1] + mb::PLAYER_EYE, p.pos[2]]
            } else {
                drop(players);
                match self
                    .sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .values()
                    .find(|e| e.mob.uuid == target.as_u128())
                {
                    Some(e) => e.mob.eye(),
                    None => return,
                }
            }
        };
        let Some(potion) = chunkwake_protocol::components::potion_id(potion_name) else {
            return;
        };
        let extra = brewed_stack(0, potion).extra;
        let from = [eye[0], eye[1] - 0.1, eye[2]];
        let dir = [
            target_eye[0] - from[0],
            target_eye[1] - 1.1 - from[1],
            target_eye[2] - from[2],
        ];
        let vel = crate::arrows::shoot(
            dir,
            0.75,
            8.0,
            [rand::random(), rand::random(), rand::random()],
        );
        let mut shot = crate::arrows::Arrow::flight(from, vel, true);
        shot.thrown_kind = Some(crate::arrows::ThrownKind::Potion);
        shot.potion_extra = extra;
        shot.owner = Some(Uuid::from_u128(uuid));
        shot.left_owner = false;
        self.launch(self.survival.potion_entity_type, shot);
        self.play_sound(
            None,
            "minecraft:entity.witch.throw",
            crate::sounds::HOSTILE,
            eye,
            1.0,
            0.8 + rand::random::<f32>() * 0.4,
        );
    }

    /// `GuardianAttackGoal`: 1 урон (3 на сложной) после 80 тиков луча.
    pub(super) fn mob_guardian_beam(&self, id: i32, target: Uuid) {
        let Some((from, elder)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.pos, e.mob.species == Species::ElderGuardian))
        else {
            return;
        };
        // `GuardianAttackGoal`: 1, на сложной 3; древний страж добавляет 2.
        let mut damage = if self.difficulty().id() == 3 {
            3.0
        } else {
            1.0
        };
        if elder {
            damage += 2.0;
        }
        let _ = self.push_control(
            target,
            Control::Hurt(
                damage,
                Cause::Mob(if elder {
                    "minecraft:elder_guardian"
                } else {
                    "minecraft:guardian"
                }),
                Some(from),
                0.0,
                0,
                survival::Blame::owner(self.mob_uuid(id)),
            ),
        );
    }

    /// `CatRelaxOnOwnerGoal.giveMorningGift`: случайный телепорт в кубе
    /// 11×5×11 вокруг держателя поводка (или самой кошки) в свободное место
    /// и дроп из `minecraft:gameplay/cat_morning_gift` перед кошкой.
    pub(super) fn cat_morning_gift(&self, id: i32) {
        let chance = mb::cat_waking_up_gift_chance(self.day_time.load(Ordering::Relaxed));
        if rand::random::<f32>() >= chance {
            return;
        }
        let cat = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&id).map(|e| {
                (
                    e.mob.pos,
                    e.mob.yaw,
                    e.mob.size(),
                    e.mob.uuid,
                    e.mob.leash.map(|l| l.holder),
                )
            })
        };
        let Some((mut pos, yaw, (width, height), uuid, leash)) = cat else {
            return;
        };
        // Центр телепорта — блок держателя поводка, иначе блок кошки.
        let origin = match leash {
            Some(crate::leash::LeashHolder::Knot(block)) => Some(block),
            Some(crate::leash::LeashHolder::Entity(holder)) => {
                let player_pos = self.hub.players.lock().unwrap().get(&holder).map(|p| p.pos);
                if let Some(p) = player_pos {
                    Some(p.map(|v| v.floor() as i32))
                } else {
                    let mobs = self.sim().mobs.lock().unwrap();
                    mobs.values()
                        .find(|e| e.mob.uuid == holder.as_u128())
                        .map(|e| e.mob.pos.map(|v| v.floor() as i32))
                }
            }
            None => None,
        }
        .unwrap_or_else(|| pos.map(|v| v.floor() as i32));

        let mut rng = rand::thread_rng();
        let target = [
            f64::from(origin[0] + rand::Rng::gen_range(&mut rng, 0..11) - 5),
            f64::from(origin[1] + rand::Rng::gen_range(&mut rng, 0..5) - 2),
            f64::from(origin[2] + rand::Rng::gen_range(&mut rng, 0..11) - 5),
        ];
        drop(rng);
        if let Some(new_pos) = self.cat_gift_teleport_target(target, uuid, width, height) {
            pos = new_pos;
            let mut mobs = self.sim().mobs.lock().unwrap();
            if let Some(e) = mobs.get_mut(&id) {
                e.mob.pos = new_pos;
                e.mob.nav.stop();
            }
        }
        let cat_block = pos.map(|v| v.floor() as i32);
        let body_yaw = f64::from(yaw).to_radians();
        let drop_pos = [
            f64::from(cat_block[0]) - body_yaw.sin(),
            f64::from(cat_block[1]),
            f64::from(cat_block[2]) + body_yaw.cos(),
        ];
        let no_prop = |_: &str| None;
        let ctx = crate::loot::Ctx {
            prop: &no_prop,
            table: "minecraft:gameplay/cat_morning_gift",
            block: "",
            tool: None,
            level: &|_| 0,
            entity: None,
            killed_by_player: false,
            smelt: &|_| None,
            tagged: &|_| false,
            location: &|_| false,
        };
        let drops = self.roll_with_modifiers(&ctx, None, None, &mut rand::thread_rng());
        for drop in drops {
            for stack in self.drop_stacks(&drop, Some(cat_block)) {
                let vel = [
                    rand::random::<f64>() * 0.2 - 0.1,
                    0.2,
                    rand::random::<f64>() * 0.2 - 0.1,
                ];
                self.drop_item(drop_pos, vel, stack, Duration::ZERO);
            }
        }
    }

    /// `LivingEntity.randomTeleport(x, y, z, false, cat_does_not_teleport_to)`:
    /// граница мира, поиск опоры вниз по `#entities_can_teleport_to`, пустое
    /// место без жидкостей и сущностей и запрет `#cat_does_not_teleport_to`.
    pub(super) fn cat_gift_teleport_target(
        &self,
        target: [f64; 3],
        self_uuid: u128,
        width: f64,
        height: f64,
    ) -> Option<[f64; 3]> {
        let now = self.game_time.load(Ordering::Relaxed);
        let border = self.border_at(now);
        let half = (border.size_at(now) / 2.0).min(commands::state::BORDER_MAX_CENTER);
        let min_x = (border.center_x - half).max(-commands::state::BORDER_MAX_CENTER);
        let max_x = (border.center_x + half).min(commands::state::BORDER_MAX_CENTER);
        let min_z = (border.center_z - half).max(-commands::state::BORDER_MAX_CENTER);
        let max_z = (border.center_z + half).min(commands::state::BORDER_MAX_CENTER);
        let eps = 1.0e-5_f64;
        let x = target[0].clamp(min_x + eps, max_x - eps);
        let z = target[2].clamp(min_z + eps, max_z - eps);
        let block_x = x.floor() as i32;
        let block_z = z.floor() as i32;
        let min_y = self.min_y();
        let max_y = min_y + self.template().height() as i32 - 1;
        let mut block_y = target[1].floor() as i32;
        let _ = self.block([block_x, block_y.clamp(min_y, max_y), block_z])?;
        let mut y = target[1];
        let entities_can_teleport_to = self
            .survival
            .block_tags
            .get("minecraft:entities_can_teleport_to");
        let ground = loop {
            if block_y <= min_y {
                return None;
            }
            block_y -= 1;
            let state = self.block([block_x, block_y, block_z])?;
            if entities_can_teleport_to.is_some_and(|tag| tag.contains(self.state_name(state))) {
                break state;
            }
            y -= 1.0;
        };
        let forbidden = self
            .survival
            .block_tags
            .get("minecraft:cat_does_not_teleport_to");
        if forbidden.is_some_and(|tag| tag.contains(self.state_name(ground))) {
            return None;
        }
        let min = [x - width / 2.0, y, z - width / 2.0];
        let max = [x + width / 2.0, y + height, z + width / 2.0];
        let bx0 = min[0].floor() as i32;
        let by0 = min[1].floor() as i32;
        let bz0 = min[2].floor() as i32;
        let bx1 = (max[0] - 1.0e-7).floor() as i32;
        let by1 = (max[1] - 1.0e-7).floor() as i32;
        let bz1 = (max[2] - 1.0e-7).floor() as i32;
        for bx in bx0..=bx1 {
            for by in by0..=by1 {
                for bz in bz0..=bz1 {
                    let p = [bx, by, bz];
                    let state = self.block(p)?;
                    if forbidden.is_some_and(|tag| tag.contains(self.state_name(state))) {
                        return None;
                    }
                    let liquid = self.water_at(Some(state))
                        || crate::fluids::state_fluid(&self.survival.placement, state)
                            .is_some_and(|f| f.kind == crate::fluids::Kind::Lava);
                    if liquid {
                        return None;
                    }
                    for b in self.shape_at(Some(state), p) {
                        let bx_lo = f64::from(bx) + b[0];
                        let by_lo = f64::from(by) + b[1];
                        let bz_lo = f64::from(bz) + b[2];
                        let bx_hi = f64::from(bx) + b[3];
                        let by_hi = f64::from(by) + b[4];
                        let bz_hi = f64::from(bz) + b[5];
                        if bx_lo < max[0] - eps
                            && bx_hi > min[0] + eps
                            && by_lo < max[1] - eps
                            && by_hi > min[1] + eps
                            && bz_lo < max[2] - eps
                            && bz_hi > min[2] + eps
                        {
                            return None;
                        }
                    }
                }
            }
        }
        let overlaps = |pos: [f64; 3], w: f64, h: f64| -> bool {
            min[0] < pos[0] + w / 2.0
                && max[0] > pos[0] - w / 2.0
                && min[1] < pos[1] + h
                && max[1] > pos[1]
                && min[2] < pos[2] + w / 2.0
                && max[2] > pos[2] - w / 2.0
        };
        {
            let dim = self.active_dim();
            let players = self.hub.players.lock().unwrap();
            for p in players.values() {
                if p.dimension == dim
                    && p.entry.uuid.as_u128() != self_uuid
                    && overlaps(p.pos, 0.6, 1.8)
                {
                    return None;
                }
            }
        }
        {
            let mobs = self.sim().mobs.lock().unwrap();
            for e in mobs.values() {
                if e.mob.uuid != self_uuid && e.mob.alive() {
                    let (w, h) = e.mob.size();
                    if overlaps(e.mob.pos, w, h) {
                        return None;
                    }
                }
            }
        }
        Some([x, y, z])
    }

    /// `PiglinAi.stopHoldingOffHandItem`: взрослый пиглин отдаёт золото —
    /// очищает левую руку и бросает добычу `gameplay/piglin_bartering` в
    /// сторону ближайшего игрока (или случайной точки рядом).
    /// `PiglinAi.broadcastAngerTarget`: взрослые пиглины в 16 блоках тоже
    /// получают цель и `HUNTED_RECENTLY`.
    pub(super) fn mob_piglin_hunt(&self, id: i32, target: u128) {
        let Some((pos, caller)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.pos, e.mob.uuid))
        else {
            return;
        };
        let mut mobs = self.sim().mobs.lock().unwrap();
        for e in mobs.values_mut() {
            if e.mob.alive()
                && e.mob.species == Species::Piglin
                && !e.mob.is_baby()
                && e.mob.uuid != caller
                && mb::dist2(e.mob.pos, pos) <= 16.0 * 16.0
            {
                e.mob.target = Some(target);
                e.mob.piglin_hunted_recently = e
                    .mob
                    .piglin_hunted_recently
                    .max(600 + rand::random::<u32>() % 1801);
            }
        }
    }

    pub(super) fn mob_piglin_barter(&self, id: i32) {
        let Some((pos, eye, input)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.pos, e.mob.eye(), e.mob.equipment[1]))
        else {
            return;
        };
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            if let Some(e) = mobs.get_mut(&id) {
                e.mob.set_item(1, None);
            }
        }
        self.hub.send_about(
            id,
            play::set_equipment(self.ids.set_equipment, id, &[(5, None)]),
        );
        let no_prop = |_: &str| None;
        let ctx = crate::loot::Ctx {
            prop: &no_prop,
            table: "minecraft:gameplay/piglin_bartering",
            block: "",
            tool: None,
            level: &|_| 0,
            entity: None,
            killed_by_player: false,
            smelt: &|_| None,
            tagged: &|_| false,
            location: &|_| false,
        };
        let drops = self.roll_with_modifiers(&ctx, None, None, &mut rand::thread_rng());
        let origin = pos.map(|v| v.floor() as i32);
        let player = {
            let dim = self.active_dim();
            let players = self.hub.players.lock().unwrap();
            players
                .values()
                .filter(|p| p.collects && p.dimension == dim)
                .map(|p| {
                    let target = [p.pos[0], p.pos[1] + 1.0, p.pos[2]];
                    let d = (p.pos[0] - pos[0]).powi(2)
                        + (p.pos[1] - pos[1]).powi(2)
                        + (p.pos[2] - pos[2]).powi(2);
                    (target, d)
                })
                .filter(|(_, d)| *d <= 16.0 * 16.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(target, _)| target)
        };
        let mut stacks: Vec<Stack> = drops
            .into_iter()
            .flat_map(|drop| self.drop_stacks(&drop, Some(origin)))
            .collect();
        if !self.barter_event(id, input, &mut stacks) {
            return;
        }
        for stack in stacks {
            let target = player.unwrap_or_else(|| {
                [
                    pos[0] + (rand::random::<f64>() - 0.5) * 2.0,
                    pos[1] + 1.0,
                    pos[2] + (rand::random::<f64>() - 0.5) * 2.0,
                ]
            });
            let delta = [target[0] - pos[0], target[1] - pos[1], target[2] - pos[2]];
            let len = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2])
                .sqrt()
                .max(1e-4);
            let vel = [
                delta[0] / len * 0.3,
                delta[1] / len * 0.3,
                delta[2] / len * 0.3,
            ];
            self.drop_item(
                [pos[0], eye[1] - 0.3, pos[2]],
                vel,
                stack,
                items::BLOCK_DELAY,
            );
        }
    }

    /// `Slime.remove` у умершего больше 1: 2–4 детей вдвое меньше
    /// (`convertTo SPLIT_ON_DEATH`: имя и постоянство переходят к ним).
    pub(super) fn slime_split(&self, m: &Mob, count: i32) {
        let count = count.clamp(0, MAX_SLIME_SPLIT);
        let size = m.cube_size / 2;
        let width = m.size().0 as f32;
        for [dx, dz] in mb::cube::split_offsets(count, f64::from(width)) {
            let pos = [m.pos[0] + dx, m.pos[1] + 0.5, m.pos[2] + dz];
            let yaw = rand::random::<f32>() * 360.0;
            let (name, persistent, species) = (m.custom_name.clone(), m.persistent, m.species);
            self.spawn_mob_with(species, pos, yaw, false, Some("SLIME_SPLIT"), |c| {
                c.set_size(size, true);
                c.custom_name = name;
                c.persistent = persistent;
            });
        }
    }

    /// `MoveToTargetPosGoal`: ближайший подходящий блок в ±8 XZ и Y-2..+6.
    pub(super) fn cat_find_block(
        base: [i32; 3],
        valid: &impl Fn([i32; 3]) -> bool,
    ) -> Option<[i32; 3]> {
        let mut best = None;
        let mut best_d = i64::MAX;
        for dx in -8..=8 {
            for dz in -8..=8 {
                if dx * dx + dz * dz > 64 {
                    continue;
                }
                for dy in -2..=6 {
                    let p = [base[0] + dx, base[1] + dy, base[2] + dz];
                    let d = i64::from(dx * dx) + i64::from(dz * dz) + i64::from(dy.abs()) * 4;
                    if d < best_d && valid(p) {
                        best_d = d;
                        best = Some(p);
                    }
                }
            }
        }
        best
    }

    /// `LongDistancePatrolGoal.tick`: лидер передаёт точку спутникам в 16
    /// блоках (`getBoundingBox().inflate(16)`).
    pub(super) fn share_patrol_target(&self, id: i32, to: [i32; 3]) {
        let mut mobs = self.sim().mobs.lock().unwrap();
        let Some((pos, species, leader)) = mobs
            .get(&id)
            .map(|e| (e.mob.pos, e.mob.species, e.mob.patrol_leader))
        else {
            return;
        };
        if !leader {
            return;
        }
        for e in mobs.values_mut() {
            if e.mob.species == species
                && e.mob.alive()
                && e.mob.patrolling
                && !e.mob.patrol_leader
                && (e.mob.pos[0] - pos[0]).abs() <= 16.0
                && (e.mob.pos[1] - pos[1]).abs() <= 16.0 + e.mob.size().1
                && (e.mob.pos[2] - pos[2]).abs() <= 16.0
            {
                e.mob.patrol_target = Some(to);
            }
        }
    }

    /// `Raider.HoldGroundAttackGoal.shoutTargeting`: союзники-разбойники в
    /// `boundingBox.inflate(8)` получают цель (и флаг агрессии при остановке).
    pub(super) fn raider_shout(&self, id: i32, target: u128, attacking: bool) {
        let mut mobs = self.sim().mobs.lock().unwrap();
        let Some((pos, (w, h), species)) = mobs
            .get(&id)
            .map(|e| (e.mob.pos, e.mob.size(), e.mob.species))
        else {
            return;
        };
        if !species.is_raider() {
            return;
        }
        let mut allies = Vec::new();
        for (&other, e) in mobs.iter() {
            if other == id || !e.mob.alive() || !e.mob.species.is_raider() {
                continue;
            }
            let (ow, oh) = e.mob.size();
            if (e.mob.pos[0] - pos[0]).abs() <= 8.0 + w / 2.0 + ow / 2.0
                && e.mob.pos[1] <= pos[1] + h + 8.0
                && e.mob.pos[1] + oh >= pos[1] - 8.0
                && (e.mob.pos[2] - pos[2]).abs() <= 8.0 + w / 2.0 + ow / 2.0
            {
                allies.push(other);
            }
        }
        for other in allies {
            if let Some(e) = mobs.get_mut(&other) {
                e.mob.target = Some(target);
                if attacking {
                    e.mob.aggressive = true;
                }
            }
        }
    }

    /// `HoldGroundAttackGoal.tick`: `Mob.playAmbientSound`.
    pub(super) fn raider_ambient(&self, id: i32) {
        let info = self.sim().mobs.lock().unwrap().get(&id).map(|e| {
            (
                e.mob.pos,
                e.mob.sound("ambient"),
                e.mob.is_baby(),
                e.mob.volume(),
            )
        });
        if let Some((pos, sound, baby, volume)) = info {
            self.play_sound(
                None,
                &sound,
                crate::sounds::HOSTILE,
                pos,
                volume,
                mob_pitch(&sound, baby),
            );
        }
    }

    /// `RaiderCelebration.tick`: `makeSound(getCelebrateSound())`.
    pub(super) fn raider_celebrate(&self, id: i32) {
        let info = self.sim().mobs.lock().unwrap().get(&id).map(|e| {
            (
                e.mob.pos,
                e.mob.sound("celebrate"),
                e.mob.is_baby(),
                e.mob.volume(),
            )
        });
        if let Some((pos, sound, baby, volume)) = info {
            self.play_sound(
                None,
                &sound,
                crate::sounds::HOSTILE,
                pos,
                volume,
                mob_pitch(&sound, baby),
            );
        }
    }

    /// `Raider.pickUpItem`: поднять знамя капитана рейда, надеть на голову и
    /// стать капитаном текущей волны, если его ещё нет.
    pub(super) fn raid_banner_pickup(&self, id: i32, item_id: i32) {
        let Some((stack, _)) = self
            .sim()
            .dropped
            .lock()
            .unwrap()
            .get(&item_id)
            .map(|d| (d.stack, u32::from(!d.free_for_mobs())))
        else {
            return;
        };
        let Some(white) = self.item_id("minecraft:white_banner") else {
            return;
        };
        if stack.item != white || stack.count != 1 || !ominous_banner_stack(&stack) {
            return;
        }
        let info = {
            let mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get(&id) else { return };
            let m = &e.mob;
            if !m.alive() || !mb::can_be_patrol_leader(m.species) {
                return;
            }
            let Some(raid_id) = m.raider_raid_id else {
                return;
            };
            (raid_id, m.raider_wave, m.uuid, m.drop_chances[5])
        };
        let ongoing = self
            .raids
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.id == info.0 && r.active() && !r.has_leader(info.1));
        if !ongoing {
            return;
        }
        {
            let mut dropped = self.sim().dropped.lock().unwrap();
            let Some(d) = dropped.get(&item_id) else {
                return;
            };
            if !d.free_for_mobs()
                || d.stack.count != 1
                || d.stack.item != stack.item
                || d.stack.extra != stack.extra
            {
                return;
            }
            dropped.remove(&item_id);
        }
        self.hub.send_about(
            item_id,
            inv::take_item_entity(self.ids.take_item_entity, item_id, id, 1),
        );
        self.hub.remove_tracked(&[item_id]);
        self.mark_drops_dirty();
        self.mark_work();
        let (old_head, pos) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&id) else { return };
            let old = e.mob.equipment[5].replace(stack);
            e.mob.drop_chances[5] = 2.0;
            e.mob.patrol_leader = true;
            e.mob.patrolling = true;
            e.mob.nav.stop();
            (old, e.mob.pos)
        };
        self.raid_set_leader(info.0, info.1, info.2);
        if let Some(old) = old_head
            && (rand::random::<f32>() - 0.1).max(0.0) < info.3
        {
            let vel = [
                (rand::random::<f64>() - 0.5) * 0.2,
                0.2,
                (rand::random::<f64>() - 0.5) * 0.2,
            ];
            self.drop_item([pos[0], pos[1] + 0.5, pos[2]], vel, old, items::BLOCK_DELAY);
        }
        self.hub.send_about(
            id,
            play::set_equipment(self.ids.set_equipment, id, &[(4, Some(stack))]),
        );
        self.refresh_mob(id);
    }
}

/// `ProjectileWeaponItem.getProjectileShotVector`: прицел, повёрнутый на
/// `angle` градусов вокруг своей вертикальной оси.
fn fan_out(aim: [f64; 3], angle: f64) -> [f64; 3] {
    let flat = aim[0].hypot(aim[2]);
    if angle == 0.0 || flat < 1.0e-4 {
        return aim;
    }
    let len = flat.hypot(aim[1]);
    let (sin, cos) = angle.to_radians().sin_cos();
    [
        aim[0] * cos - aim[2] / flat * len * sin,
        aim[1] * cos,
        aim[2] * cos + aim[0] / flat * len * sin,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Боковые болты залпа уходят ровно на 10° от прицела, в том числе
    /// при стрельбе вверх, и не меняют скорости.
    #[test]
    fn volley_fans_out_by_ten_degrees() {
        for aim in [[6.0, 0.0, 0.0], [3.0, 4.0, -2.0]] {
            let len = |v: [f64; 3]| v.iter().map(|x| x * x).sum::<f64>().sqrt();
            for angle in [10.0, -10.0] {
                let side = fan_out(aim, angle);
                assert!((len(side) - len(aim)).abs() < 1.0e-9);
                let dot: f64 = (0..3).map(|i| aim[i] * side[i]).sum();
                let turn = (dot / len(aim).powi(2)).acos().to_degrees();
                assert!((turn - 10.0).abs() < 1.0e-6, "{turn}");
            }
            assert_eq!(fan_out(aim, 0.0), aim);
        }
    }
}
