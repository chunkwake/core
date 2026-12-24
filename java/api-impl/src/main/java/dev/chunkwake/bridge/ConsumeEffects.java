package dev.chunkwake.bridge;

import io.papermc.paper.datacomponent.item.consumable.ConsumeEffect;
import io.papermc.paper.registry.set.RegistryKeySet;
import java.util.List;
import net.kyori.adventure.key.Key;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;

/** Последствия еды ({@code ConsumeEffect.*}) — значения без поведения, как в Paper. */
public final class ConsumeEffects {
    private ConsumeEffects() {
    }

    record Apply(List<PotionEffect> effects, float probability) implements ConsumeEffect.ApplyStatusEffects {
    }

    record Remove(RegistryKeySet<PotionEffectType> removeEffects) implements ConsumeEffect.RemoveStatusEffects {
    }

    record Clear() implements ConsumeEffect.ClearAllStatusEffects {
    }

    record Sound(Key sound) implements ConsumeEffect.PlaySound {
    }

    record Teleport(float diameter, boolean directionalParticles) implements ConsumeEffect.TeleportRandomly {
    }

    public static ConsumeEffect.ApplyStatusEffects apply(List<PotionEffect> effects, float probability) {
        com.google.common.base.Preconditions.checkArgument(0 <= probability && probability <= 1,
                "probability must be between 0-1, was %s", probability);
        return new Apply(List.copyOf(effects), probability);
    }

    public static ConsumeEffect.RemoveStatusEffects remove(RegistryKeySet<PotionEffectType> effects) {
        return new Remove(effects);
    }

    public static ConsumeEffect.ClearAllStatusEffects clear() {
        return new Clear();
    }

    public static ConsumeEffect.PlaySound sound(Key key) {
        return new Sound(key);
    }

    public static ConsumeEffect.TeleportRandomly teleport(float diameter, boolean directional) {
        com.google.common.base.Preconditions.checkArgument(diameter > 0, "diameter must be positive, was %s",
                diameter);
        return new Teleport(diameter, directional);
    }
}
