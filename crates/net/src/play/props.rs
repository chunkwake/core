//! Сущности без тела и ИИ, которым хватает точки и пары полей: `Marker`,
//! `Cushion` и `OminousItemSpawner`.
//!
//! Маркер клиентам не показывают вовсе (`Marker.getAddEntityPacket` бросает
//! исключение). Подушка — `BlockAttachedEntity`: стоит, пока под ней есть
//! опора, ломается с любого удара и держит одного седока. Спавнер предмета
//! отсчитывает тики и роняет стопку (`ominous_items`).

use super::mobs::SHEEP_COLORS as DYES;
use super::*;

/// `BlockAttachedEntity.CHECK_INTERVAL`.
const CHECK_INTERVAL: i32 = 100;
/// `EntityType.CUSHION`: ширина и высота.
const CUSHION_SIZE: (f64, f64) = (1.0, 0.25);
/// `Avatar.DEFAULT_VEHICLE_ATTACHMENT`: насколько игрок утоплен в сиденье.
const SEAT_SINK: f64 = 0.6;
/// `Cushion.hasAnchorBelow`: толщина слоя под подушкой, где ищется опора.
const ANCHOR: f64 = 1.0 / 64.0;
/// `Shapes.EPSILON`: щели тоньше не считаются.
const EPSILON: f64 = 1.0e-7;
/// `CushionItem.COLLISION_SHAPE_RAYCAST_EPSILON`.
const CLICK_DEPTH: f64 = 0.001;

pub(super) const MARKER: &str = "minecraft:marker";
pub(super) const CUSHION: &str = "minecraft:cushion";
pub(super) const ITEM_SPAWNER: &str = "minecraft:ominous_item_spawner";

#[derive(Clone, Debug)]
pub struct Prop {
    pub uuid: Uuid,
    pub pos: [f64; 3],
    /// Скорость только хранится: ни один из видов ею не движется.
    pub vel: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub kind: PropKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PropKind {
    Marker,
    Cushion {
        color: u8,
        /// `BlockAttachedEntity.pos`: по нему решается, можно ли ломать.
        block: [i32; 3],
        since_check: i32,
        rider: Option<(Uuid, i32)>,
    },
    Spawner {
        item: Slot,
        /// `spawn_item_after_ticks`.
        after: i64,
        age: i64,
    },
}

#[chunkwake_units::own_unit]
impl Prop {
    pub(super) fn name(&self) -> &'static str {
        match self.kind {
            PropKind::Marker => MARKER,
            PropKind::Cushion { .. } => CUSHION,
            PropKind::Spawner { .. } => ITEM_SPAWNER,
        }
    }

    pub(super) fn is_marker(&self) -> bool {
        self.kind == PropKind::Marker
    }

    fn rider(&self) -> Option<(Uuid, i32)> {
        match self.kind {
            PropKind::Cushion { rider, .. } => rider,
            _ => None,
        }
    }

    /// `Entity.positionRider`: точка крепления — верх рамки.
    fn seat(&self) -> [f64; 3] {
        let [x, y, z] = self.pos;
        [x, y + CUSHION_SIZE.1 - SEAT_SINK, z]
    }

    /// `Entity.getDismountLocationForPassenger`.
    fn top(&self) -> [f64; 3] {
        let [x, y, z] = self.pos;
        [x, y + CUSHION_SIZE.1, z]
    }

    /// Поля `SynchedEntityData`, отличные от значений по умолчанию.
    fn fields(&self) -> Vec<(u8, play::Meta)> {
        match self.kind {
            PropKind::Cushion { color, .. } if color != 0 => {
                vec![(8, play::Meta::DyeColor(color))]
            }
            PropKind::Spawner { item, .. } if item.is_some() => {
                vec![(8, play::Meta::Slot(item))]
            }
            _ => Vec::new(),
        }
    }
}

/// `Cushion.makeBoundingBox`.
fn cushion_box(pos: [f64; 3]) -> [[f64; 3]; 2] {
    let half = CUSHION_SIZE.0 / 2.0;
    [
        [pos[0] - half, pos[1], pos[2] - half],
        [pos[0] + half, pos[1] + CUSHION_SIZE.1, pos[2] + half],
    ]
}

/// Блоки, которых касается рамка; касание одной гранью не в счёт.
fn cells(lo: [f64; 3], hi: [f64; 3]) -> Vec<[i32; 3]> {
    let from = lo.map(|v| v.floor() as i32);
    let to = hi.map(|v| v.ceil() as i32 - 1);
    let mut out = Vec::new();
    for x in from[0]..=to[0] {
        for y in from[1]..=to[1] {
            for z in from[2]..=to[2] {
                out.push([x, y, z]);
            }
        }
    }
    out
}

/// Попадает ли верх блока в слой опоры (`shape.bounds().intersects(anchor)`).
fn anchors(shape: &[[f64; 6]], cell: [i32; 3], lo: [f64; 3], hi: [f64; 3]) -> bool {
    if shape.is_empty() {
        return false;
    }
    (0..3).all(|i| {
        let base = f64::from(cell[i]);
        let min = shape.iter().map(|b| b[i]).fold(f64::INFINITY, f64::min);
        let max = shape.iter().map(|b| b[i + 3]).fold(0.0, f64::max);
        base + min < hi[i] && base + max > lo[i]
    })
}

