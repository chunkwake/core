package net.minecraft.network.codec;

import com.mojang.datafixers.util.Function3;
import com.mojang.datafixers.util.Function4;
import java.util.function.BiFunction;
import java.util.function.Function;

/**
 * NMS {@code StreamCodec} (PacketEvents/ProtocolLib/DH/CraftEngine).
 *
 * <p>В ваниле у интерфейса два параметра типа ({@code B, V}). Здесь
 * оставлен один, потому что стирание типов в байткоде совпадает, а
 * {@code encode}/{@code decode} работают через {@link Object}-буфер.
 */
public interface StreamCodec<T> {
    /** {@code StreamCodec.CodecOperation}: преобразование кодека (26.3). */
    interface CodecOperation<S, T> {
        StreamCodec<T> apply(StreamCodec<S> codec);
    }

    /** {@code StreamCodec.unit(V)} (CraftEngine). */
    static <T> StreamCodec<T> unit(T value) {
        return new StreamCodec<T>() {
            @Override
            public void encode(Object output, T ignored) {
            }

            @Override
            public T decode(Object buffer) {
                return value;
            }
        };
    }

    /** {@code StreamCodec.of(StreamEncoder, StreamDecoder)}. */
    static <T> StreamCodec<T> of(StreamEncoder<T> encoder, StreamDecoder<Object, T> decoder) {
        return new StreamCodec<T>() {
            @Override
            public void encode(Object output, T value) {
                encoder.encode(output, value);
            }

            @Override
            public T decode(Object buffer) {
                return decoder.decode(buffer);
            }
        };
    }

    /** {@code StreamCodec.ofMember(StreamMemberEncoder, StreamDecoder)}. */
    static <T> StreamCodec<T> ofMember(StreamMemberEncoder<Object, T> encoder,
            StreamDecoder<Object, T> decoder) {
        return new StreamCodec<T>() {
            @Override
            public void encode(Object output, T value) {
                encoder.encode(value, output);
            }

            @Override
            public T decode(Object buffer) {
                return decoder.decode(buffer);
            }
        };
    }

    /** {@code StreamCodec.composite} для одного компонента. */
    static <C, T1> StreamCodec<C> composite(StreamCodec<T1> codec1,
            Function<C, T1> getter1, Function<T1, C> ctor) {
        return new StreamCodec<C>() {
            @Override
            public void encode(Object output, C value) {
                codec1.encode(output, getter1.apply(value));
            }

            @Override
            public C decode(Object buffer) {
                return ctor.apply(codec1.decode(buffer));
            }
        };
    }

    static <C, T1, T2> StreamCodec<C> composite(StreamCodec<T1> codec1,
            Function<C, T1> getter1, StreamCodec<T2> codec2, Function<C, T2> getter2,
            BiFunction<T1, T2, C> ctor) {
        return new StreamCodec<C>() {
            @Override
            public void encode(Object output, C value) {
                codec1.encode(output, getter1.apply(value));
                codec2.encode(output, getter2.apply(value));
            }

            @Override
            public C decode(Object buffer) {
                T1 first = codec1.decode(buffer);
                T2 second = codec2.decode(buffer);
                return ctor.apply(first, second);
            }
        };
    }

    static <C, T1, T2, T3> StreamCodec<C> composite(StreamCodec<T1> codec1,
            Function<C, T1> getter1, StreamCodec<T2> codec2, Function<C, T2> getter2,
            StreamCodec<T3> codec3, Function<C, T3> getter3,
            Function3<T1, T2, T3, C> ctor) {
        return new StreamCodec<C>() {
            @Override
            public void encode(Object output, C value) {
                codec1.encode(output, getter1.apply(value));
                codec2.encode(output, getter2.apply(value));
                codec3.encode(output, getter3.apply(value));
            }

            @Override
            public C decode(Object buffer) {
                T1 first = codec1.decode(buffer);
                T2 second = codec2.decode(buffer);
                T3 third = codec3.decode(buffer);
                return ctor.apply(first, second, third);
            }
        };
    }

    static <C, T1, T2, T3, T4> StreamCodec<C> composite(StreamCodec<T1> codec1,
            Function<C, T1> getter1, StreamCodec<T2> codec2, Function<C, T2> getter2,
            StreamCodec<T3> codec3, Function<C, T3> getter3,
            StreamCodec<T4> codec4, Function<C, T4> getter4,
            Function4<T1, T2, T3, T4, C> ctor) {
        return new StreamCodec<C>() {
            @Override
            public void encode(Object output, C value) {
                codec1.encode(output, getter1.apply(value));
                codec2.encode(output, getter2.apply(value));
                codec3.encode(output, getter3.apply(value));
                codec4.encode(output, getter4.apply(value));
            }

            @Override
            public C decode(Object buffer) {
                T1 first = codec1.decode(buffer);
                T2 second = codec2.decode(buffer);
                T3 third = codec3.decode(buffer);
                T4 fourth = codec4.decode(buffer);
                return ctor.apply(first, second, third, fourth);
            }
        };
    }

