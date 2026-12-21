package net.minecraft.network.codec;

import com.google.gson.JsonElement;
import com.google.gson.JsonParser;
import io.netty.buffer.ByteBuf;
import java.nio.charset.StandardCharsets;
import java.util.Optional;
import java.util.OptionalInt;
import java.util.function.Function;

/**
 * NMS {@code ByteBufCodecs}: в 26.3 это интерфейс с константами
 * {@link StreamCodec}. CraftEngine читает их как поля и вызывает
 * {@code encode}/{@code decode}.
 */
public interface ByteBufCodecs {
    int MAX_INITIAL_COLLECTION_SIZE = 65536;

    StreamCodec<Boolean> BOOL = codec(
            (buf, value) -> buf.writeBoolean(value), ByteBuf::readBoolean);
    StreamCodec<Byte> BYTE = codec(
            (buf, value) -> buf.writeByte(value), ByteBuf::readByte);
    StreamCodec<Float> ROTATION_BYTE = codec(
            (buf, value) -> buf.writeByte((int) (value * 256.0F / 360.0F)),
            buf -> buf.readByte() * 360.0F / 256.0F);
    StreamCodec<Short> SHORT = codec(
            (buf, value) -> buf.writeShort(value), ByteBuf::readShort);
    StreamCodec<Integer> UNSIGNED_SHORT = codec(
            (buf, value) -> buf.writeShort(value), buf -> buf.readUnsignedShort());
    StreamCodec<Integer> INT = codec(
            (buf, value) -> buf.writeInt(value), ByteBuf::readInt);
    StreamCodec<Integer> VAR_INT = codec(
            ByteBufCodecs::writeVarInt, ByteBufCodecs::readVarInt);
    StreamCodec<OptionalInt> OPTIONAL_VAR_INT = codec(
            (buf, value) -> writeVarInt(buf, value.orElse(-1)),
            buf -> {
                int value = readVarInt(buf);
                return value == -1 ? OptionalInt.empty() : OptionalInt.of(value);
            });
    StreamCodec<Long> LONG = codec(
            (buf, value) -> buf.writeLong(value), ByteBuf::readLong);
    StreamCodec<Long> VAR_LONG = codec(
            ByteBufCodecs::writeVarLong, ByteBufCodecs::readVarLong);
    StreamCodec<Float> FLOAT = codec(
            (buf, value) -> buf.writeFloat(value), ByteBuf::readFloat);
    StreamCodec<Double> DOUBLE = codec(
            (buf, value) -> buf.writeDouble(value), ByteBuf::readDouble);
    StreamCodec<byte[]> BYTE_ARRAY = byteArray(2_097_151);
    StreamCodec<long[]> LONG_ARRAY = codec(
            (buf, value) -> {
                writeVarInt(buf, value.length);
                for (long entry : value) {
                    buf.writeLong(entry);
                }
            },
            buf -> {
                long[] out = new long[Math.min(readVarInt(buf), MAX_INITIAL_COLLECTION_SIZE)];
                for (int i = 0; i < out.length; i++) {
                    out[i] = buf.readLong();
                }
                return out;
            });
    StreamCodec<java.util.BitSet> BIT_SET = codec(
            (buf, value) -> {
                long[] words = value.toLongArray();
                writeVarInt(buf, words.length);
                for (long word : words) {
                    buf.writeLong(word);
                }
            },
            buf -> java.util.BitSet.valueOf(new long[readVarInt(buf)]));
    StreamCodec<String> STRING_UTF8 = stringUtf8(32767);
    StreamCodec<Object> TAG = StreamCodec.unit(null);
    StreamCodec<Object> TRUSTED_TAG = StreamCodec.unit(null);
    StreamCodec<Object> COMPOUND_TAG = StreamCodec.unit(null);
    StreamCodec<Object> TRUSTED_COMPOUND_TAG = StreamCodec.unit(null);
    StreamCodec<Optional<Object>> OPTIONAL_COMPOUND_TAG = StreamCodec.unit(Optional.empty());
    StreamCodec<Object> VECTOR3F = StreamCodec.unit(null);
    StreamCodec<Object> QUATERNIONF = StreamCodec.unit(null);
    StreamCodec<Integer> CONTAINER_ID = VAR_INT;
    StreamCodec<Object> GAME_PROFILE_PROPERTIES = StreamCodec.unit(null);
    StreamCodec<String> PLAYER_NAME = STRING_UTF8;
    StreamCodec<Object> GAME_PROFILE = StreamCodec.unit(null);
    StreamCodec<Integer> RGB_COLOR = INT;
    StreamCodec<java.time.Instant> INSTANT = codec(
            (buf, value) -> buf.writeLong(value.toEpochMilli()),
            buf -> java.time.Instant.ofEpochMilli(buf.readLong()));
    int PUBLIC_KEY_SIZE = 256;
    int MAX_PUBLIC_KEY_HEADER_SIZE = 512;
    int MAX_PUBLIC_KEY_LENGTH = 1024;
    StreamCodec<java.security.PublicKey> PUBLIC_KEY = StreamCodec.unit(null);

