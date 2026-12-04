//! Rules shared by farmland hydration and landing on farmland.

/// Water may hydrate farmland from four blocks away at its level or one above.
pub fn hydrated(pos: [i32; 3], raining: bool, mut water: impl FnMut([i32; 3]) -> bool) -> bool {
    if raining {
        return true;
    }
    for dx in -4..=4 {
        for dz in -4..=4 {
            for dy in 0..=1 {
                if water([pos[0] + dx, pos[1] + dy, pos[2] + dz]) {
                    return true;
                }
            }
        }
    }
    false
}

/// Vanilla's landing chance rises from zero at half a block to certainty at 1.5.
pub fn trample_chance(fall: f64) -> f64 {
    (fall - 0.5).clamp(0.0, 1.0)
}

/// `BlockTags.MAINTAINS_FARMLAND`: урожай/стебли, `torchflower`,
/// `moving_piston` и калитки/ворота. Грядка под таким блоком не превращается
/// в землю.
pub fn maintains_farmland(name: &str) -> bool {
    matches!(
        name,
        "minecraft:wheat"
            | "minecraft:carrots"
            | "minecraft:potatoes"
            | "minecraft:beetroots"
            | "minecraft:melon_stem"
            | "minecraft:pumpkin_stem"
            | "minecraft:attached_melon_stem"
            | "minecraft:attached_pumpkin_stem"
            | "minecraft:torchflower_crop"
            | "minecraft:torchflower"
            | "minecraft:pitcher_crop"
            | "minecraft:moving_piston"
    ) || name.ends_with("_fence_gate")
}

/// `CropBlock`/`StemBlock`/`PitcherCropBlock`: растению нужна грядка под
/// ногами (не просто «блок из тега» — цветок `torchflower` и калитка стоят
/// и на земле).
pub fn needs_farmland_support(name: &str) -> bool {
    matches!(
        name,
        "minecraft:wheat"
            | "minecraft:carrots"
            | "minecraft:potatoes"
            | "minecraft:beetroots"
            | "minecraft:melon_stem"
            | "minecraft:pumpkin_stem"
            | "minecraft:attached_melon_stem"
            | "minecraft:attached_pumpkin_stem"
            | "minecraft:torchflower_crop"
            | "minecraft:pitcher_crop"
    )
}

/// `FarmlandBlock.canSurvive`: солидный блок сверху, не входящий в
/// `#maintains_farmland`, губит грядку.
pub fn farmland_cover_breaks(solid: bool, name: &str) -> bool {
    solid && !maintains_farmland(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_hydrates_only_inside_the_four_block_radius_and_two_levels() {
        let pos = [0, 64, 0];
        assert!(hydrated(pos, false, |p| p == [4, 65, -4]));
        assert!(!hydrated(pos, false, |p| p == [5, 64, 0]));
        assert!(!hydrated(pos, false, |p| p == [0, 63, 0]));
        assert!(hydrated(pos, true, |_| false));
    }

    #[test]
    fn landing_chance_ignores_short_falls() {
        assert_eq!(trample_chance(0.5), 0.0);
        assert_eq!(trample_chance(1.0), 0.5);
        assert_eq!(trample_chance(1.5), 1.0);
    }

    #[test]
    fn planted_crops_keep_dry_farmland() {
        assert!(maintains_farmland("minecraft:wheat"));
        assert!(maintains_farmland("minecraft:attached_melon_stem"));
        // `#maintains_farmland` 26.3: цветок и калитка тоже держат грядку.
        assert!(maintains_farmland("minecraft:torchflower"));
        assert!(maintains_farmland("minecraft:oak_fence_gate"));
        assert!(maintains_farmland("minecraft:moving_piston"));
        assert!(!maintains_farmland("minecraft:grass_block"));
        assert!(!maintains_farmland("minecraft:dirt"));
    }

    #[test]
    fn only_crops_need_farmland_support() {
        assert!(needs_farmland_support("minecraft:wheat"));
        assert!(needs_farmland_support("minecraft:pitcher_crop"));
        assert!(needs_farmland_support("minecraft:attached_pumpkin_stem"));
        // Цветок и калитка стоят и без грядки.
        assert!(!needs_farmland_support("minecraft:torchflower"));
        assert!(!needs_farmland_support("minecraft:oak_fence_gate"));
        assert!(!needs_farmland_support("minecraft:grass_block"));
    }

    #[test]
    fn solid_cover_turns_farmland_to_dirt() {
        assert!(farmland_cover_breaks(true, "minecraft:stone"));
        assert!(farmland_cover_breaks(true, "minecraft:dirt"));
        assert!(!farmland_cover_breaks(true, "minecraft:wheat"));
        assert!(!farmland_cover_breaks(true, "minecraft:oak_fence_gate"));
        assert!(!farmland_cover_breaks(false, "minecraft:stone"));
    }
}
