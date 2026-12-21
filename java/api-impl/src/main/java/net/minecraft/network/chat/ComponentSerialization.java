package net.minecraft.network.chat;

import com.mojang.serialization.Codec;
import net.minecraft.network.codec.StreamCodec;

/** NMS-заглушка {@code ComponentSerialization} (CommandAPI/CraftEngine). */
public class ComponentSerialization {
    public static final Codec<Component> CODEC = net.minecraft.util.ExtraCodecs.unit(null);
    public static final StreamCodec<Component> STREAM_CODEC = StreamCodec.unit(null);
    public static final StreamCodec<java.util.Optional<Component>> OPTIONAL_STREAM_CODEC =
            StreamCodec.unit(java.util.Optional.empty());
    public static final StreamCodec<Component> TRUSTED_STREAM_CODEC = StreamCodec.unit(null);
    public static final StreamCodec<java.util.Optional<Component>> TRUSTED_OPTIONAL_STREAM_CODEC =
            StreamCodec.unit(java.util.Optional.empty());
    public static final StreamCodec<Component> TRUSTED_CONTEXT_FREE_STREAM_CODEC =
            StreamCodec.unit(null);

    public ComponentSerialization() {
    }

    public static Codec<Component> flatRestrictedCodec(int maxLength) {
        return CODEC;
    }
}
