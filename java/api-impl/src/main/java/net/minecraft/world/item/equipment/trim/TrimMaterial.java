package net.minecraft.world.item.equipment.trim;

import com.mojang.serialization.Codec;
import net.minecraft.network.codec.StreamCodec;

/** NMS {@code TrimMaterial}. */
public class TrimMaterial {
    public static final Codec<TrimMaterial> DIRECT_CODEC = net.minecraft.util.ExtraCodecs.unit(null);
    public static final StreamCodec<TrimMaterial> DIRECT_STREAM_CODEC = StreamCodec.unit(null);
    public static final Codec<Object> CODEC = net.minecraft.util.ExtraCodecs.unit(null);
    public static final StreamCodec<Object> STREAM_CODEC = StreamCodec.unit(null);
    public static final Class<TrimMaterial> CLASS = TrimMaterial.class;

    private final net.minecraft.resources.Identifier paletteId;
    private final net.minecraft.network.chat.Component description;

    public TrimMaterial(net.minecraft.resources.Identifier paletteId,
            net.minecraft.network.chat.Component description) {
        this.paletteId = paletteId;
        this.description = description;
    }

    public TrimMaterial(String assetName, Object description, java.util.Map<?, ?> overrides,
            Object unknown) {
        this(net.minecraft.resources.Identifier.parse(assetName), null);
    }

    public TrimMaterial(String assetName, Object description, float itemModelIndex,
            java.util.Map<?, ?> overrides, Object unknown) {
        this(net.minecraft.resources.Identifier.parse(assetName), null);
    }

    public net.minecraft.resources.Identifier paletteId() {
        return this.paletteId;
    }

    public net.minecraft.network.chat.Component description() {
        return this.description;
    }
}