    static <C, T1, T2, T3, T4, T5> StreamCodec<C> composite(StreamCodec<T1> codec1,
            Function<C, T1> getter1, StreamCodec<T2> codec2, Function<C, T2> getter2,
            StreamCodec<T3> codec3, Function<C, T3> getter3, StreamCodec<T4> codec4,
            Function<C, T4> getter4, StreamCodec<T5> codec5, Function<C, T5> getter5,
            com.mojang.datafixers.util.Function5<T1, T2, T3, T4, T5, C> ctor) {
        return new StreamCodec<C>() {
            @Override
            public void encode(Object output, C value) {
                codec1.encode(output, getter1.apply(value));
                codec2.encode(output, getter2.apply(value));
                codec3.encode(output, getter3.apply(value));
                codec4.encode(output, getter4.apply(value));
                codec5.encode(output, getter5.apply(value));
            }

            @Override
            public C decode(Object buffer) {
                T1 v1 = codec1.decode(buffer);
                T2 v2 = codec2.decode(buffer);
                T3 v3 = codec3.decode(buffer);
                T4 v4 = codec4.decode(buffer);
                T5 v5 = codec5.decode(buffer);
                return ctor.apply(v1, v2, v3, v4, v5);
            }
        };
    }

    @SuppressWarnings({"rawtypes", "unchecked"})
    static StreamCodec composite(
            StreamCodec codec1, Function getter1,
            StreamCodec codec2, Function getter2,
            StreamCodec codec3, Function getter3,
            StreamCodec codec4, Function getter4,
            StreamCodec codec5, Function getter5,
            StreamCodec codec6, Function getter6,
            StreamCodec codec7, Function getter7,
            StreamCodec codec8, Function getter8,
            StreamCodec codec9, Function getter9,
            StreamCodec codec10, Function getter10,
            StreamCodec codec11, Function getter11,
            StreamCodec codec12, Function getter12,
            StreamCodec codec13, Function getter13,
            StreamCodec codec14, Function getter14,
            com.mojang.datafixers.util.Function14 ctor) {
        return new StreamCodec() {
            @Override
            public void encode(Object output, Object value) {
                codec1.encode(output, getter1.apply(value));
                codec2.encode(output, getter2.apply(value));
                codec3.encode(output, getter3.apply(value));
                codec4.encode(output, getter4.apply(value));
                codec5.encode(output, getter5.apply(value));
                codec6.encode(output, getter6.apply(value));
                codec7.encode(output, getter7.apply(value));
                codec8.encode(output, getter8.apply(value));
                codec9.encode(output, getter9.apply(value));
                codec10.encode(output, getter10.apply(value));
                codec11.encode(output, getter11.apply(value));
                codec12.encode(output, getter12.apply(value));
                codec13.encode(output, getter13.apply(value));
                codec14.encode(output, getter14.apply(value));
            }

            @Override
            public Object decode(Object buffer) {
                Object v1 = codec1.decode(buffer);
                Object v2 = codec2.decode(buffer);
                Object v3 = codec3.decode(buffer);
                Object v4 = codec4.decode(buffer);
                Object v5 = codec5.decode(buffer);
                Object v6 = codec6.decode(buffer);
                Object v7 = codec7.decode(buffer);
                Object v8 = codec8.decode(buffer);
                Object v9 = codec9.decode(buffer);
                Object v10 = codec10.decode(buffer);
                Object v11 = codec11.decode(buffer);
                Object v12 = codec12.decode(buffer);
                Object v13 = codec13.decode(buffer);
                Object v14 = codec14.decode(buffer);
                return ctor.apply(v1, v2, v3, v4, v5, v6, v7, v8, v9, v10, v11, v12, v13, v14);
            }
        };
    }
    /** Кодирование значения в буфер (26.x). */
    default void encode(Object output, T value) {
    }

    /**
     * Декодирование из буфера (DecentHolograms: passengers).
     * По умолчанию — {@code null}; конкретные пакеты переопределяют.
     */
    default T decode(Object buffer) {
        return null;
    }

    /** {@code StreamCodec.map}: перевод значения в другой тип без смены формата. */
    default <O> StreamCodec<O> map(java.util.function.Function<? super T, ? extends O> to,
            java.util.function.Function<? super O, ? extends T> from) {
        StreamCodec<T> self = this;
        return new StreamCodec<O>() {
            @Override
            public void encode(Object output, O value) {
                self.encode(output, from.apply(value));
            }

            @Override
            public O decode(Object buffer) {
                return to.apply(self.decode(buffer));
            }
        };
    }

    /** {@code StreamCodec.dispatch}: ключ кодеком {@code this}, значение — вложенным кодеком. */
    default <U> StreamCodec<U> dispatch(java.util.function.Function<? super U, ? extends T> key,
            java.util.function.Function<? super T, ? extends StreamCodec<?>> codecFor) {
        StreamCodec<T> self = this;
        return new StreamCodec<U>() {
            @Override
            public void encode(Object output, U value) {
                T keyValue = key.apply(value);
                self.encode(output, keyValue);
                @SuppressWarnings("unchecked")
                StreamCodec<U> nested = (StreamCodec<U>) codecFor.apply(keyValue);
                nested.encode(output, value);
            }

            @Override
            public U decode(Object buffer) {
                T keyValue = self.decode(buffer);
                @SuppressWarnings("unchecked")
                StreamCodec<U> nested = (StreamCodec<U>) codecFor.apply(keyValue);
                return nested.decode(buffer);
            }
        };
    }

    /** {@code StreamCodec.apply(CodecOperation)} (26.3). */
    default <O> StreamCodec<O> apply(CodecOperation<T, O> operation) {
        return operation.apply(this);
    }

    /** {@code StreamCodec.cast()}: смена типа буфера без изменений. */
    @SuppressWarnings("unchecked")
    default <S> StreamCodec<T> cast() {
        return (StreamCodec<T>) this;
    }
}
