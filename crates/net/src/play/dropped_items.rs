//! Выпавшие предметы и сферы опыта.

use super::*;

/// Чем кончилось касание блоков за тик предмета.
#[derive(Default)]
pub(super) struct Touch {
    /// Здоровье вышло: предмет сгорел.
    burnt: bool,
    /// Горящим попал в этот котёл.
    cauldron: Option<[i32; 3]>,
}

#[own_unit]
impl PlayPlan {
    /// `GiveCommand.giveItem`: каждая вошедшая стопка звучит как подобранная и
    /// на миг показана предметом, а `left` невошедших падает под ноги — поднять
    /// их может только этот игрок.
    pub(super) fn show_given(&self, uuid: Uuid, stack: Stack, left: i32, max: i32) {
        let Some((feet, yaw, pitch)) = self.player_at(uuid) else {
            return;
        };
        let max = max.max(1);
        let throw = |count: i32| {
            let vel = items::throw_velocity(yaw, pitch, rand::random());
            let stack = Stack { count, ..stack };
            self.drop_item(items::throw_origin(feet), vel, stack, Duration::ZERO)
        };
        let taken = stack.count - left;
        for _ in 0..(taken + max - 1) / max {
            let shown = throw(1);
            if let Some(item) = self.sim().dropped.lock().unwrap().get_mut(&shown) {
                // `makeFakeItem`: поднять нельзя, исчезнет в следующий тик.
                item.pickup_delay = items::NEVER_PICK_UP;
                item.age = items::LIFETIME_TICKS - 1;
            }
            let pitch = ((rand::random::<f32>() - rand::random::<f32>()) * 0.7 + 1.0) * 2.0;
            self.player_sound(uuid, "minecraft:entity.item.pickup", 0.2, pitch);
        }
        let mut left = left;
        while left > 0 {
            let count = left.min(max);
            left -= count;
            let item = throw(count);
            if let Some(item) = self.sim().dropped.lock().unwrap().get_mut(&item) {
                item.target = Some(uuid.as_u128());
            }
        }
    }

    /// Бросает предмет: клиентам — спавн со скоростью, дальше физику ведёт
    /// `tick_items`.
    pub(super) fn drop_item(
        &self,
        from: [f64; 3],
        vel: [f64; 3],
        stack: Stack,
        delay: Duration,
    ) -> i32 {
        let entity_id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        let item = Dropped::new(from, vel, stack, delay);
        self.index_drop(entity_id, from);
        self.sim().dropped.lock().unwrap().insert(entity_id, item);
        self.mark_work();
        let tracked = Tracked {
            id: entity_id,
            pos: from,
            range: self.tracking_range(self.survival.item_entity_type),
        };
        self.hub.spawn_tracked(
            tracked,
            [
                play::add_entity_moving(
                    self.ids.add_entity,
                    entity_id,
                    entity_uuid(entity_id),
                    self.survival.item_entity_type,
                    from,
                    vel,
                    0.0,
                    0.0,
                    0,
                ),
                chunkwake_protocol::inventory::set_entity_item(
                    self.ids.set_entity_data,
                    entity_id,
                    Some(stack),
                ),
            ],
        );
        entity_id
    }

    /// `CraftEntityTypes`: `World.spawnEntity(ITEM)` создаёт камень с задержкой
    /// подбора, как ванильный `ItemEntity`.
    pub(crate) fn summon_item(&self, pos: [f64; 3]) -> Option<i32> {
        let item = self.item_id("minecraft:stone")?;
        Some(self.drop_item(
            pos,
            [0.0; 3],
            Stack::new(item, 1),
            crate::items::BLOCK_DELAY,
        ))
    }

    /// `ExperienceOrb.award`: сферы на `amount` очков в точке `pos`.
    pub(super) fn spawn_orbs_with(
        &self,
        pos: [f64; 3],
        amount: i32,
        reason: u8,
        trigger: Option<Uuid>,
        source: Option<Uuid>,
    ) {
        for value in crate::orbs::award(amount) {
            // `tryMergeToExisting`: та же величина рядом — в неё (+1 к счёту).
            {
                let roll = rand::Rng::gen_range(&mut rand::thread_rng(), 0..40);
                let mut orbs = self.sim().orbs.lock().unwrap();
                if let Some(o) = orbs.iter_mut().find_map(|(&id, o)| {
                    (crate::orbs::touching(pos, o.pos, 0.0)
                        && crate::orbs::can_absorb_spawn(id, roll, value, o))
                    .then_some(o)
                }) {
                    o.count += 1;
                    o.age = 0;
                    continue;
                }
            }
            let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
            let vel = crate::orbs::spawn_velocity(rand::random());
            let orb = crate::orbs::Orb {
                pos,
                vel,
                on_ground: false,
                value,
                count: 1,
                age: 0,
                reason,
                trigger,
                source,
            };
            self.sim().orbs.lock().unwrap().insert(id, orb);
            self.mark_work();
            let range = self.tracking_range(self.survival.orb_entity_type);
            let tracked = Tracked { id, pos, range };
            self.hub.spawn_tracked(tracked, self.orb_packets(id, &orb));
        }
    }

    /// `/summon minecraft:experience_orb`: орб с заданным `Value`.
    pub(crate) fn summon_orb(&self, pos: [f64; 3], value: i32) -> Option<i32> {
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        let orb = crate::orbs::Orb {
            pos,
            vel: [0.0; 3],
            on_ground: false,
            value: value.max(1),
            count: 1,
            age: 0,
            reason: crate::orbs::REASON_UNKNOWN,
            trigger: None,
            source: None,
        };
        self.sim().orbs.lock().unwrap().insert(id, orb);
        self.mark_work();
        let range = self.tracking_range(self.survival.orb_entity_type);
        let tracked = Tracked { id, pos, range };
        self.hub.spawn_tracked(tracked, self.orb_packets(id, &orb));
        Some(id)
    }

