package net.minecraft.world.item.crafting;

import com.mojang.serialization.Codec;
import net.minecraft.core.Holder;
import net.minecraft.network.codec.StreamCodec;

/** NMS {@code Recipe} (CraftEngine). */
public interface Recipe {
    Codec<Object> DIRECT_CODEC = net.minecraft.util.ExtraCodecs.unit(null);
    Codec<Object> KEY_CODEC = net.minecraft.util.ExtraCodecs.unit(null);
    StreamCodec<Object> STREAM_CODEC = StreamCodec.unit(null);
    Codec<Object> CODEC = net.minecraft.util.ExtraCodecs.unit(null);
    Codec<Object> LIST_CODEC = net.minecraft.util.ExtraCodecs.unit(null);

    /** {@code Recipe.getId()} (CraftEngine). */
    default net.minecraft.resources.Identifier getId() {
        return null;
    }

    /** {@code Recipe.getType()} (CraftEngine). */
    default RecipeType<?> getType() {
        return null;
    }

    default boolean isSpecial() {
        return false;
    }

    default boolean showNotification() {
        return true;
    }

    default String group() {
        return "";
    }

    default RecipeSerializer<?> getSerializer() {
        return null;
    }
}
