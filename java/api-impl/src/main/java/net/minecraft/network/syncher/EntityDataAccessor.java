package net.minecraft.network.syncher;

/** NMS {@code EntityDataAccessor} (ImageFrame/ProtocolLib). */
public class EntityDataAccessor<T> {
    private final int id;
    private final EntityDataSerializer<T> serializer;

    public EntityDataAccessor(int id, EntityDataSerializer<T> serializer) {
        this.id = id;
        this.serializer = serializer;
    }

    public int getId() {
        return this.id;
    }

    public EntityDataSerializer<T> getSerializer() {
        return this.serializer;
    }

    @Override
    public String toString() {
        return "EntityDataAccessor[" + this.id + "]";
    }

    @Override
    public boolean equals(Object other) {
        return this == other || other instanceof EntityDataAccessor<?> that
                && this.id == that.id
                && java.util.Objects.equals(this.serializer, that.serializer);
    }

    @Override
    public int hashCode() {
        return java.util.Objects.hash(this.id, this.serializer);
    }
}
