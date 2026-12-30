package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.HashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.material.FluidState;
import org.bukkit.block.Biome;
import org.bukkit.generator.BiomeProvider;
import org.bukkit.generator.LimitedRegion;
import org.bukkit.generator.WorldInfo;
import org.junit.jupiter.api.AfterEach;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;

/** Буфер 16, соседние чанки 3×3 и биомы у LimitedRegion популятора. */
final class PopulatorRegionTest {
    private static final long CHUNK_STONE = 1;
    private static final long CHUNK_CHEST = 2;

    private static long key(int cx, int cz) {
        return ((long) cx << 32) ^ (cz & 0xffffffffL);
    }

    @org.junit.jupiter.api.BeforeAll
    static void vanillaSource() {
        RegistriesTest.vanillaSourceIfPresent();
    }

    @BeforeEach
    void bootstrapStates() {
        Block.BLOCK_STATE_REGISTRY.clear();
        Block.BLOCK_STATE_REGISTRY.addMapping(Blocks.AIR.defaultBlockState(), 0);
        Block stone = BlockBootstrap.createBlock("minecraft:stone");
        Block.BLOCK_STATE_REGISTRY.addMapping(new BlockState(stone, 1, false, true,
                false, FluidState.EMPTY), (int) CHUNK_STONE);
        Block chest = BlockBootstrap.createBlock("minecraft:chest");
        Block.BLOCK_STATE_REGISTRY.addMapping(new BlockState(chest, 2, false, true,
                true, FluidState.EMPTY), (int) CHUNK_CHEST);
    }

    @AfterEach
    void clearStates() {
        Block.BLOCK_STATE_REGISTRY.clear();
    }

    /** `CraftChunkData`: верх области не входит, выход за чанк обрезается, а не бросает. */
    @Test
    void chunkDataRegionIsHalfOpenAndClamped() {
        ChunkDataImpl data = new ChunkDataImpl(0, 16);
        // Камень всюду, область вырезает воздух.
        java.util.Arrays.fill(data.blocks, (char) CHUNK_STONE);
        org.bukkit.block.data.BlockData air = null;
        data.setRegion(15, 2, 3, 16, 4, 4, air);
        assertEquals(0, data.blocks[data.index(15, 2, 3)]);
        assertEquals(0, data.blocks[data.index(15, 3, 3)]);
        assertEquals(CHUNK_STONE, data.blocks[data.index(15, 4, 3)]);
        assertEquals(CHUNK_STONE, data.blocks[data.index(15, 2, 4)]);
        assertEquals(CHUNK_STONE, data.blocks[data.index(14, 2, 3)]);

        data.setRegion(-4, 14, -4, 40, 99, 1, air);
        assertEquals(0, data.blocks[data.index(0, 15, 0)]);
        assertEquals(0, data.blocks[data.index(15, 14, 0)]);
        assertEquals(CHUNK_STONE, data.blocks[data.index(0, 15, 1)]);

        // Пустая и перевёрнутая области ничего не ставят.
        data.setRegion(5, 5, 5, 5, 6, 6, air);
        data.setRegion(9, 9, 9, 7, 7, 7, air);
        assertEquals(CHUNK_STONE, data.blocks[data.index(5, 5, 5)]);
        assertEquals(CHUNK_STONE, data.blocks[data.index(8, 8, 8)]);

        // Мимо чанка запись молчит.
        data.setBlock(16, 0, 0, air);
        data.setBlock(0, 16, 0, air);
    }

