package net.minecraft.world.level.storage;

/** NMS {@code DataVersion}. */
public class DataVersion {
    private final int version;

    public DataVersion(int version) {
        this.version = version;
    }

    public int version() {
        return this.version;
    }

    @Override
    public String toString() {
        return Integer.toString(this.version);
    }

    @Override
    public boolean equals(Object other) {
        return this == other || other instanceof DataVersion that
                && this.version == that.version;
    }

    @Override
    public int hashCode() {
        return java.util.Objects.hash(this.version);
    }
}
