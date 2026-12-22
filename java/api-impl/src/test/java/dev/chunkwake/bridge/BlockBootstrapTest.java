package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.FireBlock;
import org.junit.jupiter.api.Test;

/** Реальные блоки реестра сохраняют NMS-классы, которых ждут плагины. */
final class BlockBootstrapTest {
    @Test
    void fireStaysFireBlockWithRegistryName() {
        Block fire = BlockBootstrap.createBlock("minecraft:fire");
        assertTrue(fire instanceof FireBlock);
        assertEquals("minecraft:fire", fire.name());

        Block stone = BlockBootstrap.createBlock("minecraft:stone");
        assertFalse(stone instanceof FireBlock);
        assertEquals("minecraft:stone", stone.name());
    }

    @Test
    void blockEntitiesCoverPopulatorAndVanillaBlocks() {
        for (String name : new String[] {
                "minecraft:chest", "minecraft:waxed_oxidized_copper_chest",
                "minecraft:barrel", "minecraft:oak_sign", "minecraft:oak_hanging_sign",
                "minecraft:spawner", "minecraft:oak_shelf", "minecraft:white_banner",
                "minecraft:player_wall_head", "minecraft:command_block",
                "minecraft:suspicious_sand", "minecraft:structure_block"}) {
            assertTrue(BlockBootstrap.isBlockEntityBlock(name), name);
        }
        for (String name : new String[] {
                "minecraft:stone", "minecraft:oak_planks", "minecraft:air",
                "minecraft:bookshelf", "minecraft:chest_boat"}) {
            assertFalse(BlockBootstrap.isBlockEntityBlock(name), name);
        }
    }
}
