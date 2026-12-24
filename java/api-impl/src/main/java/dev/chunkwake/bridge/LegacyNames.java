package dev.chunkwake.bridge;

import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.HashMap;
import java.util.Locale;
import java.util.Map;
import org.bukkit.Material;

/**
 * Старые имена констант API ({@code Attribute.GENERIC_MAX_HEALTH},
 * {@code Particle.REDSTONE}): Bukkit переименовал их, а собранные раньше
 * плагины зовут по-прежнему. Методы ниже подставляет в их код
 * {@link LegacyCode} вместо одноимённых методов API.
 */
public final class LegacyNames {
    /** Версии нет: плагин без {@code api-version}. */
    static final int NONE = 0;
    static final int FLATTENING = version("1.13");
    static final int PARITY = version("1.20.5");

    /** Новое имя и версия, до которой замена верна ({@code 0} — всегда). */
    private record Renamed(String always, String early, int before) {
    }

    private static final Map<String, Map<String, Renamed>> TABLE = load();

    private LegacyNames() {
    }

    private static Map<String, Map<String, Renamed>> load() {
        Map<String, Map<String, Renamed>> out = new HashMap<>();
        try (var in = new BufferedReader(new InputStreamReader(
                LegacyNames.class.getResourceAsStream("renamed-constants.txt"), StandardCharsets.UTF_8))) {
            for (String line; (line = in.readLine()) != null; ) {
                if (line.isBlank() || line.startsWith("#")) {
                    continue;
                }
                String[] f = line.split(" ");
                out.computeIfAbsent(f[0], k -> new HashMap<>()).merge(f[1],
                        f.length > 3 ? new Renamed(null, f[2], version(f[3])) : new Renamed(f[2], null, 0),
                        (a, b) -> new Renamed(b.always != null ? b.always : a.always,
                                b.early != null ? b.early : a.early, Math.max(a.before, b.before)));
            }
        } catch (java.io.IOException e) {
            throw new java.io.UncheckedIOException(e);
        }
        return out;
    }

    /** {@code 1.20.5} → сравнимое число; пустая версия — {@link #NONE}. */
    static int version(String text) {
        if (text == null || text.isBlank() || text.equals("none")) {
            return NONE;
        }
        int value = 0;
        String[] parts = text.split("\\.");
        for (int i = 0; i < 3; i++) {
            int n = 0;
            if (i < parts.length) {
                String digits = parts[i].replaceAll("\\D.*", "");
                n = digits.isEmpty() ? 0 : Math.min(Integer.parseInt(digits), 1023);
            }
            value = value << 10 | n;
        }
        return value;
    }

    static boolean knows(String owner) {
        return TABLE.containsKey(owner) || owner.equals("org/bukkit/scoreboard/DisplaySlot");
    }

    /** Нынешнее имя константы {@code name} класса {@code owner} для плагина версии {@code version}. */
    static String rename(int version, String owner, String name) {
        if (owner.equals("org/bukkit/scoreboard/DisplaySlot")) {
            return name.startsWith("SIDEBAR_") && !name.startsWith("SIDEBAR_TEAM_")
                    ? "SIDEBAR_TEAM_" + name.substring("SIDEBAR_".length()) : name;
        }
        Map<String, Renamed> names = TABLE.get(owner);
        Renamed r = names == null ? null : names.get(name);
        if (r == null) {
            return name;
        }
        if (r.early != null && version < r.before) {
            return r.early;
        }
        return r.always != null ? r.always : name;
    }

    private static String now(String owner, String name) {
        return rename(Integer.MAX_VALUE, owner, name.toUpperCase(Locale.ROOT).replace('.', '_'));
    }

    // --- замены методов API: имя метода — имя класса и исходного метода ---

    public static org.bukkit.block.banner.PatternType valueOf_PatternType(String name) {
        return org.bukkit.block.banner.PatternType.valueOf(now("org/bukkit/block/banner/PatternType", name));
    }

    public static org.bukkit.enchantments.Enchantment getByName_Enchantment(String name) {
        return org.bukkit.enchantments.Enchantment.getByName(name == null ? null
                : now("org/bukkit/enchantments/Enchantment", name));
    }

