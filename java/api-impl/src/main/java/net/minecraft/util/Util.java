package net.minecraft.util;

import java.util.function.Consumer;
import java.util.function.Supplier;
import net.minecraft.resources.Identifier;

/** NMS {@code Util}. */
public class Util {
    private Util() {
    }

    /** {@code Util.make(T, Consumer)} (26.3, CraftEngine: Block-классы). */
    public static <T> T make(T value, Consumer<T> consumer) {
        if (consumer != null) {
            consumer.accept(value);
        }
        return value;
    }

    /** {@code Util.make(Supplier)} (26.3). */
    public static <T> T make(Supplier<T> supplier) {
        return supplier.get();
    }

    /** {@code Util.mapValues(Map, Function)} (26.3, CraftEngine). */
    public static <K, V1, V2> java.util.Map<K, V2> mapValues(java.util.Map<K, V1> map,
            java.util.function.Function<? super V1, V2> mapper) {
        java.util.Map<K, V2> out = new java.util.LinkedHashMap<>();
        if (map != null) {
            for (java.util.Map.Entry<K, V1> entry : map.entrySet()) {
                out.put(entry.getKey(), mapper.apply(entry.getValue()));
            }
        }
        return out;
    }

    public static <K, V1, V2> java.util.Map<K, V2> mapValuesLazy(java.util.Map<K, V1> map,
            com.google.common.base.Function<V1, V2> mapper) {
        java.util.Map<K, V2> out = new java.util.LinkedHashMap<>();
        if (map != null) {
            for (java.util.Map.Entry<K, V1> entry : map.entrySet()) {
                out.put(entry.getKey(), mapper.apply(entry.getValue()));
            }
        }
        return out;
    }

    public static <T> T make(Supplier<T> supplier, Consumer<T> consumer) {
        T value = supplier.get();
        if (consumer != null) {
            consumer.accept(value);
        }
        return value;
    }

    /** {@code Util.makeDescriptionId(String, Identifier)} (Block/Item descriptionId). */
    public static String makeDescriptionId(String prefix, Identifier id) {
        if (id == null) {
            return prefix + ".minecraft.air";
        }
        return prefix + "." + id.getNamespace() + "." + id.getPath();
    }
}
