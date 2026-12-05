package dev.chunkwake.bridge;

import java.util.List;
import java.util.concurrent.CopyOnWriteArrayList;
import org.bukkit.Bukkit;
import org.bukkit.World;
import org.bukkit.map.MapRenderer;
import org.bukkit.map.MapView;

/** {@link MapView} над {@code MapData} Rust: номер, масштаб, центр и флаги. */
final class MapViewImpl implements MapView {
    private final int id;
    private final List<MapRenderer> renderers = new CopyOnWriteArrayList<>();
    private String dimension = WorldImpl.OVERWORLD;
    private byte scale;
    private int centerX;
    private int centerZ;
    private boolean tracking;
    private boolean unlimited;
    private boolean locked;

    MapViewImpl(int id) {
        this.id = id;
        reload();
    }

    private void reload() {
        String line = Bridge.world("mapview " + id).trim();
        if (line.isEmpty()) {
            return;
        }
        String[] f = line.split(" ");
        if (f.length < 7) {
            return;
        }
        try {
            scale = Byte.parseByte(f[0]);
            centerX = Integer.parseInt(f[1]);
            centerZ = Integer.parseInt(f[2]);
            dimension = f[3];
            tracking = !"0".equals(f[4]);
            unlimited = !"0".equals(f[5]);
            locked = !"0".equals(f[6]);
        } catch (NumberFormatException ignored) {
            // битый ответ Rust — оставляем данные по умолчанию
        }
    }

    private boolean edit(String field, String value) {
        return "1".equals(Bridge.world("mapview " + id + " " + field + " " + value).trim());
    }

    @Override public int getId() { return id; }
    @Override public boolean isVirtual() { return false; }

    @Override public Scale getScale() {
        return Scale.valueOf(scale);
    }

    @Override public void setScale(Scale value) {
        if (value == null) {
            return;
        }
        scale = value.getValue();
        edit("scale", Byte.toString(scale));
    }

    @Override public int getCenterX() { return centerX; }
    @Override public int getCenterZ() { return centerZ; }

    @Override public void setCenterX(int x) {
        centerX = x;
        edit("center", x + " " + centerZ);
    }

    @Override public void setCenterZ(int z) {
        centerZ = z;
        edit("center", centerX + " " + z);
    }

    @Override public World getWorld() {
        org.bukkit.NamespacedKey key = org.bukkit.NamespacedKey.fromString(dimension);
        World world = key == null ? null : Bukkit.getWorld(key);
        return world != null ? world : Bukkit.getWorld(dimension);
    }

    @Override public void setWorld(World world) {
        WorldImpl impl = WorldImpl.of(world);
        dimension = impl == null ? WorldImpl.OVERWORLD : impl.dim;
        edit("world", dimension);
    }

    @Override public List<MapRenderer> getRenderers() {
        return List.copyOf(renderers);
    }

    @Override public void addRenderer(MapRenderer renderer) {
        if (renderer != null) {
            renderers.add(renderer);
        }
    }

    @Override public boolean removeRenderer(MapRenderer renderer) {
        return renderers.remove(renderer);
    }

    @Override public boolean isTrackingPosition() { return tracking; }

    @Override public void setTrackingPosition(boolean value) {
        tracking = value;
        edit("tracking", value ? "1" : "0");
    }

    @Override public boolean isUnlimitedTracking() { return unlimited; }

    @Override public void setUnlimitedTracking(boolean value) {
        unlimited = value;
        edit("unlimited", value ? "1" : "0");
    }

    @Override public boolean isLocked() { return locked; }

    @Override public void setLocked(boolean value) {
        locked = value;
        edit("locked", value ? "1" : "0");
    }
}
