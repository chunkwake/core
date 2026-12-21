package net.minecraft.world.item.component;

import com.mojang.serialization.Codec;
import net.minecraft.network.codec.StreamCodec;

/** NMS {@code SwingAnimation} (26.3, CraftEngine). */
public class SwingAnimation {
    public static final SwingAnimation WHIP = new SwingAnimation();
    public static final SwingAnimation DEFAULT = new SwingAnimation();
    public static final Codec<SwingAnimation> CODEC = net.minecraft.util.ExtraCodecs.unit(DEFAULT);
    public static final StreamCodec<SwingAnimation> STREAM_CODEC = StreamCodec.unit(DEFAULT);

    public SwingAnimation() {
    }
}
