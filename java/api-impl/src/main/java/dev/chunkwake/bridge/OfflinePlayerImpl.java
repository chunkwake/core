package dev.chunkwake.bridge;

import java.util.UUID;
import org.bukkit.Location;
import org.bukkit.OfflinePlayer;
import org.bukkit.entity.Player;

/**
 * {@link OfflinePlayer}: игрок, которого нет в сети (или есть — тогда
 * проксирует к {@link PlayerImpl}). Имя берётся из кэша входов.
 */
final class OfflinePlayerImpl {
    private final ChunkwakeServer server;
    private final UUID id;
    private String name;
    final OfflinePlayer api = Stub.of(OfflinePlayer.class, this);

    /** `CraftOfflinePlayer.equals`: тот же UUID, в том числе у игрока в сети. */
    @Override
    public boolean equals(Object o) {
        return o instanceof OfflinePlayerImpl p ? p.id.equals(id)
                : o instanceof OfflinePlayer other && id.equals(other.getUniqueId());
    }

    @Override
    public int hashCode() { return 485 + id.hashCode(); }

    OfflinePlayerImpl(ChunkwakeServer server, UUID id, String name) {
        this.server = server;
        this.id = id;
        this.name = name;
    }

    public UUID getUniqueId() { return this.id; }

    public String getName() {
        if (this.name != null) {
            return this.name;
        }
        Player online = this.server.getPlayer(this.id);
        if (online != null) {
            return online.getName();
        }
        this.name = this.server.nameOf(this.id);
        return this.name;
    }

    public boolean isOnline() {
        return this.server.getPlayer(this.id) != null;
    }

    public boolean isConnected() { return isOnline(); }

    public Player getPlayer() {
        return this.server.getPlayer(this.id);
    }

    public boolean hasPlayedBefore() {
        return this.server.hasPlayed(this.id);
    }

    public long getFirstPlayed() { return 0L; }

    public long getLastPlayed() {
        return this.server.lastSeen(this.id);
    }

    public long getLastSeen() {
        return this.server.lastSeen(this.id);
    }

    /** Корень сервера, где лежат whitelist.json/banned-players.json. */
    private java.nio.file.Path accessFile(String name) {
        java.nio.file.Path level = server.levelDirectory();
        java.nio.file.Path root = level == null ? null : level.getParent();
        return root == null ? null : root.resolve(name);
    }

    private com.google.gson.JsonArray readAccess(String name) {
        java.nio.file.Path file = accessFile(name);
        if (file == null || !java.nio.file.Files.isRegularFile(file)) {
            return new com.google.gson.JsonArray();
        }
        try {
            String text = java.nio.file.Files.readString(
                    file, java.nio.charset.StandardCharsets.UTF_8);
            com.google.gson.JsonElement parsed = com.google.gson.JsonParser.parseString(text);
            return parsed.isJsonArray() ? parsed.getAsJsonArray() : new com.google.gson.JsonArray();
        } catch (Exception e) {
            return new com.google.gson.JsonArray();
        }
    }

    private void writeAccess(String name, com.google.gson.JsonArray entries) {
        java.nio.file.Path file = accessFile(name);
        if (file == null) {
            return;
        }
        try {
            java.nio.file.Files.createDirectories(file.getParent());
            java.nio.file.Files.writeString(file,
                    new com.google.gson.Gson().toJson(entries),
                    java.nio.charset.StandardCharsets.UTF_8);
        } catch (Exception ignored) {
            // как Bukkit: ошибка записи не ломает вызов плагина
        }
    }

    private static boolean sameEntry(com.google.gson.JsonObject entry, UUID id, String name) {
        if (entry.has("uuid") && entry.get("uuid").isJsonPrimitive()
                && id.toString().equalsIgnoreCase(entry.get("uuid").getAsString())) {
            return true;
        }
        return name != null && entry.has("name") && entry.get("name").isJsonPrimitive()
                && name.equalsIgnoreCase(entry.get("name").getAsString());
    }