    public static org.bukkit.block.Biome valueOf_Biome(String name) {
        return org.bukkit.block.Biome.valueOf(now("org/bukkit/block/Biome", name));
    }

    public static org.bukkit.entity.EntityType valueOf_EntityType(String name) {
        return org.bukkit.entity.EntityType.valueOf(now("org/bukkit/entity/EntityType", name));
    }

    public static org.bukkit.entity.EntityType fromName_EntityType(String name) {
        return org.bukkit.entity.EntityType.fromName(name == null ? null : now("org/bukkit/entity/EntityType", name));
    }

    public static org.bukkit.potion.PotionEffectType getByName_PotionEffectType(String name) {
        return org.bukkit.potion.PotionEffectType.getByName(name == null ? null
                : now("org/bukkit/potion/PotionEffectType", name));
    }

    public static org.bukkit.potion.PotionType valueOf_PotionType(String name) {
        return org.bukkit.potion.PotionType.valueOf(now("org/bukkit/potion/PotionType", name));
    }

    public static org.bukkit.Particle valueOf_Particle(String name) {
        return org.bukkit.Particle.valueOf(now("org/bukkit/Particle", name));
    }

    public static org.bukkit.loot.LootTables valueOf_LootTables(String name) {
        return org.bukkit.loot.LootTables.valueOf(now("org/bukkit/loot/LootTables", name));
    }

    public static org.bukkit.attribute.Attribute valueOf_Attribute(String name) {
        return org.bukkit.attribute.Attribute.valueOf(now("org/bukkit/attribute/Attribute", name));
    }

    public static org.bukkit.map.MapCursor.Type valueOf_MapCursor$Type(String name) {
        return org.bukkit.map.MapCursor.Type.valueOf(now("org/bukkit/map/MapCursor$Type", name));
    }

    public static org.bukkit.inventory.ItemFlag valueOf_ItemFlag(String name) {
        return org.bukkit.inventory.ItemFlag.valueOf(now("org/bukkit/inventory/ItemFlag", name));
    }

    public static org.bukkit.Sound valueOf_Sound(String name) {
        return org.bukkit.Sound.valueOf(now("org/bukkit/Sound", name));
    }

    /** {@code CraftLegacy.modern_values}: плагин с {@code api-version} 1.13+ старых материалов не видит. */
    public static Material[] values_Material() {
        return Arrays.copyOfRange(Material.values(), 0, Material.LEGACY_AIR.ordinal());
    }

    public static int ordinal_Material(Material material) {
        if (material.isLegacy()) {
            throw new NoSuchFieldError("Legacy field ordinal: " + material);
        }
        return material.ordinal();
    }

    /** Плагин без {@code api-version}: материалы до 1.13. */
    public static Material[] legacyValues_Material() {
        return OLD_MATERIALS.clone();
    }

    /** Из полей, а не из {@code values()}: оттуда старые материалы убирает {@link Registries}. */
    private static final Material[] OLD_MATERIALS = Arrays.stream(Material.class.getFields())
            .filter(field -> field.isEnumConstant() && field.getName().startsWith("LEGACY_"))
            .map(field -> {
                try {
                    return (Material) field.get(null);
                } catch (IllegalAccessException e) {
                    throw new IllegalStateException(e);
                }
            }).toArray(Material[]::new);

    private static String legacy(String name) {
        return name.startsWith("LEGACY_") ? name : "LEGACY_" + name;
    }

    public static Material legacyValueOf_Material(String name) {
        return Material.valueOf(legacy(name));
    }

    public static Material legacyGetMaterial_Material(String name) {
        return Material.getMaterial(legacy(name));
    }

    public static Material legacyMatchMaterial_Material(String name) {
        return Material.matchMaterial(legacy(name));
    }

    /** {@code EntityCombustEvent.getDuration()}: раньше был {@code int}. */
    public static int getDuration_EntityCombustEvent(org.bukkit.event.entity.EntityCombustEvent event) {
        return (int) event.getDuration();
    }

    /** {@code MapView.getId()}: раньше был {@code short}. */
    public static short getId_MapView(org.bukkit.map.MapView view) {
        return (short) view.getId();
    }
}
