package net.minecraft.nbt;

/** NBT double. */
public final class DoubleTag implements Tag {
    private final double value;

    public DoubleTag(double value) {
        this.value = value;
    }

    public static DoubleTag valueOf(double value) {
        return new DoubleTag(value);
    }

    public double getAsDouble() {
        return this.value;
    }

    @Override
    public byte getId() {
        return 6;
    }

    @Override
    public String toString() {
        return Double.toString(this.value);
    }

    @Override
    public boolean equals(Object other) {
        return this == other || other instanceof DoubleTag tag && Double.compare(this.value, tag.value) == 0;
    }

    @Override
    public int hashCode() {
        return Double.hashCode(this.value);
    }
}
