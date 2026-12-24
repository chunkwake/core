package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.List;
import java.util.function.Supplier;
import org.bukkit.Bukkit;
import org.bukkit.entity.Entity;
import org.bukkit.entity.LivingEntity;

/**
 * Типизированные методы сущности по видам. {@link Stub} ищет метод по цепочке:
 * делегаты вида → базовый impl → общие делегаты ({@link LivingFacet},
 * {@link EntityFacet}), так что вид может переопределить общий метод.
 */
abstract class Facet {
    /** Одна сущность, общая для всех её делегатов. */
    static final class Ctx {
        private final WorldImpl made;
        final int id;
        final Supplier<Entity> api;
        final EntityNbt nbt;

        Ctx(WorldImpl world, int id, Supplier<Entity> api) {
            this.made = world;
            this.id = id;
            this.api = api;
            this.nbt = new EntityNbt(this::world, id);
        }

        /** Мир сейчас: сущность могла уйти в другой. */
        WorldImpl world() { return EntityFacet.worldOf(id, made); }
    }

    final Ctx c;
    final EntityNbt nbt;

    Facet(Ctx c) {
        this.c = c;
        this.nbt = c.nbt;
    }

    public final LivingEntity living() {
        return (LivingEntity) c.api.get();
    }

    final String request(String line) {
        return c.world().request(line).trim();
    }

    /** Сущность по ID: моб, немобовая или игрок; {@code null} — уже нет. */
    static Entity resolve(WorldImpl world, int id) {
        String mob = world.request("mob get " + id);
        if (!mob.isEmpty()) {
            return MobImpl.of(world, id, mob.substring(0, mob.indexOf(' ')));
        }
        String other = world.request("entity get " + id).trim();
        if (!other.isEmpty()) {
            String[] f = other.split(" ");
            var type = org.bukkit.Registry.ENTITY_TYPE.get(org.bukkit.NamespacedKey.fromString(f[1]));
            return type == null ? null
                    : NonMobImpl.wrap(world, id, f[1], java.util.UUID.fromString(f[2]), type);
        }
        for (var p : Bukkit.getOnlinePlayers()) {
            if (p.getEntityId() == id) {
                return p;
            }
        }
        return null;
    }

    /** Цепочка поиска метода для прокси с интерфейсом {@code cls}. */
    static Object[] chain(Class<?> cls, Ctx c, Object impl) {
        List<Object> out = new ArrayList<>();
        SpeciesFacets.add(cls, c, out);
        ObjectFacets.add(cls, c, out);
        MoreFacets.add(cls, c, out);
        out.add(impl);
        if (org.bukkit.entity.Mob.class.isAssignableFrom(cls)) {
            out.add(new LivingFacet.MobFacet(c));
        }
        if (LivingEntity.class.isAssignableFrom(cls)) {
            out.add(new LivingFacet(c));
        }
        out.add(new EntityFacet(c));
        MoreFacets.tail(cls, c, out);
        return out.toArray();
    }
}
