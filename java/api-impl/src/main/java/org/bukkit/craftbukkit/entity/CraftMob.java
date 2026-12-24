package org.bukkit.craftbukkit.entity;

/** Моб CraftBukkit. */
public abstract class CraftMob extends CraftLivingEntity implements org.bukkit.entity.Mob {
    protected CraftMob() {
    }

    public CraftMob(Object handle) {
        super(handle);
    }
}
