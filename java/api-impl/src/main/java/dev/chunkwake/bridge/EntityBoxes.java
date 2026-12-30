package dev.chunkwake.bridge;

import java.util.HashMap;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import org.bukkit.Location;
import org.bukkit.entity.Entity;
import org.bukkit.util.BoundingBox;

/** Прямоугольники сущностей: у зеркал мобов и прочих своих нет. */
final class EntityBoxes {
    private EntityBoxes() {}

    private static final Map<String, double[]> TYPES = new ConcurrentHashMap<>();

    /** Один снимок на обход: живые размеры мобов запрашиваются разом. */
    static final class Snapshot {
        private final Map<Integer, double[]> mobs = new HashMap<>();

        Snapshot(org.bukkit.World world) {
            for (String line : WorldImpl.request(world, "wq boxes").split("\n")) {
                String[] f = line.split(" ");
                if (f.length == 3) {
                    this.mobs.put(Integer.parseInt(f[0]),
                            new double[] {Double.parseDouble(f[1]), Double.parseDouble(f[2])});
                }
            }
        }

        /** Половина ширины самой широкой сущности; у немобов она не больше восьми. */
        double reach() {
            double widest = 16;
            for (double[] size : this.mobs.values()) {
                widest = Math.max(widest, size[0]);
            }
            return widest / 2 + 1;
        }

        BoundingBox of(Entity entity) {
            if (entity instanceof org.bukkit.entity.Player p) {
                return p.getBoundingBox();
            }
            Location at = entity.getLocation();
            double[] size = this.mobs.get(entity.getEntityId());
            if (size == null) {
                size = type(at.getWorld(), entity.getType().getKey().toString());
            }
            return box(at, size[0], size[1]);
        }
    }

    static BoundingBox box(Location at, double width, double height) {
        double half = width / 2;
        return new BoundingBox(at.getX() - half, at.getY(), at.getZ() - half,
                at.getX() + half, at.getY() + height, at.getZ() + half);
    }

    private static double[] type(org.bukkit.World world, String key) {
        return TYPES.computeIfAbsent(key, k -> {
            String[] f = WorldImpl.request(world, "wq dims " + k).split(" ");
            return f.length == 2
                    ? new double[] {Double.parseDouble(f[0]), Double.parseDouble(f[1])}
                    : new double[] {0, 0};
        });
    }
}
