package io.papermc.paper.datacomponent.item.attribute;

import dev.chunkwake.bridge.AttributeDisplays;
import net.kyori.adventure.text.ComponentLike;

/** Провайдер {@link AttributeModifierDisplay}. */
public final class ChunkwakeAttributeModifierDisplayBridge implements AttributeModifierDisplayBridge {
    @Override public AttributeModifierDisplay.Default reset() {
        return AttributeDisplays.reset();
    }

    @Override public AttributeModifierDisplay.Hidden hidden() {
        return AttributeDisplays.hidden();
    }

    @Override public AttributeModifierDisplay.OverrideText override(ComponentLike text) {
        return AttributeDisplays.override(text);
    }
}
