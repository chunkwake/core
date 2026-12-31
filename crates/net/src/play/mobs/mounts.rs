//! Верховая езда и инвентарь скакунов.

use super::super::steps::Footing;
use super::*;

#[own_unit]
impl PlayPlan {
    /// Вид и «детёныш ли» моб: для триггеров взаимодействия.
    pub(in crate::play) fn mob_interact_info(
        &self,
        id: i32,
    ) -> Option<(&'static str, bool, MobEquipment)> {
        let mobs = self.sim().mobs.lock().unwrap();
        let e = mobs.get(&id)?;
        let mut equipment = Vec::new();
        for (i, (slot, _)) in mb::EQUIPMENT_SLOTS.iter().enumerate() {
            if let Some(stack) = e.mob.item(i) {
                equipment.push((*slot, self.item_name(stack.item).to_owned(), stack.damage));
            }
        }
        if let Some(armor) = e.mob.body_armor {
            equipment.push(("body", self.item_name(armor.item).to_owned(), armor.damage));
        }
        Some((e.mob.species.name(), e.mob.is_baby(), equipment))
    }

    /// `AbstractChestedHorse.getInventoryColumns`: 5 у осла с сундуком.
    pub(in crate::play) fn mob_mount_columns(&self, id: i32) -> usize {
        let mobs = self.sim().mobs.lock().unwrap();
        mobs.get(&id).filter(|e| e.mob.chested).map_or(0, |e| {
            if matches!(e.mob.species, Species::Llama | Species::TraderLlama) {
                usize::from(e.mob.llama_strength.clamp(1, 5))
            } else {
                5
            }
        })
    }

    /// `AbstractHorse.inventory`: слоты седла (0) и брони (1).
    pub(in crate::play) fn mob_mount_equipment(&self, id: i32) -> [Option<Stack>; 2] {
        let saddle = self.item_id("minecraft:saddle");
        let mobs = self.sim().mobs.lock().unwrap();
        let Some(e) = mobs.get(&id) else {
            return [None, None];
        };
        let saddle = if e.mob.horse_saddle {
            saddle.map(|item| Stack::new(item, 1))
        } else {
            None
        };
        // `HorseInventoryMenu$2.isActive`: слот брони активен только у
        // `#minecraft:can_wear_horse_armor` и у лам (ковёр).
        let body = if crate::mobs::mount_supports_body_armor(e.mob.species) {
            e.mob.body_armor
        } else {
            None
        };
        [saddle, body]
    }

