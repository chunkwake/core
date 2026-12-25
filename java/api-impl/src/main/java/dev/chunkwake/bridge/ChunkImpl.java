package dev.chunkwake.bridge;

import org.bukkit.Chunk;
import org.bukkit.ChunkSnapshot;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockState;
import org.bukkit.entity.Entity;
import org.bukkit.plugin.Plugin;

/** Chunk, который отдаёт Rust-сторона (координаты загруженных колонн). */
final class ChunkImpl {
    private final WorldImpl world;
    private final int x;
    private final int z;
    /** Билеты плагинов и явный forceload живут дольше зеркала чанка. */
    private record Key(java.util.UUID world, int x, int z) {}
    private static final java.util.Map<Key, java.util.Set<Plugin>> TICKETS =
            new java.util.concurrent.ConcurrentHashMap<>();
    private static final java.util.Set<Key> EXPLICIT = java.util.concurrent.ConcurrentHashMap.newKeySet();

    private Key key() {
        return new Key(this.world.getUID(), this.x, this.z);
    }

    /** `CraftChunk.equals`: тот же мир и координаты. */
    @Override
    public boolean equals(Object o) {
        return o instanceof ChunkImpl c && c.x == x && c.z == z && c.world == world;
    }

    @Override
    public int hashCode() { return (31 * world.hashCode() + x) * 31 + z; }
    public java.util.Collection<org.bukkit.generator.structure.GeneratedStructure> getStructures() {
        return world.getStructures(x, z);
    }

    public java.util.Collection<org.bukkit.generator.structure.GeneratedStructure> getStructures(
            org.bukkit.generator.structure.Structure structure) {
        return world.getStructures(x, z, structure);
    }

    public java.util.Collection<org.bukkit.entity.Player> getPlayersSeeingChunk() {
        return world.getPlayersSeeingChunk(x, z);
    }


    static void forTickets(WorldImpl world,
            java.util.function.BiConsumer<Chunk, java.util.Set<Plugin>> each) {
        var uid = world.getUID();
        TICKETS.forEach((key, plugins) -> {
            if (key.world().equals(uid) && !plugins.isEmpty()) {
                each.accept(api(world, key.x(), key.z()), plugins);
            }
        });
    }
    /** PDC чанков: ключ — UUID мира + координаты, файл в каталоге измерения. */
    private static final java.util.concurrent.ConcurrentHashMap<String, PdcImpl> PDCS =
            new java.util.concurrent.ConcurrentHashMap<>();
    private static final java.util.Set<String> LOADED = java.util.concurrent.ConcurrentHashMap.newKeySet();

    private static void load(WorldImpl world) {
        String uid = world.getUID().toString();
        if (!LOADED.add(uid)) {
            return;
        }
        java.nio.file.Path file = world.getWorldPath().resolve("chunkwake_chunk_pdc.json");
        if (!java.nio.file.Files.isRegularFile(file)) {
            return;
        }
        try {
            var parsed = com.google.gson.JsonParser.parseString(
                    java.nio.file.Files.readString(file, java.nio.charset.StandardCharsets.UTF_8));
            if (!parsed.isJsonObject()) {
                return;
            }
            for (var entry : parsed.getAsJsonObject().entrySet()) {
                if (!entry.getKey().startsWith(uid + ":") || !entry.getValue().isJsonObject()) {
                    continue;
                }
                var tags = PdcImpl.Nbt.decode(entry.getValue().getAsJsonObject());
                PDCS.put(entry.getKey(), new PdcImpl(tags, ignored -> save(world)));
            }
        } catch (Exception ignored) {
            // битый файл — начинаем с пустых PDC
        }
    }

