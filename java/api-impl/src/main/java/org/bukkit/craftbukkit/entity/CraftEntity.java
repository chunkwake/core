package org.bukkit.craftbukkit.entity;

/**
 * База сущностей CraftBukkit. Классы сущностей собирает мост
 * ({@code StubClasses}), и все они наследуют {@code CraftEntity},
 * {@link CraftLivingEntity} или {@link CraftMob}: плагины приводят сущность к
 * этим классам и зовут {@code getHandle()} обычным {@code invokevirtual} —
 * с интерфейсом такой вызов падал бы с {@code IncompatibleClassChangeError}.
 */
public abstract class CraftEntity implements org.bukkit.entity.Entity {
    protected Object handle;
    /** Поле, которое CraftEngine находит по имени; тип обязан быть NMS Entity. */
    protected final net.minecraft.world.entity.Entity entity;

    protected CraftEntity() {
        this(null);
    }

    public CraftEntity(Object handle) {
        this.handle = handle;
        this.entity = handle instanceof net.minecraft.world.entity.Entity e ? e : null;
    }

    public net.minecraft.world.entity.Entity getHandle() {
        return this.handle instanceof net.minecraft.world.entity.Entity entity ? entity : null;
    }

    public void setHandle(Object handle) {
        this.handle = handle;
    }
}
