//! `Entity.startRiding(vehicle, force)` и `stopRiding` для `/ride` и плагинов.
//!
//! У лодок, вагонеток, подушек и мобов места свои: посадка идёт в них, и
//! седока дальше везёт тик транспорта. Остальные пары (дисплей на свинье,
//! игрок на стойке) ездят здесь: место седока пересчитывается каждый тик.

use super::commands::selector::Target;
use super::*;

/// Седок на транспорте, у которого нет своих мест.
#[derive(Clone, Copy)]
pub(super) struct LooseRide {
    rider: (Uuid, i32),
    vehicle: (Uuid, i32),
}

/// `EntityAttachment.VEHICLE` игрока: он сидит на 0.6 ниже точки пассажира.
const PLAYER_SINK: f64 = 0.6;

#[own_unit]
impl PlayPlan {
    /// Транспорт цели (`Entity.getVehicle`).
    pub(crate) fn vehicle_target(&self, rider: &Target) -> Option<Target> {
        let uuid = self.relations(rider.uuid, "vehicle").into_iter().next()?;
        let mut target = self.command_target(uuid)?;
        target.label = Some(self.target_component(&target));
        Some(target)
    }

    /// `getSelfAndPassengers().anyMatch(e == other)`.
    pub(crate) fn carries(&self, target: Uuid, other: Uuid) -> bool {
        let mut queue = vec![target];
        let mut seen = FastSet::default();
        while let Some(uuid) = queue.pop() {
            if uuid == other {
                return true;
            }
            if seen.insert(uuid) {
                queue.extend(self.relations(uuid, "passengers"));
            }
        }
        false
    }

    /// Посадить силой: вместимость и седло не важны.
    pub(crate) fn start_riding(&self, rider: &Target, vehicle: &Target) -> bool {
        let _there = self.enter(vehicle);
        let (id, uuid) = (vehicle.entity_id, rider.uuid);
        if rider.game_mode.is_some() {
            let seated = if self.sim().boats.lock().unwrap().contains_key(&id) {
                self.mount_boat(uuid, rider.entity_id, id, true)
            } else if self.sim().minecarts.lock().unwrap().contains_key(&id) {
                self.mount_minecart(uuid, rider.entity_id, id, true)
            } else if self.sim().mobs.lock().unwrap().contains_key(&id) {
                self.mount_mob(uuid, rider.entity_id, id)
            } else if let Some(sat) = self.use_cushion(uuid, rider.entity_id, id, true) {
                sat
            } else {
                self.mount_allowed(uuid, id) && self.ride_loose(rider, vehicle)
            };
            if seated {
                self.push_control(uuid, Control::Aboard(id));
            }
            return seated;
        }
        if self.seat_living(rider, id) {
            return true;
        }
        self.ride_loose(rider, vehicle)
    }

    /// Моб или житель садится на моба, в лодку или в вагонетку.
    fn seat_living(&self, rider: &Target, vehicle: i32) -> bool {
        let native = {
            let mut villagers = self.sim().villagers.lock().unwrap();
            let mut mobs = self.sim().mobs.lock().unwrap();
            let mut living = passengers::Living {
                mobs: &mut mobs,
                villagers: &mut villagers,
            };
            let Some(e) = living.get_mut(rider.entity_id) else {
                return false;
            };
            if e.vehicle().is_some() {
                return false;
            }
            e.uuid()
        };
        if self.sim().mobs.lock().unwrap().contains_key(&vehicle) {
            return self.seat_on_mob(rider.entity_id, vehicle);
        }
        let holds = |id: &i32| {
            self.sim().boats.lock().unwrap().contains_key(id)
                || self.sim().minecarts.lock().unwrap().contains_key(id)
        };
        if !holds(&vehicle) {
            return false;
        }
        let entry = (vehicle, native);
        self.sim().pending_riders.lock().unwrap().push(entry);
        self.seat_waiting();
        self.sim()
            .pending_riders
            .lock()
            .unwrap()
            .retain(|w| *w != entry);
        self.living_vehicle(rider.entity_id) == Some(vehicle)
    }

    /// Транспорт моба или жителя, записанный у него самого.
    fn living_vehicle(&self, id: i32) -> Option<i32> {
        let mut villagers = self.sim().villagers.lock().unwrap();
        let mut mobs = self.sim().mobs.lock().unwrap();
        let mut living = passengers::Living {
            mobs: &mut mobs,
            villagers: &mut villagers,
        };
        living.get_mut(id).and_then(|e| e.vehicle())
    }

    fn ride_loose(&self, rider: &Target, vehicle: &Target) -> bool {
        self.link_rider(rider.uuid, vehicle.uuid);
        self.sim().loose_rides.lock().unwrap().push(LooseRide {
            rider: (rider.uuid, rider.entity_id),
            vehicle: (vehicle.uuid, vehicle.entity_id),
        });
        self.send_loose(vehicle.uuid, vehicle.entity_id);
        self.carry_loose();
        true
    }