    private boolean listed(String file) {
        String name = this.name != null ? this.name : getName();
        for (com.google.gson.JsonElement e : readAccess(file)) {
            if (e.isJsonObject() && sameEntry(e.getAsJsonObject(), id, name)) {
                return true;
            }
        }
        return false;
    }

    public boolean isBanned() {
        String name = this.name != null ? this.name : getName();
        for (com.google.gson.JsonElement e : readAccess("banned-players.json")) {
            if (!e.isJsonObject()) {
                continue;
            }
            com.google.gson.JsonObject entry = e.getAsJsonObject();
            if (!sameEntry(entry, id, name)) {
                continue;
            }
            String expires = entry.has("expires") ? entry.get("expires").getAsString() : "forever";
            if ("forever".equalsIgnoreCase(expires)) {
                return true;
            }
            java.util.Date until = BanListImpl.parseDate(expires);
            return until == null || until.after(new java.util.Date());
        }
        return false;
    }

    public boolean isWhitelisted() {
        return listed("whitelist.json");
    }

    public void setWhitelisted(boolean value) {
        String name = this.name != null ? this.name : getName();
        com.google.gson.JsonArray entries = readAccess("whitelist.json");
        boolean found = false;
        for (int i = entries.size() - 1; i >= 0; i--) {
            com.google.gson.JsonElement e = entries.get(i);
            if (!e.isJsonObject() || !sameEntry(e.getAsJsonObject(), id, name)) {
                continue;
            }
            if (value) {
                found = true;
            } else {
                entries.remove(i);
            }
        }
        if (value && !found) {
            com.google.gson.JsonObject entry = new com.google.gson.JsonObject();
            entry.addProperty("uuid", id.toString());
            entry.addProperty("name", name);
            entries.add(entry);
        }
        writeAccess("whitelist.json", entries);
        Bridge.reloadAccess();
    }
    public boolean isOp() { return Bridge.opLevel(this.id) > 0; }
    public void setOp(boolean value) { Bridge.setOp(this.id, value); }

    public com.destroystokyo.paper.profile.PlayerProfile getPlayerProfile() {
        return this.server.profile(this.id, getName());
    }

    public org.bukkit.profile.PlayerProfile getPlayerProfile(boolean copy) {
        return this.server.bukkitProfile(this.id, getName());
    }

    // --- бан (`CraftOfflinePlayer.ban`): только запись в список ---

    @SuppressWarnings({"unchecked", "rawtypes"})
    private org.bukkit.BanEntry<com.destroystokyo.paper.profile.PlayerProfile> banned(String reason,
            java.util.Date until, String source) {
        return ((org.bukkit.BanList) server.getBanList(org.bukkit.BanList.Type.NAME))
                .addBan(getName() == null ? id.toString() : getName(), reason, until, source);
    }

    public org.bukkit.BanEntry<com.destroystokyo.paper.profile.PlayerProfile> ban(String reason,
            java.util.Date until, String source) {
        return banned(reason, until, source);
    }

    public org.bukkit.BanEntry<com.destroystokyo.paper.profile.PlayerProfile> ban(String reason,
            java.time.Instant until, String source) {
        return banned(reason, until == null ? null : java.util.Date.from(until), source);
    }

    public org.bukkit.BanEntry<com.destroystokyo.paper.profile.PlayerProfile> ban(String reason,
            java.time.Duration time, String source) {
        return banned(reason, time == null ? null : java.util.Date.from(java.time.Instant.now().plus(time)), source);
    }

    public java.util.Map<String, Object> serialize() { return java.util.Map.of("UUID", id.toString()); }

    // --- сохранённое на диске: статистика, место, точка возрождения ---

    private java.nio.file.Path saved(String dir, String ext) {
        java.nio.file.Path level = server.levelDirectory();
        return level == null ? null : level.resolve(dir).resolve(id + ext);
    }

    private com.google.gson.JsonObject stats() {
        java.nio.file.Path file = saved("stats", ".json");
        if (file != null && java.nio.file.Files.isRegularFile(file)) {
            try {
                return com.google.gson.JsonParser.parseString(java.nio.file.Files.readString(file)).getAsJsonObject();
            } catch (java.io.IOException | RuntimeException e) {
                server.getLogger().warning("stats " + file + ": " + e);
            }
        }
        return new com.google.gson.JsonObject();
    }

