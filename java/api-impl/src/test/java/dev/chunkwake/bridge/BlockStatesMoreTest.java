package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import org.bukkit.DyeColor;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.block.Bed;
import org.bukkit.block.CreatureSpawner;
import org.bukkit.block.Structure;
import org.bukkit.block.spawner.SpawnRule;
import org.bukkit.block.structure.Mirror;
import org.bukkit.block.structure.StructureRotation;
import org.bukkit.block.structure.UsageMode;
import org.bukkit.entity.EntityType;
import org.bukkit.util.BlockVector;
import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.Test;

/** Структурный блок, спавнер, шаблоны структур и ответы генератора о структурах. */
class BlockStatesMoreTest {
    @BeforeAll
    static void server() {
        ItemMetaKindsTest.server();
    }

    private static Object state(Material type) {
        return BlockSnapshots.unplaced(BlockDataImpl.parse(type.getKey().toString()), new LinkedHashMap<>());
    }

    @Test
    void structureBlockKeepsVanillaNbt() {
        Structure s = (Structure) state(Material.STRUCTURE_BLOCK);
        s.setStructureName("demo:house");
        s.setUsageMode(UsageMode.SAVE);
        s.setRotation(StructureRotation.CLOCKWISE_180);
        s.setMirror(Mirror.LEFT_RIGHT);
        s.setStructureSize(new BlockVector(3, 4, 5));
        s.setIntegrity(0.5F);
        assertEquals("demo:house", s.getStructureName());
        assertEquals(UsageMode.SAVE, s.getUsageMode());
        assertEquals(StructureRotation.CLOCKWISE_180, s.getRotation());
        assertEquals(Mirror.LEFT_RIGHT, s.getMirror());
        assertEquals(new BlockVector(3, 4, 5), s.getStructureSize());
        assertEquals(0.5F, s.getIntegrity());
        assertTrue(s.getBlockData().getAsString().contains("mode=save"));
        assertThrows(IllegalArgumentException.class, () -> s.setStructureSize(new BlockVector(49, 1, 1)));
    }

    @Test
    void bedColourFollowsBlock() {
        Bed bed = (Bed) state(Material.LIGHT_BLUE_BED);
        assertEquals(DyeColor.LIGHT_BLUE, bed.getColor());
        assertThrows(UnsupportedOperationException.class, () -> bed.setColor(DyeColor.RED));
    }

    @Test
    void spawnerPotentialsRoundTrip() {
        CreatureSpawner spawner = (CreatureSpawner) state(Material.SPAWNER);
        var zombie = new SnapshotImpl(EntityType.ZOMBIE, Map.of()).api;
        spawner.addPotentialSpawn(zombie, 3, new SpawnRule(0, 7, 2, 9));
        var entry = spawner.getPotentialSpawns().get(0);
        assertEquals(3, entry.getSpawnWeight());
        assertEquals(EntityType.ZOMBIE, entry.getSnapshot().getEntityType());
        assertEquals(new SpawnRule(0, 7, 2, 9), entry.getSpawnRule());
        spawner.setSpawnedEntity(zombie);
        assertTrue(spawner.getPotentialSpawns().isEmpty());
        assertEquals(EntityType.ZOMBIE, spawner.getSpawnedEntity().getEntityType());
    }

    @Test
    void templateTurnsLikeVanilla() {
        assertArrayEquals(new int[] {-2, 1}, StructureImpl.turn(1, 2, Mirror.NONE, StructureRotation.CLOCKWISE_90));
        assertArrayEquals(new int[] {1, -2}, StructureImpl.turn(1, 2, Mirror.LEFT_RIGHT, StructureRotation.NONE));
        assertArrayEquals(new double[] {0.75, 0.5},
                StructureImpl.turn(0.5, 0.25, Mirror.NONE, StructureRotation.CLOCKWISE_90));
    }

    @Test
    void templateSurvivesSaveAndLoad() throws Exception {
        StructureImpl made = new StructureImpl();
        Map<String, Object> nbt = new LinkedHashMap<>();
        nbt.put("size", List.of(1, 1, 2));
        nbt.put("palette", List.of(Map.of("Name", "minecraft:oak_log", "Properties", Map.of("axis", "x"))));
        nbt.put("blocks", List.of(Map.of("pos", List.of(0, 0, 1), "state", 0)));
        made.read(nbt);
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        made.save(out);
        var again = StructureImpl.load(new ByteArrayInputStream(out.toByteArray())).api;
        assertEquals(new BlockVector(1, 1, 2), again.getSize());
        assertEquals(1, again.getPaletteCount());
        var block = again.getPalettes().get(0).getBlocks().get(0);
        assertEquals("minecraft:oak_log[axis=x]", block.getBlockData().getAsString());
    }

    @Test
    void generatorStructureLinesBecomePieces() {
        var lookup = org.bukkit.Registry.STRUCTURE;
        var found = WorldSearch.generated("minecraft:swamp_hut;0,60,0,6,66,8;10,60,0,12,62,2", lookup::get);
        assertEquals(1, found.size());
        assertEquals(2, found.get(0).getPieces().size());
        assertEquals(12, found.get(0).getBoundingBox().getMaxX());
        assertNotNull(found.get(0).getStructure());
        assertTrue(WorldSearch.generated("", lookup::get).isEmpty());
    }

    @Test
    void poiTypesAreReachableByKey() {
        var type = io.papermc.paper.entity.poi.PoiTypes.LIGHTNING_ROD;
        assertEquals(NamespacedKey.minecraft("lightning_rod"), type.getKey());
        assertNull(org.bukkit.Registry.STRUCTURE.get(NamespacedKey.minecraft("nothing")));
    }

    @Test
    void trialSpawnerConfigurationWritesInlineConfig() {
        var spawner = (org.bukkit.block.TrialSpawner) state(Material.TRIAL_SPAWNER);
        var normal = spawner.getNormalConfiguration();
        assertEquals(6, normal.getBaseSpawnsBeforeCooldown());
        assertEquals(2, normal.getPossibleRewards().size());
        normal.setBaseSpawnsBeforeCooldown(9);
        normal.setSpawnedType(EntityType.BREEZE);
        assertEquals(9, spawner.getNormalConfiguration().getBaseSpawnsBeforeCooldown());
        assertEquals(EntityType.BREEZE, spawner.getNormalConfiguration().getSpawnedType());
        assertEquals(6, spawner.getOminousConfiguration().getBaseSpawnsBeforeCooldown());
    }

    @Test
    void containersAreNeverRefilled() {
        var chest = (com.destroystokyo.paper.loottable.LootableInventory) state(Material.CHEST);
        assertEquals(-1, chest.getLastFilled());
        org.junit.jupiter.api.Assertions.assertFalse(chest.hasBeenFilled());
    }

    @Test
    void singleSlotBlockInventoriesLiveInNbt() {
        var pot = (org.bukkit.block.DecoratedPot) state(Material.DECORATED_POT);
        pot.getSnapshotInventory().setItem(new org.bukkit.inventory.ItemStack(Material.STONE, 3));
        assertEquals(3, pot.getSnapshotInventory().getItem().getAmount());
        var shelf = (org.bukkit.block.Shelf) state(Material.OAK_SHELF);
        shelf.getSnapshotInventory().setItem(2, new org.bukkit.inventory.ItemStack(Material.STICK));
        assertNull(shelf.getSnapshotInventory().getItem(0));
        assertEquals(Material.STICK, shelf.getSnapshotInventory().getItem(2).getType());
    }
}
