package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;

import java.util.List;
import java.util.UUID;
import org.bukkit.block.BlockFace;
import org.bukkit.entity.TropicalFish;
import org.junit.jupiter.api.Test;

class EntityNbtTest {
    @Test
    void parsesTypedSnapshotAndReadsBothUuidForms() {
        var tags = EntityNbt.parse("{\"cw.age\":{\"i\":-5},\"Health\":{\"f\":7.5},"
                + "\"cw.owner\":{\"str\":\"00000000-0000-0001-0000-000000000002\"},"
                + "\"Owner\":{\"ia\":[0,1,0,2]},\"cw.pose0\":{\"list\":[{\"f\":1.0}]}}");
        assertEquals(-5.0, EntityNbt.num(tags, "cw.age", 0));
        assertEquals(7.5, EntityNbt.num(tags, "Health", 0));
        assertEquals(3.0, EntityNbt.num(tags, "missing", 3));
        UUID expected = new UUID(1, 2);
        assertEquals(expected, EntityNbt.uuidOf(tags.get("cw.owner")));
        assertEquals(expected, EntityNbt.uuidOf(tags.get("Owner")));
        assertNull(EntityNbt.uuidOf(""));
        assertEquals(List.of(1.0f), tags.get("cw.pose0"));
        assertNull(EntityNbt.parse(""));
    }

    @Test
    void patchEncodesBooleansAsBytes() {
        var patch = EntityNbt.patch("a", true, "b", new UUID(0, 1), "c", new int[] {1});
        assertEquals((byte) 1, patch.get("a"));
        assertEquals("00000000-0000-0000-0000-000000000001", patch.get("b"));
        assertArrayEquals(new int[] {1}, (int[]) patch.get("c"));
    }

    @Test
    void tropicalPatternIdsMatchVanilla() {
        assertEquals(0, SpeciesFacets.TropicalFishFacet.patternId(TropicalFish.Pattern.KOB));
        assertEquals(1, SpeciesFacets.TropicalFishFacet.patternId(TropicalFish.Pattern.FLOPPER));
        assertEquals(0x500, SpeciesFacets.TropicalFishFacet.patternId(TropicalFish.Pattern.SPOTTY));
        assertEquals(0x501, SpeciesFacets.TropicalFishFacet.patternId(TropicalFish.Pattern.CLAYFISH));
    }

    @Test
    void facingFollowsVanillaYaw() {
        assertEquals(BlockFace.SOUTH, EntityFacet.face(0));
        assertEquals(BlockFace.WEST, EntityFacet.face(90));
        assertEquals(BlockFace.NORTH, EntityFacet.face(-180));
        assertEquals(BlockFace.EAST, EntityFacet.face(-90));
        assertEquals(90f, EntityFacet.facing(-1, 0, 0)[0], 1e-4);
        assertEquals(-90f, EntityFacet.facing(0, 1, 0)[1], 1e-4);
    }
}