    private static com.google.gson.JsonObject child(com.google.gson.JsonObject o, String key) {
        if (!(o.get(key) instanceof com.google.gson.JsonObject)) {
            o.add(key, new com.google.gson.JsonObject());
        }
        return o.getAsJsonObject(key);
    }

    private int stat(String key) {
        String[] k = key.split(" ", 2);
        var value = child(child(stats(), "stats"), k[0]).get(k[1]);
        return value == null ? 0 : value.getAsInt();
    }

    /** {@code CraftOfflinePlayer.setStatistic}: сразу в файл, вход прочтёт его. */
    private void stat(String key, int value) {
        if (value < 0) {
            throw new IllegalArgumentException("Total statistic must be greater than zero");
        }
        java.nio.file.Path file = saved("stats", ".json");
        if (file == null) {
            return;
        }
        String[] k = key.split(" ", 2);
        com.google.gson.JsonObject root = stats();
        child(child(root, "stats"), k[0]).addProperty(k[1], value);
        try {
            java.nio.file.Files.createDirectories(file.getParent());
            java.nio.file.Files.writeString(file, root.toString());
        } catch (java.io.IOException e) {
            server.getLogger().warning("stats " + file + ": " + e);
        }
    }

    private static int positive(int amount) {
        if (amount < 1) {
            throw new IllegalArgumentException("Amount must be greater than 0");
        }
        return amount;
    }

    public int getStatistic(org.bukkit.Statistic s) {
        Player p = getPlayer();
        return p != null ? p.getStatistic(s) : stat(PlayerImpl.stat(s));
    }
    public void setStatistic(org.bukkit.Statistic s, int v) {
        Player p = getPlayer();
        if (p != null) {
            p.setStatistic(s, v);
        } else {
            stat(PlayerImpl.stat(s), v);
        }
    }
    public void incrementStatistic(org.bukkit.Statistic s, int n) {
        setStatistic(s, getStatistic(s) + positive(n));
    }
    public void incrementStatistic(org.bukkit.Statistic s) { incrementStatistic(s, 1); }
    public void decrementStatistic(org.bukkit.Statistic s, int n) {
        setStatistic(s, Math.max(0, getStatistic(s) - positive(n)));
    }
    public void decrementStatistic(org.bukkit.Statistic s) { decrementStatistic(s, 1); }

    public int getStatistic(org.bukkit.Statistic s, org.bukkit.Material m) {
        Player p = getPlayer();
        return p != null ? p.getStatistic(s, m) : stat(PlayerImpl.stat(s, m));
    }
    public void setStatistic(org.bukkit.Statistic s, org.bukkit.Material m, int v) {
        Player p = getPlayer();
        if (p != null) {
            p.setStatistic(s, m, v);
        } else {
            stat(PlayerImpl.stat(s, m), v);
        }
    }
    public void incrementStatistic(org.bukkit.Statistic s, org.bukkit.Material m, int n) {
        setStatistic(s, m, getStatistic(s, m) + positive(n));
    }
    public void incrementStatistic(org.bukkit.Statistic s, org.bukkit.Material m) { incrementStatistic(s, m, 1); }
    public void decrementStatistic(org.bukkit.Statistic s, org.bukkit.Material m, int n) {
        setStatistic(s, m, Math.max(0, getStatistic(s, m) - positive(n)));
    }
    public void decrementStatistic(org.bukkit.Statistic s, org.bukkit.Material m) { decrementStatistic(s, m, 1); }

