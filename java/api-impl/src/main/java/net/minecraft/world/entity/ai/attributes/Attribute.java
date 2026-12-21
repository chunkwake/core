package net.minecraft.world.entity.ai.attributes;

import com.mojang.serialization.Codec;
import net.minecraft.network.codec.StreamCodec;

/** NMS {@code Attribute}. */
public class Attribute {
    public static final Codec<Object> CODEC = net.minecraft.util.ExtraCodecs.unit(null);
    public static final StreamCodec<Object> STREAM_CODEC = StreamCodec.unit(null);

    /** {@code Attribute.Sentiment} (26.3: POSITIVE/NEUTRAL/NEGATIVE). */
    public enum Sentiment {
        POSITIVE,
        NEUTRAL,
        NEGATIVE
    }

    private final double defaultValue;
    private boolean syncable;
    private final String descriptionId;
    private Sentiment sentiment = Sentiment.NEUTRAL;

    public Attribute(double defaultValue) {
        this("attribute.name.generic", defaultValue);
    }

    protected Attribute(String descriptionId, double defaultValue) {
        this.descriptionId = descriptionId == null ? "" : descriptionId;
        this.defaultValue = defaultValue;
    }

    public double getDefaultValue() {
        return this.defaultValue;
    }

    public boolean isClientSyncable() {
        return this.syncable;
    }

    public Attribute setSyncable(boolean syncable) {
        this.syncable = syncable;
        return this;
    }

    public Attribute setSentiment(Sentiment sentiment) {
        this.sentiment = sentiment == null ? Sentiment.NEUTRAL : sentiment;
        return this;
    }

    public double sanitizeValue(double value) {
        return value;
    }

    public String getDescriptionId() {
        return this.descriptionId;
    }

    public net.minecraft.ChatFormatting getStyle(boolean positive) {
        return net.minecraft.ChatFormatting.GRAY;
    }
}
