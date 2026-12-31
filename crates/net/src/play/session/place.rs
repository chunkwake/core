//! Установка блока.

use super::use_on::UseOn;
use super::*;

const POWDER_SNOW: &str = "minecraft:powder_snow";

#[own_unit]
impl PlayPlan {
    /// `BlockItem.useOn`: установка блока.
    pub(super) async fn place_held_block(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &mut PlayerState,
        sess: &mut Session,
        on: &mut UseOn,
    ) -> Handled {
        let uuid = me.entry.uuid;
        let ids = &self.ids;
        let u = &on.u;
        let clicked = &on.clicked;
        let hand = on.hand;
        let hand_slot = Self::hand_index(&state.inv, u.hand);

        let place = hand_slot
            .and_then(|i| state.inv.slots[i])
            .filter(|_| !state.vitals.dead)
            .and_then(|s| {
                let state = self.item_blocks.get(s.item as usize).copied().flatten()?;
                let pairs = chunkwake_protocol::components::get(s.extra)
                    .block_state
                    .clone()
                    .unwrap_or_default();
                Some(self.survival.placement.with_item_state(state, &pairs))
            });
        let place_blocked = sess.login.spawn.game_mode == 2
            && hand_slot
                .and_then(|i| state.inv.slots[i])
                .is_some_and(|s| !self.adventure_can_place(s, u.pos));
        if !place_blocked
            && let (Some(mut place), Some(d)) = (place, play::direction_offset(u.face))
        {
            let clicked_state = self.block(u.pos).unwrap_or(AIR);
            // `BlockPlaceContext.replaceClicked`: трава, снег, лиана,
            // неполная стопка свечей уступают место сами.
            let item_state = place;
            let clicked_self = self.survival.placement.support.replaced_by(
                &self.survival.placement,
                clicked_state,
                item_state,
                sess.sneaking,
                Some(u.face.clamp(0, 5) as usize),
            );
            let scaffold = clicked == "minecraft:scaffolding"
                && self.state_name(item_state) == "minecraft:scaffolding";
            let (feet_yaw, _) = self.player_at(uuid).map_or((0.0, 0.0), |p| (p.1, p.2));
            let climb = scaffold
                .then(|| self.scaffolding_target(u.pos, u.face, feet_yaw, sess.sneaking))
                .flatten();
            if scaffold && climb.is_none() {
                return Ok(Flow::Pass);
            }
            let clicked_self = clicked_self && !scaffold;
            let mut target = if let Some(climb) = climb {
                climb
            } else if clicked_self {
                u.pos
            } else {
                [u.pos[0] + d[0], u.pos[1] + d[1], u.pos[2] + d[2]]
            };
            let (yaw, pitch) = self.player_at(uuid).map_or((0.0, 0.0), |p| (p.1, p.2));
            let ctx = crate::placement::Ctx {
                face: u.face.clamp(0, 5) as usize,
                yaw,
                pitch,
                cursor_y: u.cursor[1],
                cursor_x: (u.pos[0] - target[0]) as f32 + u.cursor[0],
                cursor_z: (u.pos[2] - target[2]) as f32 + u.cursor[2],
                near: [[0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]].map(|d| {
                    let p = [target[0] + d[0], target[1], target[2] + d[2]];
                    [
                        self.block(p).unwrap_or(AIR),
                        self.block([p[0], p[1] + 1, p[2]]).unwrap_or(AIR),
                    ]
                }),
            };
            let pl = &self.survival.placement;
            // Плита в плиту — двойная, на месте существующей.
            let merged = pl
                .merge_slab(clicked_state, place, &ctx, true)
                .map(|s| (u.pos, s))
                .or_else(|| {
                    pl.merge_slab(self.block(target).unwrap_or(AIR), place, &ctx, false)
                        .map(|s| (target, s))
                });
            let mut extra: Vec<([i32; 3], u32)> = Vec::new();
            let mut stands = true;
            if let Some((pos, s)) = merged {
                target = pos;
                place = s;
            } else if let Some(c) = self.survival.chests.get(&place).copied() {
                place = self.chest_placement(target, c, yaw, u.face, sess.sneaking);
            } else {
                let parts = if pl.support.is_empty() {
                    Some(pl.place(place, &ctx))
                } else {
                    pl.support
                        .place(pl, place, &ctx, clicked_self, sess.sneaking, target, &|p| {
                            self.block(p).unwrap_or(AIR)
                        })
                };
                stands = parts.is_some();
                let parts = parts.unwrap_or_else(|| pl.place(place, &ctx));
                place = parts[0].1;
                extra = parts[1..]
                    .iter()
                    .map(|(o, s)| ([target[0] + o[0], target[1] + o[1], target[2] + o[2]], *s))
                    .collect();
            }
            // Жидкость заменяема; в источник воды заводняемый блок встаёт заводнённым.
            let here = self.block(target).unwrap_or(AIR);
            let liquid = crate::fluids::fluid_of(self.state_name(here), None).is_some();
            let source = |s: u32| {
                crate::fluids::state_fluid(pl, s)
                    .is_some_and(|f| f.source && f.kind == crate::fluids::Kind::Water)
            };
            for (p, s) in &mut extra {
                let wet = source(self.block(*p).unwrap_or(AIR));
                *s = pl
                    .with_prop(*s, "waterlogged", if wet { "true" } else { "false" })
                    .unwrap_or(*s);
            }
            if !source(here) {
                // Коралл и огурец по умолчанию заводнены.
                place = pl.with_prop(place, "waterlogged", "false").unwrap_or(place);
            } else if merged.is_none()
                && let Some(w) = pl.with_prop(place, "waterlogged", "true")
            {
                place = w;
                // `CampfireBlock.getStateForPlacement`: `lit = !waterlogged`.
                if matches!(
                    self.state_name(place),
                    "minecraft:campfire" | "minecraft:soul_campfire"
                ) {
                    place = pl.with_prop(place, "lit", "false").unwrap_or(place);
                }
            }
            let free = merged.is_some()
                || clicked_self
                || here == AIR
                || liquid
                || pl
                    .support
                    .replaced_by(pl, here, item_state, sess.sneaking, None);
            let reach = self.block_interaction_range(uuid) + 1.0;
            let feet = self.player_at(uuid).map(|p| p.0);
            let in_reach = feet.is_some_and(|p| block_reach(eye_of(p), target, reach));
            let full = (0..6).all(|f| pl.sturdy(place, f));
            let inside = full && feet.is_some_and(|p| player_hits_cube(p, target));
            let protected = self.spawn_blocked(uuid, target);
            let name = self.state_name(place).to_owned();
            // `BannerItem.canPlace`: стоячее знамя требует
            // твёрдый блок снизу, настенное — за `facing`.
            let standable = stands
                && (banners::banner_color(&name).is_none()
                    || banners::can_survive(pl, place, target, |p| self.block(p)));
            let mut can = free
                && !inside
                && standable
                && extra.iter().all(|(p, _)| {
                    self.block(*p)
                        .is_some_and(|s| s == AIR || pl.support.replaceable(pl, s))
                });
            // `BlockCanBuildEvent`: плагин может разрешить или запретить.
            if in_reach && !protected && self.wants(Event::BlockCanBuild) {
                let side = if u.hand == 0 { "HAND" } else { "OFF_HAND" };
                if let Some(r) = self
                    .plugin_event(Event::BlockCanBuild, uuid, || {
                        format!(
                            "{} {side} {}\n{}",
                            world_events::xyz(target),
                            u8::from(can),
                            self.state_string(place),
                        )
                    })
                    .await
                {
                    can = r == "1";
                }
            }
            if in_reach && !protected && can {
                // Провод ставится крестом (`getStateForPlacement`), дальше — форма и сила.
                if crate::redstone::is_wire(&name) {
                    for k in ["north", "south", "west", "east"] {
                        if let Some(m) = self.survival.placement.with_prop(place, k, "side") {
                            place = m;
                        }
                    }
                }
                // Нить тянется к соседним нитям и крюкам
                // (`TripWireBlock.getStateForPlacement`).
                if crate::redstone::is_tripwire(&name) {
                    place = pl.tripwire_placement(place, &ctx);
                }
                // `GrowingPlantHeadBlock.getStateForPlacement`: верхушка
                // случайного возраста.
                if matches!(
                    name.as_str(),
                    "minecraft:kelp"
                        | "minecraft:twisting_vines"
                        | "minecraft:weeping_vines"
                        | "minecraft:cave_vines"
                ) {
                    let age = (rand::random::<u32>() % 25).to_string();
                    place = pl.with_prop(place, "age", &age).unwrap_or(place);
                }
                // Нотный блок берёт инструмент у соседей
                // (`NoteBlock.getStateForPlacement`).
                if crate::redstone::is_note_block(&name) {
                    place = self.note_instrument_at(target, place);
                }
                // `JukeboxBlock.getStateForPlacement`: сундук сверху — плейлист.
                if name == jukebox::JUKEBOX {
                    place = self.jukebox_refreshed(target, place);
                }
                // `ShelfBlock` и `AbstractSkullBlock.getStateForPlacement`: сигнал
                // виден сразу, без щелчка.
                if (self.is_kind(place, kinds::SHELF) || redstone_ticks::is_head(&name))
                    && self.powered_at(target)
                    && let Some(on) = pl.with_prop(place, "powered", "true")
                {
                    place = on;
                }
                if self.is_kind(place, kinds::SCAFFOLD) {
                    let distance = self.scaffolding_distance(target);
                    place = self.scaffolding_state(target, place, distance);
                }
                // `ItemStack.useOn` (Paper): к событию блок со своей блок-сущностью
                // уже в мире — плагины узнают по нему постройки и пишут в него
                // метки. Соседи узнают о нём после события, отмена вернёт прежнее.
                let before: Vec<_> = std::iter::once(target)
                    .chain(extra.iter().map(|e| e.0))
                    .map(|p| (p, self.block(p).unwrap_or(AIR), self.block_entity(p)))
                    .collect();
                let edit = self.world_edit.lock().unwrap();
                self.set_block(target, place);
                for &(p, s) in &extra {
                    self.set_block(p, s);
                }
                // `BlockItem.updateBlockEntityComponents`:
                // `BaseContainerBlockEntity.applyImplicitComponents`
                // переносит имя, замок, `container` и `container_loot`
                // в блок-сущность (лектерн — не контейнер).
                if let Some(id) = container_entity(&name) {
                    let mut nbt = Compound::new();
                    let mut contents = None;
                    if let Some(extra) = hand_slot.and_then(|i| state.inv.slots[i]).map(|s| s.extra)
                    {
                        let e = chunkwake_protocol::components::get(extra);
                        // `BlockItem.updateCustomBlockEntityTag`:
                        // `block_entity_data` грузится до неявных
                        // компонентов, которые затем перекрывают поля.
                        if let Some(data) = &e.block_entity_data
                            && let Some((bed_id, data)) = block_entity_data_nbt(data)
                            && bed_id == id
                        {
                            for (key, value) in data {
                                nbt.insert(key, value);
                            }
                        }
                        contents = apply_container_components(&e, &name, &mut nbt);
                        // `DecoratedPotBlockEntity.applyImplicitComponents`:
                        // `pot_decorations` становится `sherds`; у предмета по
                        // умолчанию это четыре кирпича.
                        let brick = self.item_id("minecraft:brick");
                        if name == "minecraft:decorated_pot"
                            && let sides = e.pot_decorations.unwrap_or([brick; 4])
                            && let Some(tag) = crate::stack_nbt::sherds_tag(&sides, &|id| {
                                Some(self.item_name(id).to_owned())
                            })
                        {
                            nbt.insert("sherds".into(), tag);
                        }
                    }
                    self.set_block_entity(target, Some(BlockEntity { id: id.into(), nbt }));
                    if let Some(contents) = contents {
                        self.set_container_slots(target, &contents);
                    }
                }
                // Пустые блок-сущности, которые ваниль тоже рассылает при установке.
                if matches!(
                    name.as_str(),
                    "minecraft:creaking_heart"
                        | "minecraft:suspicious_sand"
                        | "minecraft:suspicious_gravel"
                ) && self.block_entity(target).is_none()
                {
                    self.set_block_entity(target, crate::play::generated_block_entity(&name));
                }
                // `BeehiveBlockEntity`: пчёлы с предмета возвращаются в улей.
                if matches!(name.as_str(), "minecraft:beehive" | "minecraft:bee_nest")
                    && let Some(extra) = hand_slot.and_then(|i| state.inv.slots[i]).map(|s| s.extra)
                {
                    let bees = chunkwake_protocol::components::get(extra).bees.clone();
                    if !bees.is_empty() {
                        self.set_block_entity(
                            target,
                            Some(BlockEntity {
                                id: "minecraft:beehive".into(),
                                nbt: crate::stack_nbt::hive_block_nbt(&bees),
                            }),
                        );
                    }
                }
                // `JukeboxBlock.setPlacedBy`: `block_entity_data`
                // с `RecordItem` включает `has_record`, а тики
                // продолжают сохранённую песню без события 1010.
                // `CommandBlock`/`ChainCommandBlock`/`RepeatingCommandBlock`:
                // блок-сущность создаётся при установке, `SuccessCount`
                // читает компаратор; `setPlacedBy` включает вывод по
                // `send_command_feedback`, `auto` — по типу блока.
                if command_blocks::is_command_block(&name) {
                    let component = hand_slot
                        .and_then(|i| state.inv.slots[i])
                        .and_then(|s| {
                            chunkwake_protocol::components::get(s.extra)
                                .block_entity_data
                                .as_ref()
                                .and_then(block_entity_data_nbt)
                        })
                        .filter(|(bed_id, _)| bed_id == command_blocks::ENTITY_ID)
                        .map(|(_, data)| data);
                    let existing = self
                        .block_entity(target)
                        .filter(|be| be.id == command_blocks::ENTITY_ID)
                        .map(|be| be.nbt);
                    let nbt = command_blocks::placed_nbt(
                        &name,
                        existing,
                        component,
                        self.rule_flag("send_command_feedback"),
                    );
                    self.set_block_entity(
                        target,
                        Some(BlockEntity {
                            id: command_blocks::ENTITY_ID.into(),
                            nbt,
                        }),
                    );
                }
                if self.state_name(place) == jukebox::JUKEBOX
                    && let Some(extra) = hand_slot.and_then(|i| state.inv.slots[i]).map(|s| s.extra)
                    && let Some((bed_id, data)) = chunkwake_protocol::components::get(extra)
                        .block_entity_data
                        .as_ref()
                        .and_then(block_entity_data_nbt)
                    && bed_id == jukebox::JUKEBOX
                {
                    let record = data.contains_key("RecordItem");
                    let ticks = data
                        .get("ticks_since_song_started")
                        .and_then(Tag::as_i64)
                        .is_some();
                    self.set_block_entity(
                        target,
                        Some(BlockEntity {
                            id: jukebox::JUKEBOX.into(),
                            nbt: data,
                        }),
                    );
                    if record
                        && let Some(next) =
                            self.survival
                                .placement
                                .with_prop(place, "has_record", "true")
                    {
                        self.set_block(target, next);
                    }
                    if ticks {
                        self.adopt_jukebox(target);
                    }
                }
                if banners::banner_color(self.state_name(place)).is_some() {
                    self.place_banner(target, hand_slot.and_then(|i| state.inv.slots[i]));
                }
                if let Some(id) = signs::sign_entity(self.state_name(place)) {
                    self.place_sign(target, id, hand_slot.and_then(|i| state.inv.slots[i]));
                }
                if is_skull_block(self.state_name(place)) {
                    self.place_skull(target, hand_slot.and_then(|i| state.inv.slots[i]));
                }
                drop(edit);
                place = self.block(target).unwrap_or(place);
                // `BlockPlaceEvent`: отмена — клиенту прежний блок и предмет.
                // Дверь, кровать, высокое растение: вместо обычного — `BlockMultiPlaceEvent`.
                let multi = !extra.is_empty() && self.wants(Event::BlockMultiPlace);
                let refused = if multi {
                    self.cancelled(Event::BlockMultiPlace, uuid, || {
                        let side = if u.hand == 0 { "HAND" } else { "OFF_HAND" };
                        let mut arg = format!(
                            "{} {side} {}",
                            world_events::xyz(target),
                            world_events::xyz(u.pos)
                        );
                        for (p, was, _) in &before {
                            arg.push_str(&format!(
                                "\n{} {}",
                                world_events::xyz(*p),
                                self.state_string(*was)
                            ));
                        }
                        arg
                    })
                    .await
                } else {
                    self.cancelled(Event::Place, uuid, || {
                        format!(
                            "{} {} {} {name} {} {} {} {hand} {}",
                            target[0],
                            target[1],
                            target[2],
                            u.pos[0],
                            u.pos[1],
                            u.pos[2],
                            self.state_string(here),
                        )
                    })
                    .await
                };
                if refused {
                    {
                        let _edit = self.world_edit.lock().unwrap();
                        for (p, was, entity) in &before {
                            self.set_block(*p, *was);
                            self.set_block_entity(*p, entity.clone());
                        }
                    }
                    for (p, was, _) in &before {
                        conn.send(&play::block_update(ids.block_update, *p, *was as i32))
                            .await?;
                    }
                    let held = state.inv.held_slot();
                    self.send_slots(conn, &mut state.inv, &[held]).await?;
                    conn.send(&play::block_changed_ack(ids.block_changed_ack, u.sequence))
                        .await?;
                    return Ok(Flow::Done);
                }
                on.placed = true;
                self.reset_after_use(me.entity_id, uuid, u.hand, state, &mut sess.swing);
                // Плагин сам изменил клетку (убрал тыкву, поставил другой блок):
                // остаётся его блок.
                if self.block(target) != Some(place) {
                    self.wake_near(target);
                    self.placed_sound(Some(uuid), place, target);
                    if sess.survival
                        && let Some(i) = hand_slot
                        && state.inv.consume_at(i)
                    {
                        self.send_slots(conn, &mut state.inv, &[i]).await?;
                    }
                    for p in [u.pos, target].into_iter().chain(extra.iter().map(|e| e.0)) {
                        let s = self.block(p).unwrap_or(AIR);
                        conn.send(&play::block_update(ids.block_update, p, s as i32))
                            .await?;
                    }
                    return Ok(Flow::Pass);
                }
                // `handleUseItemOn`: успешная постановка блока
                // взмахивает рукой и сбрасывает заряд удара.
                // Одна правка: тик не разошлёт промежуточные состояния.
                let edit = self.world_edit.lock().unwrap();
                if name == dried_ghast::NAME {
                    self.dried_ghast_placed(target, place);
                } else if name == POWDER_SNOW {
                    // `SolidBucketItem.getPlaceSound`: у ведра свой звук.
                    let sound = "minecraft:item.bucket.empty_powder_snow";
                    self.placed_sound_as(Some(uuid), place, target, Some(sound));
                } else {
                    self.placed_sound(Some(uuid), place, target);
                }
                // Дверь у включённого рычага сразу открыта (`getStateForPlacement`: `powered`).
                self.refresh_openable(target, false);
                // Клетка отдельно: `getStateForPlacement` и `setPlacedBy` сами
                // смотрят на сигнал (лампа, повторитель, раздатчик).
                self.wake_near(target);
                self.redstone_update(&[target]);
                let mut touched = self.update_connections(target);
                // Рельсы: форма нового и перестройка соседей (`RailState`).
                let rails = self
                    .survival
                    .placement
                    .rails(target, self.powered_at(target), &|p| {
                        self.block(p).unwrap_or(AIR)
                    });
                for (p, st) in rails {
                    self.set_block(p, st);
                    touched.push(p);
                }
                self.link_chest(target, place);
                // `MossyCarpetBlock.setPlacedBy`: ковёр сразу лезет на стены.
                if self.state_name(place) == "minecraft:pale_moss_carpet"
                    && let Some(topper) =
                        self.carpet_topper(&bonemeal::Growth::new(self), target, rand::random)
                {
                    self.set_block([target[0], target[1] + 1, target[2]], topper);
                    self.wake_near(target);
                }
                // Крюк сразу считает свою цепь
                // (`TripWireHookBlock.setPlacedBy`).
                if crate::redstone::is_tripwire_hook(&name) {
                    self.tripwire_hook_state(target, false, false, -1, None);
                }
                // `GameEvent.BLOCK_PLACE` (частота 13) — скалк
                // слышит установку в радиусе 8.
                self.emit_vibration_from(
                    [
                        target[0] as f64 + 0.5,
                        target[1] as f64 + 0.5,
                        target[2] as f64 + 0.5,
                    ],
                    "minecraft:block_place",
                    uuid,
                );
                drop(edit);
                self.advancement_placed_block(uuid, &name, target);
                // `WitherSkullBlock.setPlacedBy`.
                if matches!(
                    name.as_str(),
                    "minecraft:wither_skeleton_skull" | "minecraft:wither_skeleton_wall_skull"
                ) {
                    self.try_spawn_wither(target);
                }
                if let Some(item) = hand_slot
                    .and_then(|i| state.inv.slots[i])
                    .map(|s| self.item_name(s.item).to_owned())
                {
                    self.advancement_item_used_on_block(uuid, &item, clicked, u.pos);
                }
                if sess.survival
                    && let Some(i) = hand_slot
                    && state.inv.consume_at(i)
                {
                    // `SolidBucketItem.useOn`: в руке остаётся пустое ведро.
                    if name == POWDER_SNOW {
                        state.inv.slots[i] = self.plain_stack("minecraft:bucket");
                    }
                    self.send_slots(conn, &mut state.inv, &[i]).await?;
                }
                // Новое состояние — до подтверждения: иначе клиент откатит
                // свой предсказанный блок к воздуху до рассылки тика (мигание).
                // `handleUseItemOn` шлёт кликнутую клетку и соседнюю по
                // грани — первыми и в этом порядке; прочие наши — следом.
                let side = play::direction_offset(u.face)
                    .map(|d| [u.pos[0] + d[0], u.pos[1] + d[1], u.pos[2] + d[2]]);
                touched.extend(std::iter::once(target).chain(extra.iter().map(|e| e.0)));
                touched.sort();
                touched.dedup();
                touched.retain(|p| *p != u.pos && Some(*p) != side);
                for p in std::iter::once(u.pos).chain(side).chain(touched) {
                    let s = self.block(p).unwrap_or(AIR);
                    conn.send(&play::block_update(ids.block_update, p, s as i32))
                        .await?;
                }
                // `ItemStack.useOn` (Paper): редактор новой таблички, причина `PLACE`.
                if signs::sign_entity(self.state_name(place)).is_some() {
                    self.sign_placed(uuid, target).await;
                }
            } else {
                // Отказ: вернуть клиенту настоящие блоки, иначе предсказание
                // останется призраком (ваниль шлёт кликнутый блок и цель).
                let mut back = vec![u.pos, target];
                back.extend(extra.iter().map(|e| e.0));
                for p in back {
                    if let Some(s) = self.block(p) {
                        conn.send(&play::block_update(ids.block_update, p, s as i32))
                            .await?;
                    }
                }
            }
        }
        Ok(Flow::Pass)
    }
}
