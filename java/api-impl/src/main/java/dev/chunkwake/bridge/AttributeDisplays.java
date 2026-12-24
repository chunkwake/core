package dev.chunkwake.bridge;

import io.papermc.paper.datacomponent.item.attribute.AttributeModifierDisplay;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.ComponentLike;

/** Показ модификатора атрибута в подсказке предмета ({@code AttributeModifierDisplay}). */
public final class AttributeDisplays {
    private AttributeDisplays() {
    }

    record Default() implements AttributeModifierDisplay.Default {
    }

    record Hidden() implements AttributeModifierDisplay.Hidden {
    }

    record Override(Component text) implements AttributeModifierDisplay.OverrideText {
    }

    public static AttributeModifierDisplay.Default reset() {
        return new Default();
    }

    public static AttributeModifierDisplay.Hidden hidden() {
        return new Hidden();
    }

    public static AttributeModifierDisplay.OverrideText override(ComponentLike text) {
        return new Override(text.asComponent());
    }
}
