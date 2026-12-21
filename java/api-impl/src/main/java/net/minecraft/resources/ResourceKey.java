package net.minecraft.resources;

import com.mojang.serialization.Codec;
import net.minecraft.core.Registry;
import net.minecraft.network.codec.StreamCodec;

/** NMS {@code ResourceKey}. */
public final class ResourceKey<T> {
    private final Identifier location;
    /**
     * Поля, которые CraftEngine (ResourceKeyProxy) ищет по именам:
     * в 26.3 оба имеют тип Identifier.
     */
    private Identifier registryName;
    private Identifier identifier;

    private ResourceKey(Identifier location) {
        this.location = location;
        this.identifier = location;
        this.registryName = Identifier.parse("minecraft:root");
    }

    public static <T> ResourceKey<T> create(ResourceKey<? extends Registry<T>> registry,
            Identifier location) {
        ResourceKey<T> key = new ResourceKey<>(location);
        if (registry != null) {
            key.registryName = registry.location();
        }
        return key;
    }

    public static <T> ResourceKey<Registry<T>> createRegistryKey(Identifier location) {
        return new ResourceKey<>(location);
    }

    public Identifier location() {
        return this.location;
    }

    /** 26.x имя: {@code ResourceKey.identifier()}. */
    public Identifier identifier() {
        return this.location;
    }

    /** Ключ записи реестра (registry-тип неизвестен). */
    public static <T> ResourceKey<T> entryKey(Identifier location) {
        return new ResourceKey<>(location);
    }

    /** {@code ResourceKey.codec(ResourceKey)} (CraftEngine: Recipe.KEY_CODEC). */
    public static <T> Codec<ResourceKey<T>> codec(ResourceKey<? extends Registry<T>> registry) {
        return Identifier.CODEC.xmap(
                location -> create(registry, location),
                key -> key.location());
    }

    /** {@code ResourceKey.streamCodec(ResourceKey)} (CraftEngine). */
    @SuppressWarnings("unchecked")
    public static <T> StreamCodec<ResourceKey<T>> streamCodec(
            ResourceKey<? extends Registry<T>> registry) {
        return (StreamCodec<ResourceKey<T>>) (StreamCodec<?>) Identifier.STREAM_CODEC.map(
                location -> create(registry, location),
                key -> ((ResourceKey<?>) key).location());
    }

    /** {@code ResourceKey.REGISTRY_STREAM_CODEC} (26.x). */
    @SuppressWarnings({"rawtypes", "unchecked"})
    public static final StreamCodec<ResourceKey<? extends Registry<?>>> REGISTRY_STREAM_CODEC =
            (StreamCodec) Identifier.STREAM_CODEC.map(
                    location -> createRegistryKey(location),
                    key -> ((ResourceKey<?>) key).location());

    @Override
    public String toString() {
        return "ResourceKey[" + this.location + "]";
    }
}
