//! Сундуки: пары и медные.

use super::*;

/// `CopperChestBlock.getFromCopperBlock`: блок меди → сундук той же
/// окисленности (включая вощёные варианты).
pub(super) fn copper_chest_of(name: &str) -> Option<&'static str> {
    Some(match name {
        "minecraft:copper_block" => "minecraft:copper_chest",
        "minecraft:exposed_copper" => "minecraft:exposed_copper_chest",
        "minecraft:weathered_copper" => "minecraft:weathered_copper_chest",
        "minecraft:oxidized_copper" => "minecraft:oxidized_copper_chest",
        "minecraft:waxed_copper_block" => "minecraft:waxed_copper_chest",
        "minecraft:waxed_exposed_copper" => "minecraft:waxed_exposed_copper_chest",
        "minecraft:waxed_weathered_copper" => "minecraft:waxed_weathered_copper_chest",
        "minecraft:waxed_oxidized_copper" => "minecraft:waxed_oxidized_copper_chest",
        _ => return None,
    })
}

/// Свойства сундука: ловушка, `facing` (N0 E1 S2 W3), `type`, `waterlogged`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChestState {
    pub trapped: bool,
    /// 0 — обычный сундук; 1..=4 — медь от новой до окисленной;
    /// 5..=8 — те же стадии, покрытые воском.
    pub copper: u8,
    pub facing: u8,
    pub kind: u8,
    pub waterlogged: bool,
}

pub const CHEST_SINGLE: u8 = 0;

pub const CHEST_LEFT: u8 = 1;

pub const CHEST_RIGHT: u8 = 2;

#[chunkwake_units::own_unit]
impl ChestState {
    pub(super) fn same_family(self, other: Self) -> bool {
        if self.copper != 0 || other.copper != 0 {
            self.copper != 0 && other.copper != 0
        } else {
            self.trapped == other.trapped
        }
    }

    /// `ChestBlock.getConnectedDirection`.
    pub(super) fn connected(self) -> u8 {
        if self.kind == CHEST_LEFT {
            (self.facing + 1) % 4
        } else {
            (self.facing + 3) % 4
        }
    }
}

pub(super) fn is_copper_chest(name: &str) -> bool {
    matches!(
        name,
        "minecraft:copper_chest"
            | "minecraft:exposed_copper_chest"
            | "minecraft:weathered_copper_chest"
            | "minecraft:oxidized_copper_chest"
            | "minecraft:waxed_copper_chest"
            | "minecraft:waxed_exposed_copper_chest"
            | "minecraft:waxed_weathered_copper_chest"
            | "minecraft:waxed_oxidized_copper_chest"
    )
}

#[own_unit]
impl PlayPlan {
    pub(super) fn chest_at(&self, pos: [i32; 3]) -> Option<ChestState> {
        self.survival.chests.get(&self.block(pos)?).copied()
    }

    /// Смена стадии медного сундука сохраняет обе блок-сущности и их инвентари.
    pub(super) fn set_copper_chest(&self, pos: [i32; 3], copper: u8) -> bool {
        let Some(c) = self.chest_at(pos).filter(|c| c.copper != 0) else {
            return false;
        };
        let mut positions = vec![pos];
        if let Some((other, _)) = self.chest_partner(pos) {
            positions.push(other);
        }
        for p in positions {
            let Some(current) = self.chest_at(p) else {
                continue;
            };
            let Some(&next) = self
                .survival
                .chest_states
                .get(&ChestState { copper, ..current })
            else {
                continue;
            };
            self.set_block(p, next);
            self.redstone_update(&crate::redstone::around(p));
        }
        c.copper != copper
    }

    /// Случайные тики: три позиции на секцию за тик, затем шанс
    /// `ChangeOverTimeBlock` 0.05688889. Блок-сущности дают точный список
    /// сундуков даже для чанков, загруженных из региона и структур.
    pub(super) fn tick_copper_chests(&self) {
        let speed = self.vars.number("random_tick_speed").max(0);
        if speed == 0 {
            return;
        }
        let chance = 1.0 - (1.0_f32 - 0.05688889 / 4096.0).powi(speed.min(i32::MAX as i64) as i32);
        let simulated = self.block_ticking_set();
        let candidates: Vec<_> = {
            let world = self.dim_state().edited.read().unwrap();
            simulated
                .iter()
                .filter_map(|key| world.get(key))
                .flat_map(|(column, _)| {
                    column
                        .block_entities
                        .iter()
                        .filter(|(_, be)| be.id == "minecraft:chest")
                        .map(|(pos, _)| *pos)
                })
                .collect()
        };
        for pos in candidates {
            if rand::random::<f32>() >= chance {
                continue;
            }
            let Some(chest) = self.chest_at(pos).filter(|c| (1..=3).contains(&c.copper)) else {
                continue;
            };
            if self.weathering_advances(pos, chest.copper) {
                self.set_copper_chest(pos, chest.copper + 1);
            }
        }
    }

