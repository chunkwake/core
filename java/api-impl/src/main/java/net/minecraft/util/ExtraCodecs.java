package net.minecraft.util;

import com.mojang.serialization.Codec;

/** NMS {@code ExtraCodecs}: дополнительные codec-константы. */
public final class ExtraCodecs {
    public static final Codec<String> NON_EMPTY_STRING = Codec.STRING;
    public static final Codec<com.google.gson.JsonElement> JSON =
            Codec.STRING.xmap(com.google.gson.JsonParser::parseString, Object::toString);
    public static final Codec<Object> JAVA = Codec.STRING.xmap(s -> s, Object::toString);
    public static final Codec<Object> NBT = Codec.STRING.xmap(s -> s, Object::toString);
    public static final Codec<Integer> UNSIGNED_BYTE = Codec.intRange(0, 255);
    public static final Codec<Integer> NON_NEGATIVE_INT = Codec.intRange(0, Integer.MAX_VALUE);
    public static final Codec<Integer> POSITIVE_INT = Codec.intRange(1, Integer.MAX_VALUE);
    public static final Codec<Long> NON_NEGATIVE_LONG =
            Codec.LONG.flatXmap(
                    v -> v >= 0 ? com.mojang.serialization.DataResult.success(v)
                            : com.mojang.serialization.DataResult.error(() -> "negative"),
                    v -> v >= 0 ? com.mojang.serialization.DataResult.success(v)
                            : com.mojang.serialization.DataResult.error(() -> "negative"));
    public static final Codec<Long> POSITIVE_LONG = NON_NEGATIVE_LONG;
    public static final Codec<Float> NON_NEGATIVE_FLOAT =
            Codec.FLOAT.flatXmap(
                    v -> v >= 0 ? com.mojang.serialization.DataResult.success(v)
                            : com.mojang.serialization.DataResult.error(() -> "negative"),
                    v -> v >= 0 ? com.mojang.serialization.DataResult.success(v)
                            : com.mojang.serialization.DataResult.error(() -> "negative"));
    public static final Codec<Float> POSITIVE_FLOAT = NON_NEGATIVE_FLOAT;
    public static final Codec<byte[]> BASE64_STRING = Codec.STRING.xmap(
            s -> java.util.Base64.getDecoder().decode(s),
            b -> java.util.Base64.getEncoder().encodeToString(b));
    public static final Codec<String> ESCAPED_STRING = Codec.STRING;
    public static final Codec<Integer> CODEPOINT = Codec.INT;
    public static final Codec<String> RESOURCE_PATH_CODEC = Codec.STRING;
    public static final Codec<String> CHAT_STRING = Codec.STRING;
    public static final Codec<String> PLAYER_NAME = Codec.STRING;
    public static final Codec<java.util.regex.Pattern> PATTERN =
            Codec.STRING.xmap(java.util.regex.Pattern::compile, java.util.regex.Pattern::pattern);
    public static final Codec<java.time.Instant> INSTANT_ISO8601 =
            Codec.STRING.xmap(java.time.Instant::parse, java.time.Instant::toString);
    public static final Codec<java.net.URI> UNTRUSTED_URI =
            Codec.STRING.xmap(java.net.URI::create, java.net.URI::toString);
    public static final Codec<java.util.BitSet> BIT_SET = Codec.STRING.xmap(
            s -> new java.util.BitSet(), set -> "");
    public static final int MAX_PROPERTY_NAME_LENGTH = 64;
    public static final int MAX_PROPERTY_VALUE_LENGTH = 32767;
    public static final int MAX_PROPERTY_SIGNATURE_LENGTH = 1024;
    public static final int MAX_PROPERTIES = 1024;

    private ExtraCodecs() {
    }

    /** Замена {@code Codec.unit}, которой нет в DFU 10: всегда одно значение. */
    public static <T> Codec<T> unit(T value) {
        return Codec.STRING.xmap(ignored -> value, ignored -> "");
    }

    /** {@code ExtraCodecs.legacyEnum(Function)} (26.3: свойства блоков). */
    public static <E extends Enum<E>> Codec<E> legacyEnum(
            java.util.function.Function<String, E> resolver) {
        return Codec.STRING.comapFlatMap(name -> {
            E value = resolver.apply(name);
            return value == null
                    ? com.mojang.serialization.DataResult.error(() -> "Unknown value: " + name)
                    : com.mojang.serialization.DataResult.success(value);
        }, Enum::name);
    }

    /** {@code ExtraCodecs.intRange(int, int)} (CraftEngine Studio packets). */
    public static Codec<Integer> intRange(int min, int max) {
        return Codec.intRange(min, max);
    }

    /** {@code ExtraCodecs.longRange(int, int)}. */
    public static Codec<Long> longRange(int min, int max) {
        return Codec.LONG.flatXmap(
                v -> v >= min && v <= max ? com.mojang.serialization.DataResult.success(v)
                        : com.mojang.serialization.DataResult.error(() -> "out of range"),
                v -> v >= min && v <= max ? com.mojang.serialization.DataResult.success(v)
                        : com.mojang.serialization.DataResult.error(() -> "out of range"));
    }

    /** {@code ExtraCodecs.floatRange(float, float)}. */
    public static Codec<Float> floatRange(float min, float max) {
        return Codec.FLOAT.flatXmap(
                v -> v >= min && v <= max ? com.mojang.serialization.DataResult.success(v)
                        : com.mojang.serialization.DataResult.error(() -> "out of range"),
                v -> v >= min && v <= max ? com.mojang.serialization.DataResult.success(v)
                        : com.mojang.serialization.DataResult.error(() -> "out of range"));
    }

    public static <E> Codec<E> idResolverCodec(java.util.function.ToIntFunction<E> toId,
            java.util.function.IntFunction<E> fromId, int unknownId) {
        return Codec.INT.flatXmap(
                id -> {
                    E value = fromId.apply(id);
                    return value == null
                            ? com.mojang.serialization.DataResult.error(() -> "unknown id " + id)
                            : com.mojang.serialization.DataResult.success(value);
                },
                value -> com.mojang.serialization.DataResult.success(toId.applyAsInt(value)));
    }

    public static <T> Codec<java.util.List<T>> compactListCodec(Codec<T> element) {
        return element.listOf();
    }

    public static <T> Codec<java.util.List<T>> compactListCodec(Codec<T> element,
            Codec<java.util.List<T>> fallback) {
        return fallback == null ? element.listOf() : fallback;
    }

    public static <T> Codec<java.util.List<T>> nonEmptyList(Codec<java.util.List<T>> codec) {
        return codec;
    }
}
