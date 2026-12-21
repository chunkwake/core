package net.minecraft.util;

import com.mojang.serialization.Codec;
import java.util.function.Function;
import java.util.function.Supplier;

/** NMS {@code StringRepresentable}. */
public interface StringRepresentable {
    int PRE_BUILT_MAP_THRESHOLD = 16;

    String getSerializedName();

    /** {@code StringRepresentable.fromEnum(Supplier)} (BlockStateProperties и др.). */
    static <E extends Enum<E> & StringRepresentable> EnumCodec<E> fromEnum(Supplier<E[]> supplier) {
        E[] values = supplier.get();
        return new EnumCodec<>(values, name -> {
            for (E value : values) {
                if (value.getSerializedName().equals(name)) {
                    return value;
                }
            }
            return null;
        });
    }

    static <E extends Enum<E> & StringRepresentable> EnumCodec<E> fromEnumWithMapping(
            Supplier<E[]> supplier, Function<String, String> mapper) {
        E[] values = supplier.get();
        return new EnumCodec<>(values, name -> {
            String mapped = mapper.apply(name);
            for (E value : values) {
                if (value.getSerializedName().equals(mapped)) {
                    return value;
                }
            }
            return null;
        });
    }

    static <T extends StringRepresentable> Codec<T> fromValues(Supplier<T[]> supplier) {
        T[] values = supplier.get();
        return Codec.STRING.comapFlatMap(name -> {
            for (T value : values) {
                if (value.getSerializedName().equals(name)) {
                    return com.mojang.serialization.DataResult.success(value);
                }
            }
            return com.mojang.serialization.DataResult.error(
                    () -> "Unknown value: " + name);
        }, StringRepresentable::getSerializedName);
    }

    static <T extends StringRepresentable> Function<String, T> createNameLookup(T[] values) {
        return createNameLookup(values, StringRepresentable::getSerializedName);
    }

    static <T> Function<String, T> createNameLookup(T[] values, Function<T, String> naming) {
        return name -> {
            for (T value : values) {
                if (naming.apply(value).equals(name)) {
                    return value;
                }
            }
            return null;
        };
    }

    static com.mojang.serialization.Keyable keys(StringRepresentable[] values) {
        return new com.mojang.serialization.Keyable() {
            @Override
            public <T> java.util.stream.Stream<T> keys(
                    com.mojang.serialization.DynamicOps<T> ops) {
                return java.util.Arrays.stream(values).map(v -> ops.createString(v.getSerializedName()));
            }
        };
    }

    /** База {@code EnumCodec}: Codec по {@link #getSerializedName()}. */
    class StringRepresentableCodec<S extends StringRepresentable> implements Codec<S> {
        private final Codec<S> codec;

        public StringRepresentableCodec(S[] values, Function<String, S> resolver,
                java.util.function.ToIntFunction<S> indexer) {
            this.codec = Codec.STRING.comapFlatMap(name -> {
                S value = resolver.apply(name);
                return value == null
                        ? com.mojang.serialization.DataResult.error(
                                () -> "Unknown value: " + name)
                        : com.mojang.serialization.DataResult.success(value);
            }, StringRepresentable::getSerializedName);
        }

        @Override
        public <T> com.mojang.serialization.DataResult<com.mojang.datafixers.util.Pair<S, T>> decode(
                com.mojang.serialization.DynamicOps<T> ops, T input) {
            return this.codec.decode(ops, input);
        }

        @Override
        public <T> com.mojang.serialization.DataResult<T> encode(S input,
                com.mojang.serialization.DynamicOps<T> ops, T prefix) {
            return this.codec.encode(input, ops, prefix);
        }
    }

    /** {@code StringRepresentable.EnumCodec}: поиск по имени. */
    class EnumCodec<E extends Enum<E> & StringRepresentable>
            extends StringRepresentableCodec<E> {
        private final Function<String, E> resolver;

        public EnumCodec(E[] values, Function<String, E> resolver) {
            super(values, resolver, Enum::ordinal);
            this.resolver = resolver;
        }

        public E byName(String name) {
            return this.resolver.apply(name);
        }

        public E byName(String name, E fallback) {
            E value = this.resolver.apply(name);
            return value == null ? fallback : value;
        }

        public E byName(String name, Supplier<? extends E> fallback) {
            E value = this.resolver.apply(name);
            return value == null ? fallback.get() : value;
        }
    }
}