    @Test
    void bufferCoversThreeByThreeChunksAndTileEntities() {
        Map<Long, ChunkDataImpl> chunks = new HashMap<>();
        for (int dz = -1; dz <= 1; dz++) {
            for (int dx = -1; dx <= 1; dx++) {
                chunks.put(key(dx, dz), new ChunkDataImpl(0, 16));
            }
        }
        ChunkDataImpl center = chunks.get(key(0, 0));
        ChunkDataImpl east = chunks.get(key(1, 0));
        ChunkDataImpl west = chunks.get(key(-1, 0));
        // Камень в соседнем чанке: world (17, 5, 2) = chunk (1,0), local (1,5,2).
        east.setState(1, 5, 2, (int) CHUNK_STONE);
        west.setState(4, 7, 8, (int) CHUNK_CHEST);
        PopulatorRegion region = new PopulatorRegion(center, null, null, 0, 0, null,
                (cx, cz) -> chunks.get(key(cx, cz)));
        LimitedRegion limited = region.limited();

        assertEquals(16, limited.getBuffer());
        assertTrue(limited.isInRegion(-16, 0, -16));
        assertTrue(limited.isInRegion(31, 15, 31));
        assertFalse(limited.isInRegion(32, 0, 0));
        assertFalse(limited.isInRegion(0, -1, 0));
        assertFalse(limited.isInRegion(0, 16, 0));

        assertEquals("minecraft:stone", limited.getBlockData(17, 5, 2).getAsString());
        limited.setBlockData(18, 6, 3, BlockDataImpl.fromId((int) CHUNK_STONE));
        assertEquals(CHUNK_STONE, east.blocks[6 * 256 + 3 * 16 + 2] & 0xffff);

        // Запись за пределами 3×3 чанков игнорируется.
        limited.setBlockData(32, 6, 3, BlockDataImpl.fromId((int) CHUNK_STONE));
        assertFalse(limited.isInRegion(32, 6, 3));

        List<org.bukkit.block.BlockState> tiles = limited.getTileEntities();
        assertEquals(1, tiles.size());
        assertEquals(-12, tiles.get(0).getX());
        assertEquals(7, tiles.get(0).getY());
        assertEquals(8, tiles.get(0).getZ());

        east.setState(2, 9, 3, (int) CHUNK_STONE);
        assertEquals(9, limited.getHighestBlockYAt(18, 3));
    }

    /** Сундук популятора: таблица добычи и вещи уходят ядру, другой блок их стирает. */
    @Test
    void chestKeepsWhatThePopulatorWrote() {
        Map<Long, ChunkDataImpl> chunks = new HashMap<>();
        for (int dz = -1; dz <= 1; dz++) {
            for (int dx = -1; dx <= 1; dx++) {
                chunks.put(key(dx, dz), new ChunkDataImpl(0, 16));
            }
        }
        PopulatorRegion region = new PopulatorRegion(chunks.get(key(0, 0)), null, null, 0, 0, null,
                (cx, cz) -> chunks.get(key(cx, cz)));
        LimitedRegion limited = region.limited();
        limited.setBlockData(17, 5, 2, BlockDataImpl.fromId((int) CHUNK_CHEST));
        var chest = (org.bukkit.block.Chest) limited.getBlockState(17, 5, 2);
        assertEquals(17, chest.getX());
        chest.setSeed(42);
        assertTrue(chest.update(true, false));
        assertEquals(42, ((org.bukkit.block.Chest) limited.getBlockState(17, 5, 2)).getSeed());
        ChunkDataImpl east = chunks.get(key(1, 0));
        String wire = new String(ChunkGeneratorHost.tiles(east, 1, 0), java.nio.charset.StandardCharsets.UTF_8);
        assertEquals((5 * 256 + 2 * 16 + 1) + " {\"LootTableSeed\":{\"l\":\"42\"}}\n", wire);

        limited.setBlockData(17, 5, 2, BlockDataImpl.fromId((int) CHUNK_STONE));
        assertEquals(0, ChunkGeneratorHost.tiles(east, 1, 0).length);
        // Без force чужой блок не трогается.
        assertFalse(chest.update());
    }

