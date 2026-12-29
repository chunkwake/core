//! Точка возрождения: якорь возрождения, кровать вне оверворлда и выбор места
//! после смерти (`ServerPlayer.findRespawnPositionAndUseSpawnBlock`).

use super::{AIR, Dimension, DynamicEnvironment, PlayPlan, SpawnPoint, with_dim};
use crate::Uuid;
use chunkwake_units::own_unit;
use std::sync::atomic::Ordering;

/// Смещение внутри `respawnRadius`, урезанное расстоянием до границы.
/// `roll.rem_euclid(2 * radius + 1) - radius`.
pub(super) fn spawn_square(radius: i32, border: i32, roll: i32) -> i32 {
    let radius = radius.max(0).min(border.max(0));
    if radius == 0 {
        0
    } else {
        roll.rem_euclid(radius * 2 + 1) - radius
    }
}

const ANCHOR: &str = "minecraft:respawn_anchor";

/// `RespawnAnchorBlock.RESPAWN_HORIZONTAL_OFFSETS`, затем они же ниже, выше
/// и клетка над якорем.
fn anchor_offsets() -> impl Iterator<Item = [i32; 3]> {
    const H: [[i32; 3]; 8] = [
        [0, 0, -1],
        [-1, 0, 0],
        [0, 0, 1],
        [1, 0, 0],
        [-1, 0, -1],
        [1, 0, -1],
        [-1, 0, 1],
        [1, 0, 1],
    ];
    H.into_iter()
        .chain(H.map(|[x, _, z]| [x, -1, z]))
        .chain(H.map(|[x, _, z]| [x, 1, z]))
        .chain(std::iter::once([0, 1, 0]))
}

/// `ServerPlayer.RespawnPosAngle.calculateLookAtYaw`: взгляд на низ центра блока.
fn look_at_yaw(from: [f64; 3], block: [i32; 3]) -> f32 {
    let dx = block[0] as f64 + 0.5 - from[0];
    let dz = block[2] as f64 + 0.5 - from[2];
    let len = (dx * dx + (block[1] as f64 - from[1]).powi(2) + dz * dz).sqrt();
    if len < 1.0e-5 {
        return -90.0;
    }
    wrap((dz / len).atan2(dx / len) * 57.295_776_367_187_5 - 90.0) as f32
}

fn wrap(a: f64) -> f64 {
    let w = a % 360.0;
    if w >= 180.0 {
        w - 360.0
    } else if w < -180.0 {
        w + 360.0
    } else {
        w
    }
}

/// Куда вернуть игрока: измерение, точка, взгляд; `missing` — блока точки
/// больше нет (`TeleportTransition.missingRespawnBlock`).
pub(super) struct RespawnAt {
    pub dim: Dimension,
    pub pos: [f64; 3],
    pub look: (f32, f32),
    pub missing: bool,
    /// Точка — кровать или якорь (`PlayerRespawnEvent.isBedSpawn`/`isAnchorSpawn`).
    pub bed: bool,
    pub anchor: bool,
}

/// Чем кончилось использование якоря без светокамня.
pub(super) enum AnchorUse {
    /// Заряда нет — действие предмета.
    Pass,
    /// Точка та же: ничего.
    Same,
    /// Новая точка: сообщение игроку.
    Set,
    /// Не Ад: якорь взорвался.
    Exploded,
}

#[own_unit]
impl PlayPlan {
    /// Коробки коллизии; без `shapes.csv` твёрдое — полный куб.
    pub(super) fn collision_boxes(&self, state: u32) -> Vec<[f64; 6]> {
        self.collider(state).to_vec()
    }

