//! Лодки и плоты (`AbstractBoat`, `VehicleEntity`, `BoatItem`).
//!
//! Пустая лодка живёт на сервере: `AbstractBoat.tick`/`floatBoat` —
//! гравитация, плавучесть, трение о воду/землю, статусы
//! `IN_WATER`/`UNDER_WATER`/`UNDER_FLOWING_WATER`/`IN_AIR`/`ON_LAND`,
//! движение `move(MoverType.SELF, ...)` со столкновениями и рассылка
//! сдвига. Лодкой с водителем правит его клиент (`move_vehicle`), как у
//! ванили: сервер принимает позицию, рассылает её остальным и тянет за
//! ней игрока (подгрузку чанков).

use super::*;

/// `EntityType.BOAT`: ширина и высота коробки.
pub(super) const WIDTH: f64 = 1.375;
pub(super) const HEIGHT: f64 = 0.5625;
/// `Player.getDefaultDimensions(Pose.STANDING)`: 0.6 × 1.8.
const PLAYER_WIDTH: f64 = 0.6;
const PLAYER_HEIGHT: f64 = 1.8;
/// `VehicleEntity.hurtServer`: урон за удар множится на 10, больше 40 — сломана.
const DAMAGE_SCALE: f32 = 10.0;
const BREAK_AT: f32 = 40.0;
/// `setHurtTime(10)`.
const HURT_TIME: i32 = 10;

pub(crate) struct Boat {
    /// Имя типа сущности, оно же предмет: `minecraft:oak_boat`, `minecraft:bamboo_chest_raft`.
    pub kind: String,
    /// 27 слотов сундука (только `*_chest_boat*`/`*_chest_raft`).
    pub slots: Vec<Slot>,
    pub uuid: Uuid,
    /// `Entity.isNoGravity`.
    pub no_gravity: bool,
    pub pos: [f64; 3],
    pub yaw: f32,
    /// Накопленный урон (`DATA_ID_DAMAGE`) на тик `hit_at`; дальше −1 за тик.
    damage: f32,
    hit_at: i64,
    hurt_dir: i32,
    paddles: (bool, bool),
    /// `paddlePositions`: ход вёсел в радианах, звук — раз в оборот.
    strokes: [f32; 2],
    /// Скорость (`getDeltaMovement`).
    pub(super) vel: [f64; 3],
    /// `onGround` после последнего `move`.
    on_ground: bool,
    /// Статус плавучести (`getStatus`) и прошлого тика.
    status: Status,
    old_status: Status,
    /// Верх воды под лодкой и трение земли (`checkInWater`, `getGroundFriction`).
    water_level: f64,
    land_friction: f32,
    /// Вертикальный сдвиг прошлого тика (`checkFallDamage`).
    last_yd: f64,
    /// Тики под водой (`outOfControlTicks`): на 60 пассажиры сходят.
    out_of_control: f32,
    /// Последняя разосланная позиция и поворот (`ServerEntity.sendChanges`).
    sent: ([f64; 3], f32),
    /// Пассажиры: UUID и ID сущности игрока. Первый — водитель.
    riders: Vec<(Uuid, i32)>,
    /// Поводок (`Leashable`).
    pub leash: Option<crate::leash::Leash>,
    pub(super) custom_name: Option<Tag>,
}

/// Снимок игрока для толчков лодкой: `ServerPlayer.push` отправляет
/// себе `set_entity_motion`, а сервер знает только позицию из пакетов.
#[derive(Clone)]
struct BoatPlayer {
    id: i32,
    name: String,
    pos: [f64; 3],
    yaw: f32,
    spectator: bool,
}

/// `AbstractBoat.Status`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Status {
    InWater,
    UnderWater,
    UnderFlowingWater,
    InAir,
    OnLand,
}

#[own_unit]
impl Status {
    /// `AbstractBoat.getPaddleSound`.
    fn paddle_sound(self) -> Option<&'static str> {
        match self {
            Status::InWater | Status::UnderWater | Status::UnderFlowingWater => {
                Some("minecraft:entity.boat.paddle_water")
            }
            Status::OnLand => Some("minecraft:entity.boat.paddle_land"),
            Status::InAir => None,
        }
    }
}

#[chunkwake_units::own_unit]
impl Boat {
    /// Хвост `AbstractBoat.tick`: ход вёсел; выдаёт смещения бортов, где
    /// весло этим тиком ударило.
    fn row(&mut self) -> impl Iterator<Item = [f64; 2]> + use<> {
        use std::f32::consts::{FRAC_PI_4, FRAC_PI_8, TAU};
        let yaw = f64::from(self.yaw).to_radians();
        let view = [-yaw.sin(), yaw.cos()];
        let mut hits = [None; 2];
        for (side, rowing) in [self.paddles.0, self.paddles.1].into_iter().enumerate() {
            let at = &mut self.strokes[side];
            if !rowing {
                *at = 0.0;
                continue;
            }
            if *at % TAU <= FRAC_PI_4 && (*at + FRAC_PI_8) % TAU >= FRAC_PI_4 {
                let sign = if side == 1 { 1.0 } else { -1.0 };
                hits[side] = Some([-view[1] * sign, view[0] * sign]);
            }
            *at += FRAC_PI_8;
        }
        hits.into_iter().flatten()
    }

    /// ID пассажиров по местам.
    pub(super) fn rider_ids(&self) -> Vec<i32> {
        self.riders.iter().map(|r| r.1).collect()
    }

    fn new(kind: String, pos: [f64; 3], yaw: f32) -> Self {
        let size = if kind.contains("_chest_") { 27 } else { 0 };
        Self {
            kind,
            slots: vec![None; size],
            uuid: Uuid::from_u128(rand::random()),
            no_gravity: false,
            pos,
            yaw,
            damage: 0.0,
            hit_at: 0,
            hurt_dir: 1,
            paddles: (false, false),
            strokes: [0.0; 2],
            vel: [0.0; 3],
            on_ground: false,
            status: Status::InAir,
            old_status: Status::InAir,
            water_level: f64::NEG_INFINITY,
            land_friction: 0.6,
            last_yd: 0.0,
            out_of_control: 0.0,
            sent: (pos, yaw),
            riders: Vec::new(),
            leash: None,
            custom_name: None,
        }
    }

    /// `getMaxPassengers`: в лодке с сундуком место одно.
    fn seats(&self) -> usize {
        if self.kind.contains("_chest_") { 1 } else { 2 }
    }

    /// Сажает пассажира, если есть место.
    pub(super) fn seat_rider(&mut self, uuid: Uuid, id: i32) -> bool {
        let free = self.riders.len() < self.seats() && self.riders.iter().all(|r| r.0 != uuid);
        if free {
            self.riders.push((uuid, id));
        }
        free
    }

    pub(super) fn rider_uuids(&self) -> Vec<Uuid> {
        self.riders.iter().map(|r| r.0).collect()
    }

    /// Урон сейчас: ваниль снимает по единице каждый тик (`AbstractBoat.tick`).
    pub(super) fn damage_at(&self, now: i64) -> f32 {
        (self.damage - (now - self.hit_at).max(0) as f32).max(0.0)
    }
}

/// `VehicleEntity.destroy`: выпавший предмет носит имя лодки или вагонетки.
pub(super) fn named_stack(item: i32, name: Option<&Tag>) -> Stack {
    let mut stack = Stack::new(item, 1);
    if let Some(name) = name {
        stack.extra =
            chunkwake_protocol::components::intern(chunkwake_protocol::components::Extra {
                custom_name: Some(crate::stack_nbt::tag_to_json(name).to_string()),
                ..Default::default()
            });
    }
    stack
}

/// Предмет лодки или плота (`BoatItem`): имя типа сущности совпадает с предметом.
pub(super) fn is_boat_item(name: &str) -> bool {
    name.ends_with("_boat") || name.ends_with("_raft")
}

/// Точка пассажира в лодке (`getPassengerAttachmentPoint`).
fn seat_at(b: &Boat, index: usize, sideways: bool, low: f64) -> [f64; 3] {
    let mut offset = if b.kind.contains("_chest_") {
        0.15
    } else {
        0.0
    };
    if b.riders.len() > 1 {
        offset = if index == 0 { 0.2 } else { -0.6 };
        if sideways {
            offset += 0.2;
        }
    }
    let angle = -(b.yaw as f64).to_radians();
    let (sin, cos) = angle.sin_cos();
    [
        b.pos[0] + offset * sin,
        b.pos[1] + HEIGHT / 3.0 - low,
        b.pos[2] + offset * cos,
    ]
}

/// `Avatar.DEFAULT_VEHICLE_ATTACHMENT`: насколько игрок ниже сиденья.
const PLAYER_SEAT_LOW: f64 = 0.6;

/// `Entity.getCollisionHorizontalEscapeVector`: шаг в сторону взгляда за
/// край коробки транспорта.
pub(super) fn escape_vector(vehicle_width: f64, passenger_width: f64, yaw: f32) -> [f64; 2] {
    // Размеры сущностей и синусы у ванили во `float`.
    let width = f64::from(vehicle_width as f32) + f64::from(passenger_width as f32);
    let reach = (width + f64::from(1.0e-5_f32)) / 2.0;
    let turn = f64::from(yaw * (std::f32::consts::PI / 180.0));
    let x = -chunkwake_worldgen::carver::sin(turn);
    let z = chunkwake_worldgen::carver::cos(turn);
    let scale = f64::from(x.abs().max(z.abs()));
    [x, z].map(|v| f64::from(v) * reach / scale)
}

/// `AbstractChestBoat.interact`: с сундуком ПКМ открывает контейнер.
pub(super) enum BoatUse {
    Ride,
    /// Размер контейнера и заголовок окна.
    Open(usize, serde_json::Value),
}

#[own_unit]
impl PlayPlan {
    pub(super) fn boat_type(&self, kind: &str) -> Option<i32> {
        self.survival.entity_types.get(kind).copied()
    }

