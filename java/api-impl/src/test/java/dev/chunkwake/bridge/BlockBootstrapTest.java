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
}
