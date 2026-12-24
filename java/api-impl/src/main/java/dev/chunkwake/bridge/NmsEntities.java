package dev.chunkwake.bridge;

import java.util.UUID;
import net.minecraft.world.entity.LivingEntity;
import org.bukkit.Location;
import org.bukkit.craftbukkit.entity.CraftEntity;

/** {@code getBukkitEntity()} сущности, которую создал плагин через NMS-классы. */
public final class NmsEntities {
    private NmsEntities() {
    }

    /** Сущность мира с тем же UUID, иначе — обёртка над объектом плагина. */
    public static CraftEntity wrap(net.minecraft.world.entity.Entity nms) {
        if (Bridge.server != null && Bridge.server.getEntity(nms.getUUID()) instanceof CraftEntity known) {
            return known;
        }
        Class<?> iface = nms instanceof LivingEntity ? org.bukkit.entity.LivingEntity.class
                : org.bukkit.entity.Entity.class;
        return (CraftEntity) Stub.ofAll(new Class<?>[] {iface, craft(iface)}, new Loose(nms));
    }

    /** Класс CraftBukkit, от которого наследуется обёртка вида. */
    static Class<?> craft(Class<?> iface) {
        return org.bukkit.entity.Mob.class.isAssignableFrom(iface) ? org.bukkit.craftbukkit.entity.CraftMob.class
                : org.bukkit.entity.LivingEntity.class.isAssignableFrom(iface)
                        ? org.bukkit.craftbukkit.entity.CraftLivingEntity.class : CraftEntity.class;
    }

    /** То, что известно о сущности вне мира. */
    static final class Loose {
        private net.minecraft.world.entity.Entity nms;

        Loose(net.minecraft.world.entity.Entity nms) {
            this.nms = nms;
        }

        public net.minecraft.world.entity.Entity getHandle() { return nms; }

        public void setHandle(Object value) {
            if (value instanceof net.minecraft.world.entity.Entity e) {
                nms = e;
            }
        }

        public UUID getUniqueId() { return nms.getUUID(); }
        public int getEntityId() { return nms.getId(); }
        public Location getLocation() {
            return new Location(null, nms.getX(), nms.getY(), nms.getZ(), nms.getYRot(), nms.getXRot());
        }
        public boolean isValid() { return false; }
        public boolean isDead() { return nms.isRemoved(); }
    }
}