    /// `AbstractChestBoat.interact`: лодка с сундуком открывает окно.
    pub(super) fn boat_use(&self, id: i32) -> BoatUse {
        let boats = self.sim().boats.lock().unwrap();
        let Some(b) = boats.get(&id).filter(|b| !b.slots.is_empty()) else {
            return BoatUse::Ride;
        };
        let kind = b.kind.clone();
        let name = kind.strip_prefix("minecraft:").unwrap_or(&kind);
        let title = b
            .custom_name
            .as_ref()
            .map(crate::stack_nbt::tag_to_json)
            .unwrap_or_else(
                || serde_json::json!({ "translate": format!("entity.minecraft.{name}") }),
            );
        let size = b.slots.len();
        drop(boats);
        BoatUse::Open(size, self.hover_title(self.native_uuid(id), &kind, title))
    }

    /// `AbstractBoat.canAddPassenger`: мест больше нет.
    pub(super) fn boat_full(&self, id: i32) -> bool {
        self.sim()
            .boats
            .lock()
            .unwrap()
            .get(&id)
            .is_some_and(|b| b.riders.len() >= b.seats())
    }

    /// Слоты сундука лодки (только у `*_chest_*`).
    pub(super) fn boat_slots(&self, id: i32) -> Option<Vec<Slot>> {
        self.sim()
            .boats
            .lock()
            .unwrap()
            .get(&id)
            .filter(|b| !b.slots.is_empty())
            .map(|b| b.slots.clone())
    }

    pub(super) fn set_boat_slots(&self, id: i32, slots: &[Slot]) {
        let (changed, pos) = {
            let mut boats = self.sim().boats.lock().unwrap();
            match boats.get_mut(&id) {
                Some(b) if b.slots.len() == slots.len() => {
                    b.slots = slots.to_vec();
                    (true, b.pos)
                }
                _ => (false, [0.0; 3]),
            }
        };
        if changed {
            self.mark_entity_changed(pos);
            self.mark_work();
        }
    }

    /// `HopperBlockEntity.getContainerAt`: сундук лодки в клетке `p`.
    pub(super) fn boat_cont_at(&self, p: [i32; 3]) -> Option<Cont> {
        let lo = p.map(f64::from);
        let hi = lo.map(|v| v + 1.0);
        let boats = self.sim().boats.lock().unwrap();
        let (&id, b) = boats.iter().find(|(_, b)| {
            if b.slots.is_empty() {
                return false;
            }
            let h = WIDTH / 2.0;
            let a = [b.pos[0] - h, b.pos[1], b.pos[2] - h];
            let z = [b.pos[0] + h, b.pos[1] + HEIGHT, b.pos[2] + h];
            (0..3).all(|i| a[i] < hi[i] && z[i] > lo[i])
        })?;
        Some(Cont {
            parts: vec![boat_pos(id)],
            slots: b.slots.clone(),
            furnace: false,
            name: b.kind.clone(),
        })
    }

    fn boat_packets(&self, id: i32, b: &Boat, now: i64) -> Vec<Vec<u8>> {
        let Some(ty) = self.boat_type(&b.kind) else {
            return Vec::new();
        };
        let mut out = vec![
            play::add_entity_moving(
                self.ids.add_entity,
                id,
                b.uuid,
                ty,
                b.pos,
                [0.0; 3],
                b.yaw,
                0.0,
                0,
            ),
            inv::boat_data(
                self.ids.set_entity_data,
                id,
                0,
                b.hurt_dir,
                b.damage_at(now),
                b.paddles,
            ),
        ];
        if !b.riders.is_empty() {
            let ids: Vec<i32> = b.riders.iter().map(|r| r.1).collect();
            out.push(play::set_passengers(self.ids.set_passengers, id, &ids));
        }
        out
    }

    fn boat_tracked(&self, id: i32, b: &Boat) -> Tracked {
        let ty = self.boat_type(&b.kind).unwrap_or_default();
        // `getEffectiveRange`: не меньше дальности пассажиров — игрок 32 чанка.
        let range = if b.riders.is_empty() {
            self.tracking_range(ty)
        } else {
            self.tracking_range(ty).max(PLAYER_TRACKING_RANGE)
        };
        Tracked {
            id,
            pos: b.pos,
            range,
        }
    }

    pub(super) fn track_boats(&self, out: &mut Vec<Tracked>) {
        for (&id, b) in self.sim().boats.lock().unwrap().iter() {
            out.push(self.boat_tracked(id, b));
        }
    }

