//! Полёт и попадания снарядов.

use super::*;

/// Попадание для `ProjectileHitEvent`: стрелок, тип, место, цель и, если
/// его можно отменить, стрела до шага.
pub(super) type ProjectileHit = (
    Uuid,
    &'static str,
    [f64; 3],
    ProjectileTarget,
    Option<(i32, crate::arrows::Arrow)>,
    i32,
);

/// Во что попал снаряд (для `ProjectileHitEvent`).
#[derive(Clone, Copy, Debug)]
pub(super) enum ProjectileTarget {
    Block([i32; 3]),
    Player(Uuid),
    Mob(i32),
    Nothing,
}

#[own_unit]
impl PlayPlan {
    /// `ProjectileHitEvent` снаряда игрока или моба: `тип x y z` и цель строкой ниже — `B x y z`,
    /// `P uuid`, `M id вид` или `-`. Попадание снаряда игрока в блок
    /// или сущность можно отменить (`Some((id, стрела до шага))`): ответ ждём,
    /// и отменённые возвращаются вызывающему — стрела летит дальше, как у
    /// Paper. Остальные — уведомление без ожидания.
    pub(super) fn projectile_hit_events(
        &self,
        hits: Vec<ProjectileHit>,
    ) -> Vec<(i32, crate::arrows::Arrow)> {
        let mut vetoed = Vec::new();
        let Some(h) = self.hooks() else {
            return vetoed;
        };
        for (owner, name, pos, target, undo, id) in hits {
            // Снаряд, стрелок, место; что задето — второй строкой.
            let arg = || {
                let target = match target {
                    ProjectileTarget::Block(b) => format!("B {} {} {}", b[0], b[1], b[2]),
                    ProjectileTarget::Player(u) => format!("P:{u}"),
                    ProjectileTarget::Mob(id) => self.event_entity(id),
                    ProjectileTarget::Nothing => "-".to_owned(),
                };
                format!(
                    "{}|{} {} {} {}\n{target}",
                    self.object_token(id, name),
                    self.token_of(owner.as_u128()),
                    pos[0],
                    pos[1],
                    pos[2]
                )
            };
            match undo {
                Some(undo) => {
                    if self.entity_cancelled(Event::ProjectileHit, arg) {
                        vetoed.push(undo);
                    }
                }
                None => {
                    let _ = h.event(Event::ProjectileHit, Uuid::nil(), arg());
                }
            }
        }
        vetoed
    }

    /// `playSound(…, 1, 1.2 / (random · 0.2 + 0.9))`; трезубец в теле звучит ровно.
    pub(super) fn arrow_sound(&self, sound: &str, at: [f64; 3]) {
        let pitch = match sound {
            "minecraft:item.trident.hit" => 1.0,
            _ => 1.2 / (rand::random::<f32>() * 0.2 + 0.9),
        };
        self.play_sound(None, sound, crate::sounds::NEUTRAL, at, 1.0, pitch);
    }

    /// `ServerEntity.sendChanges` при `needsSync`: скорость, затем место вместе
    /// с поворотом. Без поворота клиент развернул бы стрелу на юг.
    fn shot_sync(
        &self,
        id: i32,
        pos: [f64; 3],
        (yaw, pitch): (f32, f32),
        vel: [f64; 3],
    ) -> [(i32, Vec<u8>); 2] {
        let sync = self.ids.entity_position_sync;
        [
            (
                id,
                play::set_entity_motion(self.ids.set_entity_motion, id, vel),
            ),
            (
                id,
                play::entity_position_sync(sync, id, pos, yaw, pitch, false),
            ),
        ]
    }

    /// `AbstractArrow.IN_GROUND` (10). Воткнувшись, стрела теряет след
    /// критического удара (8) и пронзание (9).
    fn arrow_grounded(&self, id: i32, stuck: bool, crit: bool, pierce: bool) -> Vec<u8> {
        let mut meta = Vec::new();
        if crit {
            meta.push((8, play::Meta::Byte(0)));
        }
        if pierce {
            meta.push((9, play::Meta::Byte(0)));
        }
        meta.push((10, play::Meta::Bool(stuck)));
        play::entity_meta(self.ids.set_entity_data, id, &meta)
    }

    /// `#minecraft:impact_projectiles`: эти снаряды ломают хрупкие блоки.
    pub(super) fn is_impact_projectile(arrow: &crate::arrows::Arrow) -> bool {
        if arrow.trident || arrow.firework {
            return true;
        }
        match arrow.thrown_kind {
            Some(
                crate::arrows::ThrownKind::Snowball
                | crate::arrows::ThrownKind::IceBall
                | crate::arrows::ThrownKind::Egg
                | crate::arrows::ThrownKind::WindCharge
                | crate::arrows::ThrownKind::SmallFireball
                | crate::arrows::ThrownKind::LargeFireball
                | crate::arrows::ThrownKind::DragonFireball
                | crate::arrows::ThrownKind::WitherSkull,
            ) => true,
            Some(_) => false,
            None => !arrow.thrown,
        }
    }

    pub(super) fn ice_ball_type(&self) -> i32 {
        self.survival
            .entity_types
            .get("minecraft:ice_ball")
            .copied()
            .unwrap_or(self.survival.snowball_entity_type)
    }