    /// Те же коробки без копии: для лучей и снарядов.
    pub(super) fn collider(&self, state: u32) -> &[[f64; 6]] {
        const FULL: &[[f64; 6]] = &[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
        if let Some(p) = self.survival.physics.as_deref() {
            return p.boxes_of(state);
        }
        match chunkwake_world::has_flag(state, chunkwake_world::flags::SOLID) {
            true => FULL,
            false => &[],
        }
    }

    /// `EntityType.isBlockDangerous` для игрока: горящее, колючее, снег.
    fn dangerous_for_player(&self, state: u32) -> bool {
        let name = self.state_name(state);
        matches!(
            name,
            "minecraft:fire"
                | "minecraft:soul_fire"
                | "minecraft:lava"
                | "minecraft:magma_block"
                | "minecraft:lava_cauldron"
                | "minecraft:wither_rose"
                | "minecraft:sweet_berry_bush"
                | "minecraft:cactus"
                | "minecraft:powder_snow"
        ) || (name.ends_with("campfire")
            && self.survival.placement.prop(state, "lit") == Some("true"))
    }

    /// `DismountHelper.findSafeDismountLocation` для игрока (0,6 × 1,8).
    fn safe_dismount(&self, pos: [i32; 3], check_dangerous: bool) -> Option<[f64; 3]> {
        let state = self.block(pos)?;
        if check_dangerous && self.dangerous_for_player(state) {
            return None;
        }
        // `DismountHelper.blockFloorHeight`.
        let top = |s: u32| {
            self.collision_boxes(s)
                .iter()
                .map(|b| b[4])
                .fold(f64::NEG_INFINITY, f64::max)
        };
        let here = top(state);
        let floor = if here.is_finite() {
            here
        } else {
            let below = top(self.block([pos[0], pos[1] - 1, pos[2]])?);
            if below >= 1.0 {
                below - 1.0
            } else {
                f64::NEG_INFINITY
            }
        };
        if !floor.is_finite() || floor >= 1.0 {
            return None;
        }
        if check_dangerous
            && floor <= 0.0
            && self
                .block([pos[0], pos[1] - 1, pos[2]])
                .is_some_and(|s| self.dangerous_for_player(s))
        {
            return None;
        }
        let at = [
            pos[0] as f64 + 0.5,
            pos[1] as f64 + floor,
            pos[2] as f64 + 0.5,
        ];
        let lo = [at[0] - 0.3, at[1], at[2] - 0.3];
        let hi = [at[0] + 0.3, at[1] + 1.8, at[2] + 0.3];
        const EPS: f64 = 1.0e-7;
        for x in lo[0].floor() as i32..=hi[0].floor() as i32 {
            for z in lo[2].floor() as i32..=hi[2].floor() as i32 {
                for y in lo[1].floor() as i32 - 1..=hi[1].floor() as i32 {
                    let s = self.block([x, y, z])?;
                    let hit = self.collision_boxes(s).iter().any(|b| {
                        let (bx, by, bz) = (x as f64, y as f64, z as f64);
                        bx + b[0] < hi[0] - EPS
                            && bx + b[3] > lo[0] + EPS
                            && by + b[1] < hi[1] - EPS
                            && by + b[4] > lo[1] + EPS
                            && bz + b[2] < hi[2] - EPS
                            && bz + b[5] > lo[2] + EPS
                    });
                    if hit {
                        return None;
                    }
                }
            }
        }
        // `BlockTags.INVALID_SPAWN_INSIDE`.
        let inside = |p: [i32; 3]| {
            self.block(p).is_some_and(|s| {
                matches!(
                    self.state_name(s),
                    "minecraft:end_portal" | "minecraft:end_gateway"
                )
            })
        };
        if inside(pos) || inside([pos[0], pos[1] + 1, pos[2]]) {
            return None;
        }
        Some(at)
    }

    /// `RespawnAnchorBlock.findStandUpPosition`: сначала без опасных блоков.
    fn anchor_stand_up(&self, anchor: [i32; 3]) -> Option<[f64; 3]> {
        [true, false].into_iter().find_map(|safe| {
            anchor_offsets().find_map(|[dx, dy, dz]| {
                self.safe_dismount([anchor[0] + dx, anchor[1] + dy, anchor[2] + dz], safe)
            })
        })
    }

    /// `Block.isPossibleToRespawnInThis`: не твёрдое и не жидкость.
    fn can_respawn_in(&self, pos: [i32; 3]) -> bool {
        self.block(pos).is_some_and(|s| {
            !chunkwake_world::has_flag(s, chunkwake_world::flags::SOLID)
                && !matches!(self.state_name(s), "minecraft:water" | "minecraft:lava")
        })
    }

    /// `ServerPlayer.findRespawnAndUseSpawnBlock` в измерении точки.
    fn find_respawn(
        &self,
        uuid: Uuid,
        point: SpawnPoint,
        use_charge: bool,
    ) -> Option<([f64; 3], (f32, f32))> {
        let pos = point.pos;
        let state = self.block(pos)?;
        let name = self.state_name(state);
        if name == ANCHOR
            && point.dim == Dimension::Nether
            && let Some((s, charge)) = self.anchor_charge(pos)
            && (point.forced || charge > 0)
        {
            let at = self.anchor_stand_up(pos);
            if !point.forced
                && use_charge
                && at.is_some()
                && let Some(next) =
                    self.survival
                        .placement
                        .with_prop(s, "charges", &(charge - 1).to_string())
            {
                self.set_block(pos, next);
                self.wake_near(pos);
            }
            return at.map(|v| (v, (look_at_yaw(v, pos), 0.0)));
        }
        if name.ends_with("_bed") && point.dim.environment() == DynamicEnvironment::Normal {
            return self
                .bed_spawn(pos, uuid)
                .map(|v| (v, (look_at_yaw(v, pos), 0.0)));
        }
        if !point.forced {
            return None;
        }
        (self.can_respawn_in(pos) && self.can_respawn_in([pos[0], pos[1] + 1, pos[2]])).then(|| {
            (
                [
                    pos[0] as f64 + 0.5,
                    pos[1] as f64 + 0.1,
                    pos[2] as f64 + 0.5,
                ],
                (point.angle[0], point.angle[1]),
            )
        })
    }

    /// Спавн мира с `respawn_radius`: случайная клетка в квадрате, если там
    /// можно встать. Радиус 0 и неудачный поиск оставляют точную точку.
    fn spread_world_spawn(&self, pos: [f64; 3]) -> [f64; 3] {
        let radius = self.vars.number("respawn_radius").clamp(0, 128) as i32;
        if radius == 0 {
            return pos;
        }
        let now = self.game_time.load(Ordering::Relaxed);
        let room = self
            .border_at(now)
            .distance_to(now, pos[0], pos[2])
            .floor()
            .max(0.0) as i32;
        let radius = radius.min(room);
        if radius == 0 {
            return pos;
        }
        let y = pos[1].floor() as i32;
        for _ in 0..16 {
            let dx = spawn_square(radius, i32::MAX, rand::random());
            let dz = spawn_square(radius, i32::MAX, rand::random());
            let x = pos[0].floor() as i32 + dx;
            let z = pos[2].floor() as i32 + dz;
            if let Some(at) = self.respawn_column(x, y, z) {
                return at;
            }
        }
        pos
    }

    /// Колонка, где можно встать: пол и два свободных блока.
    fn respawn_column(&self, x: i32, y: i32, z: i32) -> Option<[f64; 3]> {
        with_dim(Dimension::Overworld, || {
            for dy in -8..=8 {
                let yy = y + dy;
                let feet = [x, yy, z];
                let below = [x, yy - 1, z];
                if self.can_respawn_in(feet)
                    && self.can_respawn_in([x, yy + 1, z])
                    && self
                        .block(below)
                        .is_some_and(|s| self.survival.placement.sturdy(s, 1))
                {
                    return Some([x as f64 + 0.5, yy as f64, z as f64 + 0.5]);
                }
            }
            None
        })
    }

    /// Место возрождения. `use_block` — после смерти (якорь тратит заряд),
    /// при выходе из Края — нет.
    pub(super) fn respawn_target(&self, uuid: Uuid, use_block: bool) -> RespawnAt {
        let exact = self
            .vars
            .world_spawn(Dimension::Overworld.key())
            .unwrap_or(self.spawn);
        let world = RespawnAt {
            dim: Dimension::Overworld,
            pos: self.spread_world_spawn(exact),
            look: self.vars.world_spawn_look(Dimension::Overworld.key()),
            missing: false,
            bed: false,
            anchor: false,
        };
        let point = self
            .spawn_points
            .lock()
            .unwrap()
            .get(&uuid)
            .copied()
            .flatten();
        let Some(point) = point.filter(|p| self.dims.contains_key(&p.dim)) else {
            return world;
        };
        let block = with_dim(point.dim, || {
            self.block(point.pos).map(|s| self.state_name(s).to_owned())
        })
        .unwrap_or_default();
        match with_dim(point.dim, || self.find_respawn(uuid, point, use_block)) {
            Some((pos, look)) => RespawnAt {
                dim: point.dim,
                pos,
                look,
                missing: false,
                bed: block.ends_with("_bed"),
                anchor: block == ANCHOR,
            },
            None => RespawnAt {
                missing: true,
                ..world
            },
        }
    }

    /// `PlayerRespawnEvent` (`DEATH`, `END_PORTAL`): плагин может сменить
    /// точку; отменить возрождение нельзя.
    pub(super) fn respawn_event(&self, uuid: Uuid, at: &mut RespawnAt, reason: &str) {
        let reply = self.sync_player_event(crate::live::Event::Respawn, uuid, || {
            let [x, y, z] = at.pos;
            format!(
                "{x} {y} {z} {} {} {} {} {reason} {}",
                at.look.0,
                at.look.1,
                u8::from(at.bed),
                u8::from(at.anchor),
                at.dim.key()
            )
        });
        let mut it = reply.as_deref().unwrap_or("").split_whitespace();
        let f: Vec<f64> = it.by_ref().take(5).filter_map(|v| v.parse().ok()).collect();
        if let [x, y, z, yaw, pitch] = f[..] {
            at.pos = [x, y, z];
            at.look = (yaw as f32, pitch as f32);
            // Точка в другом мире плагина (`setRespawnLocation`).
            if let Some(dim) = it
                .next()
                .and_then(Dimension::from_key)
                .filter(|d| self.dims.contains_key(d))
            {
                at.dim = dim;
            }
        }
    }

    /// Якорь в точке игрока: после возрождения у него звук разрядки.
    pub(super) fn anchor_at_spawn(&self, uuid: Uuid) -> Option<[i32; 3]> {
        let point = self
            .spawn_points
            .lock()
            .unwrap()
            .get(&uuid)
            .copied()
            .flatten()?;
        with_dim(point.dim, || {
            self.block(point.pos)
                .is_some_and(|s| self.state_name(s) == ANCHOR)
                .then_some(point.pos)
        })
    }

    /// `RespawnAnchorBlock.useWithoutItem`.
    pub(super) fn use_anchor(&self, uuid: Uuid, pos: [i32; 3]) -> AnchorUse {
        let Some((_, charge)) = self.anchor_charge(pos) else {
            return AnchorUse::Pass;
        };
        if charge == 0 {
            return AnchorUse::Pass;
        }
        let dim = self.active_dim();
        if dim != Dimension::Nether {
            self.explode_anchor(pos);
            return AnchorUse::Exploded;
        }
        let same = self
            .spawn_points
            .lock()
            .unwrap()
            .get(&uuid)
            .copied()
            .flatten()
            .is_some_and(|p| p.dim == dim && p.pos == pos);
        if same {
            return AnchorUse::Same;
        }
        if self
            .set_spawn_event(uuid, "RESPAWN_ANCHOR", pos, 0.0, false, true)
            .is_none()
        {
            return AnchorUse::Same;
        }
        let mut points = self.spawn_points.lock().unwrap();
        points.insert(
            uuid,
            Some(SpawnPoint {
                dim,
                pos,
                angle: [0.0, 0.0],
                forced: false,
            }),
        );
        drop(points);
        self.block_sound(
            None,
            "minecraft:block.respawn_anchor.set_spawn",
            pos,
            1.0,
            1.0,
        );
        AnchorUse::Set
    }

    /// `RespawnAnchorBlock.explode`: блок убран без дропа, взрыв 5 с огнём.
    /// Вода рядом, которая хлынет в яму, гасит лучи в клетке якоря.
    fn explode_anchor(&self, pos: [i32; 3]) {
        let water_at = |p: [i32; 3]| {
            self.block(p)
                .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
                .filter(|f| f.kind == crate::fluids::Kind::Water)
        };
        // `isWaterThatWouldFlow`: источник или уровень ≥ 2 без воды под ним.
        let would_flow = |p: [i32; 3]| {
            water_at(p).is_some_and(|f| {
                f.source || (f.amount >= 2 && water_at([p[0], p[1] - 1, p[2]]).is_none())
            })
        };
        let near = [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1]]
            .iter()
            .any(|d| would_flow([pos[0] + d[0], pos[1], pos[2] + d[2]]));
        let shield = near || water_at([pos[0], pos[1] + 1, pos[2]]).is_some();
        self.set_block_entity(pos, None);
        self.set_block(pos, AIR);
        self.wake_near(pos);
        let center = pos.map(|v| v as f64 + 0.5);
        self.explode_bad_respawn(center, 5.0, false, true, shield.then_some(pos));
    }

