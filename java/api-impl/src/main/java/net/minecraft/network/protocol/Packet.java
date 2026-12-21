package net.minecraft.network.protocol;

import net.minecraft.network.PacketListener;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.network.codec.StreamDecoder;
import net.minecraft.network.codec.StreamMemberEncoder;

/** Маркер NMS-пакета: ProtocolLib проверяет его в {@code getPacketClass()}. */
public interface Packet<T extends PacketListener> {
    /**
     * {@code Packet.codec(StreamMemberEncoder, StreamDecoder)}: в 26.3
     * статические инициализаторы пакетов строят через него StreamCodec.
     */
    static <B, T extends Packet<?>> StreamCodec<T> codec(
            StreamMemberEncoder<B, T> encoder, StreamDecoder<B, T> decoder) {
        return new StreamCodec<T>() {
            @Override
            public void encode(Object output, T value) {
                encoder.encode(value, (B) output);
            }

            @Override
            public T decode(Object buffer) {
                return decoder.decode((B) buffer);
            }
        };
    }
}
