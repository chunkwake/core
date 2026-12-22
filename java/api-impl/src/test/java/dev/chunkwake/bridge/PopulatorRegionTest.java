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
import org.bukkit.generator.LimitedRegion;
import org.junit.jupiter.api.AfterEach;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;

/** Буфер 16 и соседние чанки 3×3 у LimitedRegion популятора. */
final class PopulatorRegionTest {
    private static final long CHUNK_STONE = 1;
    private static final long CHUNK_CHEST = 2;

    private static long key(int cx, int cz) {
        return ((long) cx << 32) ^ (cz & 0xffffffffL);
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
}
