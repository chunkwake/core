//! Высадка с транспорта (`DismountHelper`, `getDismountLocationForPassenger`).

use super::boats::{HEIGHT, WIDTH, escape_vector};
use super::*;

/// `Player.getDismountPoses`: стоя, присев, лёжа.
pub(super) const PLAYER: (f64, &[f64]) = (0.6, &[1.8, 1.5, 0.6]);

/// `BlockGetter.getBlockFloorHeight`: верх формы блока, у пустого — насколько
/// в него выступает нижний (забор, стена). Без опоры — `-INFINITY`.
fn floor_height(top: Option<f64>, below: impl FnOnce() -> Option<f64>) -> f64 {
    top.unwrap_or_else(|| match below() {
        Some(v) if v >= 1.0 => v - 1.0,
        _ => f64::NEG_INFINITY,
    })
}

/// `DismountHelper.isBlockFloorValid`.
fn floor_valid(height: f64) -> bool {
    !height.is_infinite() && height < 1.0
}

#[own_unit]
impl PlayPlan {
    fn floor_at(&self, cell: [i32; 3]) -> f64 {
        let top = |c: [i32; 3]| {
            let boxes = self.shape_at(self.block(c), c);
            boxes.iter().map(|b| b[4]).reduce(f64::max)
        };
        floor_height(top(cell), || top([cell[0], cell[1] - 1, cell[2]]))
    }

    /// `DismountHelper.canDismountTo`: рамка свободна и внутри границы мира.
    fn can_stand(&self, at: [f64; 3], width: f64, height: f64) -> bool {
        let half = width / 2.0;
        let low = [at[0] - half, at[2] - half].map(|v| v.floor() as i32);
        let high = [at[0] + half, at[2] + half].map(|v| (v - 1.0e-5).floor() as i32);
        crate::mobs::box_free(at, width, height, &|c| self.shape_at(self.block(c), c))
            && self
                .border_at(self.game_time.load(Ordering::Relaxed))
                .contains_box(self.game_time.load(Ordering::Relaxed), low, high)
    }

    /// `AbstractBoat.getDismountLocationForPassenger`: шаг за борт по
    /// взгляду; над водой или без места — на лодку сверху.
    pub(super) fn dismount_spot(
        &self,
        boat: [f64; 3],
        yaw: f32,
        (width, poses): (f64, &[f64]),
    ) -> [f64; 3] {
        let top = boat[1] + HEIGHT;
        let v = escape_vector(WIDTH * std::f64::consts::SQRT_2, width, yaw);
        let (x, z) = (boat[0] + v[0], boat[2] + v[1]);
        let target = [x, top, z].map(|v| v.floor() as i32);
        let below = [target[0], target[1] - 1, target[2]];
        if self.fluid_kind(below) == Some(crate::fluids::Kind::Water) {
            return [boat[0], top, boat[2]];
        }
        let spots = [target, below].map(|cell| (cell[1], self.floor_at(cell)));
        for &height in poses {
            for (y, floor) in spots {
                let spot = [x, f64::from(y) + floor, z];
                if floor_valid(floor) && self.can_stand(spot, width, height) {
                    return spot;
                }
            }
        }
        [boat[0], top, boat[2]]
    }

    /// `AbstractHorse.getDismountLocationForPassenger`: вбок от туловища, со
    /// стороны ведущей руки, затем с другой; нет места — где стоит лошадь.
    pub(super) fn horse_dismount_spot(
        &self,
        horse: [f64; 3],
        size: (f64, f64),
        yaw: f32,
        (width, poses): (f64, &[f64]),
    ) -> [f64; 3] {
        let limit = horse[1] + size.1 + 0.75;
        for side in [90.0, -90.0] {
            let v = escape_vector(size.0, width, yaw + side);
            let (x, z) = (horse[0] + v[0], horse[2] + v[1]);
            for &height in poses {
                let mut cell = [x, horse[1], z].map(|v| v.floor() as i32);
                loop {
                    let floor = self.floor_at(cell);
                    if f64::from(cell[1]) + floor > limit {
                        break;
                    }
                    let spot = [x, f64::from(cell[1]) + floor, z];
                    if floor_valid(floor) && self.can_stand(spot, width, height) {
                        return spot;
                    }
                    cell[1] += 1;
                    if f64::from(cell[1]) >= limit {
                        break;
                    }
                }
            }
        }
        horse
    }