    /// Пакеты спавна лодки для нового зрителя (пассажиры — `set_passengers`).
    pub(super) fn boat_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let now = self.game_time.load(Ordering::Relaxed);
        let boats = self.sim().boats.lock().unwrap();
        Some(self.boat_packets(id, boats.get(&id)?, now))
    }

    pub(super) fn is_boat(&self, id: i32) -> bool {
        self.sim().boats.lock().unwrap().contains_key(&id)
    }

    /// `ServerEntity.sendPairingData` для пассажира: клиент, впервые
    /// увидевший моба, получает и список пассажиров его лодки.
    pub(super) fn mob_vehicle_passengers(&self, id: i32) -> Option<Vec<u8>> {
        let villager = {
            let villagers = self.sim().villagers.lock().unwrap();
            villagers.get(&id).and_then(|v| v.body.vehicle)
        };
        // Порядок замков как в `tick_boats`: лодки, затем мобы.
        let boats = self.sim().boats.lock().unwrap();
        let mob = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.vehicle);
        let vehicle = match mob {
            Some(vehicle) => vehicle?,
            None => villager?,
        };
        let b = boats.get(&vehicle)?;
        let ids: Vec<i32> = b.riders.iter().map(|r| r.1).collect();
        Some(play::set_passengers(self.ids.set_passengers, vehicle, &ids))
    }

    /// `/summon minecraft:oak_boat`: лодка без предмета в руке.
    pub(super) fn summon_boat(
        &self,
        kind: &str,
        pos: [f64; 3],
        nbt: Option<&Compound>,
    ) -> Option<i32> {
        // В реестре есть все сущности: лодкой считаем только `*_boat`/`*_raft`.
        if !(kind.ends_with("_boat") || kind.ends_with("_raft")) {
            return None;
        }
        self.boat_type(kind)?;
        // `SummonCommand`: позиция из команды, затем NBT (её `Pos` сильнее).
        let boat = match nbt {
            Some(c) => {
                let pos = match c.get("Pos").and_then(Tag::as_list) {
                    Some(list) => {
                        let v: Vec<f64> = list
                            .iter()
                            .filter_map(|t| match t {
                                Tag::Double(v) => Some(*v),
                                Tag::Float(v) => Some(*v as f64),
                                _ => None,
                            })
                            .collect();
                        if v.len() == 3 && v.iter().all(|x| x.is_finite()) {
                            [v[0], v[1], v[2]]
                        } else {
                            pos
                        }
                    }
                    None => pos,
                };
                self.boat_from_nbt(kind, pos, c)
            }
            None => Boat::new(kind.to_owned(), pos, 0.0),
        };
        let at = boat.pos;
        let id = self.add_boat(boat);
        if !self.vehicle_created(id) {
            return None;
        }
        if let Some(c) = nbt {
            self.load_riders(id, at, c);
        }
        self.mark_entity_changed(pos);
        Some(id)
    }

    fn add_boat(&self, b: Boat) -> i32 {
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        let now = self.game_time.load(Ordering::Relaxed);
        let packets = self.boat_packets(id, &b, now);
        let tracked = self.boat_tracked(id, &b);
        let (uuid, named) = (b.uuid, b.custom_name.is_some());
        self.sim().boats.lock().unwrap().insert(id, b);
        self.hub.spawn_tracked(tracked, packets);
        self.note_spawned(id, uuid, named);
        id
    }

    /// `BoatItem.use`: лодка в точке взгляда с поворотом игрока. Мимо или без
    /// места (`noCollision`) — `false`.
    pub(super) fn place_boat(&self, uuid: Uuid, st: Stack) -> bool {
        let item = self.item_name(st.item);
        if self.boat_type(item).is_none() {
            return false;
        }
        let Some((feet, yaw, pitch)) = self.player_at(uuid) else {
            return false;
        };
        let reach = self.block_interaction_range(uuid);
        let dir = crate::arrows::aim(yaw as f64, pitch as f64, 0.0);
        let Some((at, block, face)) = self.sight(eye_of(feet), dir.map(|v| v * reach)) else {
            return false;
        };
        if !self.boat_fits(at) {
            return false;
        }
        if self.entity_place_cancelled(uuid, item, block, face) {
            return false;
        }
        // `EntityType.createDefaultStackConfig`: имя и `entity_data` предмета.
        let mut boat = self.boat_from_nbt(item, at, &self.item_entity_nbt(st, item));
        boat.yaw = yaw;
        let id = self.add_boat(boat);
        if !self.vehicle_created(id) {
            return Default::default();
        }
        self.mark_entity_changed(at);
        true
    }

    /// `Item.getPlayerPOVHitResult` с `Fluid.ANY`: контуры блоков и уровень
    /// жидкостей на пути `d`. Точка, блок и грань.
    fn sight(&self, eye: [f64; 3], d: [f64; 3]) -> Option<([f64; 3], [i32; 3], i32)> {
        let traits = |s: u32| self.survival.physics.as_deref()?.traits.get(s as usize);
        let solid = crate::ray::clip(eye, d, |cell| {
            let state = self.block(cell);
            match state.and_then(traits) {
                Some(row) => super::props::outline(row),
                None => self.shape_at(state, cell).to_vec(),
            }
        });
        let fluid = |cell: [i32; 3]| {
            let state = self.block(cell)?;
            crate::fluids::state_fluid(&self.survival.placement, state)
        };
        let wet = crate::ray::clip(eye, d, |cell| {
            let Some(own) = fluid(cell) else {
                return Vec::new();
            };
            let over = fluid([cell[0], cell[1] + 1, cell[2]]);
            // `FlowingFluid.getHeight`: под своей жидкостью — полный блок.
            let height = match over.is_some_and(|f| f.kind == own.kind) {
                true => 1.0,
                false => f64::from(own.amount) / 9.0,
            };
            vec![[0.0, 0.0, 0.0, 1.0, height, 1.0]]
        });
        let hit = match (solid, wet) {
            (Some(a), Some(b)) => Some(if b.t < a.t { b } else { a }),
            (a, b) => a.or(b),
        }?;
        let face = [4, 0, 2][hit.axis] + i32::from(d[hit.axis] < 0.0);
        let at = std::array::from_fn(|i| eye[i] + d[i] * hit.t);
        Some((at, hit.cell, face))
    }

    /// `Level.noCollision(boat, box)`: ни блоков, ни сущностей в рамке лодки.
    pub fn boat_fits(&self, at: [f64; 3]) -> bool {
        let half = WIDTH / 2.0;
        let lo = [at[0] - half, at[1], at[2] - half];
        let hi = [at[0] + half, at[1] + HEIGHT, at[2] + half];
        if !crate::ray::is_box_free(lo, hi, |cell| self.shape_at(self.block(cell), cell)) {
            return false;
        }
        let near = |b: &Boat| {
            (0..3).all(|i| {
                let (low, size) = if i == 1 { (0.0, HEIGHT) } else { (half, WIDTH) };
                b.pos[i] - low < hi[i] && b.pos[i] - low + size > lo[i]
            })
        };
        !(self.sim().boats.lock().unwrap().values().any(near)
            || self.minecart_in_box(lo, hi)
            || self.box_occupied(lo, hi))
    }

    /// `BoatDispenseItemBehavior.execute`: лодка на `0.5625 + ширина/2` перед
    /// раздатчиком, по высоте `центр + шагY·1.125`; вода спереди — ещё +1,
    /// воздух с водой под ним — +0, иначе обычный выброс (`None`). Поворот —
    /// сторона раздатчика (`Direction.toYRot`).
    pub(super) fn dispense_boat(
        &self,
        st: Stack,
        dispenser: [i32; 3],
        facing: usize,
    ) -> Option<bool> {
        let item = self.item_name(st.item);
        self.boat_type(item)?;
        let d = crate::placement::step(facing);
        let front = [
            dispenser[0] + d[0],
            dispenser[1] + d[1],
            dispenser[2] + d[2],
        ];
        let water = |p: [i32; 3]| {
            self.block(p)
                .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
                .filter(|f| f.kind == crate::fluids::Kind::Water)
        };
        let below = [front[0], front[1] - 1, front[2]];
        let lift = if water(front).is_some() {
            1.0
        } else if self
            .block(front)
            .is_some_and(|s| self.state_name(s).ends_with(":air"))
            && water(below).is_some()
        {
            0.0
        } else {
            return None;
        };
        // Ширина `EntityType` лодок и плотов — 1.375.
        let reach = 0.5625 + 1.375 / 2.0;
        let at = [
            dispenser[0] as f64 + 0.5 + reach * d[0] as f64,
            dispenser[1] as f64 + 0.5 + (d[1] as f32 * 1.125) as f64 + lift,
            dispenser[2] as f64 + 0.5 + reach * d[2] as f64,
        ];
        let yaw = match facing {
            2 => 180.0,
            4 => 90.0,
            5 => 270.0,
            _ => 0.0,
        };
        let mut boat = self.boat_from_nbt(item, at, &self.item_entity_nbt(st, item));
        boat.yaw = yaw;
        // Отмена плагином: лодки нет, предмет остаётся.
        let id = self.add_boat(boat);
        if !self.vehicle_created(id) {
            return Some(false);
        }
        self.mark_entity_changed(at);
        Some(true)
    }

    /// Твёрдый блок для коробки лодки: не воздух, не жидкость, не трава и не цветы.
    pub(super) fn blocks_boat(&self, state: u32) -> bool {
        let name = self.state_name(state);
        if name.ends_with(":air")
            || crate::fluids::state_fluid(&self.survival.placement, state).is_some()
        {
            return false;
        }
        match self.survival.physics.as_deref() {
            Some(p) => !p.boxes_of(state).is_empty(),
            None => true,
        }
    }

    /// `AbstractBoat.interact` → `startRiding`: есть место и игрок ещё не сидит.
    /// Лодка, где сидит игрок: вид, id, позиция.
    pub(super) fn boat_of_rider(&self, uuid: Uuid) -> Option<(String, i32, [f64; 3])> {
        self.sim()
            .boats
            .lock()
            .unwrap()
            .iter()
            .find(|(_, b)| b.riders.iter().any(|r| r.0 == uuid))
            .map(|(&id, b)| (b.kind.clone(), id, b.pos))
    }

    /// Первый пассажир лодки (`AbstractBoat.getControllingPassenger`).
    pub(crate) fn boat_driver(&self, entity_id: i32) -> Option<Uuid> {
        self.sim()
            .boats
            .lock()
            .unwrap()
            .get(&entity_id)
            .and_then(|b| b.riders.first().map(|r| r.0))
    }

    /// UUID, под которым `/ride` записал лодку в связи.
    pub(crate) fn boat_native_uuid(&self, entity_id: i32) -> Option<Uuid> {
        self.sim()
            .boats
            .lock()
            .unwrap()
            .get(&entity_id)
            .map(|b| b.uuid)
    }

    /// id лодки по её сохранённому UUID.
    pub(crate) fn boat_id_by_native(&self, uuid: Uuid) -> Option<i32> {
        self.sim()
            .boats
            .lock()
            .unwrap()
            .iter()
            .find(|(_, b)| b.uuid == uuid)
            .map(|(&id, _)| id)
    }

    /// Держатель поводка лодки, если это сущность, а не узел на заборе.
    pub(crate) fn boat_leasher(&self, entity_id: i32) -> Option<Uuid> {
        let holder = self
            .sim()
            .boats
            .lock()
            .unwrap()
            .get(&entity_id)
            .and_then(|b| b.leash)
            .map(|l| l.holder)?;
        match holder {
            crate::leash::LeashHolder::Entity(uuid) => Some(uuid),
            crate::leash::LeashHolder::Knot(_) => None,
        }
    }

    /// `force` — `/ride`: мест может и не быть.
    pub(super) fn mount_boat(&self, uuid: Uuid, entity_id: i32, boat: i32, force: bool) -> bool {
        if !self.mount_allowed(uuid, boat) {
            return false;
        }
        let desc = self
            .sim()
            .boats
            .lock()
            .unwrap()
            .get(&boat)
            .map(|b| (b.kind.clone(), b.pos));
        if let Some((kind, pos)) = desc
            && self.vehicle_cancelled(Event::VehicleEnter, uuid, &kind, boat, pos)
        {
            return false;
        }
        let (riders, boat_uuid, pos) = {
            let mut boats = self.sim().boats.lock().unwrap();
            let Some(b) = boats.get_mut(&boat) else {
                return false;
            };
            if !force && b.riders.len() >= b.seats() || b.riders.iter().any(|r| r.0 == uuid) {
                return false;
            }
            b.riders.push((uuid, entity_id));
            (
                b.riders.iter().map(|r| r.1).collect::<Vec<_>>(),
                b.uuid,
                b.pos,
            )
        };
        self.link_rider(uuid, boat_uuid);
        self.send_passengers(boat, &riders);
        self.emit_vibration(pos, "minecraft:entity_mount");
        true
    }

    /// Снять игрока с лодки (`stopRiding`). Возвращает место высадки
    /// (`getDismountLocationForPassenger`), если он в ней был.
    pub(super) fn leave_boat(&self, uuid: Uuid, yaw: f32) -> Option<[f64; 3]> {
        let (boat, pos, riders) = {
            let mut boats = self.sim().boats.lock().unwrap();
            let (&id, b) = boats
                .iter_mut()
                .find(|(_, b)| b.riders.iter().any(|r| r.0 == uuid))?;
            b.riders.retain(|r| r.0 != uuid);
            if b.riders.is_empty() {
                b.paddles = (false, false);
            }
            (id, b.pos, b.riders.iter().map(|r| r.1).collect::<Vec<_>>())
        };
        self.unlink_rider(uuid);
        self.send_passengers(boat, &riders);
        self.emit_vibration(pos, "minecraft:entity_dismount");
        Some(self.dismount_spot(pos, yaw, dismount::PLAYER))
    }

    /// `ServerGamePacketListenerImpl.handleMoveVehicle`: водитель двигает свою лодку.
    /// Возвращает позицию лодки, если `uuid` — её водитель.
    pub(super) fn drive_boat(&self, uuid: Uuid, pos: [f64; 3], yaw: f32) -> Option<[f64; 3]> {
        if !pos.iter().all(|v| v.is_finite()) {
            return None;
        }
        let now = self.game_time.load(Ordering::Relaxed);
        let border = self.border_at(now);
        let (id, pos, corrected, moved) = {
            let mut boats = self.sim().boats.lock().unwrap();
            let (&id, b) = boats
                .iter_mut()
                .find(|(_, b)| b.riders.first().is_some_and(|r| r.0 == uuid))?;
            let clipped = border.clip_movement(now, b.pos, pos, WIDTH);
            let corrected = clipped != pos;
            let old = b.pos;
            let pos = clipped;
            let dx = pos[0] - old[0];
            let dy = pos[1] - old[1];
            let dz = pos[2] - old[2];
            let moved = (dx * dx + dy * dy + dz * dz).sqrt();
            b.pos = pos;
            b.yaw = yaw;
            (id, pos, corrected, moved)
        };
        let cm = (moved * 100.0).round() as i32;
        if cm > 0 {
            self.award_stat(uuid, "minecraft:custom", "minecraft:boat_one_cm", cm);
        }
        if corrected {
            self.send_to(
                uuid,
                play::move_vehicle(self.ids.move_vehicle, pos, yaw, 0.0),
            );
        }
        self.hub.send_about_except(
            Some(uuid),
            id,
            play::entity_position_sync(self.ids.entity_position_sync, id, pos, yaw, 0.0, false),
        );
        Some(pos)
    }

    /// `handlePaddleBoat`: вёсла водителя видят остальные.
    pub(super) fn paddle_boat(&self, uuid: Uuid, left: bool, right: bool) {
        let now = self.game_time.load(Ordering::Relaxed);
        let (id, packet) = {
            let mut boats = self.sim().boats.lock().unwrap();
            let Some((&id, b)) = boats
                .iter_mut()
                .find(|(_, b)| b.riders.first().is_some_and(|r| r.0 == uuid))
            else {
                return;
            };
            if b.paddles == (left, right) {
                return;
            }
            b.paddles = (left, right);
            (
                id,
                inv::boat_data(
                    self.ids.set_entity_data,
                    id,
                    0,
                    b.hurt_dir,
                    b.damage_at(now),
                    b.paddles,
                ),
            )
        };
        self.hub.send_about(id, packet);
    }

    /// Удар по лодке (`VehicleEntity.hurtServer`). `None` — это не лодка.
    /// В творческом лодка исчезает с первого удара без дропа, иначе ломается
    /// при уроне больше 40 и падает предметом (`entity_drops`).
    pub(super) fn attack_boat(
        &self,
        uuid: Uuid,
        target: i32,
        held: Slot,
        creative: bool,
        hit: super::mobs::MeleeHit,
    ) -> Option<()> {
        // `Entity.isInvulnerable`: ломает только творческий игрок.
        if !creative && self.is_immune(target) {
            return None;
        }
        let pos = self.player_at(uuid)?.0;
        let reach2 = (self.entity_interaction_range(uuid) + 3.0).powi(2);
        let now = self.game_time.load(Ordering::Relaxed);
        let bonus = self.weapon_bonus(held, "minecraft:oak_boat");
        let amount = Self::melee_damage(hit.base, bonus, hit.scale, hit.crit);
        let near = self
            .sim()
            .boats
            .lock()
            .unwrap()
            .get(&target)
            .filter(|b| (0..3).map(|i| (b.pos[i] - pos[i]).powi(2)).sum::<f64>() <= reach2)
            .map(|b| b.damage_at(now));
        let Some(amount) = self.vehicle_hit(uuid, target, amount, creative, Some(near?)) else {
            return Some(());
        };
        self.hurt_boat(target, amount, creative);
        Some(())
    }

    /// Накопленный урон лодки или вагонетки (`VehicleEntity.getDamage`).
    pub(super) fn vehicle_damage(&self, id: i32) -> Option<f32> {
        let now = self.game_time.load(Ordering::Relaxed);
        if let Some(b) = self.sim().boats.lock().unwrap().get(&id) {
            return Some(b.damage_at(now));
        }
        let carts = self.sim().minecarts.lock().unwrap();
        carts.get(&id).map(|e| e.damage_at(now))
    }

    /// `VehicleEntity.hurtServer`: урон ×10 копится; больше 40 — лодка
    /// ломается и падает предметом, творческий убирает её без добычи.
    pub(super) fn hurt_boat(&self, target: i32, amount: f32, creative: bool) {
        let now = self.game_time.load(Ordering::Relaxed);
        let mut boats = self.sim().boats.lock().unwrap();
        let Some(b) = boats.get_mut(&target) else {
            return;
        };
        b.hurt_dir = -b.hurt_dir;
        b.damage = b.damage_at(now) + amount * DAMAGE_SCALE;
        b.hit_at = now;
        let broken = !creative && b.damage > BREAK_AT;
        if !broken && !creative {
            let packet = inv::boat_data(
                self.ids.set_entity_data,
                target,
                HURT_TIME,
                b.hurt_dir,
                b.damage,
                b.paddles,
            );
            drop(boats);
            self.hub.send_about(target, packet);
            return;
        }
        let Some(b) = boats.remove(&target) else {
            return;
        };
        drop(boats);
        self.remove_boat(target, &b);
        self.mark_entity_changed(b.pos);
        if broken
            && self.rule_flag("entity_drops")
            && let Some(item) = self.item_id(&b.kind)
        {
            let vel = items::pop_velocity(rand::random(), rand::random());
            let stack = named_stack(item, b.custom_name.as_ref());
            self.drop_item(b.pos, vel, stack, items::BLOCK_DELAY);
        }
        for stack in b.slots.iter().flatten() {
            let vel = items::pop_velocity(rand::random(), rand::random());
            self.drop_item(b.pos, vel, *stack, items::BLOCK_DELAY);
        }
    }

    /// Убрать пассажира из лодки (например, `/kill` моба) и вернуть
    /// актуальный список ID для `set_passengers`.
    pub(super) fn drop_boat_rider(&self, boat: i32, entity_id: i32) -> Option<Vec<i32>> {
        let mut boats = self.sim().boats.lock().unwrap();
        let b = boats.get_mut(&boat)?;
        b.riders.retain(|r| r.1 != entity_id);
        Some(b.riders.iter().map(|r| r.1).collect())
    }

    /// Лодка исчезла: пассажиры сходят, клиенты её забывают.
    pub(super) fn remove_boat(&self, id: i32, b: &Boat) {
        let mut spots = Vec::new();
        {
            let mut villagers = self.sim().villagers.lock().unwrap();
            let mut mobs = self.sim().mobs.lock().unwrap();
            let mut living = passengers::Living {
                mobs: &mut mobs,
                villagers: &mut villagers,
            };
            for r in &b.riders {
                if let Some(e) = living.get_mut(r.1) {
                    e.set_vehicle(None);
                    let yaw = e.yaw();
                    let old = e.pos();
                    let spot = self.dismount_spot(b.pos, yaw, (e.size().0, &[e.size().1]));
                    e.ride_to(spot, yaw);
                    spots.push(old);
                    spots.push(spot);
                    self.hub.send_about(
                        r.1,
                        play::entity_position_sync(
                            self.ids.entity_position_sync,
                            r.1,
                            spot,
                            yaw,
                            0.0,
                            true,
                        ),
                    );
                }
                self.unlink_rider(r.0);
                self.exit_notice(r.0, &b.kind, id, b.pos);
            }
        }
        for pos in spots {
            self.mark_entity_changed(pos);
        }
        self.hub.remove_tracked(&[id]);
    }

    /// Поля `Entity`/`AbstractBoat` из NBT (`loadAdditional`): `Motion`,
    /// `Rotation`, `UUID`, `CustomName`, `leash` и `Items` сундучной лодки.
    fn boat_from_nbt(&self, kind: &str, pos: [f64; 3], c: &Compound) -> Boat {
        let doubles = |k: &str| match c.get(k) {
            Some(Tag::List(l)) => l
                .iter()
                .filter_map(|t| match t {
                    Tag::Double(v) => Some(*v),
                    Tag::Float(v) => Some(*v as f64),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        let yaw = doubles("Rotation").first().copied().unwrap_or(0.0) as f32;
        let mut b = Boat::new(kind.to_owned(), pos, yaw);
        let motion = doubles("Motion");
        if motion.len() == 3 && motion.iter().all(|v| v.is_finite()) {
            b.vel = [motion[0], motion[1], motion[2]];
        }
        if let Some(Tag::IntArray(u)) = c.get("UUID")
            && u.len() == 4
        {
            b.uuid = Uuid::from_u128(u.iter().fold(0u128, |acc, &w| acc << 32 | w as u32 as u128));
        }
        b.custom_name = c.get("CustomName").cloned();
        if let Some(Tag::Compound(l)) = c.get("leash")
            && let Some(leash) = crate::leash::from_nbt(l)
        {
            b.leash = Some(leash);
        }
        if !b.slots.is_empty()
            && let Some(Tag::List(list)) = c.get("Items")
        {
            for t in list {
                let Some(item) = t.as_compound() else {
                    continue;
                };
                let slot = item.get("Slot").and_then(Tag::as_i64).unwrap_or(-1);
                if let Some(dst) = b.slots.get_mut(slot.max(0) as usize).filter(|_| slot >= 0) {
                    *dst = crate::stack_nbt::from_nbt(item, |n| self.item_id(n));
                }
            }
        }
        b
    }

    /// Лодки чанка `entities/*.mca` (`id` — тип лодки), остальное — мобам.
    pub(super) fn load_boat(&self, c: &Compound) -> bool {
        let Some(Tag::String(kind)) = c.get("id") else {
            return false;
        };
        if !self.survival.entity_types.contains_key(kind) || !is_boat_item(kind) {
            return false;
        }
        let pos = match c.get("Pos").and_then(Tag::as_list) {
            Some(list) => list
                .iter()
                .filter_map(|t| match t {
                    Tag::Double(v) => Some(*v),
                    Tag::Float(v) => Some(*v as f64),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            None => Vec::new(),
        };
        if pos.len() != 3 || !pos.iter().all(|v| v.is_finite()) {
            return false;
        }
        let pos = [pos[0], pos[1], pos[2]];
        let id = self.add_boat(self.boat_from_nbt(kind, pos, c));
        self.load_riders(id, pos, c);
        true
    }

    /// Лодки для записи `entities/*.mca`, по чанкам.
    pub(super) fn boats_nbt(&self) -> Vec<((i32, i32), Compound)> {
        self.sim()
            .boats
            .lock()
            .unwrap()
            .values()
            .map(|b| {
                let c = self.boat_nbt(b);
                let chunk = (
                    (b.pos[0].floor() as i32) >> 4,
                    (b.pos[2].floor() as i32) >> 4,
                );
                (chunk, c)
            })
            .collect()
    }

    /// `PlayerList.remove`: игрок — единственный пассажир лодки, и она уходит
    /// вместе с ним (`RootVehicle` в его данных, `UNLOADED_WITH_PLAYER`).
    pub(super) fn stash_root_boat(&self, uuid: Uuid) -> Option<Compound> {
        let (id, b) = {
            let mut boats = self.sim().boats.lock().unwrap();
            let id = boats
                .iter()
                .find(|(_, b)| b.riders.len() == 1 && b.riders[0].0 == uuid)
                .map(|(&id, _)| id)?;
            (id, boats.remove(&id)?)
        };
        self.unlink_rider(uuid);
        self.hub.remove_tracked(&[id]);
        self.mark_entity_changed(b.pos);
        let mut root = Compound::new();
        root.insert("Attach".into(), uuid_tag(b.uuid));
        root.insert("Entity".into(), Tag::Compound(self.boat_nbt(&b)));
        Some(root)
    }

    /// `PlayerList.placeNewPlayer`: лодка из `RootVehicle` снова в мире, игрок
    /// в ней (`startRiding(.., force)`, без `VehicleEnterEvent`).
    pub(super) fn restore_root_boat(&self, uuid: Uuid, entity_id: i32, root: &Compound) -> bool {
        let Some(c) = root.get("Entity").and_then(Tag::as_compound) else {
            return false;
        };
        let Some(Tag::String(kind)) = c.get("id") else {
            return false;
        };
        if !self.survival.entity_types.contains_key(kind) || !is_boat_item(kind) {
            return false;
        }
        let pos: Vec<f64> = match c.get("Pos").and_then(Tag::as_list) {
            Some(list) => list
                .iter()
                .filter_map(|t| match t {
                    Tag::Double(v) => Some(*v),
                    _ => None,
                })
                .collect(),
            None => Vec::new(),
        };
        if pos.len() != 3 || !pos.iter().all(|v| v.is_finite()) {
            return false;
        }
        let mut b = self.boat_from_nbt(kind, [pos[0], pos[1], pos[2]], c);
        b.riders.push((uuid, entity_id));
        let boat_uuid = b.uuid;
        let id = self.add_boat(b);
        self.link_rider(uuid, boat_uuid);
        self.send_passengers(id, &[entity_id]);
        true
    }

    /// Поля лодки для `entities/*.mca` и `RootVehicle`.
    fn boat_nbt(&self, b: &Boat) -> Compound {
        let mut c = Compound::new();
        c.insert("id".into(), Tag::String(b.kind.clone()));
        c.insert(
            "Pos".into(),
            Tag::List(b.pos.iter().map(|v| Tag::Double(*v)).collect()),
        );
        c.insert(
            "Motion".into(),
            Tag::List(b.vel.iter().map(|v| Tag::Double(*v)).collect()),
        );
        c.insert(
            "Rotation".into(),
            Tag::List(vec![Tag::Float(b.yaw), Tag::Float(0.0)]),
        );
        c.insert("UUID".into(), uuid_tag(b.uuid));
        c.insert("OnGround".into(), Tag::Byte(i8::from(b.on_ground)));
        if let Some(n) = &b.custom_name {
            c.insert("CustomName".into(), n.clone());
        }
        if let Some(leash) = &b.leash {
            c.insert("leash".into(), crate::leash::to_nbt(leash));
        }
        if let Some(riders) = passengers::rider_links(b.riders.iter().map(|r| r.0)) {
            c.insert("Passengers".into(), riders);
        }
        if !b.slots.is_empty() {
            c.insert("Items".into(), Tag::List(self.items_nbt(&b.slots)));
        }
        c
    }

    /// Тик лодок в симулируемых чанках (`AbstractBoat.tick`): статус воды,
    /// `floatBoat`, движение `move(MoverType.SELF, ...)` со столкновениями и
    /// рассылка сдвига. Лодку с водителем двигает клиент; мобы-пассажиры
    /// едут с лодкой (`positionRider`), в конце тика лодка подбирает мобов и
    /// толкает задевающие сущности (`push`).
    pub(super) fn tick_boats(&self) {
        if self.sim().boats.lock().unwrap().is_empty() {
            return;
        }
        let simulated = self.simulated_set();
        let awake = |p: [f64; 3]| {
            simulated.is_empty()
                || simulated.contains(&((p[0].floor() as i32) >> 4, (p[2].floor() as i32) >> 4))
        };
        let dim = tick_dim();
        let rules = self.team_board();
        let players: FastMap<Uuid, BoatPlayer> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| dim.is_none_or(|d| p.dimension == d))
            .map(|p| {
                (
                    p.entry.uuid,
                    BoatPlayer {
                        id: p.entity_id,
                        name: p.entry.name.clone(),
                        pos: p.pos,
                        yaw: p.yaw,
                        spectator: p.entry.game_mode == 3,
                    },
                )
            })
            .collect();
        let now = self.game_time.load(Ordering::Relaxed);
        let mut packets = Vec::new();
        let mut gone = Vec::new();
        let mut marks = Vec::new();
        let mut player_ejects = Vec::new();
        let mut player_seats = Vec::new();
        let mut splashes = Vec::new();
        // `ServerPlayer.push` шлёт себе `set_entity_motion`.
        let mut player_pushes: Vec<(Uuid, Vec<u8>)> = Vec::new();
        // Мир — последним: под чтением мира сущностей не ждут, иначе запись
        // чанка между двумя потоками останавливает оба.
        let mut villagers = self.sim().villagers.lock().unwrap();
        let mut boats = self.sim().boats.lock().unwrap();
        let mut mobs = self.sim().mobs.lock().unwrap();
        self.with_world(|w| {
            let mut living = passengers::Living {
                mobs: &mut mobs,
                villagers: &mut villagers,
            };
            let ids: Vec<i32> = boats.keys().copied().collect();
            for id in ids {
                let Some(b) = boats.get_mut(&id) else {
                    continue;
                };
                if !awake(b.pos) {
                    continue;
                }
                // В лодке с водителем физику считает его клиент
                // (`handleMoveVehicle`), сервер только принимает позицию.
                let player_controlled =
                    b.riders.first().is_some_and(|r| players.contains_key(&r.0));
                b.old_status = b.status;
                b.status = self.boat_status(b, w);
                b.out_of_control =
                    if matches!(b.status, Status::UnderWater | Status::UnderFlowingWater) {
                        b.out_of_control + 1.0
                    } else {
                        0.0
                    };
                // `AbstractBoat.tick`: три секунды под водой — пассажиры
                // сходят (`ejectPassengers`), в том числе игрок.
                if b.out_of_control >= 60.0 && !b.riders.is_empty() {
                    let riders: Vec<(Uuid, i32)> = std::mem::take(&mut b.riders);
                    for (uuid, rider) in riders {
                        let yaw = players.get(&uuid).map_or(b.yaw, |p| p.yaw);
                        let size = living.get_mut(rider).map(|e| e.size());
                        let spot = match size {
                            Some((width, height)) => {
                                self.dismount_spot(b.pos, yaw, (width, &[height]))
                            }
                            None => self.dismount_spot(b.pos, yaw, dismount::PLAYER),
                        };
                        if players.contains_key(&uuid) {
                            player_ejects.push((uuid, spot));
                        } else if let Some(e) = living.get_mut(rider) {
                            e.set_vehicle(None);
                            e.ride_to(spot, yaw);
                            marks.push(spot);
                            packets.push((
                                rider,
                                play::entity_position_sync(
                                    self.ids.entity_position_sync,
                                    rider,
                                    spot,
                                    yaw,
                                    0.0,
                                    true,
                                ),
                            ));
                        }
                        self.unlink_rider(uuid);
                        self.exit_notice(uuid, &b.kind, id, b.pos);
                    }
                    packets.push((id, play::set_passengers(self.ids.set_passengers, id, &[])));
                }
                if !player_controlled {
                    // `Entity.baseTick` → `updateFluidInteraction`: течение
                    // добавляется к скорости до `floatBoat`.
                    self.fluid_push(w, b.pos, (WIDTH, HEIGHT), &mut b.vel);
                    self.float_boat(b, w);
                    let moved = self.move_boat(b, w, now);
                    // `checkFallDamage`: `lastYd` — фактический сдвиг по Y.
                    b.last_yd = moved[1];
                    // `checkBelowWorld`: под миром лодка исчезает.
                    if b.pos[1] < self.min_y() as f64 - 64.0 {
                        gone.push(id);
                        continue;
                    }
                    // `ServerEntity.sendChanges`: сдвиг от квадрата длины
                    // 7.6293945e-6, иначе затухающая лодка слала бы крошечные шаги.
                    let d: f64 = (0..3).map(|i| (b.pos[i] - b.sent.0[i]).powi(2)).sum();
                    if d >= 7.629_394_5e-6 || (b.yaw - b.sent.1).abs() > 0.5 {
                        b.sent = (b.pos, b.yaw);
                        packets.push((
                            id,
                            play::entity_position_sync(
                                self.ids.entity_position_sync,
                                id,
                                b.pos,
                                b.yaw,
                                0.0,
                                b.on_ground,
                            ),
                        ));
                    }
                }
                if let Some(sound) = b.status.paddle_sound() {
                    let at = b.pos;
                    splashes.extend(
                        b.row()
                            .map(|[dx, dz]| (sound, [at[0] + dx, at[1], at[2] + dz])),
                    );
                } else {
                    b.row().for_each(drop);
                }
                self.boat_riders(b, &players, &mut living, &mut packets, &mut marks);
                // `AbstractBoat.tick` в конце: посадка мобов и толчки.
                if let Some(b) = boats.get_mut(&id) {
                    self.boat_contacts(
                        b,
                        id,
                        &rules,
                        &players,
                        &mut living,
                        &mut packets,
                        &mut marks,
                        &mut player_pushes,
                    );
                }
            }
            // Лодки толкают друг друга (`AbstractBoat.push` → `Entity.push`).
            let boxes: Vec<(i32, [f64; 3], [f64; 3])> = boats
                .iter()
                .filter(|(_, b)| awake(b.pos))
                .map(|(&id, b)| {
                    let (lo, hi) = b.bounds();
                    (
                        id,
                        [lo[0] - 0.2, lo[1] + 0.01, lo[2] - 0.2],
                        [hi[0] + 0.2, hi[1] - 0.01, hi[2] + 0.2],
                    )
                })
                .collect();
            for i in 0..boxes.len() {
                for j in i + 1..boxes.len() {
                    let (ia, la, ha) = boxes[i];
                    let (ib, lb, hb) = boxes[j];
                    if (0..3).any(|k| la[k] >= hb[k] || lb[k] >= ha[k]) {
                        continue;
                    }
                    if let [Some(a), Some(b)] = boats.get_disjoint_mut([&ia, &ib])
                        && rules.can_push(Some(&a.kind), Some(&b.kind))
                    {
                        push_boats(a, b);
                    }
                }
            }
            for b in boats.values() {
                for (i, r) in b.riders.iter().enumerate() {
                    if players.contains_key(&r.0) {
                        player_seats.push((r.0, seat_at(b, i, false, PLAYER_SEAT_LOW)));
                    }
                }
            }
            for &id in &gone {
                if let Some(b) = boats.remove(&id) {
                    for r in &b.riders {
                        if let Some(e) = living.get_mut(r.1) {
                            e.set_vehicle(None);
                            let yaw = e.yaw();
                            let spot = self.dismount_spot(b.pos, yaw, (e.size().0, &[e.size().1]));
                            e.ride_to(spot, yaw);
                            marks.push(spot);
                            packets.push((
                                r.1,
                                play::entity_position_sync(
                                    self.ids.entity_position_sync,
                                    r.1,
                                    spot,
                                    yaw,
                                    0.0,
                                    true,
                                ),
                            ));
                        }
                        self.unlink_rider(r.0);
                        self.exit_notice(r.0, &b.kind, id, b.pos);
                    }
                }
            }
        });
        drop(mobs);
        drop(boats);
        drop(villagers);
        for (uuid, packet) in player_pushes {
            self.send_to(uuid, packet);
        }
        if !packets.is_empty() {
            self.hub.send_many_about(packets);
        }
        self.hub.remove_tracked(&gone);
        for pos in marks {
            self.mark_entity_changed(pos);
        }
        // Игрока-пассажира высаживаем после снятия замков: без пакета положения
        // клиент остался бы на месте сиденья.
        self.seat_players(player_seats);
        for (sound, at) in splashes {
            let pitch = 0.8 + 0.4 * rand::random::<f32>();
            self.play_sound(None, sound, crate::sounds::NEUTRAL, at, 1.0, pitch);
        }
        for (uuid, spot) in player_ejects {
            let (yaw, pitch) = self.player_at(uuid).map_or((0.0, 0.0), |p| (p.1, p.2));
            let _ = self.push_control(uuid, Control::Teleport(spot, yaw, pitch));
        }
    }

    /// `AbstractBoat.positionRider`: мобы-пассажиры едут с лодкой. Игрокам
    /// места ставит [`Self::seat_players`].
    fn boat_riders(
        &self,
        b: &mut Boat,
        players: &FastMap<Uuid, BoatPlayer>,
        living: &mut passengers::Living<'_>,
        packets: &mut Vec<(i32, Vec<u8>)>,
        marks: &mut Vec<[f64; 3]>,
    ) {
        let mut i = 0;
        while i < b.riders.len() {
            let (uuid, rider) = b.riders[i];
            if players.contains_key(&uuid) {
                i += 1;
                continue;
            }
            let Some(e) = living.get_mut(rider) else {
                b.riders.remove(i);
                self.unlink_rider(uuid);
                continue;
            };
            let at = seat_at(b, i, e.sideways(), e.low());
            let yaw = self.passenger_yaw(b, i, e.sideways());
            let old = e.pos();
            if e.ride_to(at, yaw) {
                packets.push((
                    rider,
                    play::entity_position_sync(
                        self.ids.entity_position_sync,
                        rider,
                        at,
                        yaw,
                        0.0,
                        true,
                    ),
                ));
                if (old[0].floor() as i32) >> 4 != (at[0].floor() as i32) >> 4
                    || (old[2].floor() as i32) >> 4 != (at[2].floor() as i32) >> 4
                {
                    marks.push(old);
                    marks.push(at);
                }
            }
            i += 1;
        }
    }

    /// `calculatePassengerBodyYRot`: животные в полной лодке сидят боком.
    fn passenger_yaw(&self, b: &Boat, index: usize, animal: bool) -> f32 {
        if animal && b.riders.len() == b.seats() {
            let id = b.riders[index].1;
            b.yaw + if id % 2 == 0 { 90.0 } else { 270.0 }
        } else {
            b.yaw
        }
    }

    /// `AbstractBoat.tick` в конце: задевающих мобов сажает
    /// (`startRiding`), остальных толкает (`push`).
    #[allow(clippy::too_many_arguments)]
    fn boat_contacts(
        &self,
        b: &mut Boat,
        id: i32,
        rules: &crate::play::commands::team::Board,
        players: &FastMap<Uuid, BoatPlayer>,
        living: &mut passengers::Living<'_>,
        packets: &mut Vec<(i32, Vec<u8>)>,
        marks: &mut Vec<[f64; 3]>,
        pushes: &mut Vec<(Uuid, Vec<u8>)>,
    ) {
        let (lo, hi) = b.bounds();
        let slo = [lo[0] - 0.2, lo[1] + 0.01, lo[2] - 0.2];
        let shi = [hi[0] + 0.2, hi[1] - 0.01, hi[2] + 0.2];
        let player_controlled = b.riders.first().is_some_and(|r| players.contains_key(&r.0));
        let can_board = !player_controlled
            && !matches!(b.status, Status::UnderWater | Status::UnderFlowingWater)
            && b.out_of_control < 60.0
            && b.riders.len() < b.seats();
        for (rider, e) in living.iter_mut() {
            if e.vehicle().is_some() || !e.alive() {
                continue;
            }
            let ((w, h), at) = (e.size(), e.pos());
            let mlo = [at[0] - w / 2.0, at[1], at[2] - w / 2.0];
            let mhi = [at[0] + w / 2.0, at[1] + h, at[2] + w / 2.0];
            if (0..3).any(|k| slo[k] >= mhi[k] || mlo[k] >= shi[k]) {
                continue;
            }
            if can_board && b.riders.len() < b.seats() && w < WIDTH && e.boards() {
                e.set_vehicle(Some(id));
                b.riders.push((e.uuid(), rider));
                self.link_rider(e.uuid(), b.uuid);
                let index = b.riders.len() - 1;
                let at = seat_at(b, index, e.sideways(), e.low());
                let yaw = self.passenger_yaw(b, index, e.sideways());
                e.ride_to(at, yaw);
                packets.push((
                    rider,
                    play::entity_position_sync(
                        self.ids.entity_position_sync,
                        rider,
                        at,
                        yaw,
                        0.0,
                        true,
                    ),
                ));
                let ids: Vec<i32> = b.riders.iter().map(|r| r.1).collect();
                packets.push((id, play::set_passengers(self.ids.set_passengers, id, &ids)));
                marks.push(at);
                continue;
            }
            if rules.can_push(Some(&b.kind), Some(e.kind())) {
                self.push_mob(b, e);
            }
        }
        // `Entity.push` для игроков: `ServerPlayer.push` шлёт импульс
        // самому игроку, наблюдателей и пассажиров этой лодки не толкаем.
        for (&uuid, p) in players {
            if p.spectator || b.riders.iter().any(|r| r.0 == uuid) {
                continue;
            }
            if !rules.can_push(Some(&b.kind), Some(&p.name)) {
                continue;
            }
            let mlo = [
                p.pos[0] - PLAYER_WIDTH / 2.0,
                p.pos[1],
                p.pos[2] - PLAYER_WIDTH / 2.0,
            ];
            let mhi = [
                p.pos[0] + PLAYER_WIDTH / 2.0,
                p.pos[1] + PLAYER_HEIGHT,
                p.pos[2] + PLAYER_WIDTH / 2.0,
            ];
            if (0..3).any(|k| slo[k] >= mhi[k] || mlo[k] >= shi[k]) {
                continue;
            }
            self.push_player(b, uuid, p, pushes);
        }
    }

    /// `Entity.push(Entity)` для игрока: взаимный импульс 0.05, игроку —
    /// `set_entity_motion` (`ServerPlayer.push`).
    fn push_player(
        &self,
        b: &mut Boat,
        uuid: Uuid,
        p: &BoatPlayer,
        pushes: &mut Vec<(Uuid, Vec<u8>)>,
    ) {
        let Some([ix, iz]) = push_impulse(b.pos, p.pos) else {
            return;
        };
        if b.riders.is_empty() {
            b.vel[0] -= ix;
            b.vel[2] -= iz;
        }
        pushes.push((
            uuid,
            play::set_entity_motion(self.ids.set_entity_motion, p.id, [ix, 0.0, iz]),
        ));
    }

    /// `Entity.push(Entity)` для моба: взаимный импульс 0.05.
    fn push_mob(&self, b: &mut Boat, m: &mut dyn passengers::Passenger) {
        let Some([ix, iz]) = push_impulse(b.pos, m.pos()) else {
            return;
        };
        if b.riders.is_empty() {
            b.vel[0] -= ix;
            b.vel[2] -= iz;
        }
        m.shove([ix, iz]);
    }

    /// `AbstractBoat.getStatus`: сверху вниз вода, трение земли, воздух.
    fn boat_status(&self, b: &mut Boat, w: &WorldView<'_>) -> Status {
        if let Some(status) = self.boat_underwater(b, w) {
            let (_, hi) = b.bounds();
            b.water_level = hi[1];
            return status;
        }
        if self.boat_check_in_water(b, w) {
            return Status::InWater;
        }
        let friction = self.boat_ground_friction(b, w);
        if friction > 0.0 {
            b.land_friction = friction;
            Status::OnLand
        } else {
            Status::InAir
        }
    }

    /// Высота воды в клетке (`FluidState.getHeight`): источник 8/9, течение
    /// `(8 − уровень)/9`, падающая — 8/9.
    fn water_height(&self, w: &WorldView<'_>, p: [i32; 3]) -> f32 {
        let Some(state) = w.block(p) else {
            return 0.0;
        };
        match crate::fluids::state_fluid(&self.survival.placement, state) {
            Some(f) if f.kind == crate::fluids::Kind::Water => f.amount as f32 / 9.0,
            _ => 0.0,
        }
    }

    /// `AbstractBoat.getWaterLevelAbove`: верх воды над коробкой (или
    /// `maxY + 1`, если воды нет).
    fn boat_water_level_above(&self, b: &Boat, w: &WorldView<'_>) -> f32 {
        let (lo, hi) = b.bounds();
        let min_x = lo[0].floor() as i32;
        let max_x = hi[0].ceil() as i32;
        let min_y = hi[1].floor() as i32;
        let max_y = (hi[1] - b.last_yd).ceil() as i32;
        let min_z = lo[2].floor() as i32;
        let max_z = hi[2].ceil() as i32;
        for y in min_y..max_y {
            let mut block_height = 0.0f32;
            'x: for x in min_x..max_x {
                for z in min_z..max_z {
                    block_height = block_height.max(self.water_height(w, [x, y, z]));
                    if block_height >= 1.0 {
                        break 'x;
                    }
                }
            }
            if block_height < 1.0 {
                return y as f32 + block_height;
            }
        }
        (max_y + 1) as f32
    }

    /// `AbstractBoat.getGroundFriction`: среднее трение блоков под дном,
    /// задевающих коробку.
    fn boat_ground_friction(&self, b: &Boat, w: &WorldView<'_>) -> f32 {
        let (lo, hi) = b.bounds();
        let box_lo = [lo[0], lo[1] - 0.001, lo[2]];
        let box_hi = [hi[0], lo[1], hi[2]];
        let x0 = box_lo[0].floor() as i32 - 1;
        let x1 = box_hi[0].ceil() as i32 + 1;
        let y0 = box_lo[1].floor() as i32 - 1;
        let y1 = box_hi[1].ceil() as i32 + 1;
        let z0 = box_lo[2].floor() as i32 - 1;
        let z1 = box_hi[2].ceil() as i32 + 1;
        let mut friction = 0.0f32;
        let mut count = 0i32;
        for x in x0..x1 {
            for z in z0..z1 {
                let edges = i32::from(x == x0 || x == x1 - 1) + i32::from(z == z0 || z == z1 - 1);
                if edges == 2 {
                    continue;
                }
                for y in y0..y1 {
                    if edges > 0 && (y == y0 || y == y1 - 1) {
                        continue;
                    }
                    let Some(state) = w.block([x, y, z]) else {
                        continue;
                    };
                    let name = self.state_name(state);
                    // `LilyPadBlock`: лист не даёт трения.
                    if name.ends_with(":lily_pad") {
                        continue;
                    }
                    let touches = self.collision_boxes(state).iter().any(|s| {
                        let a = [
                            s[0] + x as f64,
                            s[1] + y as f64,
                            s[2] + z as f64,
                            s[3] + x as f64,
                            s[4] + y as f64,
                            s[5] + z as f64,
                        ];
                        a[3] > box_lo[0]
                            && a[0] < box_hi[0]
                            && a[4] > box_lo[1]
                            && a[1] < box_hi[1]
                            && a[5] > box_lo[2]
                            && a[2] < box_hi[2]
                    });
                    if touches {
                        friction += block_friction(name);
                        count += 1;
                    }
                }
            }
        }
        if count == 0 {
            0.0
        } else {
            friction / count as f32
        }
    }

    /// `AbstractBoat.checkInWater`: коробка задевает воду — запомнить
    /// уровень и вернуть `true`.
    fn boat_check_in_water(&self, b: &mut Boat, w: &WorldView<'_>) -> bool {
        let (lo, hi) = b.bounds();
        let min_x = lo[0].floor() as i32;
        let max_x = hi[0].ceil() as i32;
        let min_y = lo[1].floor() as i32;
        let max_y = (lo[1] + 0.001).ceil() as i32;
        let min_z = lo[2].floor() as i32;
        let max_z = hi[2].ceil() as i32;
        let mut in_water = false;
        b.water_level = f64::NEG_INFINITY;
        for x in min_x..max_x {
            for y in min_y..max_y {
                for z in min_z..max_z {
                    let h = self.water_height(w, [x, y, z]);
                    if h <= 0.0 {
                        continue;
                    }
                    let height = y as f64 + h as f64;
                    b.water_level = b.water_level.max(height);
                    in_water |= lo[1] < height;
                }
            }
        }
        in_water
    }

    /// `AbstractBoat.isUnderwater`: коробка целиком под водой.
    fn boat_underwater(&self, b: &Boat, w: &WorldView<'_>) -> Option<Status> {
        let (lo, hi) = b.bounds();
        let max_y = hi[1] + 0.001;
        let x0 = lo[0].floor() as i32;
        let x1 = hi[0].ceil() as i32;
        let y0 = hi[1].floor() as i32;
        let y1 = max_y.ceil() as i32;
        let z0 = lo[2].floor() as i32;
        let z1 = hi[2].ceil() as i32;
        let mut under_water = false;
        for x in x0..x1 {
            for y in y0..y1 {
                for z in z0..z1 {
                    let Some(state) = w.block([x, y, z]) else {
                        continue;
                    };
                    let Some(f) = crate::fluids::state_fluid(&self.survival.placement, state)
                    else {
                        continue;
                    };
                    if f.kind != crate::fluids::Kind::Water {
                        continue;
                    }
                    let height = y as f64 + f.amount as f64 / 9.0;
                    if max_y >= height {
                        continue;
                    }
                    if f.source {
                        under_water = true;
                    } else {
                        return Some(Status::UnderFlowingWater);
                    }
                }
            }
        }
        under_water.then_some(Status::UnderWater)
    }

    /// `AbstractBoat.floatBoat`: гравитация, плавучесть, трение.
    fn float_boat(&self, b: &mut Boat, w: &WorldView<'_>) {
        let mut vspeed = if b.no_gravity { 0.0 } else { -GRAVITY };
        let mut buoyancy = 0.0f32;
        let friction;
        if b.old_status == Status::InAir && b.status != Status::InAir && b.status != Status::OnLand
        {
            // Вход в воду: лодку ставит на поверхность, вертикаль гасится.
            b.water_level = b.pos[1] + HEIGHT;
            let target = self.boat_water_level_above(b, w) as f64 - HEIGHT + 0.101;
            let (lo, hi) = b.bounds();
            let dy = target - b.pos[1];
            let (l, h) = ([lo[0], lo[1] + dy, lo[2]], [hi[0], hi[1] + dy, hi[2]]);
            if self.boat_boxes(l, h, w).is_empty() {
                b.pos[1] = target;
                b.vel[1] = 0.0;
                b.last_yd = 0.0;
            }
            b.status = Status::InWater;
            return;
        }
        match b.status {
            Status::InWater => {
                buoyancy = ((b.water_level - b.pos[1]) / HEIGHT) as f32;
                friction = 0.9;
            }
            Status::UnderFlowingWater => {
                vspeed = -7.0e-4;
                friction = 0.9;
            }
            Status::UnderWater => {
                buoyancy = 0.01;
                friction = 0.45;
            }
            Status::InAir => friction = 0.9,
            // `getControllingPassenger() instanceof Player` — у пустой лодки
            // водителя нет, поэтому трение не делится пополам.
            Status::OnLand => friction = b.land_friction,
        }
        b.vel[0] *= friction as f64;
        b.vel[1] += vspeed;
        b.vel[2] *= friction as f64;
        if buoyancy > 0.0 {
            b.vel[1] = (b.vel[1] + buoyancy as f64 * (GRAVITY / 0.65)) * 0.75;
        }
    }

    /// `Entity.move(MoverType.SELF, delta)` для коробки лодки: подъём по
    /// осям Y, затем большей из X/Z, и мировой бордер.
    fn move_boat(&self, b: &mut Boat, w: &WorldView<'_>, now: i64) -> [f64; 3] {
        let mv = b.vel;
        let (lo, hi) = b.bounds();
        let l = [
            lo[0] + mv[0].min(0.0),
            lo[1] + mv[1].min(0.0),
            lo[2] + mv[2].min(0.0),
        ];
        let h = [
            hi[0] + mv[0].max(0.0),
            hi[1] + mv[1].max(0.0),
            hi[2] + mv[2].max(0.0),
        ];
        let got = collide_all(lo, hi, mv, &self.boat_boxes(l, h, w));
        let old = b.pos;
        b.pos = [old[0] + got[0], old[1] + got[1], old[2] + got[2]];
        let clipped = self.border_at(now).clip_movement(now, old, b.pos, WIDTH);
        for axis in [0, 2] {
            if clipped[axis] != b.pos[axis] {
                b.pos[axis] = clipped[axis];
            }
        }
        // `verticalCollisionBelow` == упёрлись при движении вниз.
        b.on_ground = got[1] != mv[1] && mv[1] < 0.0;
        for axis in 0..3 {
            if (got[axis] - mv[axis]).abs() > 1.0e-7 {
                b.vel[axis] = 0.0;
            }
        }
        got
    }

    /// Коробки блоков, задевающих область `lo..hi`.
    /// `Entity.move` коробки `width`×`height` с нижней точкой `pos`:
    /// сколько она пройдёт на самом деле.
    pub(super) fn sweep_box(
        &self,
        pos: [f64; 3],
        width: f64,
        height: f64,
        mv: [f64; 3],
        w: &WorldView<'_>,
    ) -> [f64; 3] {
        let r = width / 2.0;
        let lo = [pos[0] - r, pos[1], pos[2] - r];
        let hi = [pos[0] + r, pos[1] + height, pos[2] + r];
        let l = std::array::from_fn(|i| lo[i] + mv[i].min(0.0));
        let h = std::array::from_fn(|i| hi[i] + mv[i].max(0.0));
        collide_all(lo, hi, mv, &self.boat_boxes(l, h, w))
    }

    fn boat_boxes(&self, lo: [f64; 3], hi: [f64; 3], w: &WorldView<'_>) -> Vec<[f64; 6]> {
        let r = |v: f64| (v - COLLIDE_EPS).floor() as i32;
        let mut out = Vec::new();
        for x in r(lo[0])..=r(hi[0] + 2.0 * COLLIDE_EPS) {
            for y in r(lo[1]) - 1..=r(hi[1] + 2.0 * COLLIDE_EPS) {
                for z in r(lo[2])..=r(hi[2] + 2.0 * COLLIDE_EPS) {
                    let Some(state) = w.block([x, y, z]) else {
                        continue;
                    };
                    for s in self.collision_boxes(state) {
                        let a = [
                            s[0] + x as f64,
                            s[1] + y as f64,
                            s[2] + z as f64,
                            s[3] + x as f64,
                            s[4] + y as f64,
                            s[5] + z as f64,
                        ];
                        if a[3] > lo[0]
                            && a[0] < hi[0]
                            && a[4] > lo[1]
                            && a[1] < hi[1]
                            && a[5] > lo[2]
                            && a[2] < hi[2]
                        {
                            out.push(a);
                        }
                    }
                }
            }
        }
        out
    }
}

/// `getDefaultGravity` лодки.
const GRAVITY: f64 = 0.04;
/// Допуск `Shapes.collide`.
const COLLIDE_EPS: f64 = 1e-7;

#[chunkwake_units::own_unit]
impl Boat {
    fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        let half = WIDTH / 2.0;
        (
            [self.pos[0] - half, self.pos[1], self.pos[2] - half],
            [self.pos[0] + half, self.pos[1] + HEIGHT, self.pos[2] + half],
        )
    }
}

/// `EntityTypeTags.CANNOT_BE_PUSHED_ONTO_BOATS`.
pub(super) fn boardable(m: &crate::mobs::Mob) -> bool {
    !matches!(
        m.species.short(),
        "elder_guardian"
            | "cod"
            | "pufferfish"
            | "salmon"
            | "tropical_fish"
            | "dolphin"
            | "squid"
            | "glow_squid"
            | "tadpole"
            | "creaking"
            | "nautilus"
            | "zombie_nautilus"
            | "sulfur_cube"
    )
}

/// `Entity.push(Entity)`: горизонтальный импульс `0.05` в сторону `to`.
/// `f = sqrt(max(|dx|, |dz|))`, `g = min(1, 1/f)`, итог `d/f * g * 0.05`;
/// почти совпадающие координаты (`f < 0.01`) не толкаются.
pub(super) fn push_impulse(from: [f64; 3], to: [f64; 3]) -> Option<[f64; 2]> {
    let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
    let dd = dx.abs().max(dz.abs());
    if dd < 0.01 {
        return None;
    }
    let d = dd.sqrt();
    let power = (1.0 / d).min(1.0) * 0.05;
    Some([dx / d * power, dz / d * power])
}

/// `AbstractBoat.push` → `Entity.push` между двумя лодками.
fn push_boats(a: &mut Boat, b: &mut Boat) {
    // Чужую лодку толкаем, только если её низ ниже нашего верха.
    let (_, ahi) = a.bounds();
    if b.pos[1] >= ahi[1] {
        return;
    }
    let (dx, dz) = (b.pos[0] - a.pos[0], b.pos[2] - a.pos[2]);
    let dd = dx.abs().max(dz.abs());
    if dd < 0.01 {
        return;
    }
    let d = dd.sqrt();
    let power = (1.0 / d).min(1.0) * 0.05;
    let (ix, iz) = (dx / d * power, dz / d * power);
    if a.riders.is_empty() {
        a.vel[0] -= ix;
        a.vel[2] -= iz;
    }
    if b.riders.is_empty() {
        b.vel[0] += ix;
        b.vel[2] += iz;
    }
}

/// `Block.getFriction`: лёд и слизь скользят, остальное — 0.6.
pub(super) fn block_friction(name: &str) -> f32 {
    if name.ends_with(":blue_ice") {
        0.989
    } else if name.ends_with(":ice")
        || name.ends_with(":packed_ice")
        || name.ends_with(":frosted_ice")
        || name.ends_with(":brittle_ice")
    {
        0.98
    } else if name.ends_with(":slime_block") {
        0.8
    } else {
        0.6
    }
}

/// `Shapes.collide`: сколько коробка `lo..hi` пройдёт по оси `axis` на `d`.
fn collide(lo: [f64; 3], hi: [f64; 3], axis: usize, mut d: f64, boxes: &[[f64; 6]]) -> f64 {
    if d == 0.0 {
        return 0.0;
    }
    let (o1, o2) = ((axis + 1) % 3, (axis + 2) % 3);
    for b in boxes {
        let overlaps = |o: usize| b[o + 3] - COLLIDE_EPS > lo[o] && b[o] + COLLIDE_EPS < hi[o];
        if !overlaps(o1) || !overlaps(o2) {
            continue;
        }
        if d > 0.0 && b[axis] >= hi[axis] - COLLIDE_EPS {
            d = d.min(b[axis] - hi[axis]);
        } else if d < 0.0 && b[axis + 3] <= lo[axis] + COLLIDE_EPS {
            d = d.max(b[axis + 3] - lo[axis]);
        }
    }
    d
}

/// `Entity.collideWithShapes`: оси по `Direction.axisStepOrder` — Y, затем
/// большая из X и Z.
fn collide_all(lo: [f64; 3], hi: [f64; 3], mv: [f64; 3], boxes: &[[f64; 6]]) -> [f64; 3] {
    let order = if mv[0].abs() < mv[2].abs() {
        [1, 2, 0]
    } else {
        [1, 0, 2]
    };
    let mut done = [0.0; 3];
    for axis in order {
        let l = [lo[0] + done[0], lo[1] + done[1], lo[2] + done[2]];
        let h = [hi[0] + done[0], hi[1] + done[1], hi[2] + done[2]];
        done[axis] = collide(l, h, axis, mv[axis], boxes);
    }
    done
}

/// UUID как `int[4]` (`UUIDUtil.uuidToIntArray`).
pub(super) fn uuid_tag(u: Uuid) -> Tag {
    let u = u.as_u128();
    Tag::IntArray(
        (0..4)
            .rev()
            .map(|i| (u >> (32 * i)) as u32 as i32)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Конец `AbstractBoat.tick`: весло бьёт раз в оборот (16 тиков), левое —
    /// слева по ходу; поднятое сразу начинает сначала.
    #[test]
    fn paddles_splash_once_a_turn() {
        let mut b = Boat::new("minecraft:oak_boat".into(), [0.0; 3], 0.0);
        b.paddles = (true, false);
        let beats = |b: &mut Boat| (0..16).map(|_| b.row().count()).collect::<Vec<_>>();
        let first = beats(&mut b);
        assert_eq!(first[0], 0);
        assert_eq!(first[1], 1);
        assert_eq!(first[3..].iter().sum::<usize>(), 0, "{first:?}");
        assert!(beats(&mut b).iter().sum::<usize>() > 0);
        b.paddles = (false, true);
        b.row().for_each(drop);
        assert_eq!(b.strokes[0], 0.0);
        // Взгляд на юг (+Z): правый борт — запад (-X).
        let right = b.row().next().expect("правое весло");
        assert_eq!(right, [-1.0, 0.0]);
    }

    #[test]
    fn boats_push_each_other_apart() {
        let mut a = Boat::new("minecraft:oak_boat".into(), [0.0, 0.0, 0.0], 0.0);
        let mut b = Boat::new("minecraft:spruce_boat".into(), [0.9, 0.0, 0.0], 0.0);
        push_boats(&mut a, &mut b);
        assert!(a.vel[0] < 0.0, "{:?}", a.vel);
        assert!(b.vel[0] > 0.0, "{:?}", b.vel);
        assert_eq!(a.vel[1], 0.0);
    }

    #[test]
    fn collide_all_stops_at_wall_and_floor() {
        // Стена x∈[1,2] и пол y∈[-1,0] под коробкой.
        let boxes = [
            [1.0, 0.0, 0.0, 2.0, 1.0, 1.0],
            [0.0, -1.0, 0.0, 2.0, 0.0, 1.0],
        ];
        let got = collide_all([0.0, 0.0, 0.0], [0.5, 0.5, 0.5], [2.0, -1.0, 0.0], &boxes);
        assert!((got[0] - 0.5).abs() < 1e-9, "{got:?}");
        assert!(got[1].abs() < 1e-9, "{got:?}");
        assert!(got[2].abs() < 1e-9, "{got:?}");
    }

    #[test]
    fn push_impulse_matches_entity_push() {
        // Совсем рядом — импульса нет (`f < 0.01`).
        assert_eq!(push_impulse([0.0; 3], [0.0, 0.0, 0.005]), None);
        // Ближе блока: `1/f` обрезается единицей, импульс 0.05·√f.
        let [x, z] = push_impulse([0.0; 3], [0.25, 0.0, 0.0]).unwrap();
        assert!((x - 0.025).abs() < 1e-12, "{x}");
        assert_eq!(z, 0.0);
        // Дальше блока: 0.05 / sqrt(absMax), направление по осям.
        let [x, z] = push_impulse([0.0; 3], [3.0, 0.0, 4.0]).unwrap();
        assert!((x - 0.0375).abs() < 1e-12, "{x}");
        assert!((z - 0.05).abs() < 1e-12, "{z}");
    }

    #[test]
    fn escape_vector_steps_past_the_boat() {
        // Взгляд на юг (+z): шаг (0.6 + 1.375·√2)/2 по z.
        let v = escape_vector(WIDTH * std::f64::consts::SQRT_2, 0.6, 0.0);
        assert!(v[0].abs() < 1e-9);
        assert!((v[1] - 1.2722).abs() < 1e-3, "{v:?}");
        // По диагонали шаг растягивается до угла квадрата.
        let d = escape_vector(1.0, 0.0, 45.0);
        assert!(
            (d[0] + 0.5).abs() < 1e-4 && (d[1] - 0.5).abs() < 1e-4,
            "{d:?}"
        );
    }

    #[test]
    fn damage_wears_off_by_one_per_tick() {
        let mut b = Boat::new("minecraft:oak_boat".into(), [0.0; 3], 0.0);
        b.damage = 30.0;
        b.hit_at = 100;
        assert_eq!(b.damage_at(110), 20.0);
        assert_eq!(b.damage_at(200), 0.0);
        assert_eq!(b.seats(), 2);
        b.kind = "minecraft:oak_chest_boat".into();
        assert_eq!(b.seats(), 1);
    }
}
