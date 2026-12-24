package org.bukkit.craftbukkit.entity;

/** Живая сущность CraftBukkit. */
public abstract class CraftLivingEntity extends CraftEntity implements org.bukkit.entity.LivingEntity {
    protected CraftLivingEntity() {
    }

    public CraftLivingEntity(Object handle) {
        super(handle);
    }

    /** CraftBukkit объявляет здесь {@code getHandle()} со своим типом: у вызова другой дескриптор. */
    @Override
    public net.minecraft.world.entity.LivingEntity getHandle() {
        return super.getHandle() instanceof net.minecraft.world.entity.LivingEntity living ? living : null;
    }
}