    private static void save(WorldImpl world) {
        String uid = world.getUID().toString();
        com.google.gson.JsonObject root = new com.google.gson.JsonObject();
        for (var entry : PDCS.entrySet()) {
            if (entry.getKey().startsWith(uid + ":")) {
                root.add(entry.getKey(), PdcImpl.Nbt.encode(entry.getValue().tags));
            }
        }
        java.nio.file.Path file = world.getWorldPath().resolve("chunkwake_chunk_pdc.json");
        try {
            java.nio.file.Files.createDirectories(file.getParent());
            java.nio.file.Files.writeString(file, root.toString(),
                    java.nio.charset.StandardCharsets.UTF_8);
        } catch (Exception ignored) {
            // как Bukkit: ошибка записи не ломает вызов плагина
        }
    }
    ChunkImpl(WorldImpl world, int x, int z) {
        this.world = world;
        this.x = x;
        this.z = z;
    }

    public int getX() { return this.x; }
    public int getZ() { return this.z; }
    public World getWorld() { return this.world.api; }

    public Block getBlock(int bx, int by, int bz) {
        return this.world.getBlockAt((this.x << 4) + bx, by, (this.z << 4) + bz);
    }

    public boolean isEntitiesLoaded() { return isLoaded(); }

    public Entity[] getEntities() {
        java.util.List<Entity> out = new java.util.ArrayList<>();
        for (Entity entity : this.world.getEntities()) {
            org.bukkit.Location at = entity.getLocation();
            if ((at.getBlockX() >> 4) == this.x && (at.getBlockZ() >> 4) == this.z) {
                out.add(entity);
            }
        }
        return out.toArray(new Entity[0]);
    }
    public BlockState[] getTileEntities(boolean useSnapshot) {
        java.util.List<BlockState> out = new java.util.ArrayList<>();
        String page = this.world.request("blockentities " + this.x + " " + this.z);
        for (String line : page.split("\n")) {
            if (line.isEmpty()) {
                continue;
            }
            String[] f = line.split(" ");
            if (f.length < 3) {
                continue;
            }
            try {
                int bx = Integer.parseInt(f[0]);
                int by = Integer.parseInt(f[1]);
                int bz = Integer.parseInt(f[2]);
                out.add(this.world.getBlockAt(bx, by, bz).getState());
            } catch (NumberFormatException ignored) {
                // Битый ответ Rust — пропускаем строку.
            }
        }
        return out.toArray(new BlockState[0]);
    }

    public java.util.Collection<BlockState> getTileEntities(
            java.util.function.Predicate<? super Block> predicate, boolean useSnapshot) {
        java.util.List<BlockState> out = new java.util.ArrayList<>();
        for (BlockState state : getTileEntities(useSnapshot)) {
            if (predicate == null || predicate.test(state.getBlock())) {
                out.add(state);
            }
        }
        return out;
    }

    public boolean isGenerated() { return true; }
    public boolean isLoaded() {
        return "1".equals(this.world.request("chunkloaded " + this.x + " " + this.z).trim());
    }

    public Chunk.LoadLevel getLoadLevel() {
        String level = this.world.request("wq level " + this.x + " " + this.z).trim();
        return level.isEmpty() ? Chunk.LoadLevel.UNLOADED : Chunk.LoadLevel.valueOf(level);
    }

    public boolean load(boolean generate) {
        return "1".equals(this.world.request("loadchunk " + this.x + " " + this.z
                + (generate ? " 1" : " 0")).trim());
    }

    public boolean load() {
        return load(true);
    }
    public boolean unload(boolean save) {
        return "1".equals(this.world.request("unloadchunk " + this.x + " " + this.z
                + (save ? " 1" : " 0")).trim());
    }

    public boolean unload() {
        return unload(true);
    }

    public boolean isSlimeChunk() {
        // `WorldgenRandom.seedSlimeChunk` + Spigot `slimeSeed` (987234911).
        long seed = this.world.api.getSeed()
                + (long) this.x * this.x * 4987142L
                + (long) this.x * 5947611L
                + (long) this.z * this.z * 4392871L
                + (long) this.z * 389711L;
        seed ^= 987234911L;
        return new java.util.Random(seed).nextInt(10) == 0;
    }
    /** Команда {@code /forceload} или плагин; одни билеты не считаются. */
    public boolean isForceLoaded() {
        if (EXPLICIT.contains(key())) {
            return true;
        }
        return getPluginChunkTickets().isEmpty()
                && ("\n" + this.world.request("wq forced") + "\n").contains("\n" + this.x + " " + this.z + "\n");
    }