    private static <T> StreamCodec<T> codec(Encoder<T> encoder, Function<ByteBuf, T> decoder) {
        return new StreamCodec<T>() {
            @Override
            public void encode(Object output, T value) {
                encoder.encode((ByteBuf) output, value);
            }

            @Override
            public T decode(Object buffer) {
                return decoder.apply((ByteBuf) buffer);
            }
        };
    }

    private static void writeVarInt(ByteBuf buf, int value) {
        while ((value & ~0x7F) != 0) {
            buf.writeByte((value & 0x7F) | 0x80);
            value >>>= 7;
        }
        buf.writeByte(value);
    }

    private static int readVarInt(ByteBuf buf) {
        int value = 0;
        int position = 0;
        while (true) {
            int b = buf.readUnsignedByte();
            value |= (b & 0x7F) << position;
            if ((b & 0x80) == 0) {
                return value;
            }
            position += 7;
            if (position >= 35) {
                throw new IllegalArgumentException("VarInt too big");
            }
        }
    }

    private static void writeVarLong(ByteBuf buf, long value) {
        while ((value & ~0x7FL) != 0L) {
            buf.writeByte((int) (value & 0x7F) | 0x80);
            value >>>= 7;
        }
        buf.writeByte((int) value);
    }

    private static long readVarLong(ByteBuf buf) {
        long value = 0;
        int position = 0;
        while (true) {
            int b = buf.readUnsignedByte();
            value |= (long) (b & 0x7F) << position;
            if ((b & 0x80) == 0) {
                return value;
            }
            position += 7;
            if (position >= 70) {
                throw new IllegalArgumentException("VarLong too big");
            }
        }
    }

    private static StreamCodec<String> stringUtf8Codec(int maxLength) {
        return codec((buf, value) -> {
            byte[] bytes = value.getBytes(StandardCharsets.UTF_8);
            writeVarInt(buf, bytes.length);
            buf.writeBytes(bytes);
        }, buf -> {
            int length = Math.min(readVarInt(buf), maxLength * 4);
            byte[] bytes = new byte[Math.max(0, length)];
            buf.readBytes(bytes);
            return new String(bytes, StandardCharsets.UTF_8);
        });
    }

    static StreamCodec<byte[]> byteArray(int maxLength) {
        return codec((buf, value) -> {
            writeVarInt(buf, value.length);
            buf.writeBytes(value);
        }, buf -> {
            int length = Math.min(readVarInt(buf), maxLength);
            byte[] bytes = new byte[Math.max(0, length)];
            buf.readBytes(bytes);
            return bytes;
        });
    }

    static StreamCodec<String> stringUtf8(int maxLength) {
        return stringUtf8Codec(maxLength);
    }

    static StreamCodec<java.util.BitSet> fixedBitSet(int size) {
        return BIT_SET;
    }

    static StreamCodec<Optional<Object>> optionalTagCodec(
            java.util.function.Supplier<Object> accounter) {
        return StreamCodec.unit(Optional.empty());
    }

    static StreamCodec<Object> tagCodec(java.util.function.Supplier<Object> accounter) {
        return TAG;
    }

    static StreamCodec<Object> compoundTagCodec(java.util.function.Supplier<Object> accounter) {
        return COMPOUND_TAG;
    }

    static <T> StreamCodec<T> fromCodecTrusted(com.mojang.serialization.Codec<T> codec) {
        return StreamCodec.unit(null);
    }

    static <T> StreamCodec<T> fromCodec(com.mojang.serialization.Codec<T> codec) {
        return StreamCodec.unit(null);
    }

    static <T> StreamCodec<T> fromCodec(com.mojang.serialization.Codec<T> codec,
            java.util.function.Supplier<Object> accounter) {
        return StreamCodec.unit(null);
    }

