package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Set;
import java.util.UUID;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.Raid;
import org.bukkit.entity.Raider;

/**
 * {@link Raid} по строке {@code srv raids}: `id x y z омен тики статус волна волн
 * здоровье герои разбойники` (списки через запятую, пустой — `-`).
 */
record RaidImpl(WorldImpl world, String[] first) {
    static Raid of(WorldImpl world, String line) {
        return Stub.of(Raid.class, new RaidImpl(world, line.trim().split(" ")));
    }

    static List<Raid> all(WorldImpl world) {
        List<Raid> out = new ArrayList<>();
        for (String line : world.request("srv raids").split("\n")) {
            if (!line.isBlank()) {
                out.add(of(world, line));
            }
        }
        return out;
    }

    /** Живая строка; законченный рейд остаётся последним снимком. */
    private String[] now() {
        for (String line : world.request("srv raids").split("\n")) {
            if (line.startsWith(first[0] + " ")) {
                return line.trim().split(" ");
            }
        }
        return first;
    }

    private static Set<UUID> ids(String list) {
        Set<UUID> out = new LinkedHashSet<>();
        if (!list.equals("-")) {
            for (String s : list.split(",")) {
                out.add(UUID.fromString(s));
            }
        }
        return java.util.Collections.unmodifiableSet(out);
    }

    private void set(String what, int value) { world.request("srv raids " + first[0] + " " + what + " " + value); }

    public int getId() { return Integer.parseInt(first[0]); }
    public Location getLocation() {
        String[] f = now();
        return new Location(world.api, Double.parseDouble(f[1]), Double.parseDouble(f[2]), Double.parseDouble(f[3]))
                .toBlockLocation();
    }
    public int getBadOmenLevel() { return Integer.parseInt(now()[4]); }
    public void setBadOmenLevel(int level) {
        if (level < 0 || level > 5) {
            throw new IllegalArgumentException("Bad Omen level must be between 0 and 5");
        }
        set("omen", level);
    }
    public long getActiveTicks() { return Long.parseLong(now()[5]); }
    public Raid.RaidStatus getStatus() { return Raid.RaidStatus.valueOf(now()[6]); }
    public int getSpawnedGroups() { return Integer.parseInt(now()[7]); }
    public boolean isStarted() { return getSpawnedGroups() > 0; }
    public int getTotalWaves() { return Integer.parseInt(now()[8]); }
    public int getTotalGroups() { return getTotalWaves() + (getBadOmenLevel() > 1 ? 1 : 0); }
    public void setTotalWaves(int waves) {
        if (waves <= 0 || waves > 7 || waves < getSpawnedGroups()) {
            throw new IllegalArgumentException("Total waves must be between the spawned groups and 7");
        }
        set("waves", waves);
    }
    public float getTotalHealth() { return Float.parseFloat(now()[9]); }
    public Set<UUID> getHeroes() { return ids(now()[10]); }
    public List<Raider> getRaiders() {
        List<Raider> out = new ArrayList<>();
        for (UUID id : ids(now()[11])) {
            if (Bukkit.getEntity(id) instanceof Raider r) {
                out.add(r);
            }
        }
        return List.copyOf(out);
    }

    @Override public boolean equals(Object o) { return o instanceof RaidImpl r && r.first[0].equals(first[0]); }
    @Override public int hashCode() { return first[0].hashCode(); }
}