    /// Синхронизация слотов 0..2 из `HorseInventoryMenu` в моба.
    pub(in crate::play) fn set_mob_mount_equipment(&self, id: i32, slots: &[Option<Stack>]) {
        let (old_saddle, old_armor, species) = {
            let mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get(&id) else {
                return;
            };
            (e.mob.horse_saddle, e.mob.body_armor, e.mob.species)
        };
        let saddle = slots.first().copied().flatten();
        let armor_supported = crate::mobs::mount_supports_body_armor(species);
        let armor = slots.get(1).copied().flatten().filter(|_| armor_supported);
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            e.mob.horse_saddle = saddle.is_some();
            if armor_supported {
                e.mob.body_armor = armor;
            }
        }
        let mut worn = Vec::new();
        if saddle.is_some() != old_saddle {
            worn.push((7, saddle.map(|s| Stack { count: 1, ..s })));
        }
        if armor != old_armor {
            worn.push((6, armor.map(|s| Stack { count: 1, ..s })));
        }
        if !worn.is_empty() {
            self.hub
                .send_about(id, play::set_equipment(self.ids.set_equipment, id, &worn));
        }
    }

    /// `Entity.getDisplayName` для заголовка `InventoryOpenEvent`.
    pub(in crate::play) fn mob_mount_title(&self, id: i32) -> serde_json::Value {
        let mobs = self.sim().mobs.lock().unwrap();
        let Some(e) = mobs.get(&id) else {
            return serde_json::json!({"translate": "entity.minecraft.donkey"});
        };
        e.mob.custom_name.as_ref().map_or_else(
            || {
                let key = format!(
                    "entity.minecraft.{}",
                    e.mob
                        .species
                        .name()
                        .strip_prefix("minecraft:")
                        .unwrap_or(e.mob.species.name())
                );
                serde_json::json!({"translate": key})
            },
            |n| serde_json::json!({"text": n}),
        )
    }

    /// `AbstractHorse.inventory`: содержимое сундука (15 слотов).
    pub(in crate::play) fn mob_mount_slots(&self, id: i32) -> Vec<Option<Stack>> {
        let mobs = self.sim().mobs.lock().unwrap();
        mobs.get(&id).map_or_else(
            || vec![None; 15],
            |e| {
                if e.mob.chested {
                    e.mob.chest_items.to_vec()
                } else {
                    Vec::new()
                }
            },
        )
    }

    /// Записать содержимое сундука обратно в `AbstractHorse.inventory`.
    pub(in crate::play) fn set_mob_mount_slots(&self, id: i32, slots: &[Option<Stack>]) {
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            for (dst, src) in e.mob.chest_items.iter_mut().zip(slots) {
                *dst = *src;
            }
        }
    }

    /// `AbstractHorse.doPlayerRide`: посадить игрока верхом и разослать
    /// `set_passengers`. Приручённой нужна взрослость и седло, дикую
    /// взрослую лошадь так же сажают для приручения (`RunAroundLikeCrazy`).
    pub(in crate::play) fn mount_horse(&self, uuid: Uuid, entity_id: i32, horse: i32) -> bool {
        if !self.mount_allowed(uuid, horse) {
            return false;
        }
        // `Entity.startRiding`: второй раз на того же не сесть.
        if (self.sim().mobs.lock().unwrap().get(&horse))
            .is_some_and(|e| e.players().any(|p| p.0 == uuid))
        {
            return false;
        }
        let desc = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&horse)
            .map(|e| (e.mob.species.name(), e.mob.pos));
        if let Some((kind, pos)) = desc
            && self.vehicle_cancelled(Event::VehicleEnter, uuid, kind, horse, pos)
        {
            return false;
        }
        let (pos, horse_uuid, passengers) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            if mobs
                .get(&horse)
                .is_none_or(|e| e.player_seat(&mobs, horse).is_none())
            {
                return false;
            }
            let Some(e) = mobs.get_mut(&horse) else {
                return false;
            };
            if !e.mob.alive() {
                return false;
            }
            let baby = e.mob.is_baby();
            let ghast = e.mob.species == Species::HappyGhast;
            if ghast && (baby || e.mob.body_armor.is_none())
                || !ghast
                    && !crate::mobs::horse_can_mount(
                        e.mob.species,
                        e.mob.tamed,
                        e.mob.horse_saddle,
                        baby,
                    )
            {
                return false;
            }
            if !ghast && !e.mob.tamed && e.mob.horse_tame_threshold < 0 {
                // `AbstractHorse.mobInteract`: порог приручения выбирается
                // при первом заходе верхом на дикую лошадь.
                let max = crate::mobs::horse_max_temper(e.mob.species);
                e.mob.horse_tame_threshold = crate::mobs::horse_tame_threshold(rand::random(), max);
            }
            e.seat_player((uuid, entity_id));
            e.mob.ridden = true;
            e.mob.rider_forward = false;
            if e.mob.species.is_nautilus() {
                e.mob.nav.stop();
                e.mob.nautilus_input = 0;
            }
            e.mob.target = None;
            e.mob.horse_tame_check = 0;
            (e.mob.pos, e.mob.uuid, reseat(&mut mobs, horse))
        };
        self.link_rider(uuid, Uuid::from_u128(horse_uuid));
        self.send_passengers(horse, &passengers);
        self.emit_vibration_from(pos, "minecraft:entity_mount", uuid);
        true
    }

    /// `/ride`: игрок садится на любого моба (`startRiding` с `force`).
    pub(in crate::play) fn mount_mob(&self, uuid: Uuid, entity_id: i32, mount: i32) -> bool {
        if !self.mount_allowed(uuid, mount) {
            return false;
        }
        let (pos, mount_uuid, passengers) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&mount) else {
                return false;
            };
            let baby = e.mob.is_baby();
            e.seat_player((uuid, entity_id));
            // Обычный моб под седоком живёт своей жизнью, правят только скакуном.
            e.mob.ridden |= match e.mob.species {
                Species::HappyGhast => !baby && e.mob.body_armor.is_some(),
                species => {
                    crate::mobs::horse_can_mount(species, e.mob.tamed, e.mob.horse_saddle, baby)
                }
            };
            (e.mob.pos, e.mob.uuid, reseat(&mut mobs, mount))
        };
        self.link_rider(uuid, Uuid::from_u128(mount_uuid));
        self.send_passengers(mount, &passengers);
        self.emit_vibration_from(pos, "minecraft:entity_mount", uuid);
        true
    }

    /// То же для моба или жителя: `rider` ещё ни на ком не сидит.
    pub(in crate::play) fn seat_on_mob(&self, rider: i32, mount: i32) -> bool {
        let passengers = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&rider) else {
                return false;
            };
            e.set_vehicle(Some(mount));
            // Садится последним.
            e.vehicle_seat = u8::MAX;
            e.mob.nav.stop();
            reseat(&mut mobs, mount)
        };
        self.send_passengers(mount, &passengers);
        true
    }

    /// Кто остался на мобе после высадки, спереди назад.
    pub(in crate::play) fn reseated(&self, mount: i32) -> Vec<i32> {
        let mut mobs = self.sim().mobs.lock().unwrap();
        if mobs.contains_key(&mount) {
            reseat(&mut mobs, mount)
        } else {
            Vec::new()
        }
    }

    /// `Entity.stopRiding`: снять игрока и вернуть точку высадки.
    /// У верблюда задний пассажир после схода переднего становится управляющим.
    pub(in crate::play) fn leave_horse(&self, uuid: Uuid) -> Option<[f64; 3]> {
        let (id, mount, pos, passengers) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let (&id, e) = mobs
                .iter_mut()
                .find(|(_, e)| e.players().any(|r| r.0 == uuid))?;
            e.unseat_player(uuid);
            e.mob.ridden = e.rider.is_some();
            if e.mob.species.is_nautilus() {
                nautilus::clear_input(&mut e.mob);
            }
            let (mount, pos) = (dismount::Mount::of(&e.mob), e.mob.pos);
            (id, mount, pos, reseat(&mut mobs, id))
        };
        self.unlink_rider(uuid);
        self.send_passengers(id, &passengers);
        self.emit_vibration_from(pos, "minecraft:entity_dismount", uuid);
        let yaw = self.player_at(uuid).map_or(0.0, |at| at.1);
        Some(self.mob_dismount(&mount, yaw, dismount::PLAYER))
    }

    /// `ServerGamePacketListenerImpl.handleMoveVehicle` для лошади.
    pub(in crate::play) fn drive_horse(
        &self,
        uuid: Uuid,
        pos: [f64; 3],
        yaw: f32,
        grounded: bool,
    ) -> Option<[f64; 3]> {
        if !pos.iter().all(|v| v.is_finite()) || !yaw.is_finite() {
            return None;
        }
        let now = self.game_time.load(Ordering::Relaxed);
        let border = self.border_at(now);
        let mut steps = Vec::new();
        let (id, pos, corrected, pitch, seat, tread, source) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let (&id, e) = mobs
                .iter_mut()
                .find(|(_, e)| e.rider.is_some_and(|r| r.0 == uuid))?;
            if e.mob.species.is_nautilus() && !e.mob.horse_saddle || !e.mob.steered() {
                return None;
            }
            let clipped = border.clip_movement(now, e.mob.pos, pos, e.mob.size().0);
            let corrected = clipped != pos;
            // `handleMoveVehicle` двигает лошадь через `Entity.move`: шаги её.
            let width = e.mob.size().0;
            let moved = std::array::from_fn(|i| clipped[i] - e.mob.pos[i]);
            let tread = self.with_world(|w| {
                let footing = Footing {
                    pos: clipped,
                    moved,
                    width,
                    grounded,
                    crouching: false,
                    swimming: false,
                    in_water: self.water_at(w.block(clipped.map(|v| v.floor() as i32))),
                    in_lava: false,
                };
                let stride = &mut e.stride;
                self.mob_tread(w, &e.mob, true, stride, &footing, now, |_| true, &mut steps)
            });
            let tread = tread.map(|event| (clipped, event, e.mob.uuid));
            e.mob.pos = clipped;
            e.mob.yaw = yaw;
            e.mob.head_yaw = yaw;
            // Точное место уходит ниже: тик мобов не должен слать его дельтой.
            e.sent = play::quantize(clipped);
            e.sent_rot = (yaw, e.mob.pitch, yaw);
            let seat = super::player_seat_pos(&e.mob, 0);
            let source = sound_source(e.mob.species);
            (id, clipped, corrected, e.mob.pitch, seat, tread, source)
        };
        for (name, volume, pitch) in steps {
            self.play_sound(None, &name, source, pos, volume, pitch);
        }
        self.emit_treads(tread.as_slice());
        if corrected {
            self.send_to(
                uuid,
                play::move_vehicle(self.ids.move_vehicle, pos, yaw, pitch),
            );
        }
        self.hub.send_about_except(
            Some(uuid),
            id,
            play::entity_position_sync(self.ids.entity_position_sync, id, pos, yaw, pitch, false),
        );
        Some(seat)
    }

    /// `AbstractHorse.gallopSoundCounter = 0`: галоп начнётся заново.
    pub(in crate::play) fn break_gallop(&self, id: i32) {
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            e.stride.gallop = 0;
        }
    }

    /// `AbstractHorse.handleStartJump`: сам прыжок считает клиент всадника и
    /// шлёт `move_vehicle`; серверу остаются событие и звук.
    pub(in crate::play) fn horse_jump(&self, uuid: Uuid, charge: i32) {
        let found = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.iter()
                .find(|(_, e)| e.rider.is_some_and(|r| r.0 == uuid))
                .filter(|(_, e)| e.mob.is_equine() && e.mob.horse_saddle && charge > 0)
                .map(|(&id, e)| (id, e.mob.species, e.mob.pos))
        };
        let Some((id, species, pos)) = found else {
            return;
        };
        // `onPlayerJump`: с 90 % заряда прыжок полный.
        let power = if charge >= 90 {
            1.0
        } else {
            0.4 + 0.4 * f64::from(charge) / 90.0
        };
        if self.entity_cancelled(Event::HorseJump, || {
            format!("{} {power}", entity_events::mob_token(id, species))
        }) {
            return;
        }
        self.play_sound(
            None,
            "minecraft:entity.horse.jump",
            crate::sounds::NEUTRAL,
            pos,
            0.4,
            1.0,
        );
    }

    /// `ItemSteerable.boost`: рывок свиньи или страйдера (`kind`) под
    /// игроком. `false` — рывок уже идёт или игрок правит кем-то другим.
    pub(in crate::play) fn steer_boost(&self, uuid: Uuid, kind: Species) -> bool {
        let id = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some((&id, e)) = mobs
                .iter_mut()
                .find(|(_, e)| e.rider.is_some_and(|r| r.0 == uuid))
            else {
                return false;
            };
            if e.mob.species != kind || !e.mob.horse_saddle || e.mob.strider_boosting {
                return false;
            }
            e.mob.strider_boosting = true;
            e.mob.strider_boost_time = 0;
            e.mob.strider_boost = mb::strider_boost_total(rand::random());
            id
        };
        self.refresh_mob_meta(id);
        true
    }

    /// `Camel.stopJumping`: отпускание прыжка верхом запускает DASH.
    pub(in crate::play) fn camel_stop_jump(&self, uuid: Uuid) {
        let (id, pos, sound) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some((&id, e)) = mobs
                .iter_mut()
                .find(|(_, e)| e.rider.is_some_and(|r| r.0 == uuid))
            else {
                return;
            };
            if !e.mob.species.is_camel() || !e.mob.horse_saddle {
                return;
            }
            // `Camel.canJump`: лёжа и вставая не бросается.
            let sitting = e.mob.camel_stays();
            if !crate::mobs::camel_dash_ready(sitting, e.mob.camel_dash_cooldown) {
                return;
            }
            e.mob.camel_dash = true;
            e.mob.camel_dash_ticks = crate::mobs::CAMEL_DASH_TICKS;
            e.mob.camel_dash_cooldown = crate::mobs::CAMEL_DASH_COOLDOWN;
            (id, e.mob.pos, e.mob.sound("dash"))
        };
        self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
        self.refresh_mob_meta(id);
    }
}
