package net.minecraft.world.ticks;

import com.mojang.serialization.Codec;
import net.minecraft.util.StringRepresentable;

/** NMS {@code TickPriority}. */
public enum TickPriority implements StringRepresentable {
    EXTREMELY_HIGH(-3),
    VERY_HIGH(-2),
    HIGH(-1),
    NORMAL(0),
    LOW(1),
    VERY_LOW(2),
    EXTREMELY_LOW(3);

    public static final Codec<TickPriority> CODEC = StringRepresentable.fromEnum(TickPriority::values);

    private final int value;

    TickPriority(int value) {
        this.value = value;
    }

    public int getValue() {
        return this.value;
    }

    @Override
    public String getSerializedName() {
        return this.name().toLowerCase(java.util.Locale.ROOT);
    }

    public static TickPriority byValue(int value) {
        for (TickPriority priority : values()) {
            if (priority.value == value) {
                return priority;
            }
        }
        return NORMAL;
    }
}