    static <T> StreamCodec<T> optional(StreamCodec<T> codec) {
        return codec;
    }

    static <T> StreamCodec<T> trackDepth(StreamCodec<T> codec) {
        return codec;
    }

    /** {@code ByteBufCodecs.idMapper(IntFunction, ToIntFunction)} (26.3). */
    static <T> StreamCodec<T> idMapper(java.util.function.IntFunction<T> byId,
            java.util.function.ToIntFunction<T> toId) {
        return new StreamCodec<T>() {
            @Override
            public void encode(Object output, T value) {
                writeVarInt((ByteBuf) output, toId.applyAsInt(value));
            }

            @Override
            public T decode(Object buffer) {
                return byId.apply(readVarInt((ByteBuf) buffer));
            }
        };
    }

    /** {@code ByteBufCodecs.idMapper(IdMap)}. */
    static <T> StreamCodec<T> idMapper(net.minecraft.core.IdMap<T> idMap) {
        return idMapper(idMap::byId, idMap::getId);
    }

    @SuppressWarnings("unchecked")
    static StreamCodec<JsonElement> lenientJson(int maxLength) {
        return (StreamCodec<JsonElement>) (StreamCodec<?>) codec((buf, value) -> {
            String text = value.toString();
            byte[] bytes = text.getBytes(StandardCharsets.UTF_8);
            writeVarInt(buf, bytes.length);
            buf.writeBytes(bytes);
        }, buf -> {
            int length = Math.min(readVarInt(buf), maxLength * 4);
            byte[] bytes = new byte[Math.max(0, length)];
            buf.readBytes(bytes);
            return JsonParser.parseString(new String(bytes, StandardCharsets.UTF_8));
        });
    }

    @FunctionalInterface
    interface Encoder<T> {
        void encode(ByteBuf buf, T value);
    }

    /** {@code ByteBufCodecs.list()} (26.3: CodecOperation). */
    @SuppressWarnings({"rawtypes", "unchecked"})
    static StreamCodec.CodecOperation list() {
        return new StreamCodec.CodecOperation() {
            @Override
            public StreamCodec apply(StreamCodec element) {
                return new StreamCodec() {
                    @Override
                    public void encode(Object output, Object value) {
                        java.util.List<?> list = (java.util.List<?>) value;
                        writeVarInt((ByteBuf) output, list.size());
                        for (Object item : list) {
                            element.encode(output, item);
                        }
                    }

                    @Override
                    public Object decode(Object buffer) {
                        int size = Math.min(readVarInt((ByteBuf) buffer), MAX_INITIAL_COLLECTION_SIZE);
                        java.util.List<Object> list = new java.util.ArrayList<>(size);
                        for (int i = 0; i < size; i++) {
                            list.add(element.decode(buffer));
                        }
                        return list;
                    }
                };
            }
        };
    }

    static StreamCodec.CodecOperation list(int maxLength) {
        return list();
    }

    static StreamCodec.CodecOperation fixedSizeList(int size) {
        return list();
    }

    @SuppressWarnings({"rawtypes", "unchecked"})
    static StreamCodec.CodecOperation collection(java.util.function.IntFunction factory) {
        return new StreamCodec.CodecOperation() {
            @Override
            public StreamCodec apply(StreamCodec element) {
                return new StreamCodec() {
                    @Override
                    public void encode(Object output, Object value) {
                        java.util.Collection<?> collection = (java.util.Collection<?>) value;
                        writeVarInt((ByteBuf) output, collection.size());
                        for (Object item : collection) {
                            element.encode(output, item);
                        }
                    }

                    @Override
                    public Object decode(Object buffer) {
                        int size = Math.min(readVarInt((ByteBuf) buffer), MAX_INITIAL_COLLECTION_SIZE);
                        java.util.Collection<Object> out =
                                (java.util.Collection<Object>) factory.apply(size);
                        for (int i = 0; i < size; i++) {
                            out.add(element.decode(buffer));
                        }
                        return out;
                    }
                };
            }
        };
    }

    static StreamCodec.CodecOperation collection(java.util.function.IntFunction factory,
            int maxLength) {
        return collection(factory);
    }

    static StreamCodec.CodecOperation fixedSizeCollection(java.util.function.IntFunction factory,
            int size) {
        return collection(factory);
    }