    public int getStatistic(org.bukkit.Statistic s, org.bukkit.entity.EntityType e) {
        Player p = getPlayer();
        return p != null ? p.getStatistic(s, e) : stat(PlayerImpl.stat(s, e));
    }
    public void setStatistic(org.bukkit.Statistic s, org.bukkit.entity.EntityType e, int v) {
        Player p = getPlayer();
        if (p != null) {
            p.setStatistic(s, e, v);
        } else {
            stat(PlayerImpl.stat(s, e), v);
        }
    }
    public void incrementStatistic(org.bukkit.Statistic s, org.bukkit.entity.EntityType e, int n) {
        setStatistic(s, e, getStatistic(s, e) + positive(n));
    }
    public void incrementStatistic(org.bukkit.Statistic s, org.bukkit.entity.EntityType e) { incrementStatistic(s, e, 1); }
    public void decrementStatistic(org.bukkit.Statistic s, org.bukkit.entity.EntityType e, int n) {
        setStatistic(s, e, Math.max(0, getStatistic(s, e) - positive(n)));
    }
    public void decrementStatistic(org.bukkit.Statistic s, org.bukkit.entity.EntityType e) { decrementStatistic(s, e, 1); }

    private java.util.Map<String, Object> data() {
        java.nio.file.Path file = saved("playerdata", ".dat");
        if (file == null || !java.nio.file.Files.isRegularFile(file)) {
            return java.util.Map.of();
        }
        var tags = EntityNbt.parse(Bridge.world("nbtread " + file));
        return tags == null ? java.util.Map.of() : tags;
    }

    private static double[] numbers(Object tag) {
        if (tag instanceof int[] a) {
            return java.util.Arrays.stream(a).asDoubleStream().toArray();
        }
        return tag instanceof java.util.List<?> l
                ? l.stream().mapToDouble(v -> ((Number) v).doubleValue()).toArray() : new double[0];
    }

    private Location place(Object dimension, double[] pos, double yaw, double pitch) {
        WorldImpl world = dimension == null ? null : server.world(dimension.toString());
        return world == null || pos.length < 3 ? null
                : new Location(world.api, pos[0], pos[1], pos[2], (float) yaw, (float) pitch);
    }

    public Location getLocation() {
        Player p = getPlayer();
        if (p != null) {
            return p.getLocation();
        }
        var d = data();
        double[] turn = numbers(d.get("Rotation"));
        return place(d.get("Dimension"), numbers(d.get("Pos")), turn.length > 0 ? turn[0] : 0,
                turn.length > 1 ? turn[1] : 0);
    }

    public Location getLastDeathLocation() {
        Player p = getPlayer();
        if (p != null) {
            return p.getLastDeathLocation();
        }
        return data().get("LastDeathLocation") instanceof java.util.Map<?, ?> at
                ? place(at.get("dimension"), numbers(at.get("pos")), 0, 0) : null;
    }

    public Location getRespawnLocation(boolean loadLocationAndValidate) {
        Player p = getPlayer();
        if (p != null) {
            return p.getRespawnLocation(loadLocationAndValidate);
        }
        if (!(data().get("respawn") instanceof java.util.Map<?, ?> at)) {
            return null;
        }
        Object yaw = at.get("yaw") != null ? at.get("yaw") : at.get("angle");
        return place(at.get("dimension"), numbers(at.get("pos")), yaw instanceof Number n ? n.doubleValue() : 0,
                at.get("pitch") instanceof Number n ? n.doubleValue() : 0);
    }

    public Location getBedSpawnLocation() { return getRespawnLocation(true); }

    /** Время захода: у игрока не в сети — последний, как {@code Paper.LastLogin}. */
    public long getLastLogin() {
        Player p = getPlayer();
        return p != null ? p.getLastLogin() : getLastPlayed();
    }

    public io.papermc.paper.persistence.PersistentDataContainerView getPersistentDataContainer() {
        Player p = getPlayer();
        if (p != null) {
            return p.getPersistentDataContainer();
        }
        @SuppressWarnings("unchecked")
        var kept = data().get("BukkitValues") instanceof java.util.Map<?, ?> m
                ? (java.util.Map<String, Object>) m : new java.util.LinkedHashMap<String, Object>();
        return new PdcImpl(kept).api;
    }

    @Override public String toString() {
        return "OfflinePlayer{name=" + getName() + ", uuid=" + this.id + "}";
    }
}
