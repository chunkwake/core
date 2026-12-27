//! Правила случайных тиков растений и листвы.

pub fn age_limit(name: &str) -> Option<u8> {
    match name {
        "minecraft:wheat"
        | "minecraft:carrots"
        | "minecraft:potatoes"
        | "minecraft:pumpkin_stem"
        | "minecraft:melon_stem" => Some(7),
        "minecraft:beetroots" | "minecraft:nether_wart" | "minecraft:sweet_berry_bush" => Some(3),
        "minecraft:cocoa" => Some(2),
        "minecraft:cactus" | "minecraft:sugar_cane" => Some(15),
        "minecraft:torchflower_crop" => Some(2),
        _ => None,
    }
}

pub fn random_tick_candidate(name: &str) -> bool {
    age_limit(name).is_some()
        || name.ends_with("_leaves")
        || climbing_tip(name).is_some()
        || tree_wood(name).is_some()
        || matches!(
            name,
            "minecraft:bamboo"
                | "minecraft:bamboo_sapling"
                | "minecraft:brown_mushroom"
                | "minecraft:red_mushroom"
                | "minecraft:pitcher_crop"
                | "minecraft:potted_open_eyeblossom"
                | "minecraft:potted_closed_eyeblossom"
                | "minecraft:farmland"
                | "minecraft:grass_block"
                | "minecraft:mycelium"
                | "minecraft:vine"
                | "minecraft:pointed_dripstone"
                | "minecraft:sulfur_spike"
                | "minecraft:icicle"
                | "minecraft:crimson_nylium"
                | "minecraft:warped_nylium"
                | "minecraft:snow"
                | "minecraft:ice"
                | "minecraft:open_eyeblossom"
                | "minecraft:closed_eyeblossom"
                | "minecraft:turtle_egg"
                | "minecraft:dried_ghast"
        )
}

/// `gameplay/eyeblossom_open` таймлайна `day`: ключевые кадры `12600 → true`
/// и `23401 → false`, булево значение держится до следующего кадра.
pub fn eyeblossom_open_at(day_time: i64) -> bool {
    (12600..23401).contains(&day_time.rem_euclid(24000))
}

/// `gameplay/turtle_egg_hatch_chance` таймлайна `day`: перед рассветом
/// (21062–21904) яйцо трескается каждым случайным тиком, иначе в 0.002.
pub fn turtle_hatch_chance(day_time: i64) -> f32 {
    if (21062..21905).contains(&day_time.rem_euclid(24000)) {
        1.0
    } else {
        0.002
    }
}

pub fn tree_wood(name: &str) -> Option<&str> {
    match name {
        "minecraft:oak_sapling" => Some("oak"),
        "minecraft:spruce_sapling" => Some("spruce"),
        "minecraft:birch_sapling" => Some("birch"),
        "minecraft:jungle_sapling" => Some("jungle"),
        "minecraft:acacia_sapling" => Some("acacia"),
        "minecraft:dark_oak_sapling" => Some("dark_oak"),
        "minecraft:cherry_sapling" => Some("cherry"),
        "minecraft:pale_oak_sapling" => Some("pale_oak"),
        "minecraft:poplar_sapling" => Some("poplar"),
        "minecraft:mangrove_propagule" => Some("mangrove"),
        _ => None,
    }
}

/// Растущая верхушка: оставляет стебель и направление роста.
pub fn climbing_tip(name: &str) -> Option<(&'static str, i32)> {
    match name {
        "minecraft:kelp" => Some(("minecraft:kelp_plant", 1)),
        "minecraft:twisting_vines" => Some(("minecraft:twisting_vines_plant", 1)),
        "minecraft:weeping_vines" => Some(("minecraft:weeping_vines_plant", -1)),
        "minecraft:cave_vines" => Some(("minecraft:cave_vines_plant", -1)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn age_limits() {
        for name in ["wheat", "carrots", "potatoes", "melon_stem", "pumpkin_stem"] {
            assert_eq!(age_limit(&format!("minecraft:{name}")), Some(7));
        }
        for name in ["beetroots", "nether_wart", "sweet_berry_bush"] {
            assert_eq!(age_limit(&format!("minecraft:{name}")), Some(3));
        }
        assert_eq!(age_limit("minecraft:cocoa"), Some(2));
        assert_eq!(age_limit("minecraft:cactus"), Some(15));
        assert_eq!(age_limit("minecraft:sugar_cane"), Some(15));
    }

    #[test]
    fn turtle_eggs_crack_before_dawn() {
        assert_eq!(turtle_hatch_chance(21061), 0.002);
        assert_eq!(turtle_hatch_chance(21062), 1.0);
        assert_eq!(turtle_hatch_chance(24000 * 2 + 21904), 1.0);
        assert_eq!(turtle_hatch_chance(21905), 0.002);
    }

    #[test]
    fn climbing_tips_keep_direction_and_stem() {
        assert_eq!(
            climbing_tip("minecraft:kelp"),
            Some(("minecraft:kelp_plant", 1))
        );
        assert_eq!(
            climbing_tip("minecraft:twisting_vines"),
            Some(("minecraft:twisting_vines_plant", 1))
        );
        assert_eq!(
            climbing_tip("minecraft:weeping_vines"),
            Some(("minecraft:weeping_vines_plant", -1))
        );
        assert_eq!(
            climbing_tip("minecraft:cave_vines"),
            Some(("minecraft:cave_vines_plant", -1))
        );
        assert!(climbing_tip("minecraft:vine").is_none());
        assert!(random_tick_candidate("minecraft:vine"));
        // Ягоды зреют только на новой верхушке, стебель не тикает.
        assert!(!random_tick_candidate("minecraft:cave_vines_plant"));
        assert!(random_tick_candidate("minecraft:pitcher_crop"));
        assert!(random_tick_candidate("minecraft:bamboo_sapling"));
        assert!(random_tick_candidate("minecraft:brown_mushroom"));
        assert!(random_tick_candidate("minecraft:closed_eyeblossom"));
        assert!(random_tick_candidate("minecraft:turtle_egg"));
        assert!(!eyeblossom_open_at(12599));
        assert!(eyeblossom_open_at(12600));
        assert!(eyeblossom_open_at(23400));
        assert!(!eyeblossom_open_at(23401));
        assert!(eyeblossom_open_at(24000 * 3 + 18000));
        assert!(eyeblossom_open_at(-1000)); // 23000
    }

    #[test]
    fn tree_saplings_cover_version_263_species() {
        for wood in [
            "oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "cherry", "pale_oak",
            "poplar",
        ] {
            assert_eq!(tree_wood(&format!("minecraft:{wood}_sapling")), Some(wood));
        }
        assert_eq!(tree_wood("minecraft:mangrove_propagule"), Some("mangrove"));
    }
}