    /// Пассажиры без своих мест: `set_passengers` транспорта.
    pub(super) fn send_loose(&self, vehicle: Uuid, id: i32) {
        let riders: Vec<i32> = self
            .passengers_of(vehicle)
            .into_iter()
            .filter_map(|p| self.command_target(p).map(|t| t.entity_id))
            .collect();
        self.send_passengers(id, &riders);
    }

    /// `Entity.stopRiding`; `false` — цель ни на чём не сидела.
    pub(crate) fn stop_riding(&self, rider: &Target) -> bool {
        let _there = self.enter(rider);
        let uuid = rider.uuid;
        if rider.game_mode.is_some() {
            let Some(vehicle) = self.vehicle_id(uuid) else {
                return false;
            };
            let spot = self
                .leave_boat(uuid, rider.yaw)
                .or_else(|| self.leave_minecart(uuid))
                .or_else(|| self.leave_cushion(uuid))
                .or_else(|| self.leave_horse(uuid))
                .or_else(|| self.leave_loose(uuid));
            if let Some(spot) = spot {
                self.push_control(uuid, Control::StepOff(vehicle));
                // `Entity.teleportTo`: взгляд и скорость клиент оставляет свои.
                use chunkwake_protocol::play::relative as r;
                let shift = crate::live::Shift {
                    pos: spot,
                    yaw: rider.yaw,
                    pitch: rider.pitch,
                    relatives: r::KEEP_DELTA | r::X_ROT | r::Y_ROT,
                    from: Some((rider.pos, rider.yaw, rider.pitch)),
                    look: None,
                };
                self.push_control(uuid, Control::Shift(shift));
            }
            return true;
        }
        let Some(vehicle) = self.living_vehicle(rider.entity_id) else {
            return self.leave_loose(uuid).is_some();
        };
        self.unseat_living(rider.entity_id, vehicle);
        true
    }