    /// Вторая половина двойного сундука и `true`, если `pos` — правая (первая) половина.
    pub(super) fn chest_partner(&self, pos: [i32; 3]) -> Option<([i32; 3], bool)> {
        let c = self.chest_at(pos).filter(|c| c.kind != CHEST_SINGLE)?;
        let other = offset(pos, c.connected());
        let o = self.chest_at(other)?;
        (o.same_family(c) && o.facing == c.facing && o.kind == 3 - c.kind)
            .then_some((other, c.kind == CHEST_RIGHT))
    }

    /// `ChestBlock.getStateForPlacement`: смотрит на игрока, цепляется к соседу.
    pub(super) fn chest_placement(
        &self,
        pos: [i32; 3],
        c: ChestState,
        yaw: f32,
        face: i32,
        sneaking: bool,
    ) -> u32 {
        // `Direction.fromYRot`: юг, запад, север, восток → N0 E1 S2 W3.
        let look = [2u8, 3, 0, 1][((yaw / 90.0 + 0.5).floor() as i32 & 3) as usize];
        let mut facing = (look + 2) % 4;
        let mut kind = CHEST_SINGLE;
        let partner = |dir: u8| {
            self.chest_at(offset(pos, dir))
                .filter(|o| o.same_family(c) && o.kind == CHEST_SINGLE)
                .map(|o| o.facing)
        };
        let clicked = match face {
            2 => Some(0u8),
            5 => Some(1),
            3 => Some(2),
            4 => Some(3),
            _ => None,
        };
        if let Some(cf) = clicked.filter(|_| sneaking)
            && let Some(d) = partner((cf + 2) % 4)
            && d % 2 != cf % 2
        {
            facing = d;
            kind = if (d + 3) % 4 == (cf + 2) % 4 {
                CHEST_RIGHT
            } else {
                CHEST_LEFT
            };
        }
        if kind == CHEST_SINGLE && !sneaking {
            if partner((facing + 1) % 4) == Some(facing) {
                kind = CHEST_LEFT;
            } else if partner((facing + 3) % 4) == Some(facing) {
                kind = CHEST_RIGHT;
            }
        }
        let mut want = ChestState { facing, kind, ..c };
        if kind != CHEST_SINGLE
            && c.copper != 0
            && let Some(o) = self.chest_at(offset(pos, want.connected()))
        {
            let stage = (c.copper - 1) % 4;
            let other_stage = (o.copper - 1) % 4;
            let waxed = c.copper > 4 && o.copper > 4;
            want.copper = 1 + stage.min(other_stage) + if waxed { 4 } else { 0 };
        }
        self.survival
            .chest_states
            .get(&want)
            .copied()
            .unwrap_or_else(|| {
                self.survival
                    .chest_states
                    .get(&ChestState {
                        kind: CHEST_SINGLE,
                        ..want
                    })
                    .copied()
                    .unwrap_or(0)
            })
    }

    /// Поставленный двойной сундук: сосед становится второй половиной (`updateShape`).
    pub(super) fn link_chest(&self, pos: [i32; 3], state: u32) {
        let Some(c) = self
            .survival
            .chests
            .get(&state)
            .copied()
            .filter(|c| c.kind != CHEST_SINGLE)
        else {
            return;
        };
        let other = offset(pos, c.connected());
        if let Some(o) = self.chest_at(other)
            && let Some(&s) = self.survival.chest_states.get(&ChestState {
                kind: 3 - c.kind,
                copper: if c.copper != 0 { c.copper } else { o.copper },
                ..o
            })
        {
            self.set_block(other, s);
        }
    }

    /// Сломанная половина: оставшаяся становится одиночной.
    pub(super) fn unlink_chest(&self, pos: [i32; 3], old: u32) {
        let Some(c) = self
            .survival
            .chests
            .get(&old)
            .copied()
            .filter(|c| c.kind != CHEST_SINGLE)
        else {
            return;
        };
        let other = offset(pos, c.connected());
        if let Some(o) = self
            .chest_at(other)
            .filter(|o| o.kind == 3 - c.kind && o.facing == c.facing)
            && let Some(&s) = self.survival.chest_states.get(&ChestState {
                kind: CHEST_SINGLE,
                ..o
            })
        {
            self.set_block(other, s);
        }
    }
}
