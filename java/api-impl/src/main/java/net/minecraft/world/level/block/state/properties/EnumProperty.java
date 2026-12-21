package net.minecraft.world.level.block.state.properties;

import java.util.Arrays;
import java.util.List;
import java.util.Optional;
import java.util.function.Predicate;
import net.minecraft.util.StringRepresentable;

/** NMS {@code EnumProperty}. */
public final class EnumProperty<T extends Enum<T> & StringRepresentable> extends Property<T> {
    /** Поле, которое ищет CraftEngine (getValues). */
    private final List<T> values;

    private EnumProperty(String name, Class<T> type, List<T> values) {
        super(name, type, values);
        this.values = List.copyOf(values);
    }

    /** Перегрузки 26.3: без значений, с фильтром, varargs и готовым списком. */
    public static <T extends Enum<T> & StringRepresentable> EnumProperty<T> create(
            String name, Class<T> type) {
        return create(name, type, type.getEnumConstants());
    }

    @SuppressWarnings("unchecked")
    public static <T extends Enum<T> & StringRepresentable> EnumProperty<T> create(
            String name, Class<T> type, Predicate<T> filter) {
        return create(name, type, Arrays.stream(type.getEnumConstants()).filter(filter).toArray(
                n -> (T[]) java.lang.reflect.Array.newInstance(type, n)));
    }

    @SafeVarargs
    public static <T extends Enum<T> & StringRepresentable> EnumProperty<T> create(
            String name, Class<T> type, T... values) {
        return create(name, type, Arrays.asList(values));
    }

    public static <T extends Enum<T> & StringRepresentable> EnumProperty<T> create(
            String name, Class<T> type, List<T> values) {
        return new EnumProperty<>(name, type, values);
    }

    @Override
    public List<T> getPossibleValues() {
        return this.values;
    }

    @Override
    public Optional<T> getValue(String value) {
        for (T entry : this.values) {
            if (entry.getSerializedName().equals(value)) {
                return Optional.of(entry);
            }
        }
        return Optional.empty();
    }

    public String getName(T value) {
        return value.getSerializedName();
    }

    public int getInternalIndex(T value) {
        return this.values.indexOf(value);
    }

    public int getInternalIndex(Comparable<?> value) {
        return this.values.indexOf(value);
    }

    public String getName(Comparable<?> value) {
        return value instanceof StringRepresentable repr
                ? repr.getSerializedName()
                : String.valueOf(value);
    }

    @Override
    public Optional<T> parseValue(String value) {
        return this.getValue(value);
    }
}