    /// Снять моба или жителя с его транспорта и поставить рядом.
    fn unseat_living(&self, id: i32, vehicle: i32) {
        let (native, size, yaw) = {
            let mut villagers = self.sim().villagers.lock().unwrap();
            let mut mobs = self.sim().mobs.lock().unwrap();
            let mut living = passengers::Living {
                mobs: &mut mobs,
                villagers: &mut villagers,
            };
            let Some(e) = living.get_mut(id) else {
                return;
            };
            e.set_vehicle(None);
            (e.uuid(), e.size(), e.yaw())
        };
        self.unlink_rider(native);
        let place = self.plugin_entity(vehicle);
        let riders = if let Some(riders) = self.drop_boat_rider(vehicle, id) {
            riders
        } else if let Some(e) = self.sim().minecarts.lock().unwrap().get_mut(&vehicle) {
            e.drop_mob_rider();
            Vec::new()
        } else {
            self.reseated(vehicle)
        };
        self.send_passengers(vehicle, &riders);
        let mount = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&vehicle).map(|e| dismount::Mount::of(&e.mob))
        };
        let cart = {
            let carts = self.sim().minecarts.lock().unwrap();
            carts.get(&vehicle).map(|e| e.cart.clone())
        };
        let body = (size.0, &[size.1][..]);
        let spot = match (mount, cart, place) {
            (Some(mount), ..) => self.mob_dismount(&mount, yaw, body),
            (_, Some(cart), _) => self.minecart_dismount(&cart, body),
            (.., Some(at)) => self.dismount_spot(at.pos, yaw, body),
            _ => return,
        };
        if let Some(target) = self.command_target(entity_uuid(id)) {
            self.place_at(&target, spot);
        }
    }

    /// Сойти с транспорта без мест; возвращает точку над ним.
    pub(super) fn leave_loose(&self, uuid: Uuid) -> Option<[f64; 3]> {
        let ride = {
            let mut rides = self.sim().loose_rides.lock().unwrap();
            let at = rides.iter().position(|r| r.rider.0 == uuid)?;
            rides.remove(at)
        };
        self.unlink_rider(uuid);
        self.send_loose(ride.vehicle.0, ride.vehicle.1);
        Some(self.loose_top(ride.vehicle.1).unwrap_or_else(|| {
            let feet = self.player_at(uuid).map(|p| p.0);
            feet.unwrap_or(self.spawn)
        }))
    }

    /// На чём сидит игрок, если у транспорта нет мест.
    pub(super) fn loose_vehicle(&self, uuid: Uuid) -> Option<i32> {
        let rides = self.sim().loose_rides.lock().unwrap();
        let ride = rides.iter().find(|r| r.rider.0 == uuid)?;
        Some(ride.vehicle.1)
    }

    /// Точка пассажира (`EntityAttachment.PASSENGER`): верх рамки.
    fn loose_top(&self, id: i32) -> Option<[f64; 3]> {
        if let Some(e) = self.sim().mobs.lock().unwrap().get(&id) {
            let [x, y, z] = e.mob.pos;
            return Some([x, y + e.mob.size().1, z]);
        }
        if let Some(v) = self.sim().villagers.lock().unwrap().get(&id) {
            let [x, y, z] = v.pos;
            return Some([x, y + v.size().1, z]);
        }
        let entity = self.plugin_entity(id)?;
        let height = match entity.kind.as_str() {
            "minecraft:armor_stand" => {
                let stands = self.sim().armor_stands.lock().unwrap();
                stands.get(&id).map_or(0.0, |st| st.height())
            }
            kind => super::commands::kind_height(kind),
        };
        let [x, y, z] = entity.pos;
        Some([x, y + height, z])
    }

    /// `Entity.rideTick` для седоков без мест. Клиент ставит их сам, серверу
    /// место нужно для `~`, селекторов и новых зрителей.
    pub(super) fn carry_loose(&self) {
        let rides = {
            let rides = self.sim().loose_rides.lock().unwrap();
            if rides.is_empty() {
                return;
            }
            rides.clone()
        };
        let mut seats = Vec::new();
        for ride in rides {
            let there = self.loose_top(ride.vehicle.1);
            let player = self.player_at(ride.rider.0).is_some();
            let gone = there.is_none() || !player && !self.loose_exists(ride.rider.1);
            // Связь могли снять мимо `leave_loose` (смерть, другой мир).
            if gone || self.vehicle_of(ride.rider.0) != Some(ride.vehicle.0) {
                self.leave_loose(ride.rider.0);
                continue;
            }
            let Some([x, y, z]) = there else {
                continue;
            };
            if player {
                seats.push((ride.rider.0, [x, y - PLAYER_SINK, z]));
            } else {
                self.set_place(ride.rider.1, [x, y, z]);
                self.still(ride.rider.1);
            }
        }
        if !seats.is_empty() {
            self.seat_players(seats);
        }
    }

    /// Сажает поднятых из NBT седоков, когда в мире есть оба. Зовётся до тика
    /// лодок и вагонеток: они подбирают мобов, которые ни на ком не сидят.
    pub(super) fn seat_saved(&self) {
        let waiting = std::mem::take(&mut *self.sim().pending_rides.lock().unwrap());
        for (vehicle, rider) in waiting {
            match (self.command_target(vehicle), self.command_target(rider)) {
                (Some(on), Some(who)) => {
                    self.start_riding(&who, &on);
                }
                // Моб ещё в очереди или выгружен вместе со столбцом.
                _ => {
                    let mut waiting = self.sim().pending_rides.lock().unwrap();
                    waiting.push((vehicle, rider));
                }
            }
        }
    }

    /// Номера всех, кто сидит без мест или везёт таких седоков.
    pub(super) fn loose_ids(sim: &DimSim) -> FastSet<i32> {
        let rides = sim.loose_rides.lock().unwrap();
        rides
            .iter()
            .flat_map(|r| [r.rider.1, r.vehicle.1])
            .collect()
    }

    /// (транспорт, седок) под теми UUID, с которыми сущности пишутся в файл.
    pub(super) fn saved_rides(&self) -> Vec<(Uuid, Uuid)> {
        let native = |id: i32| match self.mob_uuid(id) {
            Some(uuid) => Uuid::from_u128(uuid),
            None => self.native_uuid(id),
        };
        let rides = self.sim().loose_rides.lock().unwrap().clone();
        let mut out: Vec<_> = rides
            .iter()
            .map(|r| (native(r.vehicle.1), native(r.rider.1)))
            .collect();
        let waiting = self.sim().pending_rides.lock().unwrap().clone();
        let saved = |uuid| shared::derived_id(uuid).map_or(uuid, native);
        out.extend(waiting.into_iter().map(|(v, r)| (saved(v), saved(r))));
        out
    }

    /// `Entity.rideTick` гасит скорость: иначе падение копилось бы до высадки.
    fn still(&self, id: i32) {
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            (e.mob.vel, e.fall) = ([0.0; 3], 0.0);
        } else if let Some(d) = self.sim().dropped.lock().unwrap().get_mut(&id) {
            d.vel = [0.0; 3];
        } else if let Some(s) = self.sim().armor_stands.lock().unwrap().get_mut(&id) {
            s.vel = [0.0; 3];
        }
    }

    fn loose_exists(&self, id: i32) -> bool {
        self.sim().mobs.lock().unwrap().contains_key(&id)
            || self.sim().villagers.lock().unwrap().contains_key(&id)
            || self.plugin_entity(id).is_some()
    }
}