/// Контур состояния (`getShape`) из строки `reports/block_traits.csv`.
fn outline(traits: &str) -> Vec<[f64; 6]> {
    let boxes = traits.split(';').nth(6).unwrap_or("").split('|');
    boxes
        .filter_map(|b| {
            let v: Vec<f64> = b.split(' ').filter_map(|v| v.parse().ok()).collect();
            v.try_into().ok()
        })
        .collect()
}

/// Закрыта ли рамка коробками целиком (`Shapes.join(..., ONLY_FIRST)` пуст).
fn covered(lo: [f64; 3], hi: [f64; 3], boxes: &[[f64; 6]]) -> bool {
    let cuts: [Vec<f64>; 3] = std::array::from_fn(|i| {
        let mut c = vec![lo[i], hi[i]];
        let edges = boxes.iter().flat_map(|b| [b[i], b[i + 3]]);
        c.extend(edges.filter(|v| (lo[i]..hi[i]).contains(v)));
        c.sort_by(f64::total_cmp);
        c
    });
    let mids = |i: usize| {
        let pairs = cuts[i].windows(2).filter(|w| w[1] - w[0] > EPSILON);
        pairs.map(|w| (w[0] + w[1]) / 2.0)
    };
    mids(0).all(|x| {
        mids(1).all(|y| {
            mids(2).all(|z| {
                let at = [x, y, z];
                let holds = |b: &[f64; 6]| (0..3).all(|i| b[i] < at[i] && at[i] < b[i + 3]);
                boxes.iter().any(holds)
            })
        })
    })
}

/// `AABB.clip` по коробкам блока: грань входа луча (номер `Direction`) и точка.
fn clip(
    boxes: &[[f64; 6]],
    cell: [i32; 3],
    from: [f64; 3],
    to: [f64; 3],
) -> Option<(i32, [f64; 3])> {
    let d: [f64; 3] = std::array::from_fn(|i| to[i] - from[i]);
    let (mut best, mut face) = (1.0, None);
    for b in boxes {
        for axis in 0..3 {
            if d[axis].abs() <= EPSILON {
                continue;
            }
            let back = d[axis] < 0.0;
            let base = |i: usize| f64::from(cell[i]);
            let t = (base(axis) + b[axis + 3 * usize::from(back)] - from[axis]) / d[axis];
            let inside = (0..3).filter(|&i| i != axis).all(|i| {
                let v = from[i] + d[i] * t;
                base(i) + b[i] - EPSILON < v && v < base(i) + b[i + 3] + EPSILON
            });
            if t > 0.0 && t < best && inside {
                best = t;
                // `Direction`: вниз, вверх, север, юг, запад, восток.
                face = Some([4, 0, 2][axis] + i32::from(back));
            }
        }
    }
    face.map(|f| (f, std::array::from_fn(|i| from[i] + d[i] * best)))
}

/// `Direction.fromYRot(yaw).toYRot()`.
fn quarter_turn(yaw: f32) -> f32 {
    let quarter = (f64::from(yaw) / 90.0 + 0.5).floor() as i32 & 3;
    quarter as f32 * 90.0
}

#[own_unit]
impl PlayPlan {
    /// Маркер, подушка или спавнер предмета из NBT; `None` — другой вид.
    pub(super) fn load_prop(&self, kind: &str, pos: [f64; 3], c: &Compound) -> Option<i32> {
        let kind = match kind {
            MARKER => PropKind::Marker,
            CUSHION => PropKind::Cushion {
                color: 0,
                block: pos.map(|v| v.floor() as i32),
                since_check: 0,
                rider: None,
            },
            ITEM_SPAWNER => PropKind::Spawner {
                item: None,
                after: 0,
                age: 0,
            },
            _ => return None,
        };
        let uuid = entities::nbt_uuid(c.get("UUID"));
        let mut prop = Prop {
            uuid: uuid.unwrap_or_else(|| Uuid::from_u128(rand::random())),
            pos,
            vel: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            kind,
        };
        self.read_prop(&mut prop, c);
        self.add_prop(prop)
    }

    /// `readAdditionalSaveData`: чего нет в записи, то по умолчанию.
    fn read_prop(&self, prop: &mut Prop, c: &Compound) {
        prop.vel = entities::nbt_motion(c);
        if let [yaw, pitch] = mobs::list_f64(c.get("Rotation"))[..] {
            (prop.yaw, prop.pitch) = (yaw as f32, pitch as f32);
        }
        match &mut prop.kind {
            PropKind::Marker => {}
            PropKind::Cushion { color, block, .. } => {
                let name = c.get("color").and_then(Tag::as_str);
                let found = DYES.iter().position(|d| Some(*d) == name);
                *color = found.unwrap_or(0) as u8;
                if let Some(Tag::IntArray(at)) = c.get("block_pos")
                    && let Ok(at) = <[i32; 3]>::try_from(at.as_slice())
                {
                    // `storedPos.closerThan(blockPosition(), 16)`.
                    let near: f64 = (0..3)
                        .map(|i| (f64::from(at[i]) - prop.pos[i].floor()).powi(2))
                        .sum();
                    if near < 256.0 {
                        *block = at;
                    }
                }
            }
            PropKind::Spawner { item, after, .. } => {
                *item = c
                    .get("item")
                    .and_then(Tag::as_compound)
                    .and_then(|c| crate::stack_nbt::from_nbt(c, |n| self.item_id(n)));
                let ticks = c.get("spawn_item_after_ticks").and_then(entities::tag_num);
                *after = ticks.unwrap_or(0.0) as i64;
            }
        }
    }

