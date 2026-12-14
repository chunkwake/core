//! `FallingBlockEntity`: падение под гравитацией и установка блока.

use super::*;

const GRAVITY: f64 = 0.04;
const DRAG: f64 = 0.98;
const LIFETIME: u32 = 600;

/// Один падающий блок. `pos` — нижняя точка сущности.
#[derive(Clone, Copy, Debug)]
pub struct FallingBlock {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub state: u32,
    pub age: u32,
}

impl FallingBlock {
    pub fn new(pos: [f64; 3], state: u32) -> Self {
        Self {
            pos,
            vel: [0.0; 3],
            state,
            age: 0,
        }
    }
}

impl PlayPlan {
    /// `World.spawnEntity(FALLING_BLOCK)`: состояние блока в точке спавна
    /// (`CraftEntityTypes` берёт `getBlockState(BlockPos.containing(...))`).
    pub(super) fn summon_falling_block(&self, pos: [f64; 3]) -> Option<i32> {
        let state = self.block([
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ])?;
        Some(self.add_falling_block(pos, state))
    }

    fn falling_entity_type(&self) -> i32 {
        self.survival
            .entity_types
            .get("minecraft:falling_block")
            .copied()
            .unwrap_or_default()
    }

    fn falling_packets(&self, id: i32, fb: &falling::FallingBlock) -> Vec<Vec<u8>> {
        vec![play::add_entity_moving(
            self.ids.add_entity,
            id,
            Uuid::from_u128(id as u128),
            self.falling_entity_type(),
            fb.pos,
            fb.vel,
            0.0,
            0.0,
            fb.state as i32,
        )]
    }

    fn add_falling_block(&self, pos: [f64; 3], state: u32) -> i32 {
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        let fb = falling::FallingBlock::new(pos, state);
        let range = self.tracking_range(self.falling_entity_type());
        self.sim().falling_blocks.lock().unwrap().insert(id, fb);
        self.mark_work();
        self.hub
            .spawn_tracked(Tracked { id, pos, range }, self.falling_packets(id, &fb));
        id
    }

    /// Пакеты падающего блока для нового зрителя.
    pub(super) fn falling_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let blocks = self.sim().falling_blocks.lock().unwrap();
        let fb = blocks.get(&id)?;
        Some(self.falling_packets(id, fb))
    }

    /// `FallingBlockEntity.tick`: гравитация, посадка на опору и установка
    /// состояния блока. Горизонтальная скорость у спавна нулевая.
    pub(super) fn tick_falling_blocks(&self) {
        let min_y = self.min_y();
        let dim = self.active_dim();
        let mut placed = Vec::new();
        let mut broken = Vec::new();
        let mut gone = Vec::new();
        let mut moves = Vec::new();
        {
            let mut blocks = self.sim().falling_blocks.lock().unwrap();
            for (&id, fb) in blocks.iter_mut() {
                fb.age += 1;
                fb.vel[1] = (fb.vel[1] - GRAVITY) * DRAG;
                fb.vel[0] *= DRAG;
                fb.vel[2] *= DRAG;
                let next_y = fb.pos[1] + fb.vel[1];
                let bx = fb.pos[0].floor() as i32;
                let bz = fb.pos[2].floor() as i32;
                // `FrogspawnBlock.entityInside`: падающий блок ломает икру.
                let cell = [bx, fb.pos[1].floor() as i32, bz];
                if self
                    .block(cell)
                    .is_some_and(|s| self.state_name(s) == "minecraft:frogspawn")
                {
                    broken.push(cell);
                }
                let mut support = None;
                let mut y = fb.pos[1].floor() as i32;
                while y >= min_y {
                    if self
                        .block([bx, y, bz])
                        .is_some_and(|s| self.survival.placement.solid(s))
                    {
                        support = Some(y + 1);
                        break;
                    }
                    y -= 1;
                }
                if let Some(top) = support
                    && next_y <= top as f64 + 0.001
                {
                    let target = [bx, top, bz];
                    if self
                        .block(target)
                        .is_none_or(|s| self.fluid_replaceable_of(s))
                    {
                        placed.push((target, fb.state));
                    }
                    gone.push(id);
                    continue;
                }
                fb.pos[1] = next_y;
                if next_y < min_y as f64 - 64.0 || fb.age > LIFETIME {
                    gone.push(id);
                    continue;
                }
                moves.push((id, fb.pos));
            }
            for id in &gone {
                blocks.remove(id);
            }
        }
        for (pos, state) in placed {
            self.set_block(pos, state);
        }
        if let Some(air) = self.survival.block_defaults.get("minecraft:air").copied() {
            for pos in broken {
                self.set_block(pos, air);
            }
        }
        for (id, pos) in moves {
            self.hub.send_in(
                dim,
                play::teleport_entity(self.ids.teleport_entity, id, pos, 0.0, 0.0, false),
            );
        }
        if !gone.is_empty() {
            self.hub.remove_tracked(&gone);
        }
    }
}
