package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;

import org.bukkit.entity.EntityType;
import org.bukkit.entity.Wolf;
import org.junit.jupiter.api.Test;

/** Виды, которые Rust умеет спавнить через {@code mob spawn}. */
final class MobSpeciesTest {
    @Test
    void mapsAllSupportedMobSpecies() {
        assertEquals("cow", MobImpl.species(EntityType.COW));
        assertEquals("wolf", MobImpl.species(EntityType.WOLF));
        assertEquals("piglin", MobImpl.species(EntityType.PIGLIN));
        assertEquals("iron_golem", MobImpl.species(EntityType.IRON_GOLEM));
        assertEquals("illusioner", MobImpl.species(EntityType.ILLUSIONER));
        assertEquals("ender_dragon", MobImpl.species(EntityType.ENDER_DRAGON));
        assertEquals("cat", MobImpl.species(EntityType.CAT));
        assertEquals("bat", MobImpl.species(EntityType.BAT));
        assertEquals("salmon", MobImpl.species(EntityType.SALMON));
        assertEquals("glow_squid", MobImpl.species(EntityType.GLOW_SQUID));
        assertEquals("bee", MobImpl.species(EntityType.BEE));
        assertEquals("squid", MobImpl.species(EntityType.SQUID));
        assertEquals("dolphin", MobImpl.species(EntityType.DOLPHIN));
        assertEquals("tropical_fish", MobImpl.species(EntityType.TROPICAL_FISH));
        assertEquals("pufferfish", MobImpl.species(EntityType.PUFFERFISH));
        assertEquals("axolotl", MobImpl.species(EntityType.AXOLOTL));
        assertEquals("enderman", MobImpl.species(EntityType.ENDERMAN));
        assertEquals("ghast", MobImpl.species(EntityType.GHAST));
        assertEquals("shulker", MobImpl.species(EntityType.SHULKER));
        assertEquals("husk", MobImpl.species(EntityType.HUSK));
        assertEquals("stray", MobImpl.species(EntityType.STRAY));
        assertEquals("cave_spider", MobImpl.species(EntityType.CAVE_SPIDER));
        assertEquals("silverfish", MobImpl.species(EntityType.SILVERFISH));
        assertEquals("endermite", MobImpl.species(EntityType.ENDERMITE));
        assertEquals("elder_guardian", MobImpl.species(EntityType.ELDER_GUARDIAN));
        assertEquals("hoglin", MobImpl.species(EntityType.HOGLIN));
        assertEquals("zoglin", MobImpl.species(EntityType.ZOGLIN));
        assertEquals("piglin_brute", MobImpl.species(EntityType.PIGLIN_BRUTE));
        assertEquals("bogged", MobImpl.species(EntityType.BOGGED));
        assertEquals("breeze", MobImpl.species(EntityType.BREEZE));
        assertEquals("creaking", MobImpl.species(EntityType.CREAKING));
        assertEquals("giant", MobImpl.species(EntityType.GIANT));
        assertEquals("zombie_horse", MobImpl.species(EntityType.ZOMBIE_HORSE));
        assertEquals("parched", MobImpl.species(EntityType.PARCHED));
        assertEquals("wolf", MobImpl.species(Wolf.class));
    }

    @Test
    void rejectsEntitiesWithoutALivingRustSpecies() {
        assertNull(MobImpl.species(EntityType.ARMOR_STAND));
        assertNull(MobImpl.species(EntityType.END_CRYSTAL));
    }
}
