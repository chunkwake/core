package net.minecraft.nbt;

/** NBT byte[]. */
public final class ByteArrayTag implements Tag {
    private final byte[] value;

    public ByteArrayTag(byte[] value) {
        this.value = value;
    }

    public byte[] getAsByteArray() {
        return this.value;
    }

    @Override
    public ByteArrayTag copy() {
        return new ByteArrayTag(this.value == null ? null : this.value.clone());
    }

    @Override
    public byte getId() {
        return 7;
    }

    @Override
    public boolean equals(Object other) {
        return this == other || other instanceof ByteArrayTag tag && java.util.Arrays.equals(this.value, tag.value);
    }

    @Override
    public int hashCode() {
        return java.util.Arrays.hashCode(this.value);
    }
}
