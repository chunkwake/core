package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;

import org.bukkit.entity.Arrow;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.SpectralArrow;
import org.bukkit.entity.TippedArrow;
import org.bukkit.entity.Trident;
import org.junit.jupiter.api.Test;

/** Выбор вида сущности для {@code World.spawnArrow}. */
final class ArrowSpawnTest {
    @Test
    void mapsArrowClassesToVanillaKinds() {
        assertEquals(EntityType.ARROW, ArrowSpawn.type(Arrow.class));
        assertEquals("minecraft:arrow", ArrowSpawn.kind(Arrow.class));

        assertEquals(EntityType.SPECTRAL_ARROW, ArrowSpawn.type(SpectralArrow.class));
        assertEquals("minecraft:spectral_arrow", ArrowSpawn.kind(SpectralArrow.class));

        // У зельевой стрелы нет своего `EntityType`: это `arrow` с водой.
        assertEquals(EntityType.ARROW, ArrowSpawn.type(TippedArrow.class));
        assertEquals("minecraft:tipped_arrow", ArrowSpawn.kind(TippedArrow.class));

        assertEquals(EntityType.TRIDENT, ArrowSpawn.type(Trident.class));
        assertEquals("minecraft:trident", ArrowSpawn.kind(Trident.class));
    }
}
