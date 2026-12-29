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

/// `DismountHelper.offsetsForDirection`: стороны считаются от юга по часовой.
pub(super) fn offsets(forward: i32) -> [[i32; 2]; 8] {
    let step =
        |turn: i32| [[0, 1], [-1, 0], [0, -1], [1, 0]][(forward + turn).rem_euclid(4) as usize];
    let (front, right, back, left) = (step(0), step(1), step(2), step(3));
    let both = |a: [i32; 2], b: [i32; 2]| [a[0] + b[0], a[1] + b[1]];
    [
        right,
        left,
        both(back, right),
        both(back, left),
        both(front, right),
        both(front, left),
        back,
        front,
    ]
}

/// Животное, с которого сходят.
pub(super) struct Mount {
    species: crate::mobs::Species,
    pos: [f64; 3],
    size: (f64, f64),
    yaw: f32,
}

#[own_unit]
impl Mount {
    pub(super) fn of(mob: &crate::mobs::Mob) -> Self {
        Self {
            species: mob.species,
            pos: mob.pos,
            size: mob.size(),
            yaw: mob.yaw,
        }
    }
}

#[own_unit]
impl PlayPlan {
    /// `getDismountLocationForPassenger` моба; `yaw` — поворот седока.
    pub(super) fn mob_dismount(&self, m: &Mount, yaw: f32, body: (f64, &[f64])) -> [f64; 3] {
        use crate::mobs::Species;
        let top = [m.pos[0], m.pos[1] + m.size.1, m.pos[2]];
        match m.species {
            s if s.is_horse_like() => self.horse_dismount_spot(m.pos, m.size, m.yaw, body),
            Species::Strider => self.strider_dismount(m, yaw, body).unwrap_or(top),
            Species::HappyGhast => top,
            s if s.is_animal() => self.animal_dismount(m, body).unwrap_or(top),
            _ => top,
        }
    }

    /// `Animal`: клетки вокруг, начиная с правого бока.
    fn animal_dismount(&self, m: &Mount, (width, poses): (f64, &[f64])) -> Option<[f64; 3]> {
        let forward = (f64::from(m.yaw) / 90.0 + 0.5).floor() as i32;
        let base = m.pos.map(|v| v.floor() as i32);
        let cells = offsets(forward).map(|[dx, dz]| [base[0] + dx, base[1], base[2] + dz]);
        poses.iter().find_map(|&height| {
            let mut spots = cells.iter();
            spots.find_map(|&cell| self.stand_in(cell, width, height, false))
        })
    }

    /// `Strider`: по взгляду седока и до 45° в стороны, но не в лаву.
    fn strider_dismount(
        &self,
        m: &Mount,
        yaw: f32,
        (width, poses): (f64, &[f64]),
    ) -> Option<[f64; 3]> {
        let (top, bottom) = (m.pos[1] + m.size.1, m.pos[1] - 0.5);
        let mut cells: Vec<[i32; 3]> = Vec::new();
        for turn in [0.0, -22.5, 22.5, -45.0, 45.0] {
            let v = escape_vector(m.size.0, width, yaw + turn);
            let mut cell = [m.pos[0] + v[0], top, m.pos[2] + v[1]].map(|v| v.floor() as i32);
            let mut y = top;
            while y > bottom {
                if !cells.contains(&cell) {
                    cells.push(cell);
                }
                cell[1] -= 1;
                y -= 1.0;
            }
        }
        cells
            .into_iter()
            .filter(|&cell| self.fluid_kind(cell) != Some(crate::fluids::Kind::Lava))
            .find_map(|cell| {
                let mut heights = poses.iter();
                heights.find_map(|&height| self.stand_in(cell, width, height, false))
            })
    }

    /// Середина пола клетки, если там можно встать. `climb` — лестницы и
    /// открытые люки опорой не считаются (`nonClimbableShape`).
    pub(super) fn stand_in(
        &self,
        cell: [i32; 3],
        width: f64,
        height: f64,
        climb: bool,
    ) -> Option<[f64; 3]> {
        let floor = self.floor_of(cell, climb);
        let [x, y, z] = cell.map(f64::from);
        let spot = [x + 0.5, y + floor, z + 0.5];
        (floor_valid(floor) && self.can_stand(spot, width, height)).then_some(spot)
    }

    pub(super) fn on_ladder(&self, feet: [f64; 3]) -> bool {
        self.block(feet.map(|v| v.floor() as i32))
            .is_some_and(|state| self.climbable(state))
    }

    fn climbable(&self, state: u32) -> bool {
        let name = self.state_name(state);
        let ladder = self.survival.block_tags.get("minecraft:climbable");
        ladder.is_some_and(|set| set.contains(name))
            || name.ends_with("_trapdoor")
                && self.survival.placement.prop(state, "open") == Some("true")
    }

    fn floor_at(&self, cell: [i32; 3]) -> f64 {
        self.floor_of(cell, false)
    }

    fn floor_of(&self, cell: [i32; 3], climb: bool) -> f64 {
        let top = |c: [i32; 3]| {
            if climb && self.block(c).is_some_and(|state| self.climbable(state)) {
                return None;
            }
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
                    let at = mobs::player_seat_pos(&e.mob, 1);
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
        boat.or_else(cart)
            .or_else(cushion)
            .or_else(mount)
            .or_else(|| self.loose_vehicle(uuid))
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

    /// `Entity.dismountVehicle`, когда транспорта уже нет: игрок остаётся, где
    /// сидел, но не ниже транспорта.
    pub(super) fn fall_off(&self, rider: Uuid, floor: f64) {
        let Some((pos, yaw, pitch)) = self.player_at(rider) else {
            return;
        };
        use chunkwake_protocol::play::relative as r;
        let shift = crate::live::Shift {
            pos: [pos[0], pos[1].max(floor), pos[2]],
            yaw,
            pitch,
            relatives: r::KEEP_DELTA | r::X_ROT | r::Y_ROT,
            from: Some((pos, yaw, pitch)),
            look: None,
        };
        self.push_control(rider, Control::Shift(shift));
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
        let loose = self.leave_loose(uuid).is_some();
        boat || cart || cushion || horse || loose
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_start_from_the_right_side() {
        // Смотрит на юг: правый бок — запад.
        assert_eq!(offsets(0)[..4], [[-1, 0], [1, 0], [-1, -1], [1, -1]]);
        assert_eq!(offsets(1)[..2], [[0, -1], [0, 1]]);
        assert_eq!(offsets(4), offsets(0));
        assert_eq!(offsets(2)[6..], [[0, 1], [0, -1]]);
    }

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
