package net.minecraft.world.level.storage;

/** NMS {@code LevelResource}. */
public class LevelResource {
    public static final LevelResource ROOT = new LevelResource("");
    public static final LevelResource DATA = new LevelResource("data");

    private final String name;

    public LevelResource(String name) {
        this.name = name;
    }

    public String getName() {
        return this.name;
    }

    @Override
    public String toString() {
        return this.name;
    }

    @Override
    public boolean equals(Object other) {
        return this == other || other instanceof LevelResource that
                && java.util.Objects.equals(this.name, that.name);
    }

    @Override
    public int hashCode() {
        return java.util.Objects.hash(this.name);
    }
}
