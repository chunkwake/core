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

        /** Мобы, чей прямоугольник пересекает {@code near}. */
        Snapshot(org.bukkit.World world, BoundingBox near) {
            for (String line : WorldImpl.requestLarge(world, "wq boxes" + area(near)).split("\n")) {
                String[] f = line.split(" ");
                if (f.length == 3) {
                    this.mobs.put(Integer.parseInt(f[0]),
                            new double[] {Double.parseDouble(f[1]), Double.parseDouble(f[2])});
                }
            }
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

    /** Ящик словами запроса: {@code " minX minY minZ maxX maxY maxZ"}. */
    static String area(BoundingBox b) {
        return " " + b.getMinX() + " " + b.getMinY() + " " + b.getMinZ() + " " + b.getMaxX() + " " + b.getMaxY()
                + " " + b.getMaxZ();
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