    /// `BedBlock.destroyOnUse`: обе половины убраны, взрыв 5 с огнём в изголовье.
    pub(super) fn explode_bed(&self, head: [i32; 3], foot: [i32; 3]) {
        for p in [head, foot] {
            self.wake_bed(p);
            self.set_block_entity(p, None);
            self.set_block(p, AIR);
        }
        let mut touched = crate::redstone::near(head).to_vec();
        touched.extend_from_slice(&crate::redstone::near(foot));
        self.redstone_update(&touched);
        let center = head.map(|v| v as f64 + 0.5);
        self.explode_bad_respawn(center, 5.0, false, true, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchor_offsets_follow_vanilla_order() {
        let all: Vec<_> = anchor_offsets().collect();
        assert_eq!(all.len(), 25);
        assert_eq!(all[0], [0, 0, -1]);
        assert_eq!(all[8], [0, -1, -1]);
        assert_eq!(all[16], [0, 1, -1]);
        assert_eq!(all[24], [0, 1, 0]);
    }

    #[test]
    fn spawn_square_stays_inside_the_radius() {
        assert_eq!(spawn_square(0, 10, 4), 0);
        assert_eq!(spawn_square(10, 3, 100), spawn_square(3, 3, 100));
        assert_eq!(spawn_square(10, 100, 0), -10);
        assert_eq!(spawn_square(10, 100, 10), 0);
        assert_eq!(spawn_square(10, 100, 20), 10);
        assert_eq!(spawn_square(10, 100, -1), 10);
    }

    #[test]
    fn look_at_faces_the_block() {
        // Игрок к западу от блока смотрит на восток (−90).
        assert!((look_at_yaw([-0.5, 64.0, 0.5], [0, 64, 0]) + 90.0).abs() < 1e-3);
        // К северу (меньше z) — на юг (0).
        assert!(look_at_yaw([0.5, 64.0, -0.5], [0, 64, 0]).abs() < 1e-3);
    }
}
