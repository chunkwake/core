package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.List;
import org.bukkit.NamespacedKey;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.potion.PotionType;

/** {@code CraftPotionType}: эффекты типа зелья из ядра, усиленный и долгий варианты по ключам. */
final class PotionData implements PotionType.InternalPotionData {
    private final NamespacedKey key;
    private final List<PotionEffect> effects;

    PotionData(NamespacedKey key) {
        this.key = key;
        List<PotionEffect> out = new ArrayList<>();
        for (String line : Registries.world("potioneffects " + key).split(";")) {
            String[] f = line.split(" ");
            PotionEffectType type = f.length < 3 ? null
                    : org.bukkit.Registry.MOB_EFFECT.get(NamespacedKey.fromString(f[0]));
            if (type != null) {
                out.add(new PotionEffect(type, Integer.parseInt(f[1]), Integer.parseInt(f[2])));
            }
        }
        this.effects = List.copyOf(out);
    }

    private boolean variant(String prefix) {
        return org.bukkit.Registry.POTION.get(new NamespacedKey(key.getNamespace(), prefix + key.getKey())) != null;
    }

    @Override public PotionEffectType getEffectType() {
        return effects.isEmpty() ? null : effects.getFirst().getType();
    }
    @Override public List<PotionEffect> getPotionEffects() { return effects; }
    @Override public boolean isInstant() { return effects.stream().anyMatch(e -> e.getType().isInstant()); }
    @Override public boolean isUpgradeable() { return variant("strong_"); }
    @Override public boolean isExtendable() { return variant("long_"); }
    @Override public int getMaxLevel() { return isUpgradeable() ? 2 : 1; }
}
