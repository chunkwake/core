//! Сушёный гаст (`DriedGhastBlock`): в воде размокает и оживает детёнышем.

use super::*;
use chunkwake_units::own_unit;

pub(super) const NAME: &str = "minecraft:dried_ghast";

/// `DriedGhastBlock.HYDRATION_TICK_DELAY`.
const SOAK: u64 = 5000;

/// `Direction.getYRot`.
fn facing_yaw(facing: Option<&str>) -> f32 {
    match facing {
        Some("west") => 90.0,
        Some("north") => 180.0,
        Some("east") => 270.0,
        _ => 0.0,
    }
}

#[own_unit]
impl PlayPlan {
    fn hydration(&self, state: u32) -> u8 {
        self.survival
            .placement
            .prop(state, "hydration")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    }

    fn soaked(&self, state: u32) -> bool {
        self.survival.placement.prop(state, "waterlogged") == Some("true")
    }

    /// `DriedGhastBlock.randomTick`: заводит часы на 5000 тиков.
    pub(super) fn soak_dried_ghast(&self, pos: [i32; 3], state: u32) {
        if (self.soaked(state) || self.hydration(state) > 0)
            && !self.sim().redstone_ticks.lock().unwrap().contains(pos)
        {
            self.schedule(pos, SOAK);
        }
    }

    /// `setPlacedBy` и `placeLiquid`: звук слышит и тот, кто ставит.
    pub(super) fn dried_ghast_placed(&self, pos: [i32; 3], state: u32) {
        let sound = if self.soaked(state) {
            "minecraft:block.dried_ghast.place_in_water"
        } else {
            "minecraft:block.dried_ghast.place"
        };
        self.block_sound(None, sound, pos, 1.0, 1.0);
    }

    /// `DriedGhastBlock.tick`: в воде влажность растёт до 3, следующий срок
    /// оживляет гаста; на суше влажность падает.
    pub(super) fn dried_ghast_tick(&self, pos: [i32; 3], state: u32) {
        let level = self.hydration(state);
        let turned = |level: u8| {
            self.survival
                .placement
                .with_prop(state, "hydration", &level.to_string())
        };
        let center = pos.map(|c| f64::from(c) + 0.5);
        if !self.soaked(state) {
            if let Some(dry) = level.checked_sub(1).and_then(turned) {
                self.set_block(pos, dry);
                self.emit_vibration(center, "minecraft:block_change");
            }
            return;
        }
        if level < 3 {
            if let Some(wet) = turned(level + 1)
                && self.grow_block(pos, wet)
            {
                self.block_sound(
                    None,
                    "minecraft:block.dried_ghast.transition",
                    pos,
                    1.0,
                    1.0,
                );
                self.emit_vibration(center, "minecraft:block_change");
            }
            return;
        }
        let water = self.fluid_state(Some(crate::fluids::Fluid::source(
            crate::fluids::Kind::Water,
        )));
        if !self.fade_block(pos, water) {
            return;
        }
        let at = [center[0], f64::from(pos[1]), center[2]];
        let yaw = facing_yaw(self.survival.placement.prop(state, "facing"));
        self.spawn_mob_with(
            crate::mobs::Species::HappyGhast,
            at,
            yaw,
            true,
            Some("REHYDRATION"),
            |_| {},
        );
        self.play_sound(
            None,
            "minecraft:entity.ghastling.spawn",
            crate::sounds::BLOCKS,
            at,
            1.0,
            1.0,
        );
    }
}
