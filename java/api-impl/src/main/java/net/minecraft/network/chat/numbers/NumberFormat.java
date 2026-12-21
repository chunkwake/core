package net.minecraft.network.chat.numbers;

/** NMS {@code NumberFormat}: формат чисел в scoreboard (EliteMobs/CraftEngine). */
public interface NumberFormat {
    default net.minecraft.network.chat.MutableComponent format(int value) {
        return new net.minecraft.network.chat.MutableComponent(Integer.toString(value));
    }

    default NumberFormatType<?> type() {
        return null;
    }
}
