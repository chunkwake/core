package dev.chunkwake.bridge;

import java.util.UUID;
import java.util.concurrent.ThreadLocalRandom;
import org.bukkit.Location;
import org.bukkit.entity.AbstractArrow;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.SpectralArrow;
import org.bukkit.entity.TippedArrow;
import org.bukkit.entity.Trident;
import org.bukkit.util.Vector;

/**
 * {@code World.spawnArrow}: стрела/трезубец с начальной скоростью
 * {@code direction * speed} и ванильным разбросом
 * {@code 0.007499999832361937 * spread} на компонент.
 */
final class ArrowSpawn {
    private ArrowSpawn() {
    }

    /** Ванильный `EntityType` для класса стрелы (`CraftWorld.spawnArrow`). */
    static EntityType type(Class<? extends AbstractArrow> clazz) {
        if (Trident.class.isAssignableFrom(clazz)) {
            return EntityType.TRIDENT;
        }
        if (SpectralArrow.class.isAssignableFrom(clazz)) {
            return EntityType.SPECTRAL_ARROW;
        }
        // У зельевой стрелы нет своего `EntityType`: это вариант `arrow`.
        return EntityType.ARROW;
    }

    /** Имя вида для Rust: `TippedArrow` отличается только содержимым зелья. */
    static String kind(Class<? extends AbstractArrow> clazz) {
        if (TippedArrow.class.isAssignableFrom(clazz)) {
            return "minecraft:tipped_arrow";
        }
        return switch (type(clazz)) {
            case TRIDENT -> "minecraft:trident";
            case SPECTRAL_ARROW -> "minecraft:spectral_arrow";
            default -> "minecraft:arrow";
        };
    }

    @SuppressWarnings("unchecked")
    static <T extends AbstractArrow> T spawn(WorldImpl world, Location location, Vector direction,
            float speed, float spread, Class<T> clazz) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        if (direction == null) {
            throw new IllegalArgumentException("Vector cannot be null");
        }
        if (clazz == null) {
            throw new IllegalArgumentException("clazz Entity for the arrow cannot be null");
        }
        EntityType type = type(clazz);
        Vector velocity = direction.clone();
        if (velocity.lengthSquared() != 0.0) {
            velocity.normalize().multiply(speed);
            double factor = 0.007499999832361937D * spread;
            ThreadLocalRandom random = ThreadLocalRandom.current();
            velocity.add(new Vector(
                    random.nextGaussian() * factor,
                    random.nextGaussian() * factor,
                    random.nextGaussian() * factor));
        }
        String kind = kind(clazz);
        String reply = world.request("entity spawnarrow " + kind + " "
                + location.getX() + " " + location.getY() + " " + location.getZ() + " "
                + velocity.getX() + " " + velocity.getY() + " " + velocity.getZ()).trim();
        if (reply.isEmpty()) {
            throw new IllegalStateException("chunkwake: spawnArrow " + kind + " failed");
        }
        String[] f = reply.split(" ");
        if (f.length < 2) {
            throw new IllegalStateException("chunkwake: spawnArrow " + kind + " reply: " + reply);
        }
        UUID uuid;
        try {
            uuid = UUID.fromString(f[1]);
        } catch (IllegalArgumentException e) {
            throw new IllegalStateException("chunkwake: spawnArrow " + kind + " uuid: " + f[1], e);
        }
        Class<? extends Entity> implClass = type.getEntityClass();
        if ((TippedArrow.class.isAssignableFrom(clazz)
                || SpectralArrow.class.isAssignableFrom(clazz)) && clazz.isInterface()) {
            implClass = clazz;
        }
        Entity entity = NonMobImpl.wrap(
                world, Integer.parseInt(f[0]), kind, uuid, type, implClass);
        return (T) entity;
    }
}
