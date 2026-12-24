package net.minecraft.tags;

import net.minecraft.resources.Identifier;

/** NMS {@code TagKey}: имя тега + ключ реестра. */
public final class TagKey<T> {
    private final Object registry;
    private final Identifier location;

    private TagKey(Object registry, Identifier location) {
        this.registry = registry;
        this.location = location;
    }

    public static <T> TagKey<T> create(Object registry, Identifier location) {
        return new TagKey<>(registry, location);
    }

    /** {@code TagKey.create(ResourceKey, Identifier)} (CraftEngine). */
    public static <T> TagKey<T> create(
            net.minecraft.resources.ResourceKey<? extends net.minecraft.core.Registry<T>> registry,
            Identifier location) {
        return new TagKey<>(registry, location);
    }

    /** {@code TagKey.hashedCodec(ResourceKey)} (26.3, ClientboundShowDialogPacket). */
    public static <T> com.mojang.serialization.Codec<TagKey<T>> hashedCodec(
            net.minecraft.resources.ResourceKey<? extends net.minecraft.core.Registry<T>> registry) {
        return Identifier.CODEC.xmap(location -> new TagKey<>(registry, location),
                TagKey::location);
    }

    public Identifier location() {
        return this.location;
    }

    /** 26.x имя. */
    public Identifier identifier() {
        return this.location;
    }

    public Object registry() {
        return this.registry;
    }

    @Override
    public String toString() {
        return "TagKey[" + this.location + "]";
    }

    @Override
    public boolean equals(Object other) {
        return this == other || other instanceof TagKey<?> that
                && java.util.Objects.equals(this.registry, that.registry)
                && java.util.Objects.equals(this.location, that.location);
    }

    @Override
    public int hashCode() {
        return java.util.Objects.hash(this.registry, this.location);
    }
}
