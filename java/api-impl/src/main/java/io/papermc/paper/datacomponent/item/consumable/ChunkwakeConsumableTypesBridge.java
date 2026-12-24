package io.papermc.paper.datacomponent.item.consumable;

import dev.chunkwake.bridge.ConsumeEffects;
import io.papermc.paper.registry.set.RegistryKeySet;
import java.util.List;
import net.kyori.adventure.key.Key;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;

/** Провайдер {@link ConsumeEffect}: сами значения — в {@link ConsumeEffects}. */
public final class ChunkwakeConsumableTypesBridge implements ConsumableTypesBridge {
    @Override public ConsumeEffect.ApplyStatusEffects applyStatusEffects(List<PotionEffect> effects,
            float probability) {
        return ConsumeEffects.apply(effects, probability);
    }

    @Override public ConsumeEffect.RemoveStatusEffects removeStatusEffects(RegistryKeySet<PotionEffectType> effects) {
        return ConsumeEffects.remove(effects);
    }

    @Override public ConsumeEffect.ClearAllStatusEffects clearAllStatusEffects() {
        return ConsumeEffects.clear();
    }

    @Override public ConsumeEffect.PlaySound playSoundEffect(Key key) {
        return ConsumeEffects.sound(key);
    }

    @Override public ConsumeEffect.TeleportRandomly teleportRandomlyEffect(float diameter, boolean directional) {
        return ConsumeEffects.teleport(diameter, directional);
    }
}
