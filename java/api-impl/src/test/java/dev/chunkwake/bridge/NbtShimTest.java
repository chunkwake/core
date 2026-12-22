package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.util.Optional;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.IntTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.nbt.NbtAccounter;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.StringTag;
import net.minecraft.nbt.TagParser;
import net.minecraft.nbt.TagType;
import org.junit.jupiter.api.Test;

/** Проверки NMS-шимов NBT для NBT-API и ванильной сериализации. */
final class NbtShimTest {
    @Test
    void compoundAccessorsMatch26xSignatures() {
        CompoundTag tag = new CompoundTag();
        tag.putString("name", "abc");
        tag.putInt("count", 7);
        tag.putBoolean("flag", true);
        tag.putByteArray("bytes", new byte[] {1, 2});
        tag.putIntArray("ints", new int[] {3, 4});
        tag.putLongArray("longs", new long[] {5L, 6L});

        assertEquals(Optional.of("abc"), tag.getString("name"));
        assertEquals(Optional.of(7), tag.getInt("count"));
        assertEquals(Optional.of(true), tag.getBoolean("flag"));
        assertArrayEquals(new byte[] {1, 2}, tag.getByteArray("bytes").orElseThrow());
        assertArrayEquals(new int[] {3, 4}, tag.getIntArray("ints").orElseThrow());
        assertArrayEquals(new long[] {5L, 6L}, tag.getLongArray("longs").orElseThrow());
        assertEquals(Optional.empty(), tag.getString("missing"));
        assertEquals("COMPOUND", tag.getType().getName());
        assertEquals(TagType.INT_ARRAY, tag.get("ints").getType());
        assertEquals(12, tag.get("longs").getId());
    }

    @Test
    void listTagSupportsSetTagAndStringLookup() {
        ListTag list = new ListTag();
        list.add(StringTag.valueOf("a"));
        assertEquals(Optional.of("a"), list.getString(0));
        assertTrue(list.setTag(0, StringTag.valueOf("b")));
        assertEquals(Optional.of("b"), list.getString(0));
        list.add(IntTag.valueOf(1));
        assertEquals(2, list.size());
        assertEquals(TagType.LIST, list.getType());
    }

    @Test
    void mergeMutatesNestedCompoundsAndCopiesArrays() {
        CompoundTag target = new CompoundTag();
        target.putString("keep", "x");
        target.putIntArray("ints", new int[] {1});

        CompoundTag nested = new CompoundTag();
        nested.putInt("a", 1);
        CompoundTag incoming = new CompoundTag();
        incoming.putString("keep", "y");
        incoming.putIntArray("ints", new int[] {2, 3});
        incoming.put("nested", nested);

        target.merge(incoming);
        assertEquals(Optional.of("y"), target.getString("keep"));
        assertArrayEquals(new int[] {2, 3}, target.getIntArray("ints").orElseThrow());
        assertEquals(Optional.of(1), target.getCompound("nested").orElseThrow().getInt("a"));

        CompoundTag copy = target.copy();
        target.putIntArray("ints", new int[] {9});
        assertArrayEquals(new int[] {2, 3}, copy.getIntArray("ints").orElseThrow());

        CompoundTag nestedTarget = new CompoundTag();
        nestedTarget.put("nested", new CompoundTag());
        CompoundTag nestedIncoming = new CompoundTag();
        CompoundTag child = new CompoundTag();
        child.putBoolean("flag", true);
        nestedIncoming.put("nested", child);
        nestedTarget.merge(nestedIncoming);
        assertEquals(Optional.of(true), nestedTarget.getCompound("nested").orElseThrow().getBoolean("flag"));
    }

    @Test
    void snbtParserRoundTripsOurFormat() {
        CompoundTag tag = new CompoundTag();
        tag.putString("name", "a\"b");
        tag.putLong("time", 123456789L);
        tag.putByte("flag", (byte) 1);
        tag.putIntArray("ints", new int[] {1, -2});
        tag.putLongArray("longs", new long[] {3L, 4L});
        tag.putByteArray("bytes", new byte[] {5, 6});
        tag.put("nested", new CompoundTag());
        ListTag list = new ListTag();
        list.add(StringTag.valueOf("x"));
        list.add(IntTag.valueOf(2));
        tag.put("list", list);

        String text = tag.toString();
        CompoundTag parsed = TagParser.parseCompoundFully(text);
        assertEquals(text, parsed.toString());
        assertEquals(Optional.of("a\"b"), parsed.getString("name"));
        assertEquals(Optional.of(123456789L), parsed.getLong("time"));
        assertArrayEquals(new int[] {1, -2}, parsed.getIntArray("ints").orElseThrow());
        assertArrayEquals(new long[] {3L, 4L}, parsed.getLongArray("longs").orElseThrow());
        assertArrayEquals(new byte[] {5, 6}, parsed.getByteArray("bytes").orElseThrow());
        assertEquals("{name:\"a\\\"b\"}",
                TagParser.parseCompoundFully("{\"name\":\"a\\\"b\"}").toString());
        assertEquals(Optional.of("v"), TagParser.parseCompoundFully("{k:v}").getString("k"));
    }

    @Test
    void nbtIoRoundTripsIntAndLongArrays() throws Exception {
        CompoundTag tag = new CompoundTag();
        tag.putIntArray("ints", new int[] {1, -2, 3});
        tag.putLongArray("longs", new long[] {4L, -5L});
        tag.putByteArray("bytes", new byte[] {6, 7});
        tag.putString("s", "text");

        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        NbtIo.write(tag, new DataOutputStream(bytes));
        CompoundTag read = NbtIo.read(
                new DataInputStream(new ByteArrayInputStream(bytes.toByteArray())),
                NbtAccounter.unlimitedHeap());

        assertEquals(Optional.of("text"), read.getString("s"));
        assertArrayEquals(new int[] {1, -2, 3}, read.getIntArray("ints").orElseThrow());
        assertArrayEquals(new long[] {4L, -5L}, read.getLongArray("longs").orElseThrow());
        assertArrayEquals(new byte[] {6, 7}, read.getByteArray("bytes").orElseThrow());
    }
}
