package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.util.ArrayList;
import java.util.List;
import org.bukkit.Material;
import org.bukkit.block.BlockFace;
import org.bukkit.block.data.BlockData;
import org.bukkit.block.data.type.Slab;
import org.bukkit.block.data.type.Stairs;
import org.junit.jupiter.api.Test;

/** Таблица данных блоков: интерфейс на блок как у Paper и семантика {@code CraftBlockData}. */
class BlockDataTest {
    private static BlockData data(String text) {
        return BlockDataImpl.parseStrict(text);
    }

    @Test
    void everyBlockHasItsPaperInterfaceAndAnswersItsMethods() {
        List<String> failures = new ArrayList<>();
        int blocks = 0;
        for (BlockDataTable.Def def : BlockDataTable.all()) {
            Material material = Material.matchMaterial(def.name);
            BlockData data = BlockDataImpl.defaults(def.name);
            // У блоков без своего интерфейса Material.data — старый MaterialData.
            Class<?> iface = material == null ? null
                    : BlockData.class.isAssignableFrom(material.data) ? material.data : BlockData.class;
            if (iface == null || !iface.isInstance(data)) {
                failures.add(def.name + ": не " + (iface == null ? "Material" : iface.getSimpleName()));
                continue;
            }
            blocks++;
            Object impl = Stub.impl(data);
            for (Method m : iface.getMethods()) {
                if (Modifier.isStatic(m.getModifiers()) || m.isDefault() || m.getName().equals("isSupported")) {
                    continue;
                }
                try {
                    impl.getClass().getMethod(m.getName(), m.getParameterTypes());
                    // Instrument тянет реестр звуков, которого вне сервера нет (проверяется живьём).
                    if (m.getParameterCount() == 0 && m.getReturnType() != void.class
                            && m.getReturnType() != org.bukkit.Instrument.class) {
                        m.invoke(data);
                    }
                } catch (ReflectiveOperationException e) {
                    Throwable cause = e.getCause() == null ? e : e.getCause();
                    failures.add(def.name + "." + m.getName() + ": " + cause);
                }
            }
        }
        assertEquals(List.of(), failures.subList(0, Math.min(20, failures.size())), "всего " + failures.size());
        assertTrue(blocks > 1000, "блоков " + blocks);
    }

    @Test
    void settersRejectValuesTheBlockDoesNotHave() {
        var wheat = (org.bukkit.block.data.Ageable) data("wheat");
        assertEquals(7, wheat.getMaximumAge());
        assertThrows(IllegalArgumentException.class, () -> wheat.setAge(8));
        var beet = (org.bukkit.block.data.Ageable) data("beetroots");
        assertEquals(3, beet.getMaximumAge());
        var stairs = (Stairs) data("oak_stairs");
        assertThrows(IllegalArgumentException.class, () -> stairs.setFacing(BlockFace.UP));
        assertThrows(IllegalArgumentException.class, () -> data("oak_stairs[half=middle]"));
        assertThrows(IllegalArgumentException.class, () -> data("oak_stairs[half=top,half=top]"));
    }

    @Test
    void typedSettersChangeTheState() {
        var slab = (Slab) data("minecraft:oak_slab");
        slab.setType(Slab.Type.DOUBLE);
        assertEquals("minecraft:oak_slab[type=double,waterlogged=false]", slab.getAsString());
        assertTrue(slab.isOccluding());
        assertFalse(slab.clone().equals(data("oak_slab")));
    }

    @Test
    void mergeAndMatchesUseOnlyWrittenProperties() {
        BlockData written = data("oak_stairs[half=top]");
        BlockData placed = data("oak_stairs[facing=east,half=top]");
        assertTrue(placed.matches(written));
        assertFalse(written.matches(placed));
        assertEquals("minecraft:oak_stairs[half=top]", written.getAsString(true));
        assertEquals(data("oak_stairs[facing=east,half=top]"),
                data("oak_stairs[facing=east]").merge(written));
        assertThrows(IllegalArgumentException.class, () -> placed.merge(data("stone")));
    }

    @Test
    void rotationAndMirrorFollowVanilla() {
        var stairs = (Stairs) data("oak_stairs[facing=north,shape=inner_left]");
        stairs.rotate(org.bukkit.block.structure.StructureRotation.CLOCKWISE_90);
        assertEquals(BlockFace.EAST, stairs.getFacing());
        stairs.mirror(org.bukkit.block.structure.Mirror.FRONT_BACK);
        assertEquals(BlockFace.WEST, stairs.getFacing());
        // Ванильная особенность StairBlock.mirror: внутренняя форма не меняет сторону.
        assertEquals(Stairs.Shape.INNER_LEFT, stairs.getShape());
        assertNotEquals(data("oak_stairs"), stairs);
    }

    @Test
    void unplacedTileStateKeepsItsOwnData() {
        var spawner = (org.bukkit.block.CreatureSpawner) data("spawner").createBlockState();
        spawner.setSpawnedType(org.bukkit.entity.EntityType.ZOMBIE);
        spawner.setMinSpawnDelay(10);
        spawner.setMaxSpawnDelay(40000);
        var copy = (org.bukkit.block.CreatureSpawner) spawner.copy();
        copy.setSpawnedType(org.bukkit.entity.EntityType.PIG);
        assertEquals(org.bukkit.entity.EntityType.ZOMBIE, spawner.getSpawnedType());
        assertEquals(40000, spawner.getMaxSpawnDelay());
        assertThrows(IllegalArgumentException.class, () -> spawner.setMaxSpawnDelay(5));

        var command = (org.bukkit.block.CommandBlock) data("command_block").createBlockState();
        command.setCommand("say hi");
        command.setName("x");
        assertEquals("say hi", command.getCommand());
        assertEquals("x", command.getName());

        var chest = (org.bukkit.block.Chest) data("chest").createBlockState();
        chest.setLock("key");
        assertTrue(chest.isLocked());
        assertEquals("key", chest.getLock());
        var key = new org.bukkit.NamespacedKey("test", "k");
        chest.getPersistentDataContainer().set(key, org.bukkit.persistence.PersistentDataType.INTEGER, 5);
        assertEquals(5, ((org.bukkit.block.Chest) chest.copy()).getPersistentDataContainer()
                .get(key, org.bukkit.persistence.PersistentDataType.INTEGER));

        var campfire = (org.bukkit.block.Campfire) data("campfire").createBlockState();
        campfire.setCookTime(2, 7);
        assertEquals(7, campfire.getCookTime(2));
        assertThrows(IndexOutOfBoundsException.class, () -> campfire.setCookTime(4, 1));
    }

    @Test
    void removedKeyIsNoticedForRewrite() {
        var old = java.util.Map.<String, Object>of("a", java.util.Map.of("b", 1, "c", 2));
        assertTrue(BlockSnapshots.Tile.lacks(java.util.Map.of("a", java.util.Map.of("b", 1)), old));
        assertFalse(BlockSnapshots.Tile.lacks(java.util.Map.of("a", java.util.Map.of("b", 3, "c", 2), "d", 1), old));
    }
}
