package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.ArrayList;
import java.util.List;
import org.bukkit.util.BoundingBox;
import org.bukkit.util.Vector;
import org.junit.jupiter.api.Test;

/** Разбор ответа {@code blockinfo}, обход клеток лучом и прямоугольник сущности. */
final class BlockInfoRayTest {
    @Test
    void parsesShapesFlagsAndSounds() {
        BlockInfo info = BlockInfo.parse("0 0 0 1 0.5 1|0 0.5 0.5 1 1 1\n"
                + (BlockInfo.SOLID | BlockInfo.COLLIDABLE) + ";11;2.0;3.0;PUSH;0;0 0 0 1 1 1\n"
                + "1.0 1.0 a b c d e");
        assertEquals(2, info.collision().size());
        assertEquals(new BoundingBox(0, 0, 0, 1, 1, 1), info.outline().get(0));
        assertTrue(info.is(BlockInfo.SOLID));
        assertFalse(info.is(BlockInfo.BURNABLE));
        assertEquals("PUSH", info.piston());
        assertEquals(7, info.sound().length);
    }

    @Test
    void oldCacheFallsBackToCollision() {
        BlockInfo info = BlockInfo.parse("0 0 0 1 1 1");
        assertEquals(info.collision(), info.outline());
        assertTrue(info.is(BlockInfo.SOLID));
        assertFalse(BlockInfo.parse("").is(BlockInfo.SOLID));
    }

    @Test
    void rayVisitsCellsInOrderUpToTheLimit() {
        var cells = RayTracing.cells(new Vector(0.5, 0.5, 0.5), new Vector(0, 0, -1), 2);
        List<Integer> z = new ArrayList<>();
        while (cells.hasNext()) {
            int[] cell = cells.next();
            assertArrayEquals(new int[] {0, 0}, new int[] {cell[0], cell[1]});
            z.add(cell[2]);
        }
        assertEquals(List.of(0, -1, -2), z);
    }

    @Test
    void entityBoxStandsOnItsFeet() {
        var at = new org.bukkit.Location(null, 1, 2, 3);
        assertEquals(new BoundingBox(0.7, 2, 2.7, 1.3, 3.8, 3.3), EntityBoxes.box(at, 0.6, 1.8));
    }
}
