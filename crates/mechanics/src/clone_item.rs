//! Какой предмет даёт средняя кнопка по блоку (`Block.getCloneItemStack`).

/// Имя предмета блока `name`; `None` — у блока предмета нет. `sticky` — у
/// поршня и его головки `type=sticky`.
pub fn clone_item(name: &str, sticky: bool) -> Option<String> {
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    let item = match short {
        "air" | "cave_air" | "void_air" | "water" | "lava" | "bubble_column" | "fire"
        | "soul_fire" | "moving_piston" | "nether_portal" | "end_portal" | "end_gateway"
        | "frosted_ice" => return None,
        "piston_head" if sticky => "sticky_piston",
        "piston_head" => "piston",
        "redstone_wire" => "redstone",
        "tripwire" => "string",
        "wheat" => "wheat_seeds",
        "carrots" => "carrot",
        "potatoes" => "potato",
        "beetroots" => "beetroot_seeds",
        "torchflower_crop" => "torchflower_seeds",
        "pitcher_crop" => "pitcher_pod",
        "cocoa" => "cocoa_beans",
        "melon_stem" | "attached_melon_stem" => "melon_seeds",
        "pumpkin_stem" | "attached_pumpkin_stem" => "pumpkin_seeds",
        "sweet_berry_bush" => "sweet_berries",
        "cave_vines" | "cave_vines_plant" => "glow_berries",
        "kelp_plant" => "kelp",
        "weeping_vines_plant" => "weeping_vines",
        "twisting_vines_plant" => "twisting_vines",
        "tall_seagrass" => "seagrass",
        "bamboo_sapling" => "bamboo",
        "big_dripleaf_stem" => "big_dripleaf",
        "powder_snow" => "powder_snow_bucket",
        "water_cauldron" | "lava_cauldron" | "powder_snow_cauldron" => "cauldron",
        "potted_azalea_bush" => "azalea",
        "potted_flowering_azalea_bush" => "flowering_azalea",
        "wall_torch" => "torch",
        _ if short.ends_with("candle_cake") => "cake",
        _ => {
            let plain = short.strip_prefix("potted_").unwrap_or(short);
            // Настенные таблички, факелы, знамёна, головы и кораллы.
            return Some(format!("minecraft:{}", plain.replace("_wall_", "_")));
        }
    };
    Some(format!("minecraft:{item}"))
}

#[cfg(test)]
mod tests {
    use super::clone_item;

    #[test]
    fn blocks_without_own_item() {
        let of = |b: &str| clone_item(&format!("minecraft:{b}"), false);
        for (block, item) in [
            ("stone", "stone"),
            ("cobblestone_wall", "cobblestone_wall"),
            ("redstone_wire", "redstone"),
            ("oak_wall_hanging_sign", "oak_hanging_sign"),
            ("redstone_wall_torch", "redstone_torch"),
            ("zombie_wall_head", "zombie_head"),
            ("tube_coral_wall_fan", "tube_coral_fan"),
            ("potted_poppy", "poppy"),
            ("white_candle_cake", "cake"),
            ("piston_head", "piston"),
            ("attached_melon_stem", "melon_seeds"),
        ] {
            assert_eq!(of(block), Some(format!("minecraft:{item}")), "{block}");
        }
        assert_eq!(of("water"), None);
        assert_eq!(of("nether_portal"), None);
        assert_eq!(
            clone_item("minecraft:piston_head", true).as_deref(),
            Some("minecraft:sticky_piston")
        );
    }

    /// У каждого блока данных найденный предмет действительно есть в реестре.
    #[test]
    fn every_block_gives_known_item() {
        let Ok(root) = std::env::var("CHUNKWAKE_DATA") else {
            return;
        };
        let read = |f: &str| -> serde_json::Value {
            let text = std::fs::read_to_string(format!("{root}/reports/{f}")).unwrap();
            serde_json::from_str(&text).unwrap()
        };
        let items = &read("registries.json")["minecraft:item"]["entries"];
        let missing: Vec<String> = read("blocks.json")
            .as_object()
            .unwrap()
            .keys()
            .filter_map(|b| clone_item(b, false).map(|i| (b, i)))
            .filter(|(_, i)| items.get(i.as_str()).is_none())
            .map(|(b, i)| format!("{b} -> {i}"))
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
}
