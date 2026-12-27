//! Раздатчики и выбрасыватели.

use super::*;

#[own_unit]
impl PlayPlan {
    /// Выбрасыватель и раздатчик (`DispenserBlock.dispenseFrom`): случайный
    /// непустой слот; выбрасыватель кладёт в контейнер перед собой, иначе
    /// предмет вылетает с дымом и звуком.
    pub(super) fn dispense(&self, pos: [i32; 3]) {
        use crate::hoppers as hp;
        let Some(s) = self.block(pos) else { return };
        let pl = &self.survival.placement;
        let Some(mut me) = self.cont_get(pos) else {
            return;
        };
        let full: Vec<usize> = (0..me.slots.len())
            .filter(|&i| me.slots[i].is_some())
            .collect();
        if full.is_empty() {
            if self.wants(Event::FailedDispense)
                && self.world_cancelled(Event::FailedDispense, || world_events::xyz(pos))
            {
                return;
            }
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, hp::EVENT_FAIL, pos, 0, false),
            );
            return;
        }
        let i = full[rand::Rng::gen_range(&mut rand::thread_rng(), 0..full.len())];
        let Some(st) = me.slots[i] else { return };
        let one = Stack { count: 1, ..st };
        // `BlockPreDispenseEvent`: раньше любого действия выбрасывателя и раздатчика.
        if self.wants(Event::PreDispense)
            && self.world_cancelled(Event::PreDispense, || {
                format!(
                    "{} {i}\n{}",
                    world_events::xyz(pos),
                    self.slot_line(Some(one))
                )
            })
        {
            return;
        }
        let f = pl
            .prop(s, "facing")
            .and_then(|v| crate::redstone::DIRS.iter().position(|d| *d == v))
            .unwrap_or(2);
        let front = crate::redstone::step(pos, f);
        if me.name == "minecraft:dropper"
            && let Some(mut t) = self.cont_get(front)
        {
            let (allowed, cap) = self.insert_target(&t, st, f ^ 1);
            let mut trial = t.slots.clone();
            if hp::insert_one(&mut trial, &allowed, one, |_| cap) {
                if self.move_event(&me, &t, true, one).is_some() {
                    t.slots = trial;
                    hp::take_one(&mut me.slots, i);
                    self.cont_put(&t);
                    self.cont_put(&me);
                }
            } else {
                self.hub.send(
                    None,
                    play::level_event(self.ids.level_event, hp::EVENT_FAIL, pos, 0, false),
                );
            }
            return;
        }
        let d = crate::placement::step(f);
        let r: [f64; 4] = rand::random();
        let (at, vel) = hp::dispense_motion(pos, d, r);
        if self
            .sync_event(Event::Dispense, || {
                format!(
                    "{} {} {} {} {} {} {}",
                    pos[0],
                    pos[1],
                    pos[2],
                    vel[0],
                    vel[1],
                    vel[2],
                    crate::stack_nbt::to_line(one, self.item_name(one.item))
                )
            })
            .is_some_and(|r| r.trim() == "c")
        {
            return;
        }
        // Особые действия раздатчика (`DispenseItemBehavior`): вёдра, огниво.
        let mut click = hp::EVENT_DISPENSE;
        let mut twice = false;
        let extra = if me.name == "minecraft:dispenser" {
            self.dispense_extra(&mut me, i, st, front, f)
        } else {
            None
        };
        if let Some(out) = extra {
            use block_items::Dispensed;
            let event = match out {
                Dispensed::Done => Some(hp::EVENT_DISPENSE),
                Dispensed::Fail => Some(hp::EVENT_FAIL),
                Dispensed::Drop => None,
                Dispensed::DropFail => {
                    click = hp::EVENT_FAIL;
                    None
                }
                Dispensed::DropTwice => {
                    twice = true;
                    None
                }
            };
            if let Some(event) = event {
                self.cont_put(&me);
                self.hub.send(
                    None,
                    play::level_event(self.ids.level_event, event, pos, 0, false),
                );
                self.hub.send(
                    None,
                    play::level_event(self.ids.level_event, hp::EVENT_SMOKE, pos, f as i32, false),
                );
                return;
            }
        } else if me.name == "minecraft:dispenser" {
            match self.dispense_special(&mut me, i, st, front, f) {
                Some(true) => {
                    self.cont_put(&me);
                    // Снаряды звучат сами (`EVENT_LAUNCH`).
                    let projectile = matches!(
                        self.item_name(st.item),
                        "minecraft:arrow"
                            | "minecraft:snowball"
                            | "minecraft:ice_ball"
                            | "minecraft:egg"
                            | "minecraft:splash_potion"
                            | "minecraft:lingering_potion"
                            | "minecraft:firework_rocket"
                    );
                    if !projectile {
                        self.hub.send(
                            None,
                            play::level_event(
                                self.ids.level_event,
                                hp::EVENT_DISPENSE,
                                pos,
                                0,
                                false,
                            ),
                        );
                    }
                    // `DefaultDispenseItemBehavior.dispense`: дым после любого `execute`.
                    self.hub.send(
                        None,
                        play::level_event(
                            self.ids.level_event,
                            hp::EVENT_SMOKE,
                            pos,
                            f as i32,
                            false,
                        ),
                    );
                    return;
                }
                Some(false) => {
                    self.hub.send(
                        None,
                        play::level_event(self.ids.level_event, hp::EVENT_FAIL, pos, 0, false),
                    );
                    self.hub.send(
                        None,
                        play::level_event(
                            self.ids.level_event,
                            hp::EVENT_SMOKE,
                            pos,
                            f as i32,
                            false,
                        ),
                    );
                    return;
                }
                None => {}
            }
        }
        hp::take_one(&mut me.slots, i);
        self.cont_put(&me);
        self.drop_item(at, vel, one, std::time::Duration::ZERO);
        let events = [click, hp::EVENT_DISPENSE];
        for event in &events[..if twice { 2 } else { 1 }] {
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, *event, pos, 0, false),
            );
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, hp::EVENT_SMOKE, pos, f as i32, false),
            );
        }
    }

    /// Действие раздатчика для предмета в слоте `i`: `Some(true)` — сделано,
    /// `Some(false)` — осечка, `None` — обычный выброс.
    pub(super) fn dispense_special(
        &self,
        me: &mut Cont,
        i: usize,
        st: Stack,
        front: [i32; 3],
        facing: usize,
    ) -> Option<bool> {
        use crate::fluids as fl;
        let name = self.item_name(st.item).to_owned();
        let front_state = self.block(front)?;
        let front_name = self.state_name(front_state).to_owned();
        if (front_name == "minecraft:campfire" || front_name == "minecraft:soul_campfire")
            && let Some(offer) = self.campfire_offer(&st)
        {
            if self.campfire_room(front) {
                let time = self.campfire_start_sync(front, st, &offer);
                if self.campfire_place(front, st, time) {
                    crate::hoppers::take_one(&mut me.slots, i);
                    return Some(true);
                }
            }
            // Рецепт есть, слот нет — предмет вылетает, как обычный выброс.
            return None;
        }
        let empty = matches!(
            front_name.as_str(),
            "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
        );
        let open = empty || self.fluid_replaceable(front);
        let dispenser = crate::redstone::step(front, facing ^ 1);
        let vehicle = if boats::is_boat_item(&name) {
            Some(self.dispense_boat(&name, dispenser, facing))
        } else if name.ends_with("minecart") {
            Some(self.dispense_minecart(&name, dispenser, facing))
        } else {
            None
        };
        if let Some(done) = vehicle {
            if done == Some(true) {
                crate::hoppers::take_one(&mut me.slots, i);
            }
            return done;
        }
        match name.as_str() {
            // `DispenseItemBehavior$2`: сундук надевается приручённому
            // взрослому ослу в клетке перед раздатчиком; иначе предмет
            // выбрасывается (default `OptionalDispenseItemBehavior`).
            "minecraft:chest" => {
                let mut found = false;
                let mut chested = None;
                {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    for (id, e) in mobs.iter_mut() {
                        let m = &mut e.mob;
                        if !crate::mobs::accepts_donkey_chest(m) {
                            continue;
                        }
                        let (w, h) = m.size();
                        let lo = [m.pos[0] - w / 2.0, m.pos[1], m.pos[2] - w / 2.0];
                        let hi = [m.pos[0] + w / 2.0, m.pos[1] + h, m.pos[2] + w / 2.0];
                        let b = [
                            f64::from(front[0]),
                            f64::from(front[1]),
                            f64::from(front[2]),
                        ];
                        if lo[0] < b[0] + 1.0
                            && hi[0] > b[0]
                            && lo[1] < b[1] + 1.0
                            && hi[1] > b[1]
                            && lo[2] < b[2] + 1.0
                            && hi[2] > b[2]
                        {
                            m.chested = true;
                            found = true;
                            chested = Some(*id);
                            break;
                        }
                    }
                }
                if found {
                    if let Some(id) = chested {
                        self.refresh_mob(id);
                    }
                    self.play_sound(
                        None,
                        "minecraft:entity.donkey.chest",
                        crate::sounds::NEUTRAL,
                        [
                            f64::from(front[0]) + 0.5,
                            f64::from(front[1]) + 0.5,
                            f64::from(front[2]) + 0.5,
                        ],
                        0.8,
                        1.0,
                    );
                    crate::hoppers::take_one(&mut me.slots, i);
                    Some(true)
                } else {
                    None
                }
            }
            "minecraft:bone_meal" => {
                let grown = world_events::bonemealing(Uuid::nil(), || {
                    self.bonemeal_at(front) || self.bonemeal_water(front, None)
                });
                if !grown {
                    return Some(false);
                }
                crate::hoppers::take_one(&mut me.slots, i);
                self.hub.send(
                    None,
                    play::level_event(self.ids.level_event, 1505, front, 15, false),
                );
                Some(true)
            }
            "minecraft:firework_rocket" => {
                // `getEntityJustOutsideOfBlock`: чуть за гранью раздатчика.
                let d = crate::placement::step(facing).map(f64::from);
                let from = dispenser.map(|v| f64::from(v) + 0.5);
                let at = std::array::from_fn(|a| from[a] + d[a] * 0.500_009_999_999_747_4);
                let mut rocket = self.new_rocket(st, at);
                rocket.vel = crate::arrows::shoot(d, 0.5, 1.0, rand::random());
                rocket.angled = true;
                self.launch(self.survival.firework_entity_type, rocket);
                self.hub.send(
                    None,
                    play::level_event(
                        self.ids.level_event,
                        crate::arrows::EVENT_LAUNCH,
                        dispenser,
                        0,
                        false,
                    ),
                );
                crate::hoppers::take_one(&mut me.slots, i);
                Some(true)
            }
            "minecraft:tnt" => {
                if !open {
                    return None;
                }
                let [x, y, z] = front.map(f64::from);
                self.spawn_primed_tnt([x + 0.5, y, z + 0.5], crate::tnt::FUSE, None);
                crate::hoppers::take_one(&mut me.slots, i);
                Some(true)
            }
            // Полное ведро: вылить, в слоте остаётся пустое (`DispenseItemBehavior` для `BucketItem`).
            "minecraft:water_bucket" | "minecraft:lava_bucket" => {
                let kind = if name == "minecraft:water_bucket" {
                    fl::Kind::Water
                } else {
                    fl::Kind::Lava
                };
                let here = fl::state_fluid(&self.survival.placement, front_state);
                let soak = kind == fl::Kind::Water && self.waterloggable(front);
                if !open && here.is_none() && !soak {
                    return None;
                }
                if here.is_some_and(|f| f.source && f.kind == kind) {
                    return None;
                }
                self.pour(front, kind);
                let sound = if kind == fl::Kind::Water {
                    "minecraft:item.bucket.empty"
                } else {
                    "minecraft:item.bucket.empty_lava"
                };
                self.block_sound(None, sound, front, 1.0, 1.0);
                me.slots[i] = Some(Stack {
                    item: self.item_id("minecraft:bucket")?,
                    count: 1,
                    damage: 0,
                    extra: 0,
                });
                Some(true)
            }
            // Пустое ведро и ведро снега — в `dispense_extra`.
            // Огненный и ветряной заряд (`ProjectileItem.DispenseConfig`):
            // из центра блока впереди, сила 1, разброс 6.6666665.
            "minecraft:fire_charge" | "minecraft:wind_charge" => {
                let d = crate::placement::step(facing);
                let center = front.map(|v| f64::from(v) + 0.5);
                let vel = crate::arrows::shoot(d.map(f64::from), 1.0, 6.666_666_5, rand::random());
                let kind = if name == "minecraft:fire_charge" {
                    crate::arrows::ThrownKind::SmallFireball
                } else {
                    crate::arrows::ThrownKind::WindCharge
                };
                let entity = if name == "minecraft:fire_charge" {
                    "minecraft:small_fireball"
                } else {
                    "minecraft:wind_charge"
                };
                let ty = self
                    .survival
                    .entity_types
                    .get(entity)
                    .copied()
                    .unwrap_or(self.survival.arrow_entity_type);
                let mut shot = crate::arrows::Arrow::flight(center, vel, true);
                shot.thrown_kind = Some(kind);
                self.hub.send(
                    None,
                    play::level_event(
                        self.ids.level_event,
                        if name == "minecraft:fire_charge" {
                            1018
                        } else {
                            1051
                        },
                        front,
                        0,
                        false,
                    ),
                );
                self.launch(ty, shot);
                crate::hoppers::take_one(&mut me.slots, i);
                Some(true)
            }
            // `ProjectileDispenseBehavior`: сила 1.1, разброс 6; у зелий и
            // пузырька опыта — 1.375 и 3.
            "minecraft:arrow"
            | "minecraft:snowball"
            | "minecraft:ice_ball"
            | "minecraft:egg"
            | "minecraft:splash_potion"
            | "minecraft:lingering_potion"
            | "minecraft:experience_bottle" => {
                let d = crate::placement::step(facing).map(f64::from);
                let from = dispenser.map(|v| f64::from(v) + 0.5);
                let at = [
                    from[0] + 0.7 * d[0],
                    from[1] + 0.7 * d[1] + 0.1,
                    from[2] + 0.7 * d[2],
                ];
                let (mut power, mut spread) = (
                    crate::arrows::DISPENSE_POWER,
                    crate::arrows::DISPENSE_SPREAD,
                );
                if name.ends_with("potion") || name.ends_with("experience_bottle") {
                    power *= 1.25;
                    spread *= 0.5;
                }
                let vel = crate::arrows::shoot(d, power, spread, rand::random());
                let (ty, kind) = match name.as_str() {
                    "minecraft:snowball" => (
                        self.survival.snowball_entity_type,
                        Some(crate::arrows::ThrownKind::Snowball),
                    ),
                    "minecraft:ice_ball" => (
                        self.ice_ball_type(),
                        Some(crate::arrows::ThrownKind::IceBall),
                    ),
                    "minecraft:egg" => (
                        self.survival.egg_entity_type,
                        Some(crate::arrows::ThrownKind::Egg),
                    ),
                    "minecraft:splash_potion" => (
                        self.survival.potion_entity_type,
                        Some(crate::arrows::ThrownKind::Potion),
                    ),
                    "minecraft:lingering_potion" => (
                        self.survival.lingering_entity_type,
                        Some(crate::arrows::ThrownKind::Lingering),
                    ),
                    "minecraft:experience_bottle" => (
                        self.survival
                            .entity_types
                            .get("minecraft:experience_bottle")
                            .copied()
                            .unwrap_or(self.survival.arrow_entity_type),
                        Some(crate::arrows::ThrownKind::Experience),
                    ),
                    _ => (self.survival.arrow_entity_type, None),
                };
                let mut shot = crate::arrows::Arrow::flight(at, vel, kind.is_some());
                shot.thrown_kind = kind;
                if matches!(
                    kind,
                    Some(crate::arrows::ThrownKind::Potion | crate::arrows::ThrownKind::Lingering)
                ) {
                    shot.potion_extra = st.extra;
                }
                self.launch(ty, shot);
                // `ProjectileDispenseBehavior.playSound`: свой звук запуска вместо щелчка.
                self.hub.send(
                    None,
                    play::level_event(
                        self.ids.level_event,
                        crate::arrows::EVENT_LAUNCH,
                        dispenser,
                        0,
                        false,
                    ),
                );
                self.hub.send(
                    None,
                    play::level_event(
                        self.ids.level_event,
                        crate::hoppers::EVENT_SMOKE,
                        dispenser,
                        facing as i32,
                        false,
                    ),
                );
                crate::hoppers::take_one(&mut me.slots, i);
                Some(true)
            }
            // `$7`: череп визер-скелета сначала завершает ритуал (основа из
            // душ под клеткой), иначе уходит на голову, как броня.
            "minecraft:wither_skeleton_skull" if empty && self.can_spawn_wither(front) => {
                let base = self
                    .survival
                    .block_defaults
                    .get("minecraft:wither_skeleton_skull")?;
                let state = self
                    .survival
                    .placement
                    .with_prop(*base, "rotation", &skull_rotation(facing).to_string())
                    .unwrap_or(*base);
                self.set_block(front, state);
                self.emit_vibration(front.map(|v| v as f64 + 0.5), "minecraft:block_place");
                self.try_spawn_wither(front);
                crate::hoppers::take_one(&mut me.slots, i);
                Some(true)
            }
            // `$8`: тыква на готовый шаблон голема, иначе — на голову.
            "minecraft:carved_pumpkin" if empty && self.can_spawn_golem(front) => {
                let base = self
                    .survival
                    .block_defaults
                    .get("minecraft:carved_pumpkin")?;
                // `set_block` → `after_block_change` сам зовёт `try_spawn_golem`.
                self.set_block(front, *base);
                self.emit_vibration(front.map(|v| v as f64 + 0.5), "minecraft:block_place");
                crate::hoppers::take_one(&mut me.slots, i);
                Some(true)
            }
            // `ShulkerBoxDispenseBehavior`: шалкер ставится блоком в клетку
            // перед раздатчиком. Под клеткой пусто — настенный (`facing`),
            // иначе крышкой вверх (`facing=up`). Некуда — осечка, предмет
            // остаётся в раздатчике (не выброс).
            n if n.ends_with("shulker_box") => {
                if !open {
                    return Some(false);
                }
                let Some(base) = self.survival.block_defaults.get(n) else {
                    return Some(false);
                };
                let below = self
                    .block([front[0], front[1] - 1, front[2]])
                    .map(|s| self.state_name(s));
                let wall = matches!(
                    below,
                    Some("minecraft:air" | "minecraft:cave_air" | "minecraft:void_air")
                );
                let dir = if wall { facing } else { 1 }; // 1 — `up`.
                let state = self
                    .survival
                    .placement
                    .with_prop(*base, "facing", crate::redstone::DIRS[dir])
                    .unwrap_or(*base);
                self.set_block(front, state);
                let sound = crate::sounds::place_sound(n, |s| self.survival.sounds.contains_key(s));
                self.block_sound(None, &sound, front, 1.0, 0.8);
                self.emit_vibration(front.map(|v| v as f64 + 0.5), "minecraft:block_place");
                // `BlockItem.updateBlockEntityComponents`: CustomName и `container`.
                let e = chunkwake_protocol::components::get(st.extra);
                let mut nbt = Compound::new();
                if let Some(name) = &e.custom_name {
                    nbt.insert(
                        "CustomName".into(),
                        crate::stack_nbt::json_to_tag(&crate::stack_nbt::text_json(name)),
                    );
                }
                self.set_block_entity(
                    front,
                    Some(BlockEntity {
                        id: "minecraft:shulker_box".into(),
                        nbt,
                    }),
                );
                if !e.container.is_empty() {
                    self.set_container_slots(front, &e.container);
                }
                crate::hoppers::take_one(&mut me.slots, i);
                Some(true)
            }
            // Броня (`EquipmentDispenseItemBehavior`): на игрока перед раздатчиком в пустой слот.
            n if crate::arrows::armor_slot(n).is_some() => {
                let slot = crate::arrows::armor_slot(n)?;
                // `BlockDispenseArmorEvent`: цель ищется заранее, отмена — предмет остаётся.
                if self.wants(Event::DispenseArmor) {
                    let players: Vec<(Uuid, [f64; 3])> = self
                        .hub
                        .players
                        .lock()
                        .unwrap()
                        .values()
                        .filter(|p| p.collects)
                        .map(|p| (p.entry.uuid, p.pos))
                        .collect();
                    let found = players.into_iter().find(|(u, f)| {
                        crate::arrows::in_cell(*f, front)
                            && self
                                .live
                                .lock()
                                .unwrap()
                                .get(u)
                                .is_some_and(|l| l.slots[slot].is_none())
                    });
                    if let Some((uuid, _)) = found
                        && self.world_cancelled(Event::DispenseArmor, || {
                            let item = self.slot_line(Some(Stack { count: 1, ..st }));
                            format!(
                                "{} P:{uuid}\n{item}",
                                world_events::xyz(crate::redstone::step(front, facing ^ 1))
                            )
                        })
                    {
                        return Some(true);
                    }
                }
                let target = {
                    let mut live = self.live.lock().unwrap();
                    let pos: Vec<(Uuid, [f64; 3])> = self
                        .hub
                        .players
                        .lock()
                        .unwrap()
                        .values()
                        .filter(|p| p.collects)
                        .map(|p| (p.entry.uuid, p.pos))
                        .collect();
                    let found = pos.into_iter().find(|(u, f)| {
                        crate::arrows::in_cell(*f, front)
                            && live.get(u).is_some_and(|l| l.slots[slot].is_none())
                    });
                    if let Some((u, _)) = found
                        && let Some(l) = live.get_mut(&u)
                    {
                        l.slots[slot] = Some(Stack { count: 1, ..st });
                    }
                    found.map(|f| f.0)
                };
                if let Some(uuid) = target {
                    self.push_control(uuid, Control::Slot(slot, Some(Stack { count: 1, ..st })));
                    crate::hoppers::take_one(&mut me.slots, i);
                    Some(true)
                } else if self.dispense_equip_stand(front, Stack { count: 1, ..st }) {
                    crate::hoppers::take_one(&mut me.slots, i);
                    Some(true)
                } else {
                    None
                }
            }
            // Огниво: огонь в пустоте перед раздатчиком, −1 прочности.
            "minecraft:flint_and_steel" => {
                if front_name == "minecraft:tnt"
                    && self.prime_tnt(
                        front,
                        crate::tnt::FUSE,
                        "DISPENSER",
                        None,
                        Some(crate::redstone::step(front, facing ^ 1)),
                    )
                {
                    self.wake_near(front);
                    let mut s = st;
                    me.slots[i] = (!self.wear_one(&mut s)).then_some(s);
                    return Some(true);
                }
                if !empty {
                    return Some(false);
                }
                if !self.ignite_at(front, 0) {
                    return Some(false);
                }
                self.block_sound(None, "minecraft:item.flintandsteel.use", front, 1.0, 1.0);
                let max = self
                    .survival
                    .items
                    .get(st.item as usize)
                    .map_or(64, |i| i.max_damage);
                me.slots[i] = (st.damage + 1 < max).then_some(Stack {
                    damage: st.damage + 1,
                    ..st
                });
                Some(true)
            }
            // Ножницы стригут овцу перед раздатчиком (−1 прочности); нет овцы — осечка.
            "minecraft:shears" => {
                if !self.dispense_shear(me.parts[0], front, st) {
                    return Some(false);
                }
                let mut s = st;
                me.slots[i] = (!self.wear_one(&mut s)).then_some(s);
                Some(true)
            }
            // Яйцо призыва: моб перед раздатчиком, лицом по направлению выброса.
            n if n.ends_with("_spawn_egg") => {
                let yaw = [0.0, 0.0, 180.0, 0.0, 90.0, 270.0][facing.min(5)];
                if !self.dispense_egg(n, front, yaw) {
                    return None;
                }
                crate::hoppers::take_one(&mut me.slots, i);
                Some(true)
            }
            // Сбруя (`EquipmentDispenseItemBehavior`) — на моба перед раздатчиком.
            n if n == "minecraft:saddle"
                || n == "minecraft:wolf_armor"
                || n.ends_with("_harness")
                || n.ends_with("_horse_armor")
                || n.ends_with("_nautilus_armor")
                || n.ends_with("_carpet") =>
            {
                if self.dispense_gear(me.parts[0], front, st)? {
                    crate::hoppers::take_one(&mut me.slots, i);
                }
                Some(true)
            }
            _ => None,
        }
    }
}
