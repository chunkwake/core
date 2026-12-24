package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.bukkit.Instrument;
import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.Test;

/** Таблица свойств {@code BlockType}: значения ванили 26.3. */
class BlockTypeTableTest {
    @BeforeAll
    static void vanillaSource() {
        RegistriesTest.vanillaSourceIfPresent();
    }

    @Test
    void knowsVanillaProperties() {
        assertTrue(BlockTypeTable.of("chest").interactable());
        assertFalse(BlockTypeTable.of("stone").interactable());
        assertTrue(BlockTypeTable.of("gravel").gravity());
        assertFalse(BlockTypeTable.of("dirt").gravity());
        assertEquals(15, BlockTypeTable.of("tnt").ignite());
        assertEquals(0.98f, BlockTypeTable.of("ice").friction());
        assertEquals(Instrument.BASS_GUITAR, BlockTypeTable.of("oak_planks").instrument());
    }

    @Test
    void coversEveryBlockAndDefaultsForeignOnes() {
        for (BlockDataTable.Def def : BlockDataTable.all()) {
            assertTrue(BlockTypeTable.of(def.name.substring(10)).friction() > 0, def.name);
        }
        assertEquals(0.6f, BlockTypeTable.of("craftengine_block").friction());
    }
}