    pub(super) fn add_prop(&self, prop: Prop) -> Option<i32> {
        let ty = *self.survival.entity_types.get(prop.name())?;
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        let (uuid, pos, shown) = (prop.uuid, prop.pos, !prop.is_marker());
        self.sim().props.lock().unwrap().insert(id, prop);
        self.note_native(id, uuid);
        self.mark_work();
        if shown && let Some(packets) = self.prop_spawn(id) {
            let range = self.tracking_range(ty);
            self.hub.spawn_tracked(Tracked { id, pos, range }, packets);
        }
        Some(id)
    }

    /// Пакеты появления; маркера клиенты не видят.
    pub(super) fn prop_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let props = self.sim().props.lock().unwrap();
        let p = props.get(&id).filter(|p| !p.is_marker())?;
        let ty = *self.survival.entity_types.get(p.name())?;
        let mut out = vec![play::add_entity_moving(
            self.ids.add_entity,
            id,
            p.uuid,
            ty,
            p.pos,
            p.vel,
            p.yaw,
            p.pitch,
            0,
        )];
        let fields = p.fields();
        if !fields.is_empty() {
            out.push(play::entity_meta(self.ids.set_entity_data, id, &fields));
        }
        if let Some((_, rider)) = p.rider() {
            out.push(play::set_passengers(self.ids.set_passengers, id, &[rider]));
        }
        Some(out)
    }

    pub(super) fn track_props(&self, out: &mut Vec<Tracked>) {
        for (&id, p) in self.sim().props.lock().unwrap().iter() {
            let Some(&ty) = self.survival.entity_types.get(p.name()) else {
                continue;
            };
            if p.is_marker() {
                continue;
            }
            // `getEffectiveRange`: с игроком внутри — его дальность.
            let own = self.tracking_range(ty);
            let range = if p.rider().is_some() {
                own.max(PLAYER_TRACKING_RANGE)
            } else {
                own
            };
            out.push(Tracked {
                id,
                pos: p.pos,
                range,
            });
        }
    }

    /// Номер, вид, место и поворот каждой.
    pub(super) fn plugin_props(&self) -> Vec<(i32, &'static str, [f64; 3], f32, f32)> {
        let props = self.sim().props.lock().unwrap();
        let all = props.iter();
        all.map(|(&id, p)| (id, p.name(), p.pos, p.yaw, p.pitch))
            .collect()
    }

    pub(super) fn plugin_prop(&self, id: i32) -> Option<(&'static str, [f64; 3], f32, f32)> {
        let props = self.sim().props.lock().unwrap();
        let p = props.get(&id)?;
        Some((p.name(), p.pos, p.yaw, p.pitch))
    }

    pub(super) fn prop_nbt(&self, p: &Prop) -> Compound {
        let mut c = shared::entity_head(p.name(), p.uuid, p.pos, p.vel, (p.yaw, p.pitch));
        match &p.kind {
            PropKind::Marker => {}
            PropKind::Cushion { color, block, .. } => {
                c.insert("block_pos".into(), Tag::IntArray(block.to_vec()));
                let name = DYES[usize::from(*color) % 16];
                c.insert("color".into(), Tag::String(name.into()));
            }
            PropKind::Spawner { item, after, .. } => {
                let item = item.and_then(|s| crate::stack_nbt::to_nbt(s, self.item_name(s.item)));
                if let Some(item) = item {
                    c.insert("item".into(), Tag::Compound(item));
                }
                c.insert("spawn_item_after_ticks".into(), Tag::Long(*after));
            }
        }
        c
    }

    /// `/data merge`: поля из полного NBT и рассылка. `false` — другой вид.
    pub(super) fn patch_prop(&self, id: i32, c: &Compound) -> bool {
        let Some(old) = self.sim().props.lock().unwrap().get(&id).cloned() else {
            return false;
        };
        let mut new = old.clone();
        if let Ok(pos) = <[f64; 3]>::try_from(mobs::list_f64(c.get("Pos")))
            && pos.iter().all(|v| v.is_finite())
        {
            new.pos = pos;
        }
        self.read_prop(&mut new, c);
        let moved = (old.pos, old.yaw, old.pitch) != (new.pos, new.yaw, new.pitch);
        let field = match (&old.kind, &new.kind) {
            (PropKind::Cushion { color: a, .. }, PropKind::Cushion { color: b, .. }) if a != b => {
                Some((8, play::Meta::DyeColor(*b)))
            }
            (PropKind::Spawner { item: a, .. }, PropKind::Spawner { item: b, .. }) if a != b => {
                Some((8, play::Meta::Slot(*b)))
            }
            _ => None,
        };
        self.sim().props.lock().unwrap().insert(id, new);
        if let Some(field) = field {
            self.hub.send_about(
                id,
                play::entity_meta(self.ids.set_entity_data, id, &[field]),
            );
        }
        if moved {
            self.sync_prop(id);
        }
        true
    }

    /// `/tp`: `Entity.setPos` и `needsSync`. `false` — другой вид.
    pub(super) fn place_prop(&self, id: i32, pos: [f64; 3], yaw: f32, pitch: f32) -> bool {
        {
            let mut props = self.sim().props.lock().unwrap();
            let Some(p) = props.get_mut(&id) else {
                return false;
            };
            (p.pos, p.yaw, p.pitch) = (pos, yaw, pitch);
            if let PropKind::Cushion { block, .. } = &mut p.kind {
                *block = pos.map(|v| v.floor() as i32);
            }
        }
        self.sync_prop(id);
        true
    }

    fn sync_prop(&self, id: i32) {
        let Some(p) = self.sim().props.lock().unwrap().get(&id).cloned() else {
            return;
        };
        if p.is_marker() {
            return;
        }
        self.hub.send_about(
            id,
            play::entity_position_sync(
                self.ids.entity_position_sync,
                id,
                p.pos,
                p.yaw,
                p.pitch,
                false,
            ),
        );
        if let Some((rider, _)) = p.rider() {
            self.seat_players(vec![(rider, p.seat())]);
        }
    }

    pub(super) fn tick_props(&self) {
        if self.sim().props.lock().unwrap().is_empty() {
            return;
        }
        let simulated = self.simulated_set();
        let bottom = f64::from(self.min_y() - 64);
        let (mut check, mut fallen) = (Vec::new(), Vec::new());
        let (mut ripe, mut warn) = (Vec::new(), Vec::new());
        let mut seats = Vec::new();
        for (&id, p) in self.sim().props.lock().unwrap().iter_mut() {
            let chunk = shared::chunk_of(p.pos);
            // `Marker.tick` пуст.
            if p.is_marker() || !simulated.is_empty() && !simulated.contains(&chunk) {
                continue;
            }
            // `Entity.checkBelowWorld`.
            if p.pos[1] < bottom {
                fallen.push(id);
                continue;
            }
            let (pos, seat) = (p.pos, p.seat());
            match &mut p.kind {
                PropKind::Marker => {}
                PropKind::Cushion {
                    since_check, rider, ..
                } => {
                    seats.extend(rider.map(|r| (r.0, seat)));
                    *since_check += 1;
                    if *since_check > CHECK_INTERVAL {
                        *since_check = 0;
                        check.push((id, pos));
                    }
                }
                PropKind::Spawner { item, after, age } => {
                    *age += 1;
                    if *age == *after - ominous_items::WARNING {
                        warn.push(pos);
                    }
                    if *age >= *after {
                        ripe.push((id, pos, *item));
                    }
                }
            }
        }
        if !seats.is_empty() {
            self.seat_players(seats);
        }
        for pos in warn {
            self.play_sound(
                None,
                "minecraft:block.trial_spawner.about_to_spawn_item",
                crate::sounds::NEUTRAL,
                pos,
                1.0,
                1.0,
            );
        }
        for (id, pos, item) in ripe {
            if let Some(stack) = item {
                self.release_ominous_item(pos, stack);
            }
            self.remove_prop(id);
        }
        for id in fallen {
            self.remove_prop(id);
        }
        for (id, pos) in check {
            // `Cushion.tickAtCheckInterval`: лава и огонь ранят, как удар.
            if self.cushion_burns(pos) && self.hurt_attached(id, None) == Some(true) {
                continue;
            }
            if !self.cushion_survives(pos) && self.hanging_break_event(id, "PHYSICS") {
                self.break_cushion(id, true);
            }
        }
    }

    fn cushion_burns(&self, pos: [f64; 3]) -> bool {
        let feet = self.block(pos.map(|v| v.floor() as i32));
        if feet.is_some_and(|s| self.state_name(s) == "minecraft:lava") {
            return true;
        }
        self.in_fire(pos)
    }

    /// Блок `#fire` в рамке подушки (`Cushion.destroyIfInFire`).
    fn in_fire(&self, pos: [f64; 3]) -> bool {
        let fire = self.survival.block_tags.get("minecraft:fire");
        let [lo, hi] = cushion_box(pos);
        cells(lo, hi).into_iter().any(|cell| {
            self.block(cell)
                .is_some_and(|s| fire.is_some_and(|tag| tag.contains(self.state_name(s))))
        })
    }

    /// `Cushion.wouldSurviveAt`: снизу есть опора и подушка не замурована.
    fn cushion_survives(&self, pos: [f64; 3]) -> bool {
        let [lo, hi] = cushion_box(pos);
        let (from, to) = ([lo[0], lo[1] - ANCHOR, lo[2]], [hi[0], lo[1], hi[2]]);
        let below = [from[0], from[1] - 0.125, from[2]];
        let held = cells(below, to).into_iter().any(|cell| {
            let Some(state) = self.block(cell) else {
                return true;
            };
            // Опора — контур, а не столкновения: цветок, рельс, верх песка душ.
            let physics = self.survival.physics.as_deref();
            match physics.and_then(|p| p.traits.get(state as usize)) {
                Some(traits) => anchors(&outline(traits), cell, from, to),
                None => anchors(self.shape_at(Some(state), cell), cell, from, to),
            }
        });
        let walled = |cell: [i32; 3]| {
            self.environment_kind(self.block(cell)) & crate::environment::WALL != 0
        };
        held && !cells(lo, hi).into_iter().all(walled)
    }

    /// `Cushion.isAnchorBuried`: низ подушки целиком внутри блоков.
    fn cushion_buried(&self, pos: [f64; 3]) -> bool {
        let [lo, hi] = cushion_box(pos);
        let hi = [hi[0], lo[1] + ANCHOR, hi[2]];
        // Забор снизу выше своей клетки.
        let around = cells([lo[0], lo[1] - 1.0, lo[2]], hi);
        let boxes: Vec<[f64; 6]> = around
            .into_iter()
            .flat_map(|cell| {
                let shape = self.shape_at(self.block(cell), cell);
                let moved = |b: &[f64; 6]| std::array::from_fn(|i| b[i] + f64::from(cell[i % 3]));
                shape.iter().map(moved).collect::<Vec<_>>()
            })
            .collect();
        covered(lo, hi, &boxes)
    }

    /// `CushionItem.useOn`: подушка на верх блока, по которому кликнули.
    /// `true` — поставлена, предмет надо списать. `eye` и `yaw` — взгляд игрока.
    pub fn place_cushion(
        &self,
        uuid: Uuid,
        stack: Stack,
        u: &play::UseItemOn,
        eye: [f64; 3],
        yaw: f32,
    ) -> bool {
        let Some(state) = self.block(u.pos) else {
            return false;
        };
        let mut face = u.face;
        let mut hit: [f64; 3] =
            std::array::from_fn(|i| f64::from(u.pos[i]) + f64::from(u.cursor[i]));
        // `recalculateContextForSpecialCollisionShapes`: у котла, воронки и
        // компостера луч из глаз идёт по столкновениям, а не по контуру.
        let special = self
            .survival
            .block_tags
            .get("minecraft:cushion_uses_collision_shape")
            .is_some_and(|tag| tag.contains(self.state_name(state)));
        if special {
            let len = (0..3)
                .map(|i| (hit[i] - eye[i]).powi(2))
                .sum::<f64>()
                .sqrt();
            let to =
                std::array::from_fn(|i| hit[i] + (hit[i] - eye[i]) / len.max(1.0e-5) * CLICK_DEPTH);
            let shape = self.shape_at(Some(state), u.pos);
            if let Some(found) = clip(shape, u.pos, eye, to) {
                (face, hit) = found;
            }
        }
        if face != 1 {
            return false;
        }
        let pos = [f64::from(u.pos[0]) + 0.5, hit[1], f64::from(u.pos[2]) + 0.5];
        if !self.cushion_survives(pos) || self.cushion_buried(pos) {
            return false;
        }
        let [lo, hi] = cushion_box(pos);
        let taken = self.sim().props.lock().unwrap().values().any(|p| {
            let [a, b] = cushion_box(p.pos);
            matches!(p.kind, PropKind::Cushion { .. })
                && (0..3).all(|i| lo[i] < b[i] && hi[i] > a[i])
        });
        // `EntityPlaceEvent`, как в Paper: после проверок, до появления.
        if taken || self.entity_place_cancelled(uuid, CUSHION, u.pos, u.face) {
            return false;
        }
        let nbt = self.cushion_item_nbt(stack, quarter_turn(yaw));
        let Some(id) = self.load_prop(CUSHION, pos, &nbt) else {
            return false;
        };
        self.restore_extras(id, &nbt);
        self.mark_entity_changed(pos);
        let silent = self.shared_of(id).silent;
        // `destroyIfInFire`: в огне подушка сразу падает предметом.
        if self.in_fire(pos) {
            self.hurt_attached(id, None);
        }
        if !silent {
            let sound = "minecraft:entity.cushion.place";
            self.play_sound(None, sound, crate::sounds::BLOCKS, pos, 0.75, 0.8);
        }
        self.emit_vibration_from(pos, "minecraft:entity_place", uuid);
        true
    }

    /// `EntityType.createDefaultStackConfig` подушки: цвет, имя, `custom_data`
    /// и `entity_data` предмета. Место, поворот и UUID ставит `useOn`.
    fn cushion_item_nbt(&self, stack: Stack, yaw: f32) -> Compound {
        const COLOR: &str = "minecraft:cushion/color";
        let extra = chunkwake_protocol::components::get(stack.extra);
        let mut nbt = Compound::new();
        let own = extra.other.iter().find(|(name, _)| name == COLOR);
        let color = match own.and_then(|(_, value)| crate::snbt::parse_value(value)) {
            Some(tag) => tag.as_str().map(str::to_owned),
            // Компонент снят: `Cushion.DEFAULT_COLOR`.
            None if extra.removed.iter().any(|name| name == COLOR) => None,
            None => {
                let name = self.item_name(stack.item).trim_start_matches("minecraft:");
                name.strip_suffix("_cushion").map(str::to_owned)
            }
        };
        if let Some(color) = color {
            nbt.insert("color".into(), Tag::String(color));
        }
        let data = extra.custom_data.as_deref();
        if let Some(data) = data.and_then(crate::stack_nbt::net_to_compound) {
            nbt.insert("data".into(), Tag::Compound(data));
        }
        nbt.extend(self.item_entity_nbt(stack, CUSHION));
        nbt.remove("UUID");
        nbt.remove("block_pos");
        let turn = vec![Tag::Float(yaw), Tag::Float(0.0)];
        nbt.insert("Rotation".into(), Tag::List(turn));
        nbt
    }

    /// `BlockAttachedEntity.hurtServer` подушки и узла поводка: любой удар
    /// ломает. `None` — другой вид, `Some(false)` — удар не прошёл.
    pub(crate) fn hurt_attached(&self, id: i32, by: Option<u128>) -> Option<bool> {
        let cushion = {
            let props = self.sim().props.lock().unwrap();
            props.get(&id).map(|p| match p.kind {
                PropKind::Cushion { block, .. } => Some(block),
                _ => None,
            })
        };
        // Маркер и спавнер предмета: `hurtServer` всегда `false`.
        if cushion == Some(None) {
            return Some(false);
        }
        if cushion.is_none() && self.knot_block(id).is_none() {
            return None;
        }
        let player = by.map(Uuid::from_u128).filter(|u| {
            let players = self.hub.players.lock().unwrap();
            players.contains_key(u)
        });
        let creative = player.is_some_and(|u| self.is_creative(u));
        if !creative && self.is_immune(id) {
            return Some(false);
        }
        if by.is_some() && player.is_none() && !self.vars.flag("mob_griefing") {
            return Some(false);
        }
        if let (Some(Some(block)), Some(player)) = (cushion, player) {
            // `isBreakingDeniedFor`: приключение и защита спавна.
            let mode = {
                let live = self.live.lock().unwrap();
                live.get(&player).map(|l| l.game_mode)
            };
            if matches!(mode, Some(2 | 3)) || self.spawn_blocked(player, block) {
                return Some(false);
            }
        }
        if cushion.is_some() {
            self.break_cushion(id, !creative);
        } else {
            self.break_knot(id);
        }
        Some(true)
    }

    /// Удар игрока по подушке или узлу; `None` — другая сущность.
    pub(super) fn attack_attached(&self, uuid: Uuid, target: i32) -> Option<()> {
        let at = self.attached_box(target)?;
        let feet = self.player_at(uuid)?.0;
        let reach = self.entity_interaction_range(uuid) + 3.0;
        let center: [f64; 3] = std::array::from_fn(|i| (at[0][i] + at[1][i]) / 2.0);
        let dist: f64 = (0..3).map(|i| (center[i] - feet[i]).powi(2)).sum();
        if dist > reach * reach || self.spawn_blocked(uuid, center.map(|v| v.floor() as i32)) {
            return Some(());
        }
        self.hurt_attached(target, Some(uuid.as_u128()));
        Some(())
    }

    /// Рамка подушки или узла.
    pub(super) fn attached_box(&self, id: i32) -> Option<[[f64; 3]; 2]> {
        {
            let props = self.sim().props.lock().unwrap();
            if let Some(p) = props.get(&id) {
                let cushion = matches!(p.kind, PropKind::Cushion { .. });
                return cushion.then(|| cushion_box(p.pos));
            }
        }
        let knots = self.sim().knots.lock().unwrap();
        let [x, y, z] = knots.get(&id)?.pos;
        Some([
            [x - 0.1875, y, z - 0.1875],
            [x + 0.1875, y + 0.5, z + 0.1875],
        ])
    }

    /// Подушки и узлы поводка для снарядов.
    pub(super) fn attached_boxes(&self, add: &mut dyn FnMut(i32, [[f64; 3]; 2])) {
        let mut ids: Vec<i32> = self.sim().props.lock().unwrap().keys().copied().collect();
        ids.extend(self.sim().knots.lock().unwrap().keys());
        for id in ids {
            if let Some(bounds) = self.attached_box(id) {
                add(id, bounds);
            }
        }
    }

    /// `getPickResult`: подушка своего цвета, у узла — поводок.
    pub(super) fn pick_attached(&self, id: i32) -> Option<(Stack, [[f64; 3]; 2])> {
        let bounds = self.attached_box(id)?;
        let color = {
            let props = self.sim().props.lock().unwrap();
            props.get(&id).and_then(|p| match p.kind {
                PropKind::Cushion { color, .. } => Some(color),
                _ => None,
            })
        };
        let name = color.map_or_else(|| "minecraft:lead".to_owned(), |c| dyed(c, "cushion"));
        Some((Stack::new(self.item_id(&name)?, 1), bounds))
    }

    /// `ServerExplosion.hurtEntities`: подушкам и узлам хватает любого урона,
    /// а он не меньше единицы и за стеной.
    pub(super) fn explode_attached(&self, center: [f64; 3], power: f32) {
        let reach = f64::from(power) * 2.0;
        let near =
            |p: [f64; 3]| (0..3).map(|i| (p[i] - center[i]).powi(2)).sum::<f64>() <= reach * reach;
        let mut hit: Vec<i32> = {
            let props = self.sim().props.lock().unwrap();
            let all = props.iter().filter(|(_, p)| near(p.pos));
            all.map(|(&id, _)| id).collect()
        };
        hit.extend({
            let knots = self.sim().knots.lock().unwrap();
            let all = knots.iter().filter(|(_, k)| near(k.pos));
            all.map(|(&id, _)| id).collect::<Vec<_>>()
        });
        for id in hit {
            self.hurt_attached(id, None);
        }
    }

    /// `Cushion.thunderHit` в рамке молнии 6×12×6.
    pub(super) fn lightning_cushions(&self, pos: [f64; 3]) {
        let hit: Vec<i32> = {
            let props = self.sim().props.lock().unwrap();
            let struck = props.iter().filter(|(_, p)| {
                let [lo, hi] = cushion_box(p.pos);
                matches!(p.kind, PropKind::Cushion { .. })
                    && (0..3).all(|i| {
                        let up = if i == 1 { 9.0 } else { 3.0 };
                        lo[i] < pos[i] + up && hi[i] > pos[i] - 3.0
                    })
            });
            struck.map(|(&id, _)| id).collect()
        };
        for id in hit {
            self.break_cushion(id, true);
        }
    }

    /// Убрать из мира без добычи; седок встаёт там, где сидел.
    pub(super) fn remove_prop(&self, id: i32) -> Option<Prop> {
        let prop = self.sim().props.lock().unwrap().remove(&id)?;
        if let Some((rider, _)) = prop.rider() {
            self.unlink_rider(rider);
            // `LivingEntity.dismountVehicle` с удалённого транспорта.
            let [x, y, z] = prop.pos;
            let spot = [x, y.max(prop.seat()[1]), z];
            self.send_passengers(id, &[]);
            self.seat_players(vec![(rider, spot)]);
            // Клиент сам остался бы в сиденье, а оно ниже пола.
            let (yaw, pitch) = self.player_at(rider).map_or((0.0, 0.0), |p| (p.1, p.2));
            self.push_control(rider, Control::StepOff(id));
            self.push_control(rider, Control::Teleport(spot, yaw, pitch));
        }
        if !prop.is_marker() {
            self.hub.remove_tracked(&[id]);
        }
        Some(prop)
    }

    /// `Cushion.dropItem` после `kill`.
    fn break_cushion(&self, id: i32, drops: bool) {
        // Имя читается до удаления: потом реестр его забудет.
        let shared = self.shared_of(id);
        let Some(prop) = self.remove_prop(id) else {
            return;
        };
        let PropKind::Cushion { color, .. } = prop.kind else {
            return;
        };
        let [x, y, z] = prop.pos;
        self.emit_vibration(prop.pos, "minecraft:entity_die");
        if !shared.silent {
            self.cushion_sound("minecraft:entity.cushion.break", prop.pos);
        }
        if let Some(particle) = self.particle_id("minecraft:block")
            && let Some(&wool) = self.survival.block_defaults.get(&dyed(color, "wool"))
        {
            let mut body = Writer::new();
            body.var_int(wool as i32);
            let (w, h) = (CUSHION_SIZE.0 as f32 / 4.0, CUSHION_SIZE.1 as f32 / 4.0);
            self.hub.send(
                None,
                play::level_particles_with(
                    self.ids.level_particles,
                    particle,
                    Some(&body.buf),
                    false,
                    [x, y + CUSHION_SIZE.1 * 2.0 / 3.0, z],
                    [w, h, w],
                    0.05,
                    10,
                ),
            );
        }
        if drops
            && self.vars.flag("entity_drops")
            && let Some(item) = self.item_id(&dyed(color, "cushion"))
        {
            let vel = items::pop_velocity(rand::random(), rand::random());
            let stack = boats::named_stack(item, shared.name.as_ref());
            self.drop_item(prop.pos, vel, stack, items::BLOCK_DELAY);
        }
    }

    /// Подушка, на которой сидит игрок.
    pub(super) fn cushion_of_rider(&self, uuid: Uuid) -> Option<i32> {
        let props = self.sim().props.lock().unwrap();
        let mut all = props.iter();
        all.find(|(_, p)| p.rider().is_some_and(|r| r.0 == uuid))
            .map(|(&id, _)| id)
    }

    /// `Cushion.interact`: `None` — не подушка, `Some(true)` — игрок сел.
    pub(super) fn use_cushion(
        &self,
        uuid: Uuid,
        entity_id: i32,
        target: i32,
        free: bool,
    ) -> Option<bool> {
        let taken = {
            let props = self.sim().props.lock().unwrap();
            let p = props.get(&target)?;
            let PropKind::Cushion { rider, .. } = p.kind else {
                return None;
            };
            rider.is_some()
        };
        if !free || taken || !self.mount_allowed(uuid, target) {
            return Some(false);
        }
        let prop = {
            let mut props = self.sim().props.lock().unwrap();
            let p = props.get_mut(&target)?;
            let PropKind::Cushion { rider, .. } = &mut p.kind else {
                return None;
            };
            if rider.is_some() {
                return Some(false);
            }
            *rider = Some((uuid, entity_id));
            p.clone()
        };
        self.link_rider(uuid, entity_uuid(target));
        self.send_passengers(target, &[entity_id]);
        self.seat_players(vec![(uuid, prop.seat())]);
        self.emit_vibration(prop.pos, "minecraft:entity_mount");
        if !self.shared_of(target).silent {
            self.cushion_sound("minecraft:entity.cushion.sit", prop.pos);
        }
        Some(true)
    }

    /// Встать с подушки; место высадки — её верх.
    pub(super) fn leave_cushion(&self, uuid: Uuid) -> Option<[f64; 3]> {
        let (id, prop) = {
            let mut props = self.sim().props.lock().unwrap();
            let mut all = props.iter_mut();
            let (&id, p) = all.find(|(_, p)| p.rider().is_some_and(|r| r.0 == uuid))?;
            if let PropKind::Cushion { rider, .. } = &mut p.kind {
                *rider = None;
            }
            (id, p.clone())
        };
        self.unlink_rider(uuid);
        self.send_passengers(id, &[]);
        self.emit_vibration(prop.pos, "minecraft:entity_dismount");
        if !self.shared_of(id).silent {
            self.cushion_sound("minecraft:entity.cushion.get_up", prop.pos);
        }
        Some(prop.top())
    }

    fn cushion_sound(&self, name: &str, pos: [f64; 3]) {
        self.play_sound(None, name, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
    }
}

