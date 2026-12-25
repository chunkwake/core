package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;

import java.util.List;
import java.util.Map;
import org.junit.jupiter.api.Test;

class EntityInventoryTest {
    @Test
    void mountSlotsAreSaddleBodyThenChest() {
        Map<String, Object> saddle = Map.of("id", "minecraft:saddle");
        Map<String, Object> chested = Map.of("Slot", (byte) 1, "id", "minecraft:apple");
        Map<String, Object> nbt = Map.of("equipment", Map.of("saddle", saddle), "Items", List.of(chested));
        assertEquals(saddle, EntityInventory.stored(nbt, true, 0));
        assertNull(EntityInventory.stored(nbt, true, 1));
        assertNull(EntityInventory.stored(nbt, true, 2));
        assertEquals(chested, EntityInventory.stored(nbt, true, 3));
        assertEquals(chested,
                EntityInventory.stored(Map.of("Inventory", List.of(chested)), false, 1));
    }

    @Test
    void chestSizeFollowsStrength() {
        assertEquals(0, EntityInventory.chestSlots(Map.of(), false));
        assertEquals(15, EntityInventory.chestSlots(Map.of("ChestedHorse", (byte) 1), false));
        assertEquals(9, EntityInventory.chestSlots(
                Map.of("ChestedHorse", (byte) 1, "cw.llama_strength", 3), true));
    }
}
