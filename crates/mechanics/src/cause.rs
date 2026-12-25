//! Причины урона Bukkit.

/// `CraftEventFactory.handleEntityDamageEvent`: причина Bukkit по типу урона.
pub fn bukkit_cause(kind: &str, blamed: bool) -> &'static str {
    match kind.trim_start_matches("minecraft:") {
        "arrow" | "trident" | "mob_projectile" | "fireball" | "wind_charge" | "wither_skull"
        | "thrown" | "spit" => "PROJECTILE",
        "explosion" | "player_explosion" if blamed => "ENTITY_EXPLOSION",
        "fireworks" => "ENTITY_EXPLOSION",
        "explosion" | "player_explosion" | "bad_respawn_point" => "BLOCK_EXPLOSION",
        "sweep" => "ENTITY_SWEEP_ATTACK",
        "mob_attack" | "player_attack" | "mob_attack_no_aggro" | "sting" | "mace_smash" => {
            "ENTITY_ATTACK"
        }
        "fall" | "ender_pearl" | "stalagmite" => "FALL",
        "in_fire" => "FIRE",
        "on_fire" => "FIRE_TICK",
        "melting" => "MELTING",
        "lava" => "LAVA",
        "hot_floor" => "HOT_FLOOR",
        "campfire" => "CAMPFIRE",
        "cactus" | "sweet_berry_bush" => "CONTACT",
        "drown" => "DROWNING",
        "dry_out" => "DRYOUT",
        "freeze" => "FREEZE",
        "cramming" => "CRAMMING",
        "lightning_bolt" => "LIGHTNING",
        "in_wall" => "SUFFOCATION",
        "fly_into_wall" => "FLY_INTO_WALL",
        "falling_block" | "falling_anvil" | "falling_stalactite" => "FALLING_BLOCK",
        "poison" => "POISON",
        "magic" | "indirect_magic" => "MAGIC",
        "wither" => "WITHER",
        "thorns" => "THORNS",
        "sonic_boom" => "SONIC_BOOM",
        "starve" => "STARVATION",
        "out_of_world" => "VOID",
        "outside_border" => "WORLD_BORDER",
        "generic_kill" => "KILL",
        "dragon_breath" => "DRAGON_BREATH",
        _ => "CUSTOM",
    }
}