    @SuppressWarnings({"rawtypes", "unchecked"})
    static <B, K, V, M extends java.util.Map<K, V>> StreamCodec<M> map(
            java.util.function.IntFunction<M> factory, StreamCodec<K> keyCodec,
            StreamCodec<V> valueCodec) {
        return new StreamCodec<M>() {
            @Override
            public void encode(Object output, M value) {
                writeVarInt((ByteBuf) output, value.size());
                for (java.util.Map.Entry<K, V> entry : value.entrySet()) {
                    keyCodec.encode(output, entry.getKey());
                    valueCodec.encode(output, entry.getValue());
                }
            }

            @Override
            public M decode(Object buffer) {
                int size = Math.min(readVarInt((ByteBuf) buffer), MAX_INITIAL_COLLECTION_SIZE);
                M out = factory.apply(size);
                for (int i = 0; i < size; i++) {
                    out.put(keyCodec.decode(buffer), valueCodec.decode(buffer));
                }
                return out;
            }
        };
    }

    static <B, K, V, M extends java.util.Map<K, V>> StreamCodec<M> map(
            java.util.function.IntFunction<M> factory, StreamCodec<K> keyCodec,
            StreamCodec<V> valueCodec, int maxLength) {
        return map(factory, keyCodec, valueCodec);
    }

    @SuppressWarnings({"rawtypes", "unchecked"})
    static StreamCodec.CodecOperation lengthPrefixed(int maxLength) {
        return new StreamCodec.CodecOperation() {
            @Override
            public StreamCodec apply(StreamCodec codec) {
                return codec;
            }
        };
    }

    static StreamCodec.CodecOperation lengthPrefixed(int maxLength,
            java.util.function.BiFunction prefixer) {
        return lengthPrefixed(maxLength);
    }

    static StreamCodec.CodecOperation registryFriendlyLengthPrefixed(int maxLength) {
        return lengthPrefixed(maxLength);
    }

    @SuppressWarnings({"rawtypes", "unchecked"})
    static <T, V> StreamCodec.CodecOperation fromCodec(
            com.mojang.serialization.DynamicOps<T> ops, com.mojang.serialization.Codec<V> codec) {
        return new StreamCodec.CodecOperation() {
            @Override
            public StreamCodec apply(StreamCodec ignored) {
                return StreamCodec.unit(null);
            }
        };
    }

    @SuppressWarnings({"rawtypes", "unchecked"})
    static <B, L, R> StreamCodec<Object> either(StreamCodec<L> left, StreamCodec<R> right) {
        return new StreamCodec<Object>() {
            @Override
            public void encode(Object output, Object value) {
                com.mojang.datafixers.util.Either<?, ?> either =
                        (com.mojang.datafixers.util.Either<?, ?>) value;
                either.map(leftValue -> {
                    ((ByteBuf) output).writeBoolean(true);
                    left.encode(output, (L) leftValue);
                    return null;
                }, rightValue -> {
                    ((ByteBuf) output).writeBoolean(false);
                    right.encode(output, (R) rightValue);
                    return null;
                });
            }

            @Override
            public Object decode(Object buffer) {
                return ((ByteBuf) buffer).readBoolean()
                        ? com.mojang.datafixers.util.Either.left(left.decode(buffer))
                        : com.mojang.datafixers.util.Either.right(right.decode(buffer));
            }
        };
    }

    static <T> StreamCodec<T> registry(net.minecraft.resources.ResourceKey<?> registry) {
        return StreamCodec.unit(null);
    }

    static <T> StreamCodec<T> holderRegistry(net.minecraft.resources.ResourceKey<?> registry) {
        return StreamCodec.unit(null);
    }

    static <T> StreamCodec<T> holder(net.minecraft.resources.ResourceKey<?> registry,
            StreamCodec<T> codec) {
        return codec;
    }

    static <T> StreamCodec<T> holderSet(net.minecraft.resources.ResourceKey<?> registry) {
        return StreamCodec.unit(null);
    }

    static <T> StreamCodec<T> fromCodecWithRegistries(java.util.function.Supplier<Object> ignored) {
        return StreamCodec.unit(null);
    }

    static <T> StreamCodec<T> fromCodecWithRegistries(com.mojang.serialization.Codec<T> codec) {
        return StreamCodec.unit(null);
    }

    static <T> StreamCodec<T> fromCodecWithRegistriesTrusted(
            com.mojang.serialization.Codec<T> codec) {
        return StreamCodec.unit(null);
    }
}
