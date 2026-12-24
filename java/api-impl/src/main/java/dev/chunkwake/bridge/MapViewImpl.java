package dev.chunkwake.bridge;

import java.util.List;
import java.util.concurrent.CopyOnWriteArrayList;
import org.bukkit.Bukkit;
import org.bukkit.World;
import org.bukkit.craftbukkit.map.CraftMapRenderer;
import org.bukkit.map.MapRenderer;
import org.bukkit.map.MapView;

/** {@link MapView} над {@code MapData} Rust: номер, масштаб, центр и флаги. */
final class MapViewImpl extends org.bukkit.craftbukkit.map.CraftMapView implements MapView {
    private final int id;
    private final List<MapRenderer> renderers = new CopyOnWriteArrayList<>();
    private String dimension = WorldImpl.OVERWORLD;
    private byte scale;
    private int centerX;
    private int centerZ;
    private boolean tracking;
    private boolean unlimited;
    private boolean locked;

    private static final java.util.Map<Integer, MapViewImpl> ALL = new java.util.concurrent.ConcurrentHashMap<>();

    /** Один вид на карту: рисовальщики плагинов живут в нём. */
    static MapViewImpl of(int id) {
        MapViewImpl view = ALL.computeIfAbsent(id, MapViewImpl::new);
        view.reload();
        return view;
    }

    /** Карта без моста — для тестов холста. */
    static MapViewImpl blank() {
        return new MapViewImpl();
    }

    private MapViewImpl() {
        this.id = -1;
    }

    private MapViewImpl(int id) {
        this.id = id;
        reload();
        addRenderer(new CraftMapRenderer(this::colors, this::decorations));
    }

    // ------------------------------------------------------------ рисовальщики

    /** Номера {@code map_decoration_type} по порядку реестра. */
    private static final class Kinds {
        static final List<String> NAMES = Registries.registryLines("map_decoration_type");
    }

    /** {@code HoldingPlayer}: что ещё не ушло игроку. */
    private static final class Holder {
        int minX;
        int minY;
        int maxX = 127;
        int maxY = 127;
        boolean dirty = true;
        int tick;
        long seen;
    }

    /** Карты, которые рисует JVM: пока их нет, тик ничего не спрашивает. */
    private static final java.util.Set<Integer> RENDERED = java.util.concurrent.ConcurrentHashMap.newKeySet();
    private static long now;

    private final java.util.Map<MapRenderer, java.util.Map<java.util.UUID, MapCanvasImpl>> canvases =
            new java.util.concurrent.ConcurrentHashMap<>();
    private final java.util.Map<java.util.UUID, Holder> holders = new java.util.concurrent.ConcurrentHashMap<>();
    private static final java.util.UUID SHARED = new java.util.UUID(0, 0);

    /** Раз в тик: кому Rust просит показать карты с рисовальщиками плагинов. */
    static void tick() {
        now++;
        if (RENDERED.isEmpty()) {
            return;
        }
        for (String line : Bridge.world("maprenders").split("\n")) {
            int space = line.indexOf(' ');
            if (space <= 0) {
                continue;
            }
            MapViewImpl view = ALL.get(Integer.parseInt(line.substring(space + 1)));
            org.bukkit.entity.Player player = Bukkit.getPlayer(java.util.UUID.fromString(line.substring(0, space)));
            if (view != null && player != null) {
                view.nextUpdate(player);
            }
        }
    }

    /** {@code HoldingPlayer.nextUpdatePacket}. */
    private void nextUpdate(org.bukkit.entity.Player player) {
        Holder h = holders.computeIfAbsent(player.getUniqueId(), id -> new Holder());
        if (now - h.seen > 40 && h.seen != 0) {
            // Карту убирали: в Paper держатель создался бы заново.
            holders.put(player.getUniqueId(), h = new Holder());
        }
        h.seen = now;
        if (!h.dirty && h.tick % 5 != 0) {
            h.tick++;
            return;
        }
        List<org.bukkit.map.MapCursor> cursors = new java.util.ArrayList<>();
        byte[] frame = render(player, cursors);
        String patch = "0 0 0 0 -";
        if (h.dirty) {
            patch = patch(frame, h.minX, h.minY, h.maxX, h.maxY);
            h.dirty = false;
        }
        String icons = h.tick++ % 5 == 0 ? icons(cursors) : "-";
        if (!patch.endsWith("-") || !icons.equals("-")) {
            send(player, patch, icons);
        }
    }

    /** {@code CraftPlayer.sendMap}: полный кадр сразу; {@code false} — карту рисует Rust. */
    boolean show(org.bukkit.entity.Player player) {
        if (!RENDERED.contains(id)) {
            return false;
        }
        List<org.bukkit.map.MapCursor> cursors = new java.util.ArrayList<>();
        byte[] frame = render(player, cursors);
        send(player, patch(frame, 0, 0, 127, 127), icons(cursors));
        return true;
    }

    private void send(org.bukkit.entity.Player player, String patch, String icons) {
        Bridge.world("player " + player.getUniqueId() + " mapdata " + id + " " + patch + " " + icons);
    }

    private static String patch(byte[] frame, int minX, int minY, int maxX, int maxY) {
        int width = maxX + 1 - minX;
        int height = maxY + 1 - minY;
        byte[] out = new byte[width * height];
        for (int y = 0; y < height; y++) {
            System.arraycopy(frame, minX + (minY + y) * 128, out, y * width, width);
        }
        return minX + " " + minY + " " + width + " " + height + " " + java.util.HexFormat.of().formatHex(out);
    }