fn dyed(color: u8, what: &str) -> String {
    format!("minecraft:{}_{what}", DYES[usize::from(color) % 16])
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: [f64; 6] = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    const SLAB: [f64; 6] = [0.0, 0.0, 0.0, 1.0, 0.5, 1.0];

    fn held_by(shape: &[[f64; 6]], cell: [i32; 3], pos: [f64; 3]) -> bool {
        let [lo, hi] = cushion_box(pos);
        let (from, to) = ([lo[0], lo[1] - ANCHOR, lo[2]], [hi[0], lo[1], hi[2]]);
        let below = [from[0], from[1] - 0.125, from[2]];
        cells(below, to).contains(&cell) && anchors(shape, cell, from, to)
    }

    #[test]
    fn cushion_needs_a_top_right_under_it() {
        assert!(held_by(&[FULL], [0, 63, 0], [0.5, 64.0, 0.5]));
        assert!(held_by(&[SLAB], [0, 63, 0], [0.5, 63.5, 0.5]));
        // Полублок ниже подушки, соседний столбец и пустой блок — не опора.
        assert!(!held_by(&[SLAB], [0, 63, 0], [0.5, 64.0, 0.5]));
        assert!(!held_by(&[FULL], [1, 63, 0], [0.5, 64.0, 0.5]));
        assert!(!held_by(&[], [0, 63, 0], [0.5, 64.0, 0.5]));
        // Сдвинутая подушка держится и за край соседа.
        assert!(held_by(&[FULL], [1, 63, 0], [0.7, 64.0, 0.5]));
    }

    #[test]
    fn outline_is_the_last_field_of_the_traits_row() {
        assert!(outline("2;0;0.0;0.0;DESTROY;3;").is_empty());
        let two = outline("2;0;0.0;0.0;NORMAL;3;0.0 0.0 0.0 1.0 0.5 1.0|0.5 0.5 0.0 1.0 1.0 1.0");
        assert_eq!(two, [SLAB, [0.5, 0.5, 0.0, 1.0, 1.0, 1.0]]);
    }

    #[test]
    fn anchor_is_buried_only_when_covered_whole() {
        let (lo, hi) = ([0.0, 0.5, 0.0], [1.0, 0.5 + ANCHOR, 1.0]);
        assert!(covered(lo, hi, &[FULL]));
        assert!(!covered(lo, hi, &[SLAB]));
        assert!(!covered(lo, hi, &[]));
        // Две половины вместе закрывают, одна — нет; щели на стыке нет.
        let west = [0.0, 0.0, 0.0, 0.5, 1.0, 1.0];
        let east = [0.5, 0.0, 0.0, 1.0, 1.0, 1.0];
        assert!(covered(lo, hi, &[west, east]));
        assert!(!covered(lo, hi, &[west]));
    }

    #[test]
    fn clip_finds_the_face_the_ray_enters() {
        // Дно котла: стенка слева, луч сверху проходит мимо неё.
        let floor = [0.0, 0.0, 0.0, 1.0, 0.25, 1.0];
        let wall = [0.0, 0.0, 0.0, 0.125, 1.0, 1.0];
        let (face, at) = clip(
            &[floor, wall],
            [0, 64, 0],
            [0.5, 66.0, 0.5],
            [0.5, 64.0, 0.5],
        )
        .unwrap();
        assert_eq!((face, at), (1, [0.5, 64.25, 0.5]));
        let side = clip(&[wall], [0, 64, 0], [1.0, 64.5, 0.5], [0.0, 64.5, 0.5]);
        assert_eq!(side.unwrap().0, 5);
        assert!(clip(&[floor], [0, 64, 0], [0.5, 66.0, 0.5], [0.5, 65.0, 0.5]).is_none());
    }

    #[test]
    fn cushion_turns_to_the_nearest_side() {
        let turned = [0.0, 44.0, 46.0, -90.0, 181.0, 359.0].map(quarter_turn);
        assert_eq!(turned, [0.0, 0.0, 90.0, 270.0, 180.0, 0.0]);
    }

    #[test]
    fn cells_skip_blocks_touched_by_a_face_only() {
        let [lo, hi] = cushion_box([0.5, 64.0, 0.5]);
        assert_eq!(cells(lo, hi), [[0, 64, 0]]);
        let [lo, hi] = cushion_box([1.0, 64.9, 0.5]);
        assert_eq!(cells(lo, hi).len(), 4);
    }

    #[test]
    fn rider_sinks_into_the_cushion_and_steps_off_on_top() {
        let prop = Prop {
            uuid: Uuid::nil(),
            pos: [0.5, 64.0, 0.5],
            vel: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            kind: PropKind::Cushion {
                color: 14,
                block: [0, 64, 0],
                since_check: 0,
                rider: None,
            },
        };
        assert_eq!(prop.seat(), [0.5, 63.65, 0.5]);
        assert_eq!(prop.top(), [0.5, 64.25, 0.5]);
        assert_eq!(prop.fields(), [(8, play::Meta::DyeColor(14))]);
        assert_eq!(dyed(14, "cushion"), "minecraft:red_cushion");
    }
}
