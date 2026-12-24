package dev.chunkwake.bridge;

import com.google.common.base.Preconditions;
import java.io.File;
import org.bukkit.configuration.file.YamlConfiguration;
import org.bukkit.entity.SpawnCategory;

/** Лимиты и периоды спавна категорий ({@code CraftSpawnCategory}); считает их Rust. */
final class SpawnRules {
    private SpawnRules() {}

    private static String key(SpawnCategory category) {
        Preconditions.checkArgument(category != null, "SpawnCategory cannot be null");
        return switch (category) {
            case MONSTER -> "monster";
            case ANIMAL -> "creature";
            case AMBIENT -> "ambient";
            case AXOLOTL -> "axolotls";
            case WATER_UNDERGROUND_CREATURE -> "underground_water_creature";
            case WATER_ANIMAL -> "water_creature";
            case WATER_AMBIENT -> "water_ambient";
            case MISC -> throw new IllegalArgumentException("SpawnCategory." + category + " are not supported");
        };
    }

    private static long read(String world, SpawnCategory category, int field) {
        String reply = Bridge.world("srv spawnrule " + world + " " + key(category));
        return reply.isEmpty() ? -1 : Long.parseLong(reply.split(" ")[field]);
    }

    static int limit(String world, SpawnCategory category) { return (int) read(world, category, 0); }

    static long period(String world, SpawnCategory category) { return read(world, category, 1); }

    static void set(String world, SpawnCategory category, String field, long value) {
        Bridge.world("srv spawnrule " + world + " " + key(category) + " " + field + " " + value);
    }

    /** {@code spawn-limits} и {@code ticks-per} из {@code bukkit.yml}, если файл есть. */
    static void load(File file) {
        if (!file.isFile()) {
            return;
        }
        var yml = YamlConfiguration.loadConfiguration(file);
        for (SpawnCategory category : SpawnCategory.values()) {
            if (category == SpawnCategory.MISC) {
                continue;
            }
            String limit = switch (category) {
                case MONSTER -> "monsters";
                case ANIMAL -> "animals";
                case WATER_ANIMAL -> "water-animals";
                case WATER_AMBIENT -> "water-ambient";
                case WATER_UNDERGROUND_CREATURE -> "water-underground-creature";
                case AMBIENT -> "ambient";
                default -> "axolotls";
            };
            String ticks = switch (category) {
                case MONSTER -> "monster";
                case ANIMAL -> "animal";
                case WATER_ANIMAL -> "water";
                case AXOLOTL -> "axolotl";
                default -> limit;
            };
            if (yml.isInt("spawn-limits." + limit)) {
                set("*", category, "limit", yml.getInt("spawn-limits." + limit));
            }
            if (yml.isInt("ticks-per." + ticks + "-spawns")) {
                set("*", category, "period", yml.getInt("ticks-per." + ticks + "-spawns"));
            }
        }
    }
}