    private static String icons(List<org.bukkit.map.MapCursor> cursors) {
        com.google.gson.JsonArray all = new com.google.gson.JsonArray();
        for (org.bukkit.map.MapCursor cursor : cursors) {
            int kind = Kinds.NAMES.indexOf(cursor.getType().getKey().toString());
            if (!cursor.isVisible() || kind < 0) {
                continue;
            }
            com.google.gson.JsonArray one = new com.google.gson.JsonArray();
            one.add(kind);
            one.add(cursor.getX());
            one.add(cursor.getY());
            one.add(cursor.getDirection() & 15);
            one.add(cursor.caption() == null ? null
                    : net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson()
                            .serialize(cursor.caption()));
            all.add(one);
        }
        return all.toString();
    }

    /** {@code CraftMapView.render}: рисовальщики по порядку поверх общего кадра. */
    private byte[] render(org.bukkit.entity.Player player, List<org.bukkit.map.MapCursor> cursors) {
        byte[] frame = new byte[128 * 128];
        for (MapRenderer renderer : renderers) {
            var own = canvases.computeIfAbsent(renderer, r -> new java.util.concurrent.ConcurrentHashMap<>());
            MapCanvasImpl canvas = own.computeIfAbsent(renderer.isContextual() ? player.getUniqueId() : SHARED,
                    k -> new MapCanvasImpl(this));
            canvas.base(frame);
            try {
                renderer.render(this, canvas, player);
            } catch (Throwable t) {
                Bukkit.getLogger().log(java.util.logging.Level.SEVERE,
                        "Could not render map using renderer " + renderer.getClass().getName(), t);
            }
            for (int i = 0; i < frame.length; i++) {
                byte color = canvas.buffer[i];
                if (color >= 0 || color <= -9) {
                    frame[i] = color;
                }
            }
            for (int i = 0; i < canvas.getCursors().size(); i++) {
                cursors.add(canvas.getCursors().getCursor(i));
            }
        }
        return frame;
    }

    /** {@code setColorsDirty}: прямоугольник растёт у всех держателей. */
    void dirty(int x, int y) {
        for (Holder h : holders.values()) {
            if (h.dirty) {
                h.minX = Math.min(h.minX, x);
                h.minY = Math.min(h.minY, y);
                h.maxX = Math.max(h.maxX, x);
                h.maxY = Math.max(h.maxY, y);
            } else {
                h.dirty = true;
                h.minX = h.maxX = x;
                h.minY = h.maxY = y;
            }
        }
    }

    /** Одна ванильная карта — рисует Rust; иначе кадры идут отсюда. */
    private void renderersChanged() {
        boolean vanilla = renderers.size() == 1 && renderers.get(0).getClass() == CraftMapRenderer.class;
        if (vanilla ? RENDERED.remove(id) : RENDERED.add(id)) {
            holders.clear();
            edit("rendered", vanilla ? "0" : "1");
        }
    }

    /** Игрок вышел: его холсты и очередь больше не нужны. */
    static void forget(java.util.UUID player) {
        for (Integer id : RENDERED) {
            MapViewImpl view = ALL.get(id);
            if (view != null) {
                view.holders.remove(player);
                view.canvases.values().forEach(own -> own.remove(player));
            }
        }
    }

    private byte[] colors() {
        String hex = Bridge.world("mapview " + id + " colors");
        return hex.isEmpty() ? new byte[128 * 128] : java.util.HexFormat.of().parseHex(hex);
    }

    private List<org.bukkit.map.MapCursor> decorations() {
        List<org.bukkit.map.MapCursor> out = new java.util.ArrayList<>();
        var types = io.papermc.paper.registry.RegistryAccess.registryAccess()
                .getRegistry(io.papermc.paper.registry.RegistryKey.MAP_DECORATION_TYPE);
        for (String line : Bridge.world("mapview " + id + " cursors").split("\n")) {
            String[] f = line.split(" ", 5);
            if (f.length < 5 || Integer.parseInt(f[0]) >= Kinds.NAMES.size()) {
                continue;
            }
            var type = types.get(org.bukkit.NamespacedKey.fromString(Kinds.NAMES.get(Integer.parseInt(f[0]))));
            if (type != null) {
                out.add(new org.bukkit.map.MapCursor(Byte.parseByte(f[1]), Byte.parseByte(f[2]),
                        Byte.parseByte(f[3]), type, true, f[4].isEmpty() ? null
                                : net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson()
                                        .deserialize(f[4])));
            }
        }
        return out;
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
    @Override public boolean isVirtual() {
        return !renderers.isEmpty() && !(renderers.get(0) instanceof CraftMapRenderer);
    }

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
        return new java.util.ArrayList<>(renderers);
    }

    @Override public void addRenderer(MapRenderer renderer) {
        if (!renderers.contains(renderer)) {
            renderers.add(renderer);
            renderer.initialize(this);
            renderersChanged();
        }
    }

    @Override public boolean removeRenderer(MapRenderer renderer) {
        if (!renderers.remove(renderer)) {
            return false;
        }
        canvases.remove(renderer);
        dirty(0, 0);
        dirty(127, 127);
        renderersChanged();
        return true;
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
