package net.minecraft.nbt;

import java.util.HashMap;
import java.util.Map;

/** NMS {@code TagType}: тип NBT-тега. */
public final class TagType<T extends Tag> {
    private static final Map<String, TagType<?>> BY_NAME = new HashMap<>();
    private static final Map<Integer, TagType<?>> BY_ID = new HashMap<>();

    public static final TagType<EndTag> END = create("END", 0);
    public static final TagType<ByteTag> BYTE = create("BYTE", 1);
    public static final TagType<ShortTag> SHORT = create("SHORT", 2);
    public static final TagType<IntTag> INT = create("INT", 3);
    public static final TagType<LongTag> LONG = create("LONG", 4);
    public static final TagType<FloatTag> FLOAT = create("FLOAT", 5);
    public static final TagType<DoubleTag> DOUBLE = create("DOUBLE", 6);
    public static final TagType<ByteArrayTag> BYTE_ARRAY = create("BYTE[]", 7);
    public static final TagType<StringTag> STRING = create("STRING", 8);
    public static final TagType<ListTag> LIST = create("LIST", 9);
    public static final TagType<CompoundTag> COMPOUND = create("COMPOUND", 10);
    public static final TagType<IntArrayTag> INT_ARRAY = create("INT[]", 11);
    public static final TagType<LongArrayTag> LONG_ARRAY = create("LONG[]", 12);

    private final String name;
    private final int id;

    private TagType(String name, int id) {
        this.name = name;
        this.id = id;
    }

    public static <T extends Tag> TagType<T> create(String name, int id) {
        TagType<T> type = new TagType<>(name, id);
        BY_NAME.put(name, type);
        BY_ID.put(id, type);
        return type;
    }

    public static TagType<?> byName(String name) {
        return BY_NAME.get(name);
    }

    public static TagType<?> byId(int id) {
        return BY_ID.get(id);
    }

    public String getName() {
        return this.name;
    }

    public String getPrettyName() {
        return "TAG_" + this.name;
    }

    public int getId() {
        return this.id;
    }

    @Override
    public String toString() {
        return this.name;
    }
}
