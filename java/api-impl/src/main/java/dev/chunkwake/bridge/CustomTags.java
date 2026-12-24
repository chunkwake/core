package dev.chunkwake.bridge;

import org.bukkit.NamespacedKey;
import org.bukkit.inventory.meta.tags.CustomItemTagContainer;
import org.bukkit.inventory.meta.tags.ItemTagAdapterContext;
import org.bukkit.inventory.meta.tags.ItemTagType;
import org.bukkit.persistence.PersistentDataAdapterContext;
import org.bukkit.persistence.PersistentDataContainer;
import org.bukkit.persistence.PersistentDataType;

/** Старый {@code getCustomTagContainer()} над тем же PDC ({@code DeprecatedCustomTagContainer}). */
@SuppressWarnings("deprecation")
record CustomTags(PersistentDataContainer wrapped) implements CustomItemTagContainer {
    @Override public <T, Z> void setCustomTag(NamespacedKey key, ItemTagType<T, Z> type, Z value) {
        wrapped.set(key, new Type<>(type), value);
    }

    @Override public <T, Z> boolean hasCustomTag(NamespacedKey key, ItemTagType<T, Z> type) {
        return wrapped.has(key, new Type<>(type));
    }

    @Override public <T, Z> Z getCustomTag(NamespacedKey key, ItemTagType<T, Z> type) {
        return wrapped.get(key, new Type<>(type));
    }

    @Override public void removeCustomTag(NamespacedKey key) { wrapped.remove(key); }
    @Override public boolean isEmpty() { return wrapped.isEmpty(); }
    @Override public ItemTagAdapterContext getAdapterContext() { return new Context(wrapped.getAdapterContext()); }

    private record Context(PersistentDataAdapterContext context) implements ItemTagAdapterContext {
        @Override public CustomItemTagContainer newTagContainer() {
            return new CustomTags(context.newPersistentDataContainer());
        }
    }

    /** {@code ItemTagType} как {@code PersistentDataType}; вложенный контейнер — тоже PDC. */
    private record Type<T, Z>(ItemTagType<T, Z> old) implements PersistentDataType<Object, Z> {
        @SuppressWarnings("unchecked")
        @Override public Class<Object> getPrimitiveType() {
            Class<?> type = old.getPrimitiveType();
            return (Class<Object>) (type == CustomItemTagContainer.class ? PersistentDataContainer.class : type);
        }

        @Override public Class<Z> getComplexType() { return old.getComplexType(); }

        @Override public Object toPrimitive(Z value, PersistentDataAdapterContext context) {
            T out = old.toPrimitive(value, new Context(context));
            return out instanceof CustomTags tags ? tags.wrapped : out;
        }

        @SuppressWarnings("unchecked")
        @Override public Z fromPrimitive(Object value, PersistentDataAdapterContext context) {
            Object in = value instanceof PersistentDataContainer tags ? new CustomTags(tags) : value;
            return old.fromPrimitive((T) in, new Context(context));
        }
    }
}