    pub(super) fn orb_packets(&self, id: i32, o: &crate::orbs::Orb) -> [Vec<u8>; 2] {
        [
            play::add_entity_moving(
                self.ids.add_entity,
                id,
                Uuid::from_u128(id as u128 | 1 << 64),
                self.survival.orb_entity_type,
                o.pos,
                o.vel,
                0.0,
                0.0,
                0,
            ),
            chunkwake_protocol::inventory::set_orb_value(self.ids.set_entity_data, id, o.value),
        ]
    }

    pub(super) fn track_orbs(&self, out: &mut Vec<Tracked>) {
        let range = self.tracking_range(self.survival.orb_entity_type);
        for (&id, o) in self.sim().orbs.lock().unwrap().iter() {
            out.push(Tracked {
                id,
                pos: o.pos,
                range,
            });
        }
    }

    pub(super) fn orb_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let orbs = self.sim().orbs.lock().unwrap();
        Some(self.orb_packets(id, orbs.get(&id)?).to_vec())
    }

    /// Движение сферы за тик (`ExperienceOrb.tick`); `true` — клиенту нужна
    /// синхронизация.
    fn orb_physics(
        &self,
        o: &mut crate::orbs::Orb,
        target: Option<[f64; 3]>,
        w: &WorldView<'_>,
    ) -> bool {
        use crate::orbs;
        let was = (o.on_ground, target.is_some());
        self.fluid_push(w, o.pos, orbs::SIZE, &mut o.vel);
        let eye = [o.pos[0], o.pos[1] + orbs::EYE_HEIGHT, o.pos[2]];
        if self.eye_in_water(w, eye) {
            orbs::float(&mut o.vel);
        } else {
            o.vel[1] -= orbs::GRAVITY;
        }
        let cell = o.pos.map(|c| c.floor() as i32);
        let lava = w.block(cell).is_some_and(|s| {
            crate::fluids::state_fluid(&self.survival.placement, s)
                .is_some_and(|f| f.kind == crate::fluids::Kind::Lava)
        });
        if lava {
            let side = || f64::from((rand::random::<f32>() - rand::random::<f32>()) * 0.2);
            o.vel = [side(), f64::from(0.2f32), side()];
        }
        if let Some(target) = target {
            orbs::pull(o, target);
        }
        let fall = o.vel[1];
        let body = entity_move::Body {
            size: orbs::SIZE,
            gravity: orbs::GRAVITY,
        };
        let step = self.move_body(w, body, &mut o.pos, &mut o.vel);
        o.on_ground = step.landed;
        let mut friction = 0.98f32;
        if step.landed {
            friction *= self.ground_friction(step.ground);
        }
        o.vel = o.vel.map(|v| v * f64::from(friction));
        if step.landed && fall < -orbs::GRAVITY {
            o.vel[1] = -fall * 0.4;
        }
        o.age += 1;
        // Ведомую сферу клиент сам не тянет: синхронизация каждые 2 тика.
        target.is_some() && o.age.is_multiple_of(2)
            || o.age.is_multiple_of(20)
            || was != (o.on_ground, target.is_some())
    }

    /// Тик сфер: тяга к ближайшему игроку в 8 блоках, физика, исчезновение.
    pub(super) fn tick_orbs(&self) {
        let mut orbs = self.sim().orbs.lock().unwrap();
        if orbs.is_empty() {
            return;
        }
        let now = self.game_time.load(Ordering::Relaxed);
        let border = self.border_at(now);
        // Наблюдатели и мёртвые сферы не притягивают (`EntitySelector.NO_SPECTATORS`).
        let players: Vec<[f64; 3]> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.collects)
            .map(|p| p.pos)
            .collect();
        let min_y = self.min_y();
        let simulated = self.simulated_set();
        let mut syncs = Vec::new();
        let mut gone = Vec::new();
        self.with_world(|w| {
            for (&id, o) in orbs.iter_mut() {
                // Сфера вне симуляции висит на месте, пока чанк не начнут тикать.
                if !simulated.is_empty() && !simulated.contains(&chunk_of(o.pos)) {
                    continue;
                }
                let near = players
                    .iter()
                    .map(|p| {
                        (
                            p,
                            (p[0] - o.pos[0]).powi(2)
                                + (p[1] - o.pos[1]).powi(2)
                                + (p[2] - o.pos[2]).powi(2),
                        )
                    })
                    .filter(|(_, d)| *d < crate::orbs::FOLLOW_RANGE.powi(2))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(p, _)| *p);
                let old_pos = o.pos;
                let mut sync = self.orb_physics(o, near, w);
                let clipped = border.clip_movement(now, old_pos, o.pos, 0.5);
                for axis in [0, 2] {
                    if clipped[axis] != o.pos[axis] {
                        o.pos[axis] = clipped[axis];
                        o.vel[axis] = 0.0;
                        sync = true;
                    }
                }
                if sync {
                    syncs.push((id, o.pos, o.vel, o.on_ground));
                }
                if o.age >= crate::orbs::LIFETIME_TICKS
                    || o.pos[1] < min_y as f64 - items::VOID_DEPTH
                {
                    gone.push(id);
                }
            }
        });
        for id in &gone {
            orbs.remove(id);
        }
        // `scanForMerges` раз в 20 тиков: соседние сферы той же величины сливаются.
        let ids: Vec<i32> = orbs
            .iter()
            .filter(|(_, o)| o.age % 20 == 1)
            .map(|(&id, _)| id)
            .collect();
        // Сетка по блокам: касание — не дальше 1.0 по осям, хватает соседних клеток.
        let cell = |p: [f64; 3]| p.map(|c| c.floor() as i32);
        let mut grid: FastMap<[i32; 3], Vec<i32>> = FastMap::default();
        if !ids.is_empty() {
            for (&id, o) in orbs.iter() {
                grid.entry(cell(o.pos)).or_default().push(id);
            }
        }
        let mut merges: Vec<(i32, i32)> = Vec::new();
        for a in ids {
            let Some(&oa) = orbs.get(&a) else { continue };
            let c = cell(oa.pos);
            let others = (-1..=1)
                .flat_map(|dx| (-1..=1).flat_map(move |dy| (-1..=1).map(move |dz| [dx, dy, dz])))
                .filter_map(|o| grid.get(&[c[0] + o[0], c[1] + o[1], c[2] + o[2]]))
                .flatten()
                .copied()
                .filter(|&b| {
                    b != a
                        && orbs.get(&b).is_some_and(|ob| {
                            ob.value == oa.value && crate::orbs::touching(oa.pos, ob.pos, 0.5)
                        })
                });
            merges.extend(others.map(|b| (a, b)));
        }
        if !merges.is_empty() && self.wants(Event::OrbMerge) {
            // Плагин зовётся без замка сфер.
            drop(orbs);
            merges.retain(|&(a, b)| {
                !self.entity_cancelled(Event::OrbMerge, || {
                    format!("{} {}", self.event_entity(a), self.event_entity(b))
                })
            });
            orbs = self.sim().orbs.lock().unwrap();
        }
        for (a, b) in merges {
            if !orbs.contains_key(&a) {
                continue;
            }
            if let Some(ob) = orbs.remove(&b) {
                let o = orbs.get_mut(&a).unwrap();
                o.count += ob.count;
                o.age = o.age.min(ob.age);
                gone.push(b);
            }
        }
        drop(orbs);
        // Синхронизация всех сущностей тика — одной рассылкой.
        let gone_set: HashSet<i32> = gone.iter().copied().collect();
        self.hub.send_many_about(
            syncs
                .drain(..)
                .filter(|s| !gone_set.contains(&s.0))
                .flat_map(|(id, pos, vel, on_ground)| {
                    [
                        (
                            id,
                            play::entity_position_sync(
                                self.ids.entity_position_sync,
                                id,
                                pos,
                                0.0,
                                0.0,
                                on_ground,
                            ),
                        ),
                        (
                            id,
                            play::set_entity_motion(self.ids.set_entity_motion, id, vel),
                        ),
                    ]
                }),
        );
        self.hub.remove_tracked(&gone);
    }

    /// Сфера у ног игрока (`ExperienceOrb.playerTouch`): ID, величина, позиция.
    pub(super) fn orb_near(&self, feet: [f64; 3]) -> Option<(i32, i32, [f64; 3])> {
        self.sim()
            .orbs
            .lock()
            .unwrap()
            .iter()
            .find(|(_, o)| items::in_reach(feet, o.pos))
            .map(|(&id, o)| (id, o.value, o.pos))
    }

    /// Забрать одну сферу из `id` (слитая отдаёт по одной, исчезает на последней).
    pub(super) fn take_orb(&self, id: i32, collector: i32) -> bool {
        let mut orbs = self.sim().orbs.lock().unwrap();
        let Some(o) = orbs.get_mut(&id) else {
            return false;
        };
        o.count -= 1;
        let last = o.count == 0;
        if last {
            orbs.remove(&id);
        }
        drop(orbs);
        // Клиент на подбор сферы сам играет её звук.
        self.hub.send_about(
            id,
            chunkwake_protocol::inventory::take_item_entity(
                self.ids.take_item_entity,
                id,
                collector,
                1,
            ),
        );
        if last {
            self.hub.remove_tracked(&[id]);
        }
        true
    }

    /// Подбор сферы: `PlayerPickupExperienceEvent` (отмена — сфера остаётся),
    /// Починка с `PlayerItemMendEvent`, остаток через `PlayerExpChangeEvent`.
    /// `true` — сфера забрана.
    pub(super) async fn absorb_orb(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        collector: i32,
        state: &mut PlayerState,
        (id, value, pos): (i32, i32, [f64; 3]),
    ) -> Result<bool, NetError> {
        if self
            .cancelled(Event::PickupXp, uuid, || {
                format!("{value} {} {} {}", pos[0], pos[1], pos[2])
            })
            .await
        {
            return Ok(false);
        }
        if !self.take_orb(id, collector) {
            return Ok(false);
        }
        let slots = [state.inv.held_slot(), survival::OFFHAND, 5, 6, 7, 8];
        let names = ["HAND", "OFF_HAND", "HEAD", "CHEST", "LEGS", "FEET"];
        let mut left = value;
        let mut changed = Vec::new();
        // `repairPlayerItems`: случайный повреждённый предмет с Починкой, пока есть опыт.
        while left > 0 {
            let open: Vec<usize> = (0..slots.len())
                .filter(|&k| {
                    state.inv.slots[slots[k]].is_some_and(|s| {
                        s.damage > 0
                            && chunkwake_protocol::components::stack_level(
                                s.extra,
                                "minecraft:mending",
                            ) > 0
                    })
                })
                .collect();
            if open.is_empty() {
                break;
            }
            let k = open[rand::Rng::gen_range(&mut rand::thread_rng(), 0..open.len())];
            let Some(mut s) = state.inv.slots[slots[k]] else {
                break;
            };
            let mut repair = crate::orbs::mend_repair(left, s.damage);
            let reply = self
                .plugin_event(Event::Mend, uuid, || {
                    format!(
                        "{} {repair} {left} {}",
                        names[k],
                        crate::stack_nbt::to_line(s, self.item_name(s.item))
                    )
                })
                .await;
            match reply.as_deref().map(str::trim) {
                Some("c") => break,
                Some(r) if !r.is_empty() => {
                    repair = r.parse::<i32>().unwrap_or(repair).clamp(0, s.damage)
                }
                _ => {}
            }
            if repair <= 0 {
                break;
            }
            s.damage -= repair;
            state.inv.slots[slots[k]] = Some(s);
            changed.push(slots[k]);
            left = crate::orbs::mend_left(left, repair);
        }
        if !changed.is_empty() {
            changed.dedup();
            self.send_slots(conn, &mut state.inv, &changed).await?;
        }
        if left > 0
            && let Some(r) = self
                .plugin_event(Event::ExpChange, uuid, || left.to_string())
                .await
            && let Ok(n) = r.trim().parse::<i32>()
        {
            left = n;
        }
        if left != 0 {
            let old = state.xp.level;
            state.xp.add_points(left);
            self.send_xp(conn, collector, &state.xp).await?;
            self.xp_sounds(uuid, old, &state.xp);
        }
        Ok(true)
    }

    /// Игрок бросает предмет вперёд (`Player.drop`).
    pub(super) fn throw(&self, uuid: Uuid, feet: [f64; 3], yaw: f32, pitch: f32, stack: Stack) {
        let name = self.item_name(stack.item).to_owned();
        self.award_stat(uuid, "minecraft:dropped", &name, stack.count);
        self.award_stat(uuid, "minecraft:custom", "minecraft:drop", 1);
        let id = self.drop_item(
            items::throw_origin(feet),
            items::throw_velocity(yaw, pitch, rand::random()),
            stack,
            items::THROW_DELAY,
        );
        if let Some(d) = self.sim().dropped.lock().unwrap().get_mut(&id) {
            d.owner = Some(uuid.as_u128());
        }
    }

    pub(super) fn track_drops(&self, out: &mut Vec<Tracked>) {
        let range = self.tracking_range(self.survival.item_entity_type);
        for (&id, d) in self.sim().dropped.lock().unwrap().iter() {
            out.push(Tracked {
                id,
                pos: d.pos,
                range,
            });
        }
    }

    /// Пакеты спавна предмета на земле для нового зрителя.
    pub(super) fn drop_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let dropped = self.sim().dropped.lock().unwrap();
        let d = dropped.get(&id)?;
        Some(vec![
            play::add_entity_moving(
                self.ids.add_entity,
                id,
                entity_uuid(id),
                self.survival.item_entity_type,
                d.pos,
                d.vel,
                0.0,
                0.0,
                0,
            ),
            chunkwake_protocol::inventory::set_entity_item(
                self.ids.set_entity_data,
                id,
                Some(d.stack),
            ),
        ])
    }

    /// Подбор предметов у ног игрока в инвентарь. Возвращает изменённые слоты.
    /// Предметы, которые игрок подберёт в этот тик (для событий плагинов).
    /// Кладёт предмет в индекс по его чанку. Зовётся при появлении и при
    /// переносе между чанками (предметы летают).
    pub(super) fn index_drop(&self, id: i32, pos: [f64; 3]) {
        let chunk = (pos[0].floor() as i32 >> 4, pos[2].floor() as i32 >> 4);
        self.sim()
            .dropped_by_chunk
            .lock()
            .unwrap()
            .entry(chunk)
            .or_default()
            .push(id);
    }

    /// Пометить индекс «чанк -> предметы» устаревшим после изъятия предмета.
    pub(super) fn mark_drops_dirty(&self) {
        self.sim().drops_dirty.store(true, Ordering::Relaxed);
    }

    /// Пересобирает индекс «чанк → предметы» по текущему набору.
    pub(super) fn rebuild_drop_index(&self) {
        let dropped = self.sim().dropped.lock().unwrap();
        let mut cells: Vec<(i32, (i32, i32))> = Vec::with_capacity(dropped.len());
        for (&id, d) in dropped.iter() {
            let chunk = (d.pos[0].floor() as i32 >> 4, d.pos[2].floor() as i32 >> 4);
            cells.push((id, chunk));
        }
        // Замок индекса — только после `dropped`: `drops_near` берёт их в том
        // же порядке, иначе сессия игрока и тик могли бы встать намертво.
        drop(dropped);
        let mut index = self.sim().dropped_by_chunk.lock().unwrap();
        // Карта и векторы переиспользуются: новый `HashMap` на каждый тик —
        // это аллокация на чанк с предметами, то есть на весь бой.
        for ids in index.values_mut() {
            ids.clear();
        }
        for (id, chunk) in cells {
            index.entry(chunk).or_default().push(id);
        }
        index.retain(|_, ids| !ids.is_empty());
    }

    /// Предметы в чанке и его соседях в пределах `r` чанков.
    pub(super) fn drops_near(&self, pos: [f64; 3], r: i32) -> Vec<(i32, Dropped)> {
        let (cx, cz) = (pos[0].floor() as i32 >> 4, pos[2].floor() as i32 >> 4);
        let index = self.sim().dropped_by_chunk.lock().unwrap();
        let dropped = self.sim().dropped.lock().unwrap();
        let mut out = Vec::new();
        for dx in -r..=r {
            for dz in -r..=r {
                let Some(ids) = index.get(&(cx + dx, cz + dz)) else {
                    continue;
                };
                for &id in ids {
                    if let Some(d) = dropped.get(&id) {
                        out.push((id, *d));
                    }
                }
            }
        }
        out
    }

    /// Предметы, которые этот игрок может подобрать: в радиусе и не на паузе.
    pub(super) fn pickup_candidates(&self, uuid: Uuid, feet: [f64; 3]) -> Vec<(i32, Stack)> {
        // Радиус подбора — 1 блок, то есть не больше двух чанков по стороне.
        self.drops_near(feet, 1)
            .into_iter()
            .filter(|(_, d)| d.free_for(uuid.as_u128()) && items::in_reach(feet, d.pos))
            .map(|(id, d)| (id, d.stack))
            .collect()
    }

    /// Воткнутые стрелы, до которых дотягивается игрок.
    pub(super) fn arrow_candidates(&self, feet: [f64; 3]) -> Vec<(i32, [f64; 3])> {
        let arrows = self.sim().arrows.lock().unwrap();
        arrows
            .iter()
            .filter(|(_, a)| a.stuck && a.pickup() == 1 && items::in_reach(feet, a.pos))
            .map(|(&id, a)| (id, a.pos))
            .collect()
    }

    /// Воткнутые стрелы у ног (`AbstractArrow.playerTouch`): в инвентарь, если есть место.
    pub(super) fn pickup_arrows(
        &self,
        collector: i32,
        feet: [f64; 3],
        inv: &mut Inventory,
        vetoed: &HashSet<i32>,
    ) -> Vec<usize> {
        let mut changed = Vec::new();
        let near: Vec<(i32, Option<chunkwake_protocol::inventory::Stack>)> = self
            .arrow_candidates(feet)
            .into_iter()
            .map(|(id, _)| id)
            .filter(|id| !vetoed.contains(id))
            .map(|id| {
                let pickup = self
                    .sim()
                    .arrows
                    .lock()
                    .unwrap()
                    .get(&id)
                    .and_then(|a| a.pickup_item);
                (id, pickup)
            })
            .collect();
        let default = self.item_id("minecraft:arrow");
        if default.is_none() && near.iter().all(|(_, stack)| stack.is_none()) {
            return changed;
        }
        let mut taken = Vec::new();
        for (id, pickup) in near {
            let Some(stack) = pickup.or_else(|| {
                default.map(|item| chunkwake_protocol::inventory::Stack {
                    item,
                    count: 1,
                    damage: 0,
                    extra: 0,
                })
            }) else {
                continue;
            };
            let mut trial = inv.clone();
            let (slots, left) = trial.add_components(stack.item, 1, 64, stack.extra, stack.damage);
            if left > 0 || self.sim().arrows.lock().unwrap().remove(&id).is_none() {
                continue;
            }
            *inv = trial;
            changed.extend(slots);
            self.hub.send_about(
                id,
                chunkwake_protocol::inventory::take_item_entity(
                    self.ids.take_item_entity,
                    id,
                    collector,
                    1,
                ),
            );
            taken.push(id);
        }
        self.hub.remove_tracked(&taken);
        changed
    }

    pub(super) fn pickup(
        &self,
        uuid: Uuid,
        collector: i32,
        feet: [f64; 3],
        inv: &mut Inventory,
        vetoed: &HashSet<i32>,
    ) -> Vec<usize> {
        let mut changed = self.pickup_arrows(collector, feet, inv, vetoed);
        let mut taken = Vec::new();
        // Только предметы рядом: подбор идёт в радиусе блока.
        let near: Vec<i32> = self
            .drops_near(feet, 1)
            .into_iter()
            .filter(|(_, d)| {
                d.free_for(uuid.as_u128()) && items::in_reach(feet, d.pos) && !vetoed.contains(&0)
            })
            .map(|(id, _)| id)
            .collect();
        if near.is_empty() {
            return changed;
        }
        let mut dropped = self.sim().dropped.lock().unwrap();
        for id in near {
            let Some(d) = dropped.get_mut(&id) else {
                continue;
            };
            if !d.free_for(uuid.as_u128()) || !items::in_reach(feet, d.pos) || vetoed.contains(&id)
            {
                continue;
            }
            let max = self
                .survival
                .items
                .get(d.stack.item as usize)
                .map_or(64, |i| i.max_stack);
            // С износом и компонентами: зачарованное, именованное, знамя с узором.
            let (slots, left) = inv.add_components(
                d.stack.item,
                d.stack.count,
                max as i32,
                d.stack.extra,
                d.stack.damage,
            );
            let got = d.stack.count - left;
            if got == 0 {
                continue;
            }
            changed.extend(slots);
            self.hub.send_about(
                id,
                chunkwake_protocol::inventory::take_item_entity(
                    self.ids.take_item_entity,
                    id,
                    collector,
                    got,
                ),
            );
            let name = self.item_name(d.stack.item).to_owned();
            self.award_stat(uuid, "minecraft:picked_up", &name, got);
            if left == 0 {
                taken.push(id);
            } else {
                d.stack.count = left;
                self.hub.send_about(
                    id,
                    chunkwake_protocol::inventory::set_entity_item(
                        self.ids.set_entity_data,
                        id,
                        Some(d.stack),
                    ),
                );
            }
        }
        if !taken.is_empty() {
            self.mark_drops_dirty();
        }
        for id in &taken {
            dropped.remove(id);
        }
        self.hub.remove_tracked(&taken);
        changed
    }

    /// `ItemStack.canBeHurtBy`: какой урон предмету не страшен.
    pub(super) fn item_resists(&self, stack: Stack, kind: &str) -> bool {
        let fire = matches!(
            kind,
            "in_fire" | "on_fire" | "lava" | "hot_floor" | "campfire" | "fireball"
        );
        let blast = kind.contains("explosion");
        let name = self.item_name(stack.item);
        if let Some(types) = &chunkwake_protocol::components::get(stack.extra).damage_resistant {
            return types.iter().any(|t| match t.as_str() {
                "#minecraft:is_fire" => fire,
                "#minecraft:is_explosion" => blast,
                t => t.strip_prefix("minecraft:") == Some(kind),
            });
        }
        fire && (name == "minecraft:ancient_debris"
            || name.starts_with("minecraft:netherite_") && !name.ends_with("_template"))
            || blast && name == "minecraft:nether_star"
    }

    fn hurt_item(&self, d: &mut Dropped, amount: f32, kind: &str, touch: &mut Touch) {
        if !touch.burnt && !self.item_resists(d.stack, kind) {
            touch.burnt = d.hurt(amount);
        }
    }

    /// `Entity.baseTick`: горящий предмет теряет здоровье раз в секунду.
    fn item_burns(&self, d: &mut Dropped, w: &WorldView<'_>, touch: &mut Touch) {
        if d.fire == 0 {
            return;
        }
        if self.item_resists(d.stack, "in_fire") {
            d.fire = 0;
            return;
        }
        let cell = d.pos.map(|v| v.floor() as i32);
        let lava = self.environment_kind(w.block(cell)) & crate::environment::LAVA != 0;
        if d.fire.is_multiple_of(20) && !lava {
            self.hurt_item(d, 1.0, "on_fire", touch);
        }
        d.fire -= 1;
    }

    /// `applyEffectsFromBlocks`: пузыри, кактус, огонь, лава, вода и котлы.
    fn item_contact(&self, d: &mut Dropped, w: &WorldView<'_>, burns: bool, touch: &mut Touch) {
        use crate::environment as env;
        let a = [d.pos[0] - 0.125, d.pos[1], d.pos[2] - 0.125].map(|v| (v + 1e-5).floor() as i32);
        let b = [d.pos[0] + 0.125, d.pos[1] + 0.25, d.pos[2] + 0.125]
            .map(|v| (v - 1e-5).floor() as i32);
        let mut seen = 0;
        for x in a[0]..=b[0] {
            for y in a[1]..=b[1] {
                for z in a[2]..=b[2] {
                    let p = [x, y, z];
                    let state = w.block(p);
                    let kind = self.environment_kind(state);
                    if kind & env::HARMS_ITEMS == 0 {
                        continue;
                    }
                    if kind & env::CACTUS != 0 {
                        self.hurt_item(d, 1.0, "cactus", touch);
                    }
                    if kind & env::BUBBLES != 0
                        && let crate::mobs::Grip::Bubbles { drag } = self.surface(state).grip
                    {
                        let up = [x, y + 1, z];
                        let above = w.block(up).unwrap_or(AIR);
                        let open = self.shape_at(Some(above), up).is_empty()
                            && crate::fluids::state_fluid(&self.survival.placement, above)
                                .is_none();
                        d.vel[1] = crate::mobs::bubble_push(d.vel[1], drag, open);
                    }
                    let mut kind = kind;
                    // Жидкость действует только до своей поверхности.
                    if kind & (env::LAVA | env::WATER) != 0 && !self.wades(w, d.pos[1], p) {
                        kind &= !(env::LAVA | env::WATER);
                    }
                    if kind & (env::LAVA_CAULDRON | env::WET_CAULDRON) != 0 {
                        // `getEntityInsideCollisionShape`: содержимое от дна.
                        let level = self
                            .survival
                            .placement
                            .prop(state.unwrap_or(AIR), "level")
                            .and_then(|v| v.parse::<f64>().ok())
                            .unwrap_or(3.0);
                        if d.pos[1] - f64::from(y) >= (6.0 + 3.0 * level) / 16.0 {
                            kind = 0;
                        } else if kind & env::WET_CAULDRON != 0 && d.fire > 0 {
                            touch.cauldron = Some(p);
                        }
                    }
                    seen |= kind;
                }
            }
        }
        let hot = !self.item_resists(d.stack, "in_fire");
        if seen & env::FIRE != 0 {
            if hot {
                d.fire = d.fire.max(env::FIRE_TICKS);
            }
            if burns {
                let soul = if seen & env::SOUL_FIRE != 0 { 2.0 } else { 1.0 };
                self.hurt_item(d, soul, "in_fire", touch);
            }
        }
        if seen & (env::LAVA | env::LAVA_CAULDRON) != 0 && hot {
            d.fire = d.fire.max(env::LAVA_TICKS);
            if burns {
                self.hurt_item(d, 4.0, "lava", touch);
            }
        }
        if seen & (env::WATER | env::WET_CAULDRON) != 0 {
            d.fire = 0;
        }
    }

    /// `LayeredCauldronBlock.handleEntityOnFireInside`: горящий тратит слой.
    pub(super) fn quench_in_cauldron(&self, p: [i32; 3], by: impl FnOnce() -> String) {
        let Some(state) = self.block(p) else { return };
        let pl = &self.survival.placement;
        let Some(level) = pl.prop(state, "level").and_then(|v| v.parse::<u8>().ok()) else {
            return;
        };
        let of = |name: &str| self.survival.block_defaults.get(name).copied();
        // Рыхлый снег от огня тает в воду того же уровня без слоя.
        let next = if level <= 1 {
            of("minecraft:cauldron")
        } else {
            of("minecraft:water_cauldron")
                .and_then(|w| pl.with_prop(w, "level", &(level - 1).to_string()))
        };
        if let Some(next) = next
            && let Some(next) = self.cauldron_event(p, next, "EXTINGUISH", by)
        {
            self.set_block(p, next);
            self.redstone_update(&crate::redstone::near(p));
        }
    }

    /// Тик предметов (`ItemEntity.tick`): физика, слияние стопок, исчезновение.
    /// Клиентам — позиция и скорость при толчках и раз в секунду в полёте.
    /// Движение предмета за тик (`ItemEntity.tick`): течение, тяжесть или
    /// всплытие, столкновения с формами блоков, трение. `true` — скорость
    /// сменилась скачком, клиенту нужна синхронизация.
    pub(super) fn item_physics(
        &self,
        id: i32,
        d: &mut crate::items::Dropped,
        w: &WorldView<'_>,
        burns: bool,
        touch: &mut Touch,
    ) -> bool {
        const SIZE: (f64, f64) = (0.25, 0.25);
        let before = d.vel;
        self.item_burns(d, w, touch);
        let was_wet = self.fluid_push(w, d.pos, SIZE, &mut d.vel);
        // Плавучесть: медленно всплывает, теряя скорость.
        let mut float = |k: f64| {
            d.vel[0] *= k;
            d.vel[2] *= k;
            if d.vel[1] < f64::from(0.06f32) {
                d.vel[1] += f64::from(5.0e-4f32);
            }
        };
        if was_wet.water > f64::from(0.1f32) {
            float(f64::from(0.99f32));
        } else if was_wet.lava > f64::from(0.1f32) {
            float(f64::from(0.95f32));
        } else if !d.no_gravity {
            d.vel[1] -= items::GRAVITY;
        }
        // Почти лежащий предмет двигается раз в 4 тика.
        let slow = d.vel[0] * d.vel[0] + d.vel[2] * d.vel[2] <= f64::from(1.0e-5f32);
        if !d.on_ground || !slow || d.age.wrapping_add(id as u32).is_multiple_of(4) {
            let body = entity_move::Body {
                size: SIZE,
                gravity: items::GRAVITY,
            };
            let step = self.move_body(w, body, &mut d.pos, &mut d.vel);
            d.on_ground = step.landed;
            self.item_contact(d, w, burns, touch);
            let mut friction = 0.98f32;
            if d.on_ground {
                friction *= self.ground_friction(step.ground);
            }
            let friction = f64::from(friction);
            d.vel = [
                d.vel[0] * friction,
                d.vel[1] * items::DRAG,
                d.vel[2] * friction,
            ];
            if d.on_ground && d.vel[1] < 0.0 {
                d.vel[1] *= -0.5;
            }
        } else {
            self.item_contact(d, w, burns, touch);
        }
        if d.age != items::NO_AGE {
            d.age = d.age.wrapping_add(1);
        }
        let wet = self.fluid_push(w, d.pos, SIZE, &mut d.vel);
        if d.resting() && wet.water == 0.0 && wet.lava == 0.0 {
            d.vel = [0.0; 3];
        }
        // `needsSync`: предмет в жидкости или резко сменил скорость.
        let jolt: f64 = (0..3).map(|i| (d.vel[i] - before[i]).powi(2)).sum();
        wet.water > 0.0 || wet.lava > 0.0 || jolt > 0.01
    }

    pub(super) fn tick_items(&self) {
        let mut dropped = self.sim().dropped.lock().unwrap();
        if dropped.is_empty() {
            return;
        }
        let game_time = self.game_time.load(Ordering::Relaxed);
        let border = self.border_at(game_time);
        let min_y = self.min_y();
        // Предметы вне радиуса симуляции стоят: как чанки, которые не тикают.
        let simulated = self.simulated_set();
        let asleep = |d: &crate::items::Dropped| {
            !simulated.is_empty() && !simulated.contains(&chunk_of(d.pos))
        };
        // Один замок мира на фазу: предметы проверяют опору тысячами раз.
        // Полный куб виден сразу; плита, лист или край соседнего блока держат
        // предмет своей формой.
        let held = |w: &WorldView<'_>, pos: [f64; 3]| {
            let below = [pos[0], pos[1] - 0.01, pos[2]].map(|c| c.floor() as i32);
            let full = |s: u32| self.survival.placement.sturdy(s, 1);
            (below[1] >= min_y && w.block(below).is_none_or(full))
                || self.sweep_box(pos, 0.25, 0.25, [0.0, -items::GRAVITY, 0.0], w)[1]
                    > -items::GRAVITY / 2.0
        };
        // Буферы тика: не новые векторы на каждый вызов, а взятые из запаса
        // мира — на бой с сотнями дропа это сотни аллокаций за тик.
        let mut syncs = std::mem::take(&mut *self.sim().items_syncs.lock().unwrap());
        let mut gone = std::mem::take(&mut *self.sim().items_gone.lock().unwrap());
        // Кого проверять на слияние: летящих раз в 2 тика, лежащих раз в 40 (как ванила).
        let mut merging = std::mem::take(&mut *self.sim().items_merging.lock().unwrap());
        syncs.clear();
        gone.clear();
        merging.clear();
        let mut bundle_spill: Vec<([f64; 3], Vec<Stack>)> = Vec::new();
        // Со слушателями исчезновение и слияние ждут ответа вне замка.
        let ask_despawn = self.wants(Event::ItemDespawn);
        let ask_merge = self.wants(Event::ItemMerge);
        let mut expired = Vec::new();
        let mut pairs: Vec<(i32, i32)> = Vec::new();
        // Пересборка индекса - O(предметов). Делаем её только когда состав
        // чанков реально изменился, а не каждый тик на покоящихся предметах.
        let mut index_stale = self.sim().drops_dirty.swap(false, Ordering::Relaxed);
        let fire_damage = self.rule_flag("fire_damage");
        let newborn = self.newborn();
        let mut quenched = Vec::new();
        let mut flamed: Vec<(i32, bool)> = Vec::new();
        self.with_world(|w| {
            w.prefetch(dropped.values().flat_map(|d| {
                let cell = d.pos.map(|c| c.floor() as i32);
                [cell, [cell[0], cell[1] - 1, cell[2]]]
            }));
            for (&id, d) in dropped.iter_mut() {
                if id >= newborn || asleep(d) {
                    continue;
                }
                // `ItemEntity.tick`: задержка подбора убывает каждый тик.
                if d.pickup_delay != items::NEVER_PICK_UP {
                    d.pickup_delay = d.pickup_delay.saturating_sub(1);
                }
                let cell = d.pos.map(|c| c.floor() as i32);
                let dry = |p: [i32; 3]| {
                    w.block(p).is_none_or(|s| {
                        crate::fluids::state_fluid(&self.survival.placement, s).is_none()
                    })
                };
                // Вода смывает лежащий предмет сразу, огонь и кактус его губят.
                // `EntityType.ITEM.updateInterval`.
                let due = (game_time as u32)
                    .wrapping_add(id as u32)
                    .is_multiple_of(items::SYNC_TICKS);
                let calm = d.fire == 0
                    && self.environment_kind(w.block(cell)) & crate::environment::HARMS_ITEMS == 0;
                if d.resting() && calm && dry(cell) {
                    if d.age != items::NO_AGE {
                        d.age += 1;
                    }
                    if d.age.is_multiple_of(40) {
                        merging.push(id);
                    }
                    if due {
                        let news = d.news();
                        if news.0 || news.1 {
                            syncs.push((id, d.pos, d.vel, d.on_ground, news));
                        }
                    }
                    // Раз в 4 тика: не убрали ли опору.
                    if !d.age.is_multiple_of(4) || held(w, d.pos) {
                        if d.expired() && ask_despawn {
                            expired.push(id);
                        } else if d.expired() {
                            let items = bundles::contents(&d.stack);
                            if !items.is_empty() {
                                bundle_spill.push((d.pos, items));
                            }
                            gone.push(id);
                        }
                        continue;
                    }
                    // Возраст прибавит `item_physics`.
                    if d.age != items::NO_AGE {
                        d.age = d.age.wrapping_sub(1);
                    }
                    d.on_ground = false;
                    // Скорость, набранная за три тика без движения.
                    d.vel[1] = -3.0 * items::GRAVITY;
                }
                let old_pos = d.pos;
                let (mut touch, was_burning) = (Touch::default(), d.fire > 0);
                let mut hit = self.item_physics(id, d, w, fire_damage, &mut touch);
                if let Some(p) = touch.cauldron {
                    quenched.push((id, p));
                }
                if (d.fire > 0) != was_burning {
                    flamed.push((id, d.fire > 0));
                }
                if touch.burnt {
                    let items = bundles::contents(&d.stack);
                    if !items.is_empty() {
                        bundle_spill.push((d.pos, items));
                    }
                    gone.push(id);
                    continue;
                }
                let clipped = border.clip_movement(game_time, old_pos, d.pos, 0.25);
                for axis in [0, 2] {
                    if clipped[axis] != d.pos[axis] {
                        d.pos[axis] = clipped[axis];
                        d.vel[axis] = 0.0;
                        hit = true;
                    }
                }
                if chunk_of(old_pos) != chunk_of(d.pos) {
                    index_stale = true;
                }
                if hit || due {
                    let news = d.news();
                    if news.0 || news.1 {
                        syncs.push((id, d.pos, d.vel, d.on_ground, news));
                    }
                }
                let void = d.pos[1] < min_y as f64 - items::VOID_DEPTH;
                if ask_despawn && !void && d.expired() {
                    expired.push(id);
                } else if void || d.expired() {
                    let items = bundles::contents(&d.stack);
                    if !items.is_empty() {
                        bundle_spill.push((d.pos, items));
                    }
                    gone.push(id);
                } else if d
                    .age
                    .is_multiple_of(if d.pos.map(|c| c.floor() as i32) == cell {
                        40
                    } else {
                        2 // сменил клетку
                    })
                {
                    merging.push(id);
                }
            }
        });
        if !gone.is_empty() {
            index_stale = true;
        }
        for id in &gone {
            dropped.remove(id);
        }
        // Слияние: меньшая стопка уходит в большую, большая остаётся на месте.
        let mut updated = Vec::new();
        // Сетка по блокам: слияние в радиусе < 0.75, хватает соседних клеток (O(n), не O(n²)).
        let cell = |p: [f64; 3]| p.map(|c| c.floor() as i32);
        let mut grid: FastMap<[i32; 3], Vec<i32>> = FastMap::default();
        // Лежащие предметы проверяются раз в 40 тиков, поэтому обычно их здесь
        // единицы: перебор дешевле, чем раскладывать по сетке все предметы мира.
        let by_grid = merging.len() > 8;
        if by_grid {
            for (&id, d) in dropped.iter() {
                grid.entry(cell(d.pos)).or_default().push(id);
            }
        }
        for &a in &merging {
            let Some(&da) = dropped.get(&a) else { continue };
            let max = self
                .survival
                .items
                .get(da.stack.item as usize)
                .map_or(64, |i| i.max_stack) as i32;
            let c = cell(da.pos);
            let other = if by_grid {
                (-1..=1)
                    .flat_map(|dx| {
                        (-1..=1).flat_map(move |dy| (-1..=1).map(move |dz| [dx, dy, dz]))
                    })
                    .filter_map(|o| grid.get(&[c[0] + o[0], c[1] + o[1], c[2] + o[2]]))
                    .flatten()
                    .filter(|&&b| b != a)
                    .find_map(|&b| {
                        let db = *dropped.get(&b)?;
                        items::can_merge(&da, &db, max).then_some((b, db))
                    })
            } else {
                dropped
                    .iter()
                    .find(|&(&b, db)| b != a && items::can_merge(&da, db, max))
                    .map(|(&b, db)| (b, *db))
            };
            let Some((b, db)) = other else { continue };
            let (keep, absorbed) = if da.stack.count >= db.stack.count {
                (a, b)
            } else {
                (b, a)
            };
            if ask_merge {
                if !pairs
                    .iter()
                    .any(|&(k, a)| a == keep || a == absorbed || k == absorbed)
                {
                    pairs.push((keep, absorbed));
                }
                continue;
            }
            let add = dropped[&absorbed];
            let d = dropped.get_mut(&keep).unwrap();
            d.stack.count += add.stack.count;
            // `ItemEntity.merge`: задержка — большая, возраст — меньший.
            d.pickup_delay = d.pickup_delay.max(add.pickup_delay);
            d.age = d.age.min(add.age);
            updated.push((keep, d.stack));
            dropped.remove(&absorbed);
            gone.push(absorbed);
        }
        drop(dropped);
        if !expired.is_empty() || !pairs.is_empty() {
            self.despawn_items(&expired, &mut gone);
            self.merge_items(&pairs, &mut updated, &mut gone);
            index_stale = true;
        }
        if !bundle_spill.is_empty() {
            index_stale = true;
            for (pos, items) in bundle_spill {
                for stack in items {
                    self.drop_item(pos, [0.0, 0.05, 0.0], stack, Duration::from_millis(10));
                }
            }
        }
        for (id, p) in quenched {
            self.quench_in_cauldron(p, || self.object_token(id, "minecraft:item"));
        }
        for (id, burning) in flamed {
            if !gone.contains(&id) {
                self.hub.send_about(
                    id,
                    chunkwake_protocol::inventory::set_entity_flags(
                        self.ids.set_entity_data,
                        id,
                        u8::from(burning),
                    ),
                );
            }
        }
        // Индекс пересобираем только когда поменялся состав чанков: предметы
        // обычно покоятся, и полная перестройка O(предметов) каждый тик -
        // чистая трата. Появление/изъятие предмета или переход в другой чанк
        // выставляют `index_stale`, и тогда карта пересобирается как раньше.
        if index_stale {
            self.rebuild_drop_index();
        }
        // Синхронизация всех сущностей тика — одной рассылкой.
        let gone_set: FastSet<i32> = gone.iter().copied().collect();
        self.hub.send_many_about(
            syncs
                .drain(..)
                .filter(|s| !gone_set.contains(&s.0))
                .flat_map(|(id, pos, vel, on_ground, (moved, sped))| {
                    let place = moved.then(|| {
                        play::entity_position_sync(
                            self.ids.entity_position_sync,
                            id,
                            pos,
                            0.0,
                            0.0,
                            on_ground,
                        )
                    });
                    let speed =
                        sped.then(|| play::set_entity_motion(self.ids.set_entity_motion, id, vel));
                    [place, speed].into_iter().flatten().map(move |p| (id, p))
                }),
        );
        for (id, stack) in updated {
            if !gone.contains(&id) {
                self.hub.send_about(
                    id,
                    chunkwake_protocol::inventory::set_entity_item(
                        self.ids.set_entity_data,
                        id,
                        Some(stack),
                    ),
                );
            }
        }
        self.hub.remove_tracked(&gone);
        // Буферы возвращаются в запас: следующий тик возьмёт их без аллокаций.
        return_tick_buffer(&self.sim().items_syncs, &mut syncs);
        return_tick_buffer(&self.sim().items_gone, &mut gone);
        return_tick_buffer(&self.sim().items_merging, &mut merging);
    }
}