    /** Дерево: область уходит в ядро сериями, а ответ проходит через отбор плагина. */
    @Test
    void treeGoesThroughThePredicate() {
        Map<Long, ChunkDataImpl> chunks = new HashMap<>();
        for (int dz = -1; dz <= 1; dz++) {
            for (int dx = -1; dx <= 1; dx++) {
                chunks.put(key(dx, dz), new ChunkDataImpl(0, 32));
            }
        }
        chunks.get(key(1, 1)).setState(15, 0, 15, (int) CHUNK_CHEST);
        PopulatorRegion region = new PopulatorRegion(chunks.get(key(0, 0)), null, null, 0, 0, null,
                (cx, cz) -> chunks.get(key(cx, cz)));
        var requests = new java.util.ArrayList<String>();
        var before = Bridge.offline;
        Bridge.offline = line -> {
            requests.add(line);
            return "1 3 5 3 1 17 6 3 1";
        };
        try {
            var at = new org.bukkit.Location(null, 3, 5, 3);
            var random = new java.util.Random(7);
            var seen = new java.util.ArrayList<Integer>();
            assertTrue(region.limited().generateTree(at, random, org.bukkit.TreeType.TREE,
                    (java.util.function.Predicate<? super org.bukkit.block.BlockState>) state -> {
                        seen.add(state.getX());
                        return state.getX() == 17;
                    }));
            assertEquals("regiontree oak " + new java.util.Random(7).nextLong()
                    + " 3 5 3 -16 0 -16 48 32 48 0 32|2303 0 1 2 71424 0", requests.get(0));
            assertEquals(List.of(3, 17), seen);
            assertEquals(0, chunks.get(key(0, 0)).blocks[5 * 256 + 3 * 16 + 3]);
            assertEquals(1, chunks.get(key(1, 0)).blocks[6 * 256 + 3 * 16 + 1]);
            // Без отбора встаёт всё; за областью — ошибка, как в Paper.
            assertTrue(region.limited().generateTree(at, random, org.bukkit.TreeType.TREE));
            assertEquals(1, chunks.get(key(0, 0)).blocks[5 * 256 + 3 * 16 + 3]);
            org.junit.jupiter.api.Assertions.assertThrows(IllegalArgumentException.class,
                    () -> region.limited().generateTree(new org.bukkit.Location(null, 40, 5, 3), random,
                            org.bukkit.TreeType.TREE));
        } finally {
            Bridge.offline = before;
        }
    }

    @Test
    void biomeCellsRoundTripAndInitFromProvider() {
        Map<Long, ChunkDataImpl> chunks = new HashMap<>();
        for (int dz = -1; dz <= 1; dz++) {
            for (int dx = -1; dx <= 1; dx++) {
                chunks.put(key(dx, dz), new ChunkDataImpl(0, 16));
            }
        }
        ChunkDataImpl center = chunks.get(key(0, 0));
        ChunkDataImpl east = chunks.get(key(1, 0));
        PopulatorRegion region = new PopulatorRegion(center, null, null, 0, 0, null,
                (cx, cz) -> chunks.get(key(cx, cz)));
        LimitedRegion limited = region.limited();

        assertEquals(Biome.PLAINS, limited.getBiome(2, 8, 2));
        limited.setBiome(2, 8, 2, Biome.DESERT);
        assertEquals(Biome.DESERT, limited.getBiome(2, 8, 2));
        // Та же клетка 4×4×4 (x 0..3, y 8..11, z 0..3) — тот же биом.
        assertEquals(Biome.DESERT, limited.getBiome(3, 9, 3));
        assertEquals(Biome.PLAINS, limited.getBiome(4, 8, 2));

        // Запись биома в соседний чанк (world 18,6,3 = chunk 1,0 local 2,6,3).
        limited.setBiome(18, 6, 3, Biome.JUNGLE);
        assertEquals(Biome.JUNGLE, limited.getBiome(18, 6, 3));
        assertEquals(Biome.JUNGLE, limited.getBiome(16, 4, 0));
        assertEquals(Biome.JUNGLE, east.biomeCell(0, 1, 0));

        // Вне области 3×3 запись игнорируется.
        limited.setBiome(32, 6, 3, Biome.SWAMP);
        assertEquals(Biome.PLAINS, limited.getBiome(31, 7, 3));

        assertEquals(Biome.DESERT, ChunkDataImpl.biomeFromId(
                ChunkDataImpl.biomeId(Biome.DESERT)));

        ChunkDataImpl fresh = new ChunkDataImpl(0, 16);
        fresh.initBiomes(new BiomeProvider() {
            @Override
            public Biome getBiome(WorldInfo info, int x, int y, int z) {
                return Biome.DESERT;
            }

            @Override
            public List<Biome> getBiomes(WorldInfo info) {
                return List.of(Biome.DESERT);
            }
        }, null, 0, 0);
        assertEquals(Biome.DESERT, fresh.biomeCell(0, 0, 0));
        assertEquals(Biome.DESERT, fresh.biomeCell(3, 3, 3));
    }
}
