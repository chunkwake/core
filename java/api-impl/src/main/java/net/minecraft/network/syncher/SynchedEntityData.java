package net.minecraft.network.syncher;

import java.util.HashMap;
import java.util.Map;

/** NMS {@code SynchedEntityData} (минимально) + DataValue/DataItem. */
public class SynchedEntityData {
    private static final java.util.concurrent.atomic.AtomicInteger NEXT_ID =
            new java.util.concurrent.atomic.AtomicInteger();
    private final Map<EntityDataAccessor<?>, Object> values = new HashMap<>();

    /** {@code SynchedEntityData.defineId(Class, EntityDataSerializer)} (26.3). */
    public static <T> EntityDataAccessor<T> defineId(Class<?> owner,
            EntityDataSerializer<T> serializer) {
        return new EntityDataAccessor<>(NEXT_ID.getAndIncrement(), serializer);
    }

    public <T> T get(EntityDataAccessor<T> accessor) {
        @SuppressWarnings("unchecked")
        T value = (T) this.values.get(accessor);
        return value;
    }

    /** {@code SynchedEntityData.getItem(EntityDataAccessor)} (LevelledMobs). */
    private <T> DataItem<T> getItem(EntityDataAccessor<T> accessor) {
        return new DataItem<>(accessor, this.get(accessor));
    }

    public java.util.List<DataValue<?>> packAll() {
        return this.getNonDefaultValues();
    }

    public <T> void set(EntityDataAccessor<T> accessor, T value, boolean force) {
        this.set(accessor, value);
    }

    public <T> void set(EntityDataAccessor<T> accessor, T value) {
        this.values.put(accessor, value);
    }

    /** Значение метаданных в сетевом виде (id + serializer + value). */
    public static final class DataValue<T> {
        private final int id;
        private final EntityDataSerializer<T> serializer;
        private final T value;

        public DataValue(int id, EntityDataSerializer<T> serializer, T value) {
            this.id = id;
            this.serializer = serializer;
            this.value = value;
        }

        public int id() {
            return this.id;
        }

        public EntityDataSerializer<T> serializer() {
            return this.serializer;
        }

        public T value() {
            return this.value;
        }

        public static <T> DataValue<T> create(EntityDataAccessor<T> accessor, T value) {
            return new DataValue<>(accessor.getId(), accessor.getSerializer(), value);
        }

        public int getId() {
            return this.id;
        }

        public EntityDataSerializer<T> getSerializer() {
            return this.serializer;
        }

        public T getValue() {
            return this.value;
        }

        public void setValue(T value) {
        }
    }

    /** Пара accessor→value; {@link #value()} даёт {@link DataValue}. */
    public static final class DataItem<T> {
        private final EntityDataAccessor<T> accessor;
        private final T value;

        public DataItem(EntityDataAccessor<T> accessor, T value) {
            this.accessor = accessor;
            this.value = value;
        }

        public EntityDataAccessor<T> accessor() {
            return this.accessor;
        }

        /** {@code DataItem.getAccessor()} (LevelledMobs). */
        public EntityDataAccessor<T> getAccessor() {
            return this.accessor;
        }

        /** {@code DataItem.getValue()} (LevelledMobs). */
        public DataValue<T> getValue() {
            return this.value();
        }

        public T rawValue() {
            return this.value;
        }

        public DataValue<T> value() {
            return new DataValue<>(this.accessor.getId(), this.accessor.getSerializer(),
                    this.value);
        }
    }

    /** {@code SynchedEntityData.getNonDefaultValues()} (LevelledMobs). */
    @SuppressWarnings({"unchecked", "rawtypes"})
    public java.util.List<DataValue<?>> getNonDefaultValues() {
        java.util.List<DataValue<?>> out = new java.util.ArrayList<>();
        for (java.util.Map.Entry<EntityDataAccessor<?>, Object> entry : this.values.entrySet()) {
            out.add(new DataValue(entry.getKey().getId(),
                    entry.getKey().getSerializer(), entry.getValue()));
        }
        return out;
    }

    /** {@code SynchedEntityData.define(...)}. */
    public <T> void define(EntityDataAccessor<T> accessor, T value) {
        this.set(accessor, value);
    }

    public static final class Builder {
        public <T> Builder define(EntityDataAccessor<T> accessor, T value) {
            return this;
        }

        public SynchedEntityData build() {
            return new SynchedEntityData();
        }
    }
}
