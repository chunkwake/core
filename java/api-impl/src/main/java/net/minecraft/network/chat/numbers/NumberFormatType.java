package net.minecraft.network.chat.numbers;

import com.mojang.serialization.MapCodec;
import net.minecraft.network.codec.StreamCodec;

/** NMS {@code NumberFormatType} (26.3). */
public interface NumberFormatType<T extends NumberFormat> {
    MapCodec<T> mapCodec();

    StreamCodec<T> streamCodec();
}
