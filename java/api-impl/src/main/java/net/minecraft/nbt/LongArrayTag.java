package net.minecraft.nbt;

/** NBT long[]. */
public final class LongArrayTag implements Tag {
    private final long[] value;

    public LongArrayTag(long[] value) {
        this.value = value;
    }

    public long[] getAsLongArray() {
        return this.value;
    }

    @Override
    public LongArrayTag copy() {
        return new LongArrayTag(this.value == null ? null : this.value.clone());
    }

    @Override
    public byte getId() {
        return TAG_LONG_ARRAY;
    }

    @Override
    public boolean equals(Object other) {
        return this == other || other instanceof LongArrayTag tag && java.util.Arrays.equals(this.value, tag.value);
    }

    @Override
    public int hashCode() {
        return java.util.Arrays.hashCode(this.value);
    }
}
