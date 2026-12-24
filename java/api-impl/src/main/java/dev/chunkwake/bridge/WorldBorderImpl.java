package dev.chunkwake.bridge;

import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.WorldBorder;

/**
 * {@link WorldBorder}: у мира — настоящая граница Rust ({@code srv border}),
 * у {@code Server#createWorldBorder} — отдельная, которую можно показать
 * одному игроку ({@code Player#setWorldBorder}).
 */
final class WorldBorderImpl implements WorldBorder {
    private static final double MAX_SIZE = 5.999997E7F;
    private static final double MAX_CENTER = 2.9999984E7;
    /** Поля ответа: центр X и Z, диаметр, урон, буфер, время и дистанция предупреждения. */
    private static final double[] DEFAULTS = {0, 0, MAX_SIZE, 0.2, 5, 300, 5};
    private static final String[] NAMES = {"x", "z", "size", "damage", "buffer", "time", "blocks"};

    private final WorldImpl world;
    private final double[] own = DEFAULTS.clone();
    /** Сдвиг отдельной границы: откуда, начало и длительность в миллисекундах. */
    private double from;
    private long started;
    private long millis;
    private final java.util.Set<PlayerImpl> viewers =
            java.util.Collections.newSetFromMap(new java.util.concurrent.ConcurrentHashMap<>());

    WorldBorderImpl(WorldImpl world) {
        this.world = world;
    }

    private double get(int i) {
        if (world == null) {
            return i == 2 ? ownSize() : own[i];
        }
        String[] f = world.request("srv border").trim().split(" ");
        return f.length > i ? Double.parseDouble(f[i]) : DEFAULTS[i];
    }

    private synchronized double ownSize() {
        long gone = System.currentTimeMillis() - started;
        return gone >= millis ? own[2] : from + (own[2] - from) * gone / millis;
    }

    private void set(int i, double value) {
        if (world != null) {
            world.request("srv border " + NAMES[i] + " " + value);
            return;
        }
        own[i] = value;
        show();
    }

    private void show() {
        viewers.removeIf(p -> p.shownBorder() != this);
        viewers.forEach(p -> Bridge.world(wire(p)));
    }

    /** Показать игроку; {@code WorldBorder#initializeBorder} сеансу. */
    void showTo(PlayerImpl player) {
        if (world == null) {
            viewers.add(player);
        }
        Bridge.world(wire(player));
    }

    private synchronized String wire(PlayerImpl p) {
        long left = Math.max(0, millis - (System.currentTimeMillis() - started));
        return "srv pborder " + p.id + " " + get(0) + " " + get(1) + " " + get(2) + " "
                + (world == null ? own[2] : get(2)) + " " + (world == null ? left : 0) + " "
                + (int) get(6) + " " + (int) get(5);
    }

    @Override public World getWorld() { return world == null ? null : world.api; }
    public boolean isVirtual() { return world == null; }

    @Override public void reset() {
        if (world != null) {
            setCenter(0, 0);
            for (int i = 2; i < DEFAULTS.length; i++) {
                set(i, DEFAULTS[i]);
            }
            return;
        }
        System.arraycopy(DEFAULTS, 0, own, 0, own.length);
        millis = 0;
        show();
    }

    @Override public double getSize() { return get(2); }
    @Override public void setSize(double size) { changeSize(size, 0); }

    @Override public void changeSize(double size, long ticks) {
        check(ticks >= 0 && ticks <= Integer.MAX_VALUE, "ticks must be between 0-" + Integer.MAX_VALUE);
        check(size >= 1.0 && size <= MAX_SIZE, "newSize must be between 1.0 and " + MAX_SIZE);
        if (world != null) {
            world.request("srv border size " + size + " " + ticks);
            return;
        }
        synchronized (this) {
            from = ownSize();
            started = System.currentTimeMillis();
            millis = ticks * 50;
            own[2] = size;
        }
        show();
    }

    @Override public Location getCenter() { return new Location(getWorld(), get(0), 0.0, get(1)); }

    @Override public void setCenter(double x, double z) {
        check(Math.abs(x) <= MAX_CENTER, "x coordinate cannot be outside +- " + MAX_CENTER);
        check(Math.abs(z) <= MAX_CENTER, "z coordinate cannot be outside +- " + MAX_CENTER);
        if (world != null) {
            world.request("srv border center " + x + " " + z);
            return;
        }
        own[0] = x;
        own[1] = z;
        show();
    }

    @Override public void setCenter(Location location) { setCenter(location.getX(), location.getZ()); }
    @Override public double getDamageBuffer() { return get(4); }
    @Override public void setDamageBuffer(double blocks) { set(4, blocks); }
    @Override public double getDamageAmount() { return get(3); }
    @Override public void setDamageAmount(double damage) { set(3, damage); }
    @Override public int getWarningTimeTicks() { return (int) get(5); }

    @Override public void setWarningTimeTicks(int ticks) {
        check(ticks >= 0, "ticks cannot be lower than 0");
        set(5, ticks);
    }

    @Override public int getWarningDistance() { return (int) get(6); }
    @Override public void setWarningDistance(int distance) { set(6, distance); }

    @Override public boolean isInside(Location location) {
        check(location != null, "location cannot be null");
        if (world != null && !world.api.equals(location.getWorld())) {
            return false;
        }
        double half = getSize() / 2.0;
        double x = location.getBlockX();
        double z = location.getBlockZ();
        // `WorldBorder.isWithinBounds(BlockPos)`: блок по его углу.
        return x >= get(0) - half && x < get(0) + half && z >= get(1) - half && z < get(1) + half;
    }

    @Override public double getMaxSize() { return MAX_SIZE; }
    @Override public double getMaxCenterCoordinate() { return MAX_CENTER; }

    private static void check(boolean ok, String message) {
        if (!ok) {
            throw new IllegalArgumentException(message);
        }
    }
}
