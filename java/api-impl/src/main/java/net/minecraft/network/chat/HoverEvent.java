package net.minecraft.network.chat;

/** NMS {@code HoverEvent}: подсказка над текстом. */
public interface HoverEvent {
    record ShowText(Component value) implements HoverEvent {
    }
}