    private void forceload(boolean add) {
        this.world.request("forceload " + (this.x << 4) + " " + (this.z << 4)
                + (add ? " add" : " remove"));
    }

    public void setForceLoaded(boolean force) {
        if (force) {
            EXPLICIT.add(key());
            this.forceload(true);
        } else {
            EXPLICIT.remove(key());
            if (getPluginChunkTickets().isEmpty()) {
                this.forceload(false);
            }
        }
    }

    public boolean addPluginChunkTicket(Plugin plugin) {
        var tickets = TICKETS.computeIfAbsent(key(), k -> java.util.concurrent.ConcurrentHashMap.newKeySet());
        boolean added = tickets.add(plugin);
        if (added && tickets.size() == 1) {
            this.forceload(true);
        }
        return added;
    }

    public boolean removePluginChunkTicket(Plugin plugin) {
        var tickets = TICKETS.get(key());
        boolean removed = tickets != null && tickets.remove(plugin);
        if (removed && tickets.isEmpty() && !EXPLICIT.contains(key())) {
            this.forceload(false);
        }
        return removed;
    }

    public java.util.Collection<Plugin> getPluginChunkTickets() {
        var tickets = TICKETS.get(key());
        return tickets == null ? java.util.Set.of() : java.util.Set.copyOf(tickets);
    }
    public org.bukkit.persistence.PersistentDataContainer getPersistentDataContainer() {
        load(world);
        String key = world.getUID() + ":" + x + ":" + z;
        return PDCS.computeIfAbsent(key,
                ignored -> new PdcImpl(new java.util.LinkedHashMap<>(), tags -> save(world))).api;
    }

    public long getInhabitedTime() { return 0L; }

    /** Есть ли в чанке блок с таким состоянием (по снимку, без запроса на клетку). */
    public boolean contains(org.bukkit.block.data.BlockData data) {
        if (data == null) {
            throw new IllegalArgumentException("block cannot be null");
        }
        ChunkSnapshot snapshot = getChunkSnapshot(false, false, false, false);
        for (int y = this.world.getMinHeight(); y < this.world.getMaxHeight(); y++) {
            for (int bx = 0; bx < 16; bx++) {
                for (int bz = 0; bz < 16; bz++) {
                    if (snapshot.getBlockData(bx, y, bz).equals(data)) {
                        return true;
                    }
                }
            }
        }
        return false;
    }

    public boolean contains(org.bukkit.block.Biome biome) {
        if (biome == null) {
            throw new IllegalArgumentException("biome cannot be null");
        }
        ChunkSnapshot snapshot = getChunkSnapshot(false, true, false, false);
        for (int y = this.world.getMinHeight(); y < this.world.getMaxHeight(); y += 4) {
            for (int bx = 0; bx < 16; bx += 4) {
                for (int bz = 0; bz < 16; bz += 4) {
                    if (snapshot.getBiome(bx, y, bz).equals(biome)) {
                        return true;
                    }
                }
            }
        }
        return false;
    }
    public ChunkSnapshot getChunkSnapshot(boolean includeMaxBlockY, boolean includeBiome,
            boolean includeBiomeTempRain, boolean includeLightData) {
        int flags = (includeMaxBlockY ? 0b1 : 0)
                | (includeBiome ? 0b10 : 0)
                | (includeBiomeTempRain ? 0b100 : 0)
                | (includeLightData ? 0b1000 : 0);
        String hex = this.world.requestLarge(
                "chunksnapshot " + this.x + " " + this.z + " " + flags);
        if (hex.isEmpty()) {
            return null;
        }
        try {
            byte[] compressed = java.util.HexFormat.of().parseHex(hex);
            return ChunkSnapshotImpl.parse(this.world, this.x, this.z, flags, compressed);
        } catch (IllegalArgumentException e) {
            throw new IllegalStateException("chunk snapshot: " + e.getMessage(), e);
        }
    }

    static Chunk api(WorldImpl world, int x, int z) {
        return Stub.of(org.bukkit.craftbukkit.CraftChunk.class, new ChunkImpl(world, x, z));
    }
}