    /// `positionRider` для игроков: место на сервере едет с транспортом.
    /// Без этого второй пассажир оставался там, где сел: чанки за ним не шли,
    /// а остальные теряли его из виду. Верблюда двигает его тик, но второго
    /// седока он не ведёт — это здесь же.
    pub(super) fn seat_players(&self, mut seats: Vec<(Uuid, [f64; 3])>) {
        for e in self.sim().mobs.lock().unwrap().values() {
            if e.mob.species != crate::mobs::Species::HappyGhast {
                seats.extend(e.players().skip(1).map(|r| {
                    let at = mobs::camel_seat_pos(e.mob.pos, e.mob.yaw, 1);
                    (r.0, at)
                }));
            }
        }
        for (uuid, pos) in seats {
            if self.player_at(uuid).is_some_and(|p| p.0 != pos) {
                self.moved(
                    uuid,
                    Move {
                        pos: Some(pos),
                        rot: None,
                        on_ground: false,
                    },
                );
            }
        }
    }

    /// На чём сидит игрок: лодка, вагонетка, подушка или животное.
    pub(super) fn vehicle_id(&self, uuid: Uuid) -> Option<i32> {
        let boat = self.boat_of_rider(uuid).map(|b| b.1);
        let cart = || self.cart_of_rider(uuid).map(|c| c.0);
        let mount = || {
            let mobs = self.sim().mobs.lock().unwrap();
            let mut all = mobs.iter();
            all.find(|(_, e)| e.players().any(|r| r.0 == uuid))
                .map(|(&id, _)| id)
        };
        let cushion = || self.cushion_of_rider(uuid);
        boat.or_else(cart).or_else(cushion).or_else(mount)
    }

    /// `ServerPlayer.removeVehicle`: игрок узнаёт о высадке раньше нового
    /// места. Сидящий клиент `player_position` пропускает
    /// (`handleMovePlayer`) и падал сквозь лодку. Оставшихся пассажиров следом
    /// несёт общая рассылка.
    pub(super) async fn send_step_off(
        &self,
        conn: &mut Connection,
        vehicle: Option<i32>,
    ) -> Result<(), NetError> {
        if let Some(id) = vehicle {
            conn.send(&play::set_passengers(self.ids.set_passengers, id, &[]))
                .await?;
        }
        Ok(())
    }

    /// `ServerPlayer.teleport` → `removeVehicle`: телепорт и смерть высаживают.
    /// Иначе клиент остаётся пассажиром на прежнем месте, а транспорт
    /// продолжает считать игрока своим.
    pub(super) fn leave_vehicles(&self, uuid: Uuid) -> bool {
        // Paper `removeVehicle`: `VehicleExitEvent` без отмены.
        if let Some((kind, id, pos)) = self.boat_of_rider(uuid) {
            self.exit_notice(uuid, &kind, id, pos);
        } else if let Some((id, pos)) = self.cart_of_rider(uuid) {
            self.exit_notice(uuid, "minecraft:minecart", id, pos);
        }
        let boat = self.leave_boat(uuid, 0.0).is_some();
        let cart = self.leave_minecart(uuid).is_some();
        let cushion = self.leave_cushion(uuid).is_some();
        let horse = self.leave_horse(uuid).is_some();
        boat || cart || cushion || horse
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floor_follows_the_vanilla_rule() {
        assert_eq!(floor_height(Some(0.5), || unreachable!()), 0.5);
        assert_eq!(floor_height(None, || Some(1.5)), 0.5);
        assert_eq!(floor_height(None, || Some(1.0)), 0.0);
        assert!(!floor_valid(floor_height(None, || Some(0.5))));
        assert!(!floor_valid(floor_height(None, || None)));
        assert!(!floor_valid(1.0));
    }
}