    /// `Projectile.mayInteract`: игрок в выживании или креативе, иначе
    /// `mob_griefing` (моб, раздатчик, снаряд без владельца).
    pub(super) fn projectile_owner_may_break(&self, owner: Option<Uuid>) -> bool {
        let Some(owner) = owner else {
            return self.rule_flag("mob_griefing");
        };
        let live = self
            .live
            .lock()
            .unwrap()
            .get(&owner)
            .map(|l| i32::from(l.game_mode));
        if let Some(mode) = live {
            return matches!(mode, 0 | 1);
        }
        let mode = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&owner)
            .map(|p| p.entry.game_mode);
        match mode {
            Some(mode) => matches!(mode, 0 | 1),
            None => self.rule_flag("mob_griefing"),
        }
    }

    /// `ChorusFlower` / `DecoratedPot` / `PointedDripstone.onProjectileHit`.
    pub(super) fn note_projectile_break(
        &self,
        fragile: &mut Vec<(i32, [i32; 3], Option<Uuid>)>,
        arrow: &crate::arrows::Arrow,
        world: &WorldView<'_>,
        cell: Option<[i32; 3]>,
        speed: f64,
        id: i32,
    ) {
        if !self.rule_flag("projectiles_can_break_blocks") || !Self::is_impact_projectile(arrow) {
            return;
        }
        let Some(cell) = cell else { return };
        let Some(name) = world
            .block(cell)
            .and_then(|state| self.survival.placement.name(state))
        else {
            return;
        };
        let breaks = matches!(name, "minecraft:chorus_flower" | "minecraft:decorated_pot")
            || (arrow.trident && speed > 0.6 && super::speleothems::landing_event(name).is_some());
        if breaks {
            fragile.push((id, cell, arrow.owner));
        }
    }

    /// `ThrownEnderpearl.onHit`: хозяин переносится, получает 5 урона и слышит
    /// себя; раз в 20 бросков на прежнем месте появляется эндермит.
    fn pearl_lands(&self, uuid: Uuid, pos: [f64; 3]) {
        let Some((from, look)) = ({
            let players = self.hub.players.lock().unwrap();
            // `isAllowedToTeleportOwner`: спящего жемчуг не будит.
            players
                .get(&uuid)
                .filter(|p| p.sleeping.is_none())
                .map(|p| (p.dimension, (p.pos, p.yaw, p.pitch)))
        }) else {
            return;
        };
        if self
            .live
            .lock()
            .unwrap()
            .get(&uuid)
            .is_some_and(|l| l.health <= 0.0)
        {
            return;
        }
        let (was, yaw, pitch) = look;
        let here = self.active_dim();
        // Paper: отменённый `ENDER_PEARL` — ни переноса, ни урона.
        let Some((to, yaw, pitch, dim)) =
            self.teleport_event(uuid, "ENDER_PEARL", (pos, yaw, pitch, here))
        else {
            return;
        };
        if from == here
            && rand::random::<f32>() < 0.05
            && self.rule_flag("spawn_monsters")
            && self.difficulty() != Difficulty::Peaceful
        {
            let kind = crate::mobs::Species::Endermite;
            self.spawn_mob(kind, was, look.1, false, Some("ENDER_PEARL"));
        }
        if from == dim {
            self.push_control(
                uuid,
                Control::Shift(crate::live::Shift {
                    pos: to,
                    yaw,
                    pitch,
                    relatives: play::relative::X_ROT | play::relative::Y_ROT,
                    from: Some(look),
                    look: None,
                }),
            );
        } else if self.dims.contains_key(&dim) {
            self.switch_player_dimension_look(uuid, dim, to, (yaw, pitch));
        }
        // `#is_fall`: правило отключает и урон от жемчуга.
        if self.rule_flag("fall_damage") {
            self.push_control(
                uuid,
                Control::Hurt(
                    5.0,
                    Cause::Typed("minecraft:ender_pearl"),
                    None,
                    0.0,
                    0,
                    crate::survival::Blame::NONE,
                ),
            );
        }
        let sound = "minecraft:entity.player.teleport";
        self.play_sound(None, sound, crate::sounds::PLAYERS, pos, 1.0, 1.0);
    }

    pub(super) fn tick_arrows(&self) {
        use crate::arrows as ar;
        if self.sim().arrows.lock().unwrap().is_empty() {
            return;
        }
        let players: Vec<(Uuid, [f64; 3], bool, i32)> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .map(|p| (p.entry.uuid, p.pos, p.collects, p.entity_id))
            .collect();
        let alive: Vec<(Uuid, [f64; 3])> =
            players.iter().filter(|p| p.2).map(|p| (p.0, p.1)).collect();
        let alive_ids: Vec<(Uuid, i32)> =
            players.iter().filter(|p| p.2).map(|p| (p.0, p.3)).collect();
        // `ThrownEnderpearl.tick`: мёртвый владелец (не после титров) теряет
        // жемчуг, если правило включено. Офлайн-игрок в списке не числится.
        let dead_owners: FastSet<Uuid> = if self.rule_flag("ender_pearls_vanish_on_death") {
            let dead: Vec<Uuid> = self
                .live
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, live)| live.health <= 0.0)
                .map(|(id, _)| *id)
                .collect();
            let online: Vec<Uuid> = {
                let players = self.hub.players.lock().unwrap();
                dead.into_iter()
                    .filter(|id| players.contains_key(id))
                    .collect()
            };
            let won = self.won_game.lock().unwrap();
            online.into_iter().filter(|id| !won.contains(id)).collect()
        } else {
            FastSet::default()
        };
        let mut mob_targets: Vec<villagers::Mark> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, entry)| entry.mob.alive())
            .map(|(&id, entry)| (entry.mob.uuid, entry.mob.pos, entry.mob.size(), id))
            .collect();
        mob_targets.extend(self.villager_marks());
        // Дракон целиком не мишень: попадают в его части. Первые `heads`
        // отметок — головы и шеи, им достаётся весь урон.
        let heads = self.mark_dragon_parts(&mut mob_targets);
        let mut head_shots: Vec<i32> = Vec::new();
        let mob_boxes: Vec<_> = mob_targets
            .iter()
            .map(|(uuid, pos, size, _)| (*uuid, *pos, *size))
            .collect();
        // Рамки, картины, стойки, лодки и вагонетки.
        let fixtures = self.projectile_fixtures();
        // Подшаги стрел (~0.1 блока) много раз проверяют одни клетки: ответ — на тик.
        // Мир берётся один раз на фазу: `with_world` ниже держит один замок.
        let water_seen: std::cell::RefCell<FastMap<[i32; 3], bool>> = Default::default();
        // `ClipContext.Block.COLLIDER`: снаряд долетает до настоящей формы блока.
        let boxes =
            |w: &WorldView<'_>, c: [i32; 3]| w.block(c).map_or(&[][..], |s| self.collider(s));
        let water = |w: &WorldView<'_>, c: [i32; 3]| {
            if let Some(&v) = water_seen.borrow().get(&c) {
                return v;
            }
            let v = w
                .block(c)
                .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
                .is_some_and(|f| f.kind == crate::fluids::Kind::Water);
            water_seen.borrow_mut().insert(c, v);
            v
        };
        let crossbow = |a: &ar::Arrow| {
            a.weapon
                .is_some_and(|s| self.item_name(s.item) == "minecraft:crossbow")
        };
        // `AbstractArrow.onHitEntity` и `ThrownTrident.onHitEntity`.
        let body_sound = |a: &ar::Arrow| match a.trident {
            true => "minecraft:item.trident.hit",
            false => a.hit_sound(crossbow(a)),
        };
        let mut gone = Vec::new();
        let mut stuck = Vec::new();
        // Воткнутые, у которых убрали блок: клиент снова считает их полёт.
        let mut loosened: Vec<(i32, [f64; 3])> = Vec::new();
        // Чем звучит удар стрелы по телу и где: играет, только если ранила.
        let mut hit_sounds: FastMap<i32, (&'static str, [f64; 3])> = FastMap::default();
        let mut returning: Vec<[f64; 3]> = Vec::new();
        let mut bounced = Vec::new();
        let mut broken = Vec::new();
        // Ракеты без взрывов: событие есть, звука хлопка нет.
        let mut quiet = Vec::new();
        // `dealExplosionDamage` ракеты на элитрах: игрок, к которому она прицеплена.
        let mut blasted = Vec::new();
        // `dealExplosionDamage` соседям: цель, урон, точка взрыва и хозяин ракеты.
        enum BlastTarget {
            Player(usize),
            Mob(i32),
        }
        let mut blasts: Vec<(BlastTarget, f32, [f64; 3], Option<Uuid>)> = Vec::new();
        let mut impacts = Vec::new();
        // Каким яйцом бросили: от него окрас цыплёнка.
        let mut eggs: FxHashMap<i32, i32> = FxHashMap::default();
        // `ProjectileUtil.computeMargin` разбившихся зелий.
        let mut margins: HashMap<i32, f64> = HashMap::new();
        // Блок, о который разбилась бутылка: вода гасит огонь вокруг.
        let mut splash_cells = FxHashMap::default();
        // Огненный/ветряной заряд: прямое попадание и удар о блок.
        type SpecialHit = (ar::ThrownKind, Option<Uuid>, [f64; 3], Option<u128>, i32);
        let mut special_hits: Vec<SpecialHit> = Vec::new();
        // Полёт заряда в момент удара: по нему отбрасывает.
        let mut shoves: HashMap<i32, [f64; 3]> = HashMap::new();
        // `ProjectileHitEvent` снарядов игроков: собираем под замком, шлём после.
        let hit_events = self
            .hooks()
            .is_some_and(|h| h.listens(Event::ProjectileHit));
        let mut projectile_hits: Vec<ProjectileHit> = Vec::new();
        let mut special_blocks: Vec<(ar::ThrownKind, [f64; 3], i32)> = Vec::new();
        // Взрывы с мощностью плагина (`Explosive.setYield`).
        let mut yields: HashMap<i32, (f32, bool)> = HashMap::new();
        // Синие черепа визера (`WitherSkull.isDangerous`).
        let mut blues: Vec<i32> = Vec::new();
        let mut landed = Vec::new();
        // Попадания в мишень: `set_block` нельзя звать под `with_world`
        // (там уже держится чтение `edited`, а запись ждёт его же).
        let mut target_hits: Vec<TargetHit> = Vec::new();
        // Блоки, в которые кто-то попал в этом тике.
        let mut struck: Vec<[i32; 3]> = Vec::new();
        // `onProjectileHit`: горшок, цветок хоруса, сталактит.
        let mut fragile: Vec<(i32, [i32; 3], Option<Uuid>)> = Vec::new();
        // Горящая стрела у костра и ТНТ (`CampfireBlock`/`TntBlock.onProjectileHit`).
        let mut fire_blocks: Vec<(i32, [i32; 3], Option<Uuid>)> = Vec::new();
        // Горящие стрелы, попавшие в сущность: цель горит 5 секунд.
        let mut burning_hits: Vec<i32> = Vec::new();
        // Стрелы, у которых сменился флаг горения: клиенту обновляют метаданные.
        let mut fire_flags: Vec<(i32, u8)> = Vec::new();
        // Неживые мишени: `hurtServer` зовётся после замка стрел.
        let mut fixture_hits: Vec<fixtures::FixtureHit> = Vec::new();
        let mut hurt = Vec::new();
        // `tipped_arrow` моба: эффект после прошедшего урона.
        let mut arrow_effects: Vec<(Uuid, (i32, i32, i32), i32)> = Vec::new();
        let mut mob_arrow_effects: Vec<(i32, (i32, i32, i32), i32)> = Vec::new();
        // Кого стрела ранила: огонь и зелье — только после прошедшего урона.
        let mut wounded: Vec<(i32, i32)> = Vec::new();
        // «Откидывание» лука у попавших в этом тике.
        let mut punches: HashMap<i32, i32> = HashMap::new();
        // Зельевые стрелы, выдохшиеся в земле.
        let mut faded: Vec<i32> = Vec::new();
        let mut hurt_mobs = Vec::new();
        // `EvokerFangs`: попадания клыков по игрокам и мобам в момент атаки.
        let mut fang_players: Vec<(Uuid, [f64; 3], i32, Option<Uuid>)> = Vec::new();
        let mut fang_mobs: Vec<(i32, [f64; 3], Option<Uuid>)> = Vec::new();
        let mut fangs_up: Vec<i32> = Vec::new();
        // Вернувшиеся трезубцы: позиция для клиента и предмет для дропа.
        let mut trident_syncs = Vec::new();
        let mut trident_returns: Vec<(i32, Option<Stack>, [f64; 3], bool)> = Vec::new();
        let simulated = self.simulated_set();
        let now = self.game_time.load(Ordering::Relaxed);
        let border = self.border_at(now);
        let newborn = self.newborn();
        {
            let mut arrows = self.sim().arrows.lock().unwrap();
            self.with_world(|w| {
                for (&id, a) in arrows.iter_mut() {
                    // Стрела в нетикающем чанке висит в воздухе, как и в ванили.
                    if a.held || id >= newborn {
                        continue;
                    }
                    // Ракета за игроком на элитрах идёт с ним куда угодно.
                    if a.attached.is_none()
                        && !simulated.is_empty()
                        && !simulated.contains(&chunk_of(a.pos))
                    {
                        continue;
                    }
                    // `EvokerFangs.tick`: клык ждёт `Warmup`, на −1 показывается,
                    // на −8 бьёт рамкой, раздутой на 0.2, на −23 исчезает.
                    if a.thrown_kind == Some(ar::ThrownKind::Fangs) {
                        a.age += 1;
                        let delay = i64::from(a.life) - a.age as i64;
                        if delay == -1 {
                            fangs_up.push(id);
                        }
                        if delay == -8 {
                            let pos = a.pos;
                            for (uuid, feet) in &alive {
                                if a.owner == Some(*uuid) {
                                    continue;
                                }
                                if (feet[0] - pos[0]).abs() < 0.45 + 0.3
                                    && (feet[2] - pos[2]).abs() < 0.45 + 0.3
                                    && feet[1] + 1.8 > pos[1]
                                    && feet[1] < pos[1] + 0.8
                                {
                                    fang_players.push((*uuid, pos, id, a.owner));
                                }
                            }
                            for (uuid, feet, size, mob_id) in &mob_targets {
                                if a.owner.map(|u| u.as_u128()) == Some(*uuid) {
                                    continue;
                                }
                                let half = 0.45 + size.0 / 2.0;
                                if (feet[0] - pos[0]).abs() < half
                                    && (feet[2] - pos[2]).abs() < half
                                    && feet[1] + size.1 > pos[1]
                                    && feet[1] < pos[1] + 0.8
                                {
                                    fang_mobs.push((*mob_id, pos, a.owner));
                                }
                            }
                        }
                        if delay <= -23 {
                            gone.push(id);
                        }
                        continue;
                    }
                    if a.thrown_kind == Some(ar::ThrownKind::Pearl)
                        && a.owner.is_some_and(|owner| dead_owners.contains(&owner))
                    {
                        gone.push(id);
                        continue;
                    }
                    if matches!(a.thrown_kind, Some(ar::ThrownKind::Potion)) {
                        // `age` считает только лежащих; срок полёта — `life`.
                        a.life = a.life.saturating_add(1);
                        margins.insert(id, crate::potions::splash_margin(u32::from(a.life)));
                    }
                    // `Entity.oldPosition`: сюда жемчуг переносит хозяина.
                    let start = a.pos;
                    let burst = |kind, at| {
                        if kind == ar::ThrownKind::Pearl {
                            start
                        } else {
                            at
                        }
                    };
                    let punch = a.punch;
                    // `ThrownTrident.tick`: с Loyalty после попадания летит к
                    // хозяину, игнорируя блоки (`noPhysics`).
                    if a.trident && a.loyalty > 0 && a.dealt_damage {
                        let owner = a.owner.and_then(|u| {
                            alive.iter().find(|(id, _)| *id == u).map(|(_, feet)| *feet)
                        });
                        let Some(feet) = owner else {
                            trident_returns.push((id, a.trident_item, a.pos, a.creative_only));
                            gone.push(id);
                            continue;
                        };
                        let eye = [feet[0], feet[1] + items::EYE_HEIGHT, feet[2]];
                        let d = [eye[0] - a.pos[0], eye[1] - a.pos[1], eye[2] - a.pos[2]];
                        let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                        if dist < 1.3 {
                            trident_returns.push((id, a.trident_item, feet, a.creative_only));
                            gone.push(id);
                            continue;
                        }
                        // `clientSideReturnTridentTickCount == 0`: раз за возврат.
                        if a.flight_steps == 0 {
                            a.flight_steps = 1;
                            returning.push(a.pos);
                        }
                        let loyalty = a.loyalty as f64;
                        a.pos[1] += d[1] * 0.015 * loyalty;
                        let accel = 0.05 * loyalty;
                        let len = dist.max(1e-6);
                        a.vel = [
                            a.vel[0] * 0.95 + d[0] / len * accel,
                            a.vel[1] * 0.95 + d[1] / len * accel,
                            a.vel[2] * 0.95 + d[2] / len * accel,
                        ];
                        a.pos = [
                            a.pos[0] + a.vel[0],
                            a.pos[1] + a.vel[1],
                            a.pos[2] + a.vel[2],
                        ];
                        trident_syncs.push((id, a.pos, a.facing(), a.vel));
                        continue;
                    }
                    // `Arrows::step` гасит скорость при попадании в блок.
                    // Для мишени нужна скорость до шага (направление грани и
                    // ось расчёта сигнала).
                    let vel_before = a.vel;
                    // Стрела до шага: отменённое попадание вернёт её в полёт.
                    let before = *a;
                    let was_on_fire = a.on_fire();
                    let mut undo_taken = false;
                    for hit in ar::step_fixtures(
                        a,
                        &alive,
                        &mob_boxes,
                        &fixtures,
                        |owner, target| {
                            // `Projectile.canHitEntity`: союзник без friendly
                            // fire пропускает стрелу насквозь.
                            let players = self.hub.players.lock().unwrap();
                            let name = |id: Uuid| {
                                players
                                    .values()
                                    .find(|p| p.entry.uuid == id)
                                    .map(|p| p.entry.name.clone())
                            };
                            match (name(owner), name(target)) {
                                (Some(a), Some(b)) => self.can_harm_player(&a, &b),
                                _ => true,
                            }
                        },
                        |c| boxes(w, c),
                        |c| water(w, c),
                        |from, to| border.clip_projectile(now, from, to),
                    ) {
                        if hit_events && let Some(owner) = a.owner {
                            let target = match hit {
                                ar::Hit::Block(cell, _) => Some(ProjectileTarget::Block(
                                    cell.unwrap_or(a.pos.map(|v| v.floor() as i32)),
                                )),
                                ar::Hit::Player(k, ..) => {
                                    Some(ProjectileTarget::Player(alive_ids[k].0))
                                }
                                ar::Hit::Mob(k, ..) => {
                                    Some(ProjectileTarget::Mob(mob_targets[k].3))
                                }
                                ar::Hit::Pop if a.thrown => Some(ProjectileTarget::Nothing),
                                _ => None,
                            };
                            if let Some(target) = target {
                                let entity_hit =
                                    matches!(hit, ar::Hit::Player(..) | ar::Hit::Mob(..));
                                // Отменить можно попадание в блок или сущность
                                // (не хлопок ракеты): первое за шаг откатывает весь шаг.
                                let undo = (entity_hit || matches!(hit, ar::Hit::Block(..)))
                                    .then_some((id, before))
                                    .filter(|_| !undo_taken);
                                undo_taken |= undo.is_some();
                                projectile_hits.push((
                                    owner,
                                    a.entity_name(),
                                    a.pos,
                                    target,
                                    undo,
                                    id,
                                ));
                            }
                        }
                        match hit {
                            ar::Hit::Pop => {
                                broken.push((id, true, a.pos));
                                if a.attached.is_some() && a.explosions == 0 {
                                    quiet.push(id);
                                }
                                // `dealExplosionDamage`: `f = 5 + 2·взрывов`,
                                // соседям в 5 блоках — `f·√((5−d)/5)`, если
                                // луч до тела не упирается в блок.
                                if a.explosions > 0 {
                                    let f = 5.0 + 2.0 * a.explosions as f32;
                                    let from = a.pos;
                                    let owner = a.owner;
                                    let attached = a.attached;
                                    let dist2 = |p: [f64; 3]| {
                                        (0..3).map(|i| (p[i] - from[i]).powi(2)).sum::<f64>()
                                    };
                                    let visible = |feet: [f64; 3]| {
                                        [feet[1], feet[1] + 0.5].iter().any(|&y| {
                                            let to = [feet[0], y, feet[2]];
                                            let d =
                                                [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
                                            let len =
                                                (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                                            let steps = (len / 0.25).ceil().max(1.0) as usize;
                                            (0..=steps).all(|i| {
                                                let t = i as f64 / steps as f64;
                                                let p = [
                                                    from[0] + d[0] * t,
                                                    from[1] + d[1] * t,
                                                    from[2] + d[2] * t,
                                                ];
                                                boxes(w, p.map(|v| v.floor() as i32)).is_empty()
                                            })
                                        })
                                    };
                                    for (k, (uuid, feet)) in alive.iter().enumerate() {
                                        if attached == Some(*uuid) {
                                            continue;
                                        }
                                        let d2 = dist2(*feet);
                                        if d2 > 25.0 || !visible(*feet) {
                                            continue;
                                        }
                                        blasts.push((
                                            BlastTarget::Player(k),
                                            ar::firework_damage(f, d2.sqrt()),
                                            from,
                                            owner,
                                        ));
                                    }
                                    for (uuid, feet, _, mob_id) in mob_targets.iter() {
                                        if attached.map(|u| u.as_u128()) == Some(*uuid) {
                                            continue;
                                        }
                                        let d2 = dist2(*feet);
                                        if d2 > 25.0 || !visible(*feet) {
                                            continue;
                                        }
                                        blasts.push((
                                            BlastTarget::Mob(*mob_id),
                                            ar::firework_damage(f, d2.sqrt()),
                                            from,
                                            owner,
                                        ));
                                    }
                                }
                                if let Some(owner) = a.attached
                                    && a.explosions > 0
                                {
                                    blasted.push((owner, 5.0 + 2.0 * a.explosions as f32));
                                }
                                gone.push(id);
                            }
                            ar::Hit::Block(cell, speed) if a.shatters() => {
                                struck.extend(cell);
                                self.note_projectile_break(&mut fragile, a, w, cell, speed, id);
                                landed.push(a.pos);
                                broken.push((id, false, a.pos));
                                if let Some(kind) = a.thrown_kind {
                                    impacts.push((
                                        kind,
                                        a.owner,
                                        burst(kind, a.pos),
                                        a.potion_extra,
                                        None,
                                        id,
                                    ));
                                }
                                if let Some(cell) = cell {
                                    splash_cells.insert(id, cell);
                                }
                                gone.push(id);
                            }
                            ar::Hit::Block(cell, speed) => {
                                struck.extend(cell);
                                self.note_projectile_break(&mut fragile, a, w, cell, speed, id);
                                if a.special() {
                                    let kind = a.thrown_kind.unwrap_or(ar::ThrownKind::WindCharge);
                                    special_blocks.push((kind, a.pos, id));
                                    if a.dangerous {
                                        blues.push(id);
                                    }
                                    if let Some(blast) = a.blast {
                                        yields.insert(id, blast);
                                    }
                                    gone.push(id);
                                    continue;
                                }
                                landed.push(a.pos);
                                if a.on_fire()
                                    && let Some(cell) = cell
                                {
                                    fire_blocks.push((id, cell, a.owner));
                                }
                                target_hits.push(TargetHit {
                                    arrow: id,
                                    cell,
                                    // Точка удара: стрела отступила от неё на 0.05.
                                    pos: std::array::from_fn(|i| {
                                        let v = vel_before[i];
                                        let back = if v == 0.0 { 0.0 } else { v.signum() };
                                        a.pos[i] + back * f64::from(0.05f32)
                                    }),
                                    vel: vel_before,
                                    owner: a.owner,
                                    direct: a.entity_name().to_owned(),
                                });
                                let sound = before.hit_sound(crossbow(a));
                                stuck.push((
                                    id,
                                    (a.pos, a.facing()),
                                    sound,
                                    before.crit,
                                    before.pierce > 0,
                                ));
                                a.landed = true;
                            }
                            ar::Hit::Loose => loosened.push((id, a.vel)),
                            ar::Hit::Border => {
                                bounced.push((id, a.pos, a.facing(), a.vel));
                            }
                            ar::Hit::Player(k, d, vel) => {
                                if a.thrown || a.special() {
                                    if a.special() {
                                        let kind =
                                            a.thrown_kind.unwrap_or(ar::ThrownKind::WindCharge);
                                        if a.dangerous {
                                            blues.push(id);
                                        }
                                        if let Some(blast) = a.blast {
                                            yields.insert(id, blast);
                                        }
                                        special_hits.push((
                                            kind,
                                            a.owner,
                                            a.pos,
                                            Some(alive_ids[k].0.as_u128()),
                                            id,
                                        ));
                                        gone.push(id);
                                        continue;
                                    }
                                    broken.push((id, false, a.pos));
                                    if let Some(kind) = a.thrown_kind {
                                        impacts.push((
                                            kind,
                                            a.owner,
                                            burst(kind, a.pos),
                                            a.potion_extra,
                                            Some(alive_ids[k].0),
                                            id,
                                        ));
                                    }
                                    // Снежок не ранит, но толкает
                                    // (`#knocks_back_players_even_with_zero_damage`).
                                    let ball = match a.thrown_kind {
                                        Some(ar::ThrownKind::IceBall) => {
                                            Some(ar::ice_ball_damage(vel))
                                        }
                                        Some(ar::ThrownKind::Snowball) => Some(0.0),
                                        _ => None,
                                    };
                                    if let Some(ball) = ball {
                                        hurt.push((
                                            alive_ids[k],
                                            ball,
                                            0,
                                            vel,
                                            a.owner,
                                            a.pos,
                                            (id, a.entity_name()),
                                        ));
                                    }
                                    gone.push(id);
                                } else {
                                    hurt.push((
                                        alive_ids[k],
                                        d,
                                        punch,
                                        vel,
                                        a.owner,
                                        a.pos,
                                        (id, a.entity_name()),
                                    ));
                                    hit_sounds.insert(id, (body_sound(a), a.pos));
                                    if a.on_fire() {
                                        burning_hits.push(id);
                                    }
                                    if let Some(effect) = a.arrow_effect {
                                        arrow_effects.push((alive_ids[k].0, effect, id));
                                    }
                                    for e in self.tipped_effects(a) {
                                        let e = (e.id, i32::from(e.amplifier), e.duration);
                                        arrow_effects.push((alive_ids[k].0, e, id));
                                    }
                                    if a.stopped {
                                        gone.push(id);
                                    } else if a.trident {
                                        bounced.push((id, a.pos, a.facing(), a.vel));
                                    }
                                }
                            }
                            ar::Hit::Mob(k, d, push) => {
                                if a.special() {
                                    let kind = a.thrown_kind.unwrap_or(ar::ThrownKind::WindCharge);
                                    if a.dangerous {
                                        blues.push(id);
                                    }
                                    if let Some(blast) = a.blast {
                                        yields.insert(id, blast);
                                    }
                                    special_hits.push((
                                        kind,
                                        a.owner,
                                        a.pos,
                                        Some(mob_targets[k].0),
                                        id,
                                    ));
                                    shoves.insert(id, push);
                                    gone.push(id);
                                    continue;
                                }
                                if a.thrown
                                    && let Some(kind) = a.thrown_kind
                                {
                                    // `ThrowableItemProjectile.onHit`: разбивается
                                    // и о моба.
                                    broken.push((id, false, a.pos));
                                    let hit = Uuid::from_u128(mob_targets[k].0);
                                    impacts.push((
                                        kind,
                                        a.owner,
                                        burst(kind, a.pos),
                                        a.potion_extra,
                                        Some(hit),
                                        id,
                                    ));
                                    gone.push(id);
                                    if matches!(
                                        kind,
                                        ar::ThrownKind::Potion
                                            | ar::ThrownKind::Lingering
                                            | ar::ThrownKind::Experience
                                    ) {
                                        continue;
                                    }
                                }
                                // Обычные стрелы (`thrown == false`) тоже ранят
                                // мобов; раньше ветка была только для брошенных.
                                let d = if a.thrown_kind == Some(ar::ThrownKind::IceBall) {
                                    ar::ice_ball_damage(push)
                                } else {
                                    d
                                };
                                if k < heads {
                                    head_shots.push(id);
                                }
                                if !a.thrown {
                                    hit_sounds.insert(id, (body_sound(a), a.pos));
                                }
                                if punch > 0 {
                                    punches.insert(id, punch);
                                }
                                hurt_mobs.push((
                                    mob_targets[k].3,
                                    d,
                                    push,
                                    a.owner.map(|u| u.as_u128()),
                                    a.trident_item,
                                    a.entity_name(),
                                    a.weapon,
                                    id,
                                    a.killed,
                                    a.killed_n,
                                ));
                                if a.on_fire() {
                                    burning_hits.push(id);
                                }
                                if let Some(effect) = a.arrow_effect {
                                    mob_arrow_effects.push((mob_targets[k].3, effect, id));
                                }
                                for e in self.tipped_effects(a) {
                                    let e = (e.id, i32::from(e.amplifier), e.duration);
                                    mob_arrow_effects.push((mob_targets[k].3, e, id));
                                }
                                if a.stopped {
                                    gone.push(id);
                                } else if a.trident {
                                    bounced.push((id, a.pos, a.facing(), a.vel));
                                }
                            }
                            ar::Hit::Fixture(k, d, push) => {
                                let speed: f64 = push.iter().map(|v| v * v).sum();
                                let arrow = !a.thrown && !a.special();
                                fixture_hits.push(fixtures::FixtureHit {
                                    target: fixtures[k].id,
                                    owner: a.owner,
                                    damage: match a.thrown_kind {
                                        Some(kind) => fixtures::thrown_damage(kind, push),
                                        None => d,
                                    },
                                    thrown: a.thrown_kind.filter(|_| !arrow),
                                    flaming: (arrow && a.on_fire()).then_some(speed),
                                });
                                if a.special() {
                                    let kind = a.thrown_kind.unwrap_or(ar::ThrownKind::WindCharge);
                                    if a.dangerous {
                                        blues.push(id);
                                    }
                                    if let Some(blast) = a.blast {
                                        yields.insert(id, blast);
                                    }
                                    special_hits.push((kind, a.owner, a.pos, None, id));
                                    gone.push(id);
                                } else if a.thrown {
                                    // `ThrowableItemProjectile.onHit`: зелье
                                    // разбивается, жемчуг переносит.
                                    broken.push((id, false, a.pos));
                                    if let Some(kind) = a.thrown_kind {
                                        let extra = a.potion_extra;
                                        impacts.push((
                                            kind,
                                            a.owner,
                                            burst(kind, a.pos),
                                            extra,
                                            None,
                                            id,
                                        ));
                                    }
                                    gone.push(id);
                                } else if a.stopped {
                                    gone.push(id);
                                }
                            }
                        }
                    }
                    // `BaseFireBlock.entityInside` / `Entity.lavaIgnite`: стрела
                    // загорается, пролетая сквозь огонь (8 с) или лаву (15 с).
                    // Шагов не больше 48: сорвавшаяся позиция не должна
                    // просматривать полмира под замком чанков.
                    if !a.stuck
                        && !a.thrown
                        && !a.firework
                        && a.fire_ticks < 15 * 20
                        && !water(w, a.pos.map(|c| c.floor() as i32))
                    {
                        let d = [
                            a.pos[0] - before.pos[0],
                            a.pos[1] - before.pos[1],
                            a.pos[2] - before.pos[2],
                        ];
                        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                        if len > 1e-4 {
                            let steps = ((len / 0.4).ceil() as usize).clamp(1, 48);
                            for i in 0..=steps {
                                let t = i as f64 / steps as f64;
                                let cell = [
                                    (before.pos[0] + d[0] * t).floor() as i32,
                                    (before.pos[1] + d[1] * t).floor() as i32,
                                    (before.pos[2] + d[2] * t).floor() as i32,
                                ];
                                if let Some(state) = w.block(cell) {
                                    if self.is_kind(state, kinds::LAVA) {
                                        a.fire_ticks = a.fire_ticks.max(15 * 20);
                                        break;
                                    } else if self.is_kind(state, kinds::FIRE) {
                                        a.fire_ticks = a.fire_ticks.max(8 * 20);
                                    }
                                }
                            }
                        }
                    }
                    if was_on_fire != a.on_fire() {
                        fire_flags.push((id, u8::from(a.on_fire())));
                    }
                    if a.stuck {
                        if a.fades() {
                            a.fade();
                            faded.push(id);
                        }
                        if a.age >= ar::DESPAWN || a.pos[1] < self.min_y() as f64 - 64.0 {
                            gone.push(id);
                        }
                    } else if a.pos[1] < self.min_y() as f64 - 64.0 {
                        gone.push(id);
                    }
                    // `ThrownTrident.playerTouch`: подобрать воткнутый трезубец.
                    if a.trident
                        && !(a.loyalty > 0 && a.dealt_damage)
                        && (a.stuck || a.dealt_damage)
                        && let Some((_, feet)) = alive.iter().find(|(u, f)| {
                            (a.owner.is_none() || a.owner == Some(*u))
                                && (a.pos[0] - f[0]).abs() < 0.8
                                && (a.pos[2] - f[2]).abs() < 0.8
                                && a.pos[1] >= f[1] - 0.3
                                && a.pos[1] <= f[1] + 1.8
                        })
                    {
                        trident_returns.push((id, a.trident_item, *feet, a.creative_only));
                        gone.push(id);
                    }
                }
                gone.sort_unstable();
                gone.dedup();
                eggs.extend(impacts.iter().filter_map(|hit| {
                    let egg = arrows.get(&hit.5)?.pickup_item?;
                    (hit.0 == ar::ThrownKind::Egg).then_some((hit.5, egg.item))
                }));
                for id in &gone {
                    arrows.remove(id);
                }
            });
        }
        // Плагин отменил попадание: ни урона, ни эффектов, стрела летит
        // дальше сквозь цель (шаг без столкновения, `0.99` и гравитация).
        if !projectile_hits.is_empty() {
            let vetoed = self.projectile_hit_events(std::mem::take(&mut projectile_hits));
            if !vetoed.is_empty() {
                let ids: Vec<i32> = vetoed.iter().map(|v| v.0).collect();
                gone.retain(|g| !ids.contains(g));
                stuck.retain(|s| !ids.contains(&s.0));
                bounced.retain(|b| !ids.contains(&b.0));
                hurt.retain(|h| !ids.contains(&h.6.0));
                hurt_mobs.retain(|h| !ids.contains(&h.7));
                arrow_effects.retain(|e| !ids.contains(&e.2));
                mob_arrow_effects.retain(|e| !ids.contains(&e.2));
                broken.retain(|b| !ids.contains(&b.0));
                impacts.retain(|i| !ids.contains(&i.5));
                special_hits.retain(|s| !ids.contains(&s.4));
                special_blocks.retain(|s| !ids.contains(&s.2));
                target_hits.retain(|t| !ids.contains(&t.arrow));
                fragile.retain(|hit| !ids.contains(&hit.0));
                fire_blocks.retain(|hit| !ids.contains(&hit.0));
                burning_hits.retain(|h| !ids.contains(h));
                let mut arrows = self.sim().arrows.lock().unwrap();
                for (id, mut a) in vetoed {
                    a.pos = [
                        a.pos[0] + a.vel[0],
                        a.pos[1] + a.vel[1],
                        a.pos[2] + a.vel[2],
                    ];
                    a.vel = a.vel.map(|v| v * ar::DRAG);
                    if !a.no_gravity {
                        a.vel[1] -= if a.thrown {
                            ar::THROWN_GRAVITY
                        } else {
                            ar::GRAVITY
                        };
                    }
                    a.age += 1;
                    arrows.insert(id, a);
                }
            }
        }
        // `FireworkExplodeEvent`: отменённая ракета гаснет без урона соседям.
        if self.wants(Event::FireworkExplode) {
            let vetoed: Vec<(i32, [f64; 3])> = broken
                .iter()
                .filter(|b| b.1 && !quiet.contains(&b.0))
                .filter(|b| {
                    self.entity_cancelled(Event::FireworkExplode, || {
                        self.object_token(b.0, "minecraft:firework_rocket")
                    })
                })
                .map(|b| (b.0, b.2))
                .collect();
            broken.retain(|b| !vetoed.iter().any(|v| v.0 == b.0));
            blasts.retain(|b| !vetoed.iter().any(|v| v.1 == b.2));
        }
        for (_, cell, owner) in fragile {
            if self.projectile_owner_may_break(owner) {
                // `DecoratedPotBlock.onProjectileHit`: снаряд сначала трескает вазу.
                if let Some(state) = self.block(cell)
                    && self.state_name(state) == "minecraft:decorated_pot"
                {
                    self.set_block(cell, self.cracked_pot(state));
                }
                self.break_drops(cell);
                self.set_block(cell, AIR);
            }
        }
        for (_, cell, owner) in fire_blocks {
            let flammable = self.block(cell).is_some_and(|s| {
                matches!(
                    self.state_name(s),
                    "minecraft:campfire" | "minecraft:soul_campfire" | "minecraft:tnt"
                )
            });
            if flammable && self.projectile_owner_may_break(owner) {
                self.ignite_at(cell, 0);
            }
        }
        for id in faded {
            // `Arrow.tick`: облачко (`EVENT_POTION_PUFF`) цветом зелья, затем
            // стрела становится обычной.
            self.hub
                .send_about(id, inv::entity_event(self.ids.entity_event, id, 0));
            self.hub.send_about(
                id,
                inv::set_arrow_effect_color(self.ids.set_entity_data, id, -1),
            );
        }
        for (id, flags) in fire_flags {
            self.hub.send_about(
                id,
                chunkwake_protocol::inventory::set_entity_flags(
                    self.ids.set_entity_data,
                    id,
                    flags | self.shared_of(id).bits(),
                ),
            );
        }
        for pos in landed {
            self.emit_vibration(pos, "minecraft:projectile_land");
        }
        for (owner, damage) in blasted {
            self.push_control(
                owner,
                Control::Hurt(
                    damage,
                    Cause::Fireworks(None),
                    None,
                    0.0,
                    0,
                    crate::survival::Blame::NONE,
                ),
            );
        }
        for (target, damage, pos, owner) in blasts {
            match target {
                BlastTarget::Player(k) => {
                    let (uuid, _) = alive[k];
                    let attacker = owner.filter(|o| *o != uuid).and_then(|o| {
                        self.hub
                            .players
                            .lock()
                            .unwrap()
                            .values()
                            .find(|p| p.entry.uuid == o)
                            .map(|p| p.entry.name.clone())
                    });
                    let cause =
                        Cause::Fireworks(attacker.as_deref().map(crate::survival::intern_name));
                    let blame = survival::Blame::owner(owner.map(|o| o.as_u128()));
                    self.push_control(uuid, Control::Hurt(damage, cause, Some(pos), 0.0, 0, blame));
                }
                BlastTarget::Mob(id) if self.is_villager(id) => {
                    let blow = villagers::Blow {
                        amount: damage,
                        kind: Some("minecraft:fireworks"),
                        from: Some(pos),
                        ..self.blow_by(owner.map(|o| o.as_u128()))
                    };
                    self.strike_villager(id, blow);
                }
                BlastTarget::Mob(id) => self.firework_hurt_mob(id, damage, pos, owner),
            }
        }
        for (id, rocket, pos) in broken {
            if rocket && !quiet.contains(&id) {
                self.play_sound(
                    None,
                    "minecraft:entity.firework_rocket.blast",
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
            }
            // `FireworkRocketEntity.explode` шлёт 17 (частицы взрыва), снежок, яйцо
            // и ледышка — 3; бутылки и жемчуг исчезают без события.
            let silent = impacts.iter().any(|(kind, .., it)| {
                *it == id
                    && !matches!(
                        kind,
                        ar::ThrownKind::Snowball | ar::ThrownKind::Egg | ar::ThrownKind::IceBall
                    )
            });
            if silent {
                continue;
            }
            let event = if rocket {
                crate::arrows::EVENT_FIREWORK_EXPLODE
            } else {
                crate::arrows::EVENT_BREAK
            };
            self.hub.send_about(
                id,
                chunkwake_protocol::inventory::entity_event(self.ids.entity_event, id, event),
            );
        }
        for (kind, owner, pos, extra, direct_hit, id) in impacts {
            match kind {
                ar::ThrownKind::Snowball => {}
                ar::ThrownKind::IceBall => self.play_sound(
                    None,
                    "minecraft:entity.ice_ball.break",
                    crate::sounds::NEUTRAL,
                    pos,
                    0.5,
                    crate::sounds::pitch_throw(),
                ),
                ar::ThrownKind::Egg => {
                    if rand::random::<u8>().is_multiple_of(8) {
                        let count = if rand::random::<u8>().is_multiple_of(32) {
                            4
                        } else {
                            1
                        };
                        let (count, species) = self.egg_event(id, owner, count);
                        for _ in 0..count {
                            // `chicken/variant` предмета; обычное яйцо — умеренный.
                            let shell = eggs.get(&id).map(|&egg| self.item_name(egg));
                            let variant = match shell {
                                Some("minecraft:blue_egg") => crate::mobs::CHICKEN_VARIANT_COLD,
                                Some("minecraft:brown_egg") => crate::mobs::CHICKEN_VARIANT_WARM,
                                _ => crate::mobs::CHICKEN_VARIANT_TEMPERATE,
                            };
                            let paint = |m: &mut crate::mobs::Mob| m.chicken_variant = variant;
                            self.spawn_mob_with(species, pos, 0.0, true, Some("EGG"), paint);
                        }
                    }
                }
                ar::ThrownKind::Pearl => {
                    if let Some(uuid) = owner {
                        self.pearl_lands(uuid, pos);
                    }
                }
                ar::ThrownKind::Potion => {
                    self.bottle_breaks(pos, Some(extra));
                    if self.is_water_potion(extra) {
                        let block = splash_cells.get(&id).copied();
                        self.water_splash(extra, pos, direct_hit, block, owner);
                    }
                    let margin = margins.get(&id).copied().unwrap_or(0.0);
                    self.splash_potion(extra, pos, margin, direct_hit, owner);
                }
                ar::ThrownKind::Lingering => {
                    self.bottle_breaks(pos, Some(extra));
                    // `affectEntitiesAround` общий и для оседающей бутылки воды.
                    if self.is_water_potion(extra) {
                        let block = splash_cells.get(&id).copied();
                        self.water_splash(extra, pos, direct_hit, block, owner);
                    }
                    self.spawn_lingering(extra, pos, owner);
                }
                ar::ThrownKind::Experience => {
                    // `ThrownExperienceBottle.onHit`: осколки и
                    // `ExperienceOrb.award(3 + nextInt(5) + nextInt(5))`.
                    self.bottle_breaks(pos, None);
                    let bonus =
                        (rand::random::<u8>() % 5) as i32 + (rand::random::<u8>() % 5) as i32;
                    let xp = self.exp_bottle_event(id, 3 + bonus);
                    self.spawn_orbs_with(pos, xp, crate::orbs::REASON_EXP_BOTTLE, owner, None);
                }
                // Разобраны отдельно: урон/поджог/порыв, а не «снаряд разбился».
                ar::ThrownKind::SmallFireball
                | ar::ThrownKind::LargeFireball
                | ar::ThrownKind::DragonFireball
                | ar::ThrownKind::WitherSkull
                | ar::ThrownKind::WindCharge
                | ar::ThrownKind::ShulkerBullet
                | ar::ThrownKind::LlamaSpit
                | ar::ThrownKind::Fangs => {}
            }
        }
        for (kind, pos, id) in special_blocks {
            match kind {
                ar::ThrownKind::SmallFireball => {
                    // `SmallFireball.onHitBlock`: огонь в соседней пустой клетке.
                    let at = pos.map(|c| c.floor() as i32);
                    if !self.ignite_cancelled(at, "FIREBALL", None, None) {
                        self.ignite_at(at, 0);
                    }
                }
                ar::ThrownKind::LargeFireball => {
                    self.explode_fireball(pos, yields.get(&id).copied());
                }
                ar::ThrownKind::WindCharge => self.wind_burst(pos, yields.get(&id).copied()),
                ar::ThrownKind::DragonFireball => self.dragon_fireball_hit(id, pos),
                ar::ThrownKind::WitherSkull => {
                    self.explode_skull(id, pos, yields.get(&id).copied(), blues.contains(&id));
                }
                // `ShulkerBullet.onHitBlock`.
                ar::ThrownKind::ShulkerBullet => self.play_sound(
                    None,
                    "minecraft:entity.shulker_bullet.hit",
                    crate::sounds::HOSTILE,
                    pos,
                    1.0,
                    1.0,
                ),
                _ => {}
            }
        }
        for (kind, owner, pos, direct, id) in special_hits {
            let blast = yields.get(&id).copied();
            let vel = shoves.get(&id).copied();
            let blue = blues.contains(&id);
            self.special_projectile_hit(id, kind, owner, pos, direct, blast, vel, blue);
        }
        for cell in struck {
            self.amethyst_shot(cell);
        }
        for hit in target_hits {
            if let Some(cell) = hit.cell {
                self.bell_shot(cell, hit.pos, hit.vel, hit.owner);
            }
            self.target_hit(hit.arrow, hit.pos, hit.vel, hit.owner, &hit.direct);
        }
        for hit in fixture_hits {
            self.hurt_fixture(hit);
        }
        self.hub.send_many_about(
            trident_syncs
                .into_iter()
                .flat_map(|(id, pos, facing, vel)| self.shot_sync(id, pos, facing, vel)),
        );
        for (_, item, pos, creative_only) in trident_returns {
            if !creative_only && let Some(stack) = item {
                self.drop_item(
                    pos,
                    items::pop_velocity(rand::random(), rand::random()),
                    stack,
                    Duration::ZERO,
                );
            }
        }
        for pos in returning {
            self.play_sound(
                None,
                "minecraft:item.trident.return",
                crate::sounds::NEUTRAL,
                pos,
                10.0,
                1.0,
            );
        }
        self.hub
            .send_many_about(loosened.into_iter().flat_map(|(id, vel)| {
                [
                    (id, self.arrow_grounded(id, false, false, false)),
                    (
                        id,
                        play::set_entity_motion(self.ids.set_entity_motion, id, vel),
                    ),
                ]
            }));
        self.hub.send_many_about(
            stuck
                .iter()
                .flat_map(|(id, (pos, facing), _, crit, pierce)| {
                    let [stop, place] = self.shot_sync(*id, *pos, *facing, [0.0; 3]);
                    [
                        stop,
                        place,
                        (*id, self.arrow_grounded(*id, true, *crit, *pierce)),
                    ]
                }),
        );
        for (_, (pos, _), sound, ..) in stuck {
            self.arrow_sound(sound, pos);
        }
        self.hub.send_many_about(
            bounced
                .into_iter()
                .flat_map(|(id, pos, facing, vel)| self.shot_sync(id, pos, facing, vel)),
        );
        for id in fangs_up {
            self.hub
                .send_about(id, inv::entity_event(self.ids.entity_event, id, 4));
        }
        for (uuid, pos, id, owner) in fang_players {
            let blame = survival::Blame::owner(owner.map(|o| o.as_u128()))
                .via(id, "minecraft:evoker_fangs");
            self.push_control(
                uuid,
                Control::Hurt(
                    6.0,
                    if owner.is_some() {
                        Cause::Typed("minecraft:indirect_magic")
                    } else {
                        Cause::Magic
                    },
                    Some(pos),
                    0.0,
                    0,
                    blame,
                ),
            );
        }
        if !fang_mobs.is_empty() {
            let mut hits = Vec::new();
            for &(id, at, owner) in &fang_mobs {
                let blow = villagers::Blow {
                    amount: 6.0,
                    kind: Some(match owner {
                        Some(_) => "minecraft:indirect_magic",
                        None => "minecraft:magic",
                    }),
                    from: owner.map(|_| at),
                    ..self.blow_by(owner.map(|o| o.as_u128()))
                };
                self.strike_villager(id, blow);
            }
            {
                let mut mobs = self.sim().mobs.lock().unwrap();
                for (mob_id, at, owner) in fang_mobs {
                    if let Some(e) = mobs.get_mut(&mob_id)
                        && let Some(died) = crate::mobs::hurt(
                            &mut e.mob,
                            6.0,
                            if owner.is_some() {
                                crate::mobs::Source::at(at, owner.map(|u| u.as_u128()))
                                    .kind("minecraft:indirect_magic")
                            } else {
                                crate::mobs::Source::of("minecraft:magic")
                            },
                            0.0,
                        )
                    {
                        hits.push((mob_id, died));
                    }
                }
            }
            for (mob_id, _) in hits {
                self.show_hurt(mob_id);
                self.refresh_mob(mob_id);
            }
        }
        for ((uuid, _), d, punch, vel, owner, pos, (arrow_id, arrow_name)) in hurt {
            // Стрела моба: урон `arrow` со стрелком-не-игроком растёт со сложностью.
            let shooter = owner.and_then(|o| {
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.values()
                    .find(|e| e.mob.uuid == o.as_u128())
                    .map(|e| e.mob.species.name())
            });
            let (d, cause) = match shooter {
                Some(kind) => (
                    survival::mob_damage_for(self.difficulty(), d),
                    Cause::MobArrow(kind),
                ),
                None => (d, Cause::Arrow),
            };
            let cause = match arrow_name {
                "minecraft:trident" => Cause::Typed("minecraft:trident"),
                "minecraft:ice_ball" | "minecraft:snowball" => Cause::Typed("minecraft:thrown"),
                _ => cause,
            };
            if d <= 0.0 && arrow_name != "minecraft:snowball" {
                continue;
            }
            self.push_control(
                uuid,
                Control::Hurt(
                    d,
                    cause,
                    Some(pos),
                    0.0,
                    0,
                    survival::Blame {
                        flight: Some(survival::Flight {
                            dir: [vel[0], vel[2]],
                            punch,
                            sound: hit_sounds.get(&arrow_id).map(|s| s.0),
                        }),
                        ..survival::Blame::owner(owner.map(|o| o.as_u128()))
                            .via(arrow_id, arrow_name)
                    },
                ),
            );
            if burning_hits.contains(&arrow_id) {
                let fire = Control::Ignite(ar::HIT_FIRE_TICKS);
                self.push_control(uuid, Control::AfterShot(arrow_id, Box::new(fire)));
            }
        }
        for (uuid, (effect, amplifier, duration), shot) in arrow_effects {
            let effect = Control::Effect {
                effect: survival::Effect::plain(effect, amplifier as u8, duration),
                force: false,
                command: false,
            };
            self.push_control(uuid, Control::AfterShot(shot, Box::new(effect)));
        }
        for hit in hurt_mobs.extract_if(.., |h| self.is_villager(h.0)) {
            let (id, damage, push, owner, trident, direct, _, arrow, ..) = hit;
            let marked = self
                .sim()
                .villagers
                .lock()
                .unwrap()
                .get(&id)
                .map(|v| (v.pos, v.trader));
            let Some((feet, trader)) = marked else {
                continue;
            };
            let bonus = trident.map_or(0.0, |t| self.weapon_bonus(Some(t), trader.entity_name()));
            let soft = matches!(
                direct,
                "minecraft:snowball"
                    | "minecraft:ice_ball"
                    | "minecraft:egg"
                    | "minecraft:ender_pearl"
            );
            let kind = match trident {
                Some(_) => "minecraft:trident",
                None if soft => "minecraft:thrown",
                None => "minecraft:arrow",
            };
            let blow = villagers::Blow {
                amount: damage + bonus,
                kind: Some(kind),
                from: Some([feet[0] - push[0], feet[1], feet[2] - push[2]]),
                direct: Some((arrow, direct)),
                ..self.blow_by(owner)
            };
            if blow.amount <= 0.0 && !soft || !self.strike_villager(id, blow) {
                continue;
            }
            wounded.push((id, arrow));
            if let Some(kick) = ar::punch_kick(punches.get(&arrow).copied().unwrap_or(0), push)
                && let Some(v) = self.sim().villagers.lock().unwrap().get_mut(&id)
            {
                for (v, k) in v.body.vel.iter_mut().zip(kick) {
                    *v += k;
                }
            }
            if burning_hits.contains(&arrow) {
                self.ignite_villager(id, ar::HIT_FIRE_TICKS);
            }
            if let Some(&(sound, at)) = hit_sounds.get(&arrow) {
                self.arrow_sound(sound, at);
            }
            if trident.is_none() && !soft && !self.arrow_pierces(arrow) {
                self.arrow_stuck(id);
            }
            if let Some(owner) = owner {
                let victim = self
                    .sim()
                    .villagers
                    .lock()
                    .unwrap()
                    .get(&id)
                    .map(|v| v.uuid);
                if let Some(victim) = victim {
                    self.note_hurt(Uuid::from_u128(owner), victim.as_u128());
                }
                self.advancement_player_hurt_entity(
                    Uuid::from_u128(owner),
                    trader.entity_name(),
                    direct,
                    kind,
                );
            }
        }
        if !hurt_mobs.is_empty() {
            // Достижения и добивание стрелы применяем после того, как
            // отпустим `sim.mobs`: внутри них берётся `live`, а порядок
            // захвата — `live` -> `sim.mobs`.
            let mut hurt_advancements: Vec<(Uuid, &'static str, &'static str, &'static str)> =
                Vec::new();
            let mut quarrels: Vec<(Uuid, u128)> = Vec::new();
            type ArrowKillAdv = (
                Uuid,
                &'static str,
                i32,
                [Option<&'static str>; 8],
                u8,
                Option<Stack>,
            );
            let mut arrow_kill_advancements: Vec<ArrowKillAdv> = Vec::new();
            // Стрелы скелетов и разбойников достижений и убийств никому не дают.
            let shooters: Vec<u128> = {
                let players = self.hub.players.lock().unwrap();
                let owners = hurt_mobs.iter().filter_map(|h| h.3);
                owners
                    .filter(|&o| players.contains_key(&Uuid::from_u128(o)))
                    .collect()
            };
            let mut mobs = self.sim().mobs.lock().unwrap();
            let mut damaged = Vec::new();
            let mut struck = Vec::new();
            let mut stuck_in = Vec::new();
            let mut died = Vec::new();
            let mut killers = Vec::new();
            let mut strikes = Vec::new();
            for (
                id,
                damage,
                push,
                owner,
                trident,
                direct,
                weapon,
                arrow_id,
                arrow_kills,
                arrow_kills_n,
            ) in hurt_mobs
            {
                let mut damage = damage;
                let victim = mobs.get(&id).map(|e| e.mob.species);
                if let Some(item) = trident
                    && let Some(kind) = victim
                {
                    damage += self.weapon_bonus(Some(item), kind.name());
                }
                // `Snowball.getDamage`: ранит только ифрита.
                if direct == "minecraft:snowball" && victim == Some(crate::mobs::Species::Blaze) {
                    damage = 3.0;
                }
                // Снежок, яйцо и жемчуг не ранят, но толкают (`hurt(thrown, 0)`).
                let soft = matches!(
                    direct,
                    "minecraft:snowball"
                        | "minecraft:ice_ball"
                        | "minecraft:egg"
                        | "minecraft:ender_pearl"
                );
                let damage_type = if trident.is_some() {
                    "minecraft:trident"
                } else if soft {
                    "minecraft:thrown"
                } else {
                    "minecraft:arrow"
                };
                // `WitherBoss.hurtServer`: своих (`#wither_friends`) не ранит.
                let friendly = victim == Some(crate::mobs::Species::Wither)
                    && owner.is_some_and(|o| {
                        mobs.values()
                            .any(|e| e.mob.uuid == o && e.mob.species.is_undead())
                    });
                // `EnderDragon.hurt`: ранит только игрок.
                let friendly = friendly
                    || victim == Some(crate::mobs::Species::EnderDragon)
                        && owner.is_none_or(|o| mobs.values().any(|e| e.mob.uuid == o));
                if let Some(e) = mobs.get_mut(&id) {
                    e.mob.dragon_head_hit = head_shots.contains(&arrow_id);
                }
                if (damage > 0.0 || soft)
                    && !friendly
                    && let Some(entry) = mobs.get_mut(&id)
                    && let feet = entry.mob.pos
                    && let Some(dead) = crate::mobs::hurt(
                        &mut entry.mob,
                        damage,
                        // `Projectile.calculateHorizontalHurtKnockbackDirection`:
                        // толкает по полёту, а не от точки удара.
                        crate::mobs::Source::projectile(
                            [feet[0] - push[0], feet[1], feet[2] - push[2]],
                            owner,
                        )
                        .kind(damage_type)
                        .via(Some((arrow_id, direct))),
                        f64::from(0.4f32),
                    )
                {
                    damaged.push(entry.mob.pos);
                    wounded.push((id, arrow_id));
                    // `AbstractArrow.doKnockback`.
                    let punch = punches.get(&arrow_id).copied().unwrap_or(0);
                    if let Some(kick) = ar::punch_kick(punch, push) {
                        let yields = (1.0 - entry.mob.knockback_resistance()).max(0.0);
                        if yields > 0.0 {
                            entry.mob.needs_sync = true;
                            entry.mob.vel[0] += kick[0] * yields;
                            entry.mob.vel[1] += kick[1];
                            entry.mob.vel[2] += kick[2] * yields;
                        }
                    }
                    if trident.is_none() && !soft {
                        stuck_in.push((id, arrow_id));
                    }
                    // `AbstractArrow.onHitEntity`: огонь остаётся, только если урон прошёл.
                    if burning_hits.contains(&arrow_id) && !entry.mob.species.info().fire_immune {
                        entry.environment.burning =
                            entry.environment.burning.max(ar::HIT_FIRE_TICKS);
                    }
                    let shooter = owner.filter(|o| shooters.contains(o));
                    if let (Some(owner), Some(victim)) = (shooter, victim) {
                        quarrels.push((Uuid::from_u128(owner), entry.mob.uuid));
                        hurt_advancements.push((
                            Uuid::from_u128(owner),
                            victim.name(),
                            direct,
                            damage_type,
                        ));
                    }
                    if dead {
                        died.push(entry.mob.pos);
                        if let Some(owner) = shooter {
                            killers.push((id, Uuid::from_u128(owner), damage_type));
                        }
                        // `KilledByArrowTrigger`: жертвы этой стрелы.
                        if trident.is_none()
                            && !soft
                            && let Some(owner) = shooter
                            && let Some(victim) = victim
                        {
                            arrow_kill_advancements.push((
                                Uuid::from_u128(owner),
                                victim.name(),
                                arrow_id,
                                arrow_kills,
                                arrow_kills_n,
                                weapon,
                            ));
                        }
                    }
                    if let Some(item) = trident
                        && chunkwake_protocol::components::stack_level(
                            item.extra,
                            "minecraft:channeling",
                        ) > 0
                        && self.weather().thunder
                    {
                        strikes.push((
                            owner,
                            [
                                entry.mob.pos[0].floor() as i32,
                                entry.mob.pos[1].floor() as i32,
                                entry.mob.pos[2].floor() as i32,
                            ],
                        ));
                    }
                    struck.push((id, arrow_id));
                }
            }
            drop(mobs);
            for (id, arrow) in struck {
                if let Some(&(sound, at)) = hit_sounds.get(&arrow) {
                    self.arrow_sound(sound, at);
                }
                self.refresh_mob(id);
            }
            for (id, arrow) in stuck_in {
                if !self.arrow_pierces(arrow) {
                    self.arrow_stuck(id);
                }
            }
            for (owner, victim) in quarrels {
                self.note_hurt(owner, victim);
            }
            for (owner, victim, direct, damage_type) in hurt_advancements {
                self.advancement_player_hurt_entity(owner, victim, direct, damage_type);
            }
            for (owner, victim, arrow_id, arrow_kills, arrow_kills_n, weapon) in
                arrow_kill_advancements
            {
                let mut victims: Vec<&'static str> = arrow_kills[..arrow_kills_n as usize]
                    .iter()
                    .flatten()
                    .copied()
                    .collect();
                victims.push(victim);
                {
                    let mut arrows = self.sim().arrows.lock().unwrap();
                    if let Some(arrow) = arrows.get_mut(&arrow_id)
                        && (arrow.killed_n as usize) < arrow.killed.len()
                    {
                        arrow.killed[arrow.killed_n as usize] = Some(victim);
                        arrow.killed_n += 1;
                    }
                }
                let weapon = weapon.map(|s| self.item_name(s.item));
                let live = self.live.lock().unwrap().get(&owner).cloned();
                let (slots, selected) = match &live {
                    Some(l) => (&l.slots[..], l.selected),
                    None => (&[][..], 0),
                };
                self.advancement_killed_by_arrow(owner, &victims, weapon, slots, selected);
            }
            for (id, uuid, damage) in killers {
                self.set_mob_killer(id, uuid, -1, Some(damage));
            }
            for (owner, pos) in strikes {
                match owner {
                    Some(owner) => self.channel_lightning(Uuid::from_u128(owner), pos),
                    None => {
                        self.strike_block(pos);
                    }
                }
            }
            for pos in damaged {
                self.emit_vibration(pos, "minecraft:entity_damage");
            }
            for pos in died {
                self.emit_vibration(pos, "minecraft:entity_die");
            }
        }
        // `Arrow.doPostHurtEffects`: зелье действует, только если урон прошёл.
        mob_arrow_effects.retain(|e| wounded.contains(&(e.0, e.2)));
        for (id, (effect, amplifier, duration), _) in mob_arrow_effects {
            let Some(name) = self.effect_name(effect) else {
                continue;
            };
            let instant = survival::instant_effect(name, amplifier as u8);
            self.mob_potion_effect(
                id,
                survival::Effect::plain(effect, amplifier as u8, duration),
                instant,
                1.0,
                None,
                None,
            );
        }
        self.hub.remove_tracked(&gone);
    }

    /// Осколки и звон бутылки; `None` — бутылка опыта. Мгновенные зелья
    /// (`Potion.hasInstantEffects`) сыплют другими частицами.
    fn bottle_breaks(&self, pos: [f64; 3], potion: Option<u32>) {
        const WATER: i32 = -13_083_194;
        let base = potion.and_then(|extra| {
            let patch = chunkwake_protocol::components::get(extra);
            let id = crate::potions::contents(&patch, self.survival.potion_component)?.potion?;
            self.survival.potions.get(id as usize)
        });
        let instant = base.is_some_and(|name| {
            crate::potions::effects(name).iter().any(|e| {
                matches!(
                    e.effect,
                    "minecraft:instant_health"
                        | "minecraft:instant_damage"
                        | "minecraft:saturation"
                )
            })
        });
        let color = potion.map_or(WATER, |extra| self.potion_color(extra));
        let (shards, crash) = if instant { (2007, 1054) } else { (2002, 1053) };
        let at = pos.map(|v| v.floor() as i32);
        for (event, data) in [(shards, color), (crash, 0)] {
            let packet = play::level_event(self.ids.level_event, event, at, data, false);
            self.hub.send(None, packet);
        }
    }

    /// Эффекты из `potion_contents` предмета-зелья (базовый зелья + свои).
    pub(super) fn potion_effects(&self, extra: u32) -> Vec<survival::Effect> {
        let patch = chunkwake_protocol::components::get(extra);
        let Some(contents) = crate::potions::contents(&patch, self.survival.potion_component)
        else {
            return Vec::new();
        };
        let mut effects = Vec::new();
        if let Some(id) = contents.potion
            && let Some(name) = self.survival.potions.get(id as usize)
        {
            for brew in crate::potions::effects(name) {
                if let Some(&effect_id) = self.survival.effects.get(brew.effect) {
                    effects.push(survival::Effect::plain(
                        effect_id,
                        brew.amplifier,
                        brew.duration,
                    ));
                }
            }
        }
        effects.extend(contents.effects.into_iter().map(|e| survival::Effect {
            id: e.id,
            amplifier: e.amplifier,
            duration: e.duration,
            ambient: e.ambient,
            particles: e.particles,
            show_icon: e.show_icon,
            age: 0,
        }));
        effects
    }

    pub(super) fn splash_potion(
        &self,
        extra: u32,
        pos: [f64; 3],
        margin: f64,
        direct_hit: Option<Uuid>,
        owner: Option<Uuid>,
    ) {
        // `HealOrHarmMobEffect`: у урона от брошенного зелья виновник — метатель.
        let blame = survival::Blame::owner(owner.map(|o| o.as_u128()));
        let effects = self.potion_effects(extra);
        if effects.is_empty() {
            return;
        }
        let Ok(picked) = self.splash_event(extra, pos, margin, direct_hit) else {
            return;
        };
        let players: Vec<_> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.collects)
            .map(|p| (p.entry.uuid, p.pos))
            .collect();
        for (uuid, feet) in players {
            let reach = crate::potions::splash_reach(pos, margin, feet, crate::mobs::PLAYER_SIZE);
            let Some(distance) = reach.or((direct_hit == Some(uuid)).then_some(0.0)) else {
                continue;
            };
            let mut strength = crate::potions::splash_strength(distance, direct_hit == Some(uuid));
            if let Some(picked) = &picked {
                match picked.get(&format!("P:{uuid}")) {
                    Some(&s) => strength = s,
                    None => continue,
                }
            }
            for mut effect in effects.iter().copied() {
                match survival::instant_effect(
                    self.effect_name(effect.id).unwrap_or_default(),
                    effect.amplifier,
                ) {
                    survival::Instant::Heal(amount) => {
                        self.push_control(
                            uuid,
                            Control::Heal(crate::potions::splash_instant_amount(amount, strength)),
                        );
                        continue;
                    }
                    survival::Instant::Harm(amount) => {
                        self.push_control(
                            uuid,
                            Control::Hurt(
                                crate::potions::splash_instant_amount(amount, strength),
                                Cause::Typed("minecraft:indirect_magic"),
                                Some(pos),
                                0.0,
                                0,
                                blame,
                            ),
                        );
                        continue;
                    }
                    _ => {}
                }
                if effect.duration > 1 {
                    effect.duration = (effect.duration as f64 * strength).round() as i32;
                }
                if effect.duration < 20
                    && !matches!(
                        self.effect_name(effect.id),
                        Some("minecraft:instant_health" | "minecraft:instant_damage")
                    )
                {
                    continue;
                }
                self.push_control(
                    uuid,
                    Control::Effect {
                        effect,
                        force: false,
                        command: false,
                    },
                );
            }
        }
        // Мобы в радиусе 4: те же эффекты, но `active_effects` вместо Vitals.
        self.splash_mobs(&effects, pos, margin, picked.as_ref(), direct_hit, blame.by);
    }
}
