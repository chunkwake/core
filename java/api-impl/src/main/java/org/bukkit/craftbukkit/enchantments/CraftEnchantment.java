package org.bukkit.craftbukkit.enchantments;

/** CraftBukkit {@code CraftEnchantment} (CraftEngine). */
public class CraftEnchantment {
    /** Поле, которое ищет CraftEngine (CraftEnchantmentProxy#getHandle). */
    public Object handle;

    public CraftEnchantment() {
    }

    public Object getHandle() {
        return this.handle;
    }
}
