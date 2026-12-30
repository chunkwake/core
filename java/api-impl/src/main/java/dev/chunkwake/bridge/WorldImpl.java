package dev.chunkwake.bridge;

import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.util.ArrayList;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.nio.file.Path;
import java.util.UUID;
import org.bukkit.Location;
import org.bukkit.NamespacedKey;
import org.bukkit.Particle;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.entity.Entity;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;

/**
 * {@link World} — одно измерение сервера, как {@code CraftWorld} над своим
 * {@code ServerLevel}. Все запросы к Rust идут с префиксом {@code @<ключ>}:
 * общее «активное» измерение Rust следует за игроками и для плагина не годится.
 *
 * <p>Имена как у {@code PaperWorldLoader}: {@code world}, {@code world_nether},
 * {@code world_the_end}. UUID и PDC мира — в файлах Paper
 * {@code data/paper/metadata.dat} и {@code data/paper/persistent_data_container.dat}
 * каталога измерения: мир с Paper переносится вместе с ними.
 */
public final class WorldImpl extends org.bukkit.craftbukkit.CraftWorld implements WorldHandle, WorldMore, WorldSearch {
    public World world() { return api; }

    static final String OVERWORLD = "minecraft:overworld";
    static final String NETHER = "minecraft:the_nether";
    static final String END = "minecraft:the_end";

    final World api = new WorldApi(this);
    private final ChunkwakeServer server;
    /** Ключ измерения, например {@code minecraft:the_nether}. */
    final String dim;
    private volatile boolean unloaded;
    private volatile UUID uid;
    private volatile PdcImpl pdc;
    private volatile WorldBorderImpl border;

    /** NMS-уровень для плагинов (Orebfuscator: {@code world.getHandle()}). */
    private final net.minecraft.server.level.ServerLevel handle =
            new net.minecraft.server.level.ServerLevel();

    WorldImpl(ChunkwakeServer server, String dim) {
        this.server = server;
        this.dim = dim;
        // CE читает поле CraftWorld.world (FieldGetter), а не getHandle();
        // оба должны указывать на один ServerLevel, иначе CE пишет в один
        // мир, а Bukkit/BlockImpl читают из другого.
        this.world = this.handle;
        ((org.bukkit.craftbukkit.CraftWorld) this.api).world = this.handle;
        this.handle.setWorld((org.bukkit.craftbukkit.CraftWorld) this.api);
        this.handle.setDimension(this.dim);
        try {
            Path level = this.server.getLevelDirectory();
            Path store = (level == null ? Path.of(".") : level)
                    .resolve("chunkwake-custom-blocks.txt");
            CustomBlockStore.bind(this.dim, store);
        } catch (Throwable ignored) {
            // без каталога мира persistence просто отключён
        }
    }

    @Override
    public net.minecraft.server.level.ServerLevel getHandle() {
        return this.handle;
    }

    /**
     * Восстанавливает custom-блок из CustomBlockStore через CE place.
     * Вызывается лениво из {@code ServerLevel.getBlockState}.
     */
    public net.minecraft.world.level.block.state.BlockState restoreCustomBlock(
            net.minecraft.core.BlockPos pos) {
        if (CustomBlockStore.restoring()) {
            return null;
        }
        String saved = CustomBlockStore.get(this.dim, pos);
        if (saved == null) {
            return null;
        }
        int bracket = saved.indexOf('[');
        String id = bracket < 0 ? saved : saved.substring(0, bracket);
        String properties = bracket < 0 ? "" : saved.substring(bracket + 1).replace("]", "");
        CustomBlockStore.restoring(true);
        try {
            org.bukkit.plugin.Plugin plugin =
                    org.bukkit.Bukkit.getPluginManager().getPlugin("CraftEngine");
            if (plugin == null) {
                return null;
            }
            ClassLoader loader = plugin.getClass().getClassLoader();
            Class<?> api = Class.forName(
                    "net.momirealms.craftengine.bukkit.api.CraftEngineBlocks", true, loader);
            Class<?> keyClass = Class.forName(
                    "net.momirealms.craftengine.core.util.Key", true, loader);
            Class<?> immutableClass = Class.forName(
                    "net.momirealms.craftengine.core.block.ImmutableBlockState", true, loader);
            Class<?> propertyClass = Class.forName(
                    "net.momirealms.craftengine.core.block.property.Property", true, loader);
            Object key = keyClass.getMethod("of", String.class).invoke(null, id);
            Object definition = api.getMethod("byId", keyClass).invoke(null, key);
            if (definition == null) {
                return null;
            }
            Object state = definition.getClass().getMethod("defaultState").invoke(definition);
            if (!properties.isBlank()) {
                for (String pair : properties.split(",")) {
                    int equals = pair.indexOf('=');
                    if (equals <= 0) {
                        continue;
                    }
                    String name = pair.substring(0, equals).trim();
                    String text = pair.substring(equals + 1).trim();
                    Object property = state.getClass().getMethod("getProperty", String.class)
                            .invoke(state, name);
                    if (property == null) {
                        continue;
                    }
                    Object value = property.getClass().getMethod("valueByName", String.class)
                            .invoke(property, text);
                    if (value == null) {
                        continue;
                    }
                    state = immutableClass.getMethod("with", propertyClass, Comparable.class)
                            .invoke(state, property, value);
                }
            }
            org.bukkit.Location location = new org.bukkit.Location(
                    this.api, pos.getX(), pos.getY(), pos.getZ());
            api.getMethod("place", org.bukkit.Location.class, immutableClass, boolean.class)
                    .invoke(null, location, state, false);
            net.minecraft.world.level.block.state.BlockState overlay = this.handle.overlayState(pos);
            return overlay == null || overlay.isAir() ? null : overlay;
        } catch (Throwable ignored) {
            return null;
        } finally {
            CustomBlockStore.restoring(false);
        }
    }

    /** Номер мира для числовых вызовов моста ({@link BlockStates}); -1 — ещё не спрошен. */
    private volatile int bridgeId = -1;

    int bridgeId() {
        int id = bridgeId;
        if (id < 0) {
            String text = request("dimid");
            if (text.isEmpty()) {
                return -1;
            }
            bridgeId = id = Integer.parseInt(text);
        }
        return id;
    }

    /** Запрос к миру этого измерения. */
    String request(String line) {
        return Bridge.world("@" + dim + " " + line);
    }

    /** Запрос с большим ответом (hex-снимок чанка). */
    String requestLarge(String line) {
        byte[] bytes = Bridge.worldBytes("@" + dim + " " + line, 4 << 20);
        return new String(bytes, java.nio.charset.StandardCharsets.UTF_8);
    }

    /** Запрос к миру, которому принадлежит {@code w} (чужой {@link World} — как к оверворлду). */
    static String request(World w, String line) {
        WorldImpl impl = of(w);
        return impl != null ? impl.request(line) : Bridge.world("@" + OVERWORLD + " " + line);
    }

    /** Большой ответ (сундук 54 слота с NBT); вне мира — обычный запрос. */
    static String requestLarge(World w, String line) {
        WorldImpl impl = of(w);
        if (impl != null) {
            return impl.requestLarge(line);
        }
        byte[] bytes = Bridge.worldBytes("@" + OVERWORLD + " " + line, 4 << 20);
        return new String(bytes, java.nio.charset.StandardCharsets.UTF_8);
    }

    public static WorldImpl of(World w) {
        if (w instanceof WorldApi api) {
            return api.impl instanceof WorldImpl wi ? wi : null;
        }
        return Stub.impl(w) instanceof WorldImpl wi ? wi : null;
    }

    public org.bukkit.Chunk[] getLoadedChunks() {
        String data = request("loadedchunks");
        if (data == null || data.isBlank()) {
            return new org.bukkit.Chunk[0];
        }
        java.util.List<org.bukkit.Chunk> chunks = new java.util.ArrayList<>();
        for (String line : data.split("\n")) {
            String[] parts = line.trim().split(" ");
            if (parts.length == 2) {
                try {
                    chunks.add(ChunkImpl.api(this, Integer.parseInt(parts[0]),
                            Integer.parseInt(parts[1])));
                } catch (NumberFormatException ignored) {
                    // пропускаем битую строку
                }
            }
        }
        return chunks.toArray(new org.bukkit.Chunk[0]);
    }

    /** {@code World#isChunkLoaded}: есть ли колонка в активной размерности. */
    public boolean isChunkLoaded(int x, int z) {
        return "1".equals(request("chunkloaded " + x + " " + z).trim());
    }

    public boolean unloadChunk(int x, int z) {
        return unloadChunk(x, z, true);
    }

    public boolean unloadChunk(int x, int z, boolean save) {
        return "1".equals(request("unloadchunk " + x + " " + z
                + (save ? " 1" : " 0")).trim());
    }

    /**
     * {@code World#getEntity(UUID)}: игроки, живые мобы, поддерживаемые
     * немобовые сущности (стрелы, лодки, вагонетки, ТНТ, сферы, облака,
     * глаза Края) и выпавшие предметы этого измерения.
     */
    public org.bukkit.entity.Entity getEntity(UUID uuid) {
        if (uuid == null) {
            return null;
        }
        org.bukkit.entity.Player player = org.bukkit.Bukkit.getPlayer(uuid);
        if (player != null) {
            return player.getWorld().equals(api) ? player : null;
        }
        String id = request("byuuid " + uuid).trim();
        return id.isEmpty() ? null : Facet.resolve(this, Integer.parseInt(id));
    }

    /** {@code World#getEntitiesByClasses}: фильтр по классам Bukkit-сущностей. */
    public java.util.Collection<org.bukkit.entity.Entity> getEntitiesByClasses(
            Class<?>... classes) {
        java.util.List<org.bukkit.entity.Entity> out = new java.util.ArrayList<>();
        for (org.bukkit.entity.Entity entity : getEntities()) {
            for (Class<?> type : classes) {
                if (type != null && type.isInstance(entity)) {
                    out.add(entity);
                    break;
                }
            }
        }
        return out;
    }

    public org.bukkit.Chunk getChunkAt(int x, int z) {
        // Bukkit `World#getChunkAt` загружает чанк (а не просто отдаёт дескриптор).
        request("loadchunk " + x + " " + z);
        return ChunkImpl.api(this, x, z);
    }

    public org.bukkit.Chunk getChunkAt(org.bukkit.Location location) {
        return getChunkAt(location.getBlockX() >> 4, location.getBlockZ() >> 4);
    }

    /**
     * Загрузить чанк вне главного потока; ответ — в тике сервера, загруженный — сразу.
     * {@code null} — чанка нет, а создавать его не просили.
     */
    void loadAsync(int x, int z, boolean generate, boolean urgent,
            java.util.function.Consumer<? super org.bukkit.Chunk> done) {
        if (org.bukkit.Bukkit.isPrimaryThread() && isChunkLoaded(x, z)) {
            done.accept(getChunkAt(x, z));
            return;
        }
        AsyncChunks.submit(urgent, () -> loadChunk(x, z, generate), server.scheduler()::post,
                present -> done.accept(present ? ChunkImpl.api(this, x, z) : null));
    }

    /** {@code Entity.teleportAsync}: сначала чанк места назначения, затем сам перенос. */
    static java.util.concurrent.CompletableFuture<Boolean> whenLoaded(org.bukkit.Location to,
            java.util.function.BooleanSupplier teleport) {
        WorldImpl world = to == null ? null : of(to.getWorld());
        if (world == null) {
            return java.util.concurrent.CompletableFuture.completedFuture(teleport.getAsBoolean());
        }
        var out = new java.util.concurrent.CompletableFuture<Boolean>();
        world.loadAsync(to.getBlockX() >> 4, to.getBlockZ() >> 4, true, true, chunk -> {
            try {
                out.complete(teleport.getAsBoolean());
            } catch (Throwable t) {
                out.completeExceptionally(t);
            }
        });
        return out;
    }

    private java.util.concurrent.CompletableFuture<org.bukkit.Chunk> futureChunk(int x, int z, boolean generate, boolean urgent) {
        var out = new java.util.concurrent.CompletableFuture<org.bukkit.Chunk>();
        loadAsync(x, z, generate, urgent, out::complete);
        return out;
    }

    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(
            int x, int z) {
        return futureChunk(x, z, true, false);
    }

    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(
            int x, int z, boolean generate) {
        return futureChunk(x, z, generate, false);
    }

    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(
            org.bukkit.Location at) {
        return futureChunk(at.getBlockX() >> 4, at.getBlockZ() >> 4, true, false);
    }

    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(
            org.bukkit.Location at, boolean generate) {
        return futureChunk(at.getBlockX() >> 4, at.getBlockZ() >> 4, generate, false);
    }

    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(
            org.bukkit.block.Block at) {
        return futureChunk(at.getX() >> 4, at.getZ() >> 4, true, false);
    }

    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(
            org.bukkit.block.Block at, boolean generate) {
        return futureChunk(at.getX() >> 4, at.getZ() >> 4, generate, false);
    }

    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(
            int x, int z) {
        return futureChunk(x, z, true, true);
    }

    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(
            int x, int z, boolean generate) {
        return futureChunk(x, z, generate, true);
    }

    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(
            org.bukkit.Location at) {
        return futureChunk(at.getBlockX() >> 4, at.getBlockZ() >> 4, true, true);
    }

    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(
            org.bukkit.Location at, boolean generate) {
        return futureChunk(at.getBlockX() >> 4, at.getBlockZ() >> 4, generate, true);
    }

    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(
            org.bukkit.block.Block at) {
        return futureChunk(at.getX() >> 4, at.getZ() >> 4, true, true);
    }

    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(
            org.bukkit.block.Block at, boolean generate) {
        return futureChunk(at.getX() >> 4, at.getZ() >> 4, generate, true);
    }

    public void getChunkAtAsync(int x, int z, org.bukkit.World.ChunkLoadCallback callback) {
        loadAsync(x, z, true, false, callback::onLoad);
    }

    public void getChunkAtAsync(org.bukkit.Location at, org.bukkit.World.ChunkLoadCallback callback) {
        loadAsync(at.getBlockX() >> 4, at.getBlockZ() >> 4, true, false, callback::onLoad);
    }

    public void getChunkAtAsync(org.bukkit.block.Block at, org.bukkit.World.ChunkLoadCallback callback) {
        loadAsync(at.getX() >> 4, at.getZ() >> 4, true, false, callback::onLoad);
    }

    public org.bukkit.WorldBorder getWorldBorder() {
        WorldBorderImpl current = this.border;
        if (current == null) {
            synchronized (this) {
                current = this.border;
                if (current == null) {
                    current = new WorldBorderImpl(this);
                    this.border = current;
                }
            }
        }
        return current;
    }

    public String getName() {
        if (!dim.equals(OVERWORLD) && !dim.equals(NETHER) && !dim.equals(END)) {            int colon = dim.indexOf(':');
            return colon < 0 ? dim : dim.substring(colon + 1);
        }
        String base = server.levelDirectory().getFileName().toString();
        return switch (dim) {
            case OVERWORLD -> base;
            case NETHER -> base + "_nether";
            case END -> base + "_the_end";
            default -> base + "_" + dim.replace(':', '_');
        };
    }

    void markUnloaded() {
        this.unloaded = true;
        // слот мира может занять другой: номер спросим заново
        this.bridgeId = -1;
    }

    boolean isUnloaded() { return this.unloaded; }

    /** Динамический мир (`WorldCreator`), а не оверворлд/Ад/Край. */
    boolean isDynamic() {
        return !dim.equals(OVERWORLD) && !dim.equals(NETHER) && !dim.equals(END);
    }

    public NamespacedKey getKey() { return NamespacedKey.fromString(dim); }
    public net.kyori.adventure.key.Key key() { return getKey(); }

    public World.Environment getEnvironment() {
        return switch (dim) {
            case NETHER -> World.Environment.NETHER;
            case END -> World.Environment.THE_END;
            case OVERWORLD -> World.Environment.NORMAL;
            default -> switch (request("environment").trim()) {
                case "NETHER" -> World.Environment.NETHER;
                case "THE_END" -> World.Environment.THE_END;
                default -> World.Environment.NORMAL;
            };
        };
    }

    /** `World.getWorldType`: у динамического мира — `WorldCreator.type()`. */
    public org.bukkit.WorldType getWorldType() {
        String name = isDynamic() ? request("worldtype").trim() : "NORMAL";
        org.bukkit.WorldType type = org.bukkit.WorldType.getByName(name);
        return type == null ? org.bukkit.WorldType.NORMAL : type;
    }

    /** `World.getTime`: время суток 0..24000 (не путать с `getFullTime`). */
    public long getTime() {
        String value = request("time").trim();
        return value.isEmpty() ? 0L : Math.floorMod(Long.parseLong(value), 24_000L);
    }

    /** `World.getFullTime`: часы мира без остатка по суткам. */
    public long getFullTime() {
        String value = request("fulltime").trim();
        return value.isEmpty() ? 0L : Long.parseLong(value);
    }

    /** Возраст мира: `setTime` его не трогает. */
    public long getGameTime() {
        String value = request("gametime").trim();
        return value.isEmpty() ? 0L : Long.parseLong(value);
    }

    public boolean isDayTime() {
        long time = getTime();
        return time < 12_300L || time > 23_850L;
    }

    public void setTime(long time) {
        request("settime " + Math.floorMod(time, 24_000L));
    }

    public void setFullTime(long time) {
        request("setfulltime " + Math.max(0L, time));
    }

    public long getSeed() {
        // `@<ключ> seed`: у динамического мира (`WorldCreator.seed`) свой сид,
        // у оверворлда/Ада/Края — сид базового уровня.
        String seed = request("seed").trim();
        return seed.isEmpty() ? 0L : Long.parseLong(seed);
    }

    /** Как {@code CraftWorld.getWorldPath}: каталог измерения ({@code dimensions/<ns>/<путь>}). */
    public java.nio.file.Path getWorldPath() {
        NamespacedKey k = getKey();
        return server.levelDirectory().resolve("dimensions").resolve(k.namespace()).resolve(k.value());
    }

    public java.io.File getWorldFolder() { return getWorldPath().toFile(); }

    /** Низ и верх мира: тип измерения не меняется, спрашивается один раз. */
    private volatile int[] heights;

    /**
     * Высоты из {@code dimension_type}: датапак может задать свои. Пока мир не
     * отвечает, — ванильные: обычный мир −64..320, Ад и Край 0..256.
     */
    private int[] heights() {
        int[] known = heights;
        if (known != null) {
            return known;
        }
        String[] f = request("wq height").trim().split(" ");
        if (f.length == 2) {
            int min = Integer.parseInt(f[0]);
            known = new int[] {min, min + Integer.parseInt(f[1])};
            heights = known;
            return known;
        }
        return getEnvironment() == World.Environment.NORMAL ? new int[] {-64, 320} : new int[] {0, 256};
    }

    public int getMinHeight() { return heights()[0]; }

    public int getMaxHeight() { return heights()[1]; }

    public int getLogicalHeight() {
        return getEnvironment() == World.Environment.NETHER
                ? 128 : getMaxHeight() - getMinHeight();
    }

    /** {@code NoiseGeneratorSettings.seaLevel}: 63, Ад 32, Край 0. */
    public int getSeaLevel() {
        return switch (getEnvironment()) {
            case NETHER -> 32;
            case THE_END -> 0;
            default -> {
                String value = request("sealevel").trim();
                yield value.isEmpty() ? 63 : Integer.parseInt(value);
            }
        };
    }

    public boolean isNatural() { return getEnvironment() == World.Environment.NORMAL; }
    public boolean isUltraWarm() { return getEnvironment() == World.Environment.NETHER; }
    public boolean hasSkyLight() { return getEnvironment() == World.Environment.NORMAL; }
    public boolean hasCeiling() { return getEnvironment() == World.Environment.NETHER; }
    public boolean isPiglinSafe() { return getEnvironment() == World.Environment.NETHER; }
    public boolean isBedWorks() { return getEnvironment() == World.Environment.NORMAL; }
    public boolean isRespawnAnchorWorks() { return getEnvironment() == World.Environment.NETHER; }
    public double getCoordinateScale() {
        return getEnvironment() == World.Environment.NETHER ? 8.0 : 1.0;
    }

    // --- UUID и PDC мира: файлы Paper в `data/paper/` измерения ---

    private java.nio.file.Path paperData(String name) {
        return getWorldPath().resolve("data").resolve("paper").resolve(name + ".dat");
    }

    /** Корень {@code SavedData}: {@code {data: …, DataVersion: n}}. */
    private JsonObject readSaved(String name) {
        if (Bridge.table == null) {
            return null;
        }
        String json = Bridge.world("nbtread " + paperData(name));
        if (json.isEmpty()) {
            return null;
        }
        JsonObject root = JsonParser.parseString(json).getAsJsonObject();
        return root.has("data") && root.getAsJsonObject("data").has("c")
                ? root.getAsJsonObject("data").getAsJsonObject("c") : null;
    }

    private void writeSaved(String name, JsonObject data) {
        if (Bridge.table == null) {
            return;
        }
        JsonObject root = new JsonObject();
        JsonObject wrapped = new JsonObject();
        wrapped.add("c", data);
        root.add("data", wrapped);
        JsonObject version = new JsonObject();
        version.addProperty("i", ChunkwakeServer.Unsafe.DATA_VERSION);
        root.add("DataVersion", version);
        Bridge.world("nbtwrite " + paperData(name) + "\n" + root);
    }

    /**
     * {@code PaperWorldMetadata.uuid}: из файла, а нет файла — случайный и
     * сразу на диск, как {@code PaperWorldLoader.loadWorldData}.
     */
    public UUID getUID() {
        UUID u = uid;
        if (u != null) {
            return u;
        }
        synchronized (this) {
            if (uid != null) {
                return uid;
            }
            JsonObject data = readSaved("metadata");
            if (data != null && data.has("uuid") && data.getAsJsonObject("uuid").has("ia")) {
                var a = data.getAsJsonObject("uuid").getAsJsonArray("ia");
                long most = (long) a.get(0).getAsInt() << 32 | a.get(1).getAsInt() & 0xFFFFFFFFL;
                long least = (long) a.get(2).getAsInt() << 32 | a.get(3).getAsInt() & 0xFFFFFFFFL;
                uid = new UUID(most, least);
            } else {
                boolean custom = !dim.equals(OVERWORLD) && !dim.equals(NETHER) && !dim.equals(END);
                uid = (custom || Bridge.table == null)
                        ? UUID.nameUUIDFromBytes(dim.getBytes(java.nio.charset.StandardCharsets.UTF_8))
                        : UUID.randomUUID();
                JsonObject out = new JsonObject();
                JsonObject ia = new JsonObject();
                var arr = new com.google.gson.JsonArray();
                arr.add((int) (uid.getMostSignificantBits() >> 32));
                arr.add((int) uid.getMostSignificantBits());
                arr.add((int) (uid.getLeastSignificantBits() >> 32));
                arr.add((int) uid.getLeastSignificantBits());
                ia.add("ia", arr);
                out.add("uuid", ia);
                writeSaved("metadata", out);
            }
            return uid;
        }
    }

    /** {@code PaperWorldPDC}: правка сразу пишется в файл мира. */
    public org.bukkit.persistence.PersistentDataContainer getPersistentDataContainer() {
        PdcImpl p = pdc;
        if (p == null) {
            synchronized (this) {
                if (pdc == null) {
                    JsonObject data = readSaved("persistent_data_container");
                    Map<String, Object> tags = data == null ? new LinkedHashMap<>() : PdcImpl.Nbt.decode(data);
                    pdc = new PdcImpl(tags, t -> writeSaved("persistent_data_container", PdcImpl.Nbt.encode(t)));
                }
                p = pdc;
            }
        }
        return p.api;
    }

    // --- Метаданные (`Metadatable`): `WorldMetadataStore` по UUID мира ---

    public void setMetadata(String key, org.bukkit.metadata.MetadataValue value) {
        server.metadata().worlds.setMetadata(api, key, value);
    }
    public List<org.bukkit.metadata.MetadataValue> getMetadata(String key) {
        return server.metadata().worlds.getMetadata(api, key);
    }
    public boolean hasMetadata(String key) { return server.metadata().worlds.hasMetadata(api, key); }
    public void removeMetadata(String key, org.bukkit.plugin.Plugin owner) {
        server.metadata().worlds.removeMetadata(api, key, owner);
    }

    // --- Геймрулы: у каждого мира свои, как `/gamerule` в этом мире ---

    public <T> T getGameRuleValue(org.bukkit.GameRule<T> rule) {
        return rule instanceof RegistryValues.GameRuleImpl<?> r ? rule.getType().cast(
                RegistryValues.GameRules.value(this, r)) : null;
    }

    public <T> T getGameRuleDefault(org.bukkit.GameRule<T> rule) {
        return rule == null ? null : rule.getDefaultValue();
    }

    public <T> boolean setGameRule(org.bukkit.GameRule<T> rule, T value) {
        return rule instanceof RegistryValues.GameRuleImpl<?> r && value != null
                && RegistryValues.GameRules.set(this, r, value);
    }

    /** Имена как у {@code GameRule.getName()}: {@code minecraft:keep_inventory}. */
    public String[] getGameRules() {
        return RegistryValues.GameRules.names().stream().map(n -> "minecraft:" + n).toArray(String[]::new);
    }

    public boolean isGameRule(String name) {
        return rule(name) != null;
    }

    public String getGameRuleValue(String name) {
        org.bukkit.GameRule<?> r = rule(name);
        Object v = r == null ? null : getGameRuleValue(r);
        return v == null ? null : v.toString();
    }

    @SuppressWarnings("unchecked")
    public boolean setGameRuleValue(String name, String value) {
        org.bukkit.GameRule<Object> r = (org.bukkit.GameRule<Object>) rule(name);
        if (r == null || value == null) {
            return false;
        }
        Object parsed;
        if ((Class<?>) r.getType() == Integer.class) {
            try {
                parsed = Integer.parseInt(value);
            } catch (NumberFormatException e) {
                return false;
            }
        } else if (value.equals("true") || value.equals("false")) {
            parsed = Boolean.parseBoolean(value);
        } else {
            return false;
        }
        return setGameRule(r, parsed);
    }

    private static org.bukkit.GameRule<?> rule(String name) {
        NamespacedKey k = name == null ? null : NamespacedKey.fromString(name);
        return k == null ? null : org.bukkit.Registry.GAME_RULE.get(k);
    }

    // --- Блоки ---

    public Location getSpawnLocation() {
        String[] p = request("spawnpos").trim().split(" ");
        if (p.length == 5) {
            try {
                // `RespawnData.pos` — целый блок.
                return new Location(api, Math.floor(Double.parseDouble(p[0])), Math.floor(Double.parseDouble(p[1])),
                        Math.floor(Double.parseDouble(p[2])), Float.parseFloat(p[3]), Float.parseFloat(p[4]));
            } catch (NumberFormatException ignored) {
                // ниже — запасная точка, как в старом поведении
            }
        }
        return new Location(api, 0, 64, 0);
    }

    public boolean setSpawnLocation(int x, int y, int z) { return setSpawnLocation(x, y, z, 0); }

    public boolean setSpawnLocation(int x, int y, int z, float yaw) {
        request("spawnpos " + x + " " + y + " " + z + " " + yaw + " 0");
        return true;
    }

    public boolean setSpawnLocation(Location location) {
        if (location.getWorld() != api) {
            return false;
        }
        request("spawnpos " + spawnPoint(location));
        return true;
    }

    private static String spawnPoint(Location at) {
        return at.getBlockX() + " " + at.getBlockY() + " " + at.getBlockZ() + " " + at.getYaw() + " " + at.getPitch();
    }

    /**
     * {@code MinecraftServer.setInitialSpawn}: точку нового мира выбирает его
     * генератор. {@code null} и точка без мира оставляют выбор ядру.
     */
    void initialSpawn(org.bukkit.generator.ChunkGenerator generator) {
        if (generator == null || !"0".equals(request("spawninit").trim())) {
            return;
        }
        Location at = generator.getFixedSpawnLocation(api, new java.util.Random(api.getSeed()));
        if (at == null || at.getWorld() == null) {
            return;
        }
        if (at.getWorld() != api) {
            throw new IllegalStateException("Cannot set spawn point for " + getName()
                    + " to be in another world (" + at.getWorld().getKey() + ")");
        }
        request("spawninit " + spawnPoint(at));
    }

    /** {@code World#getPVP}: серверный флаг из {@code server.properties}. */
    public boolean getPVP() {
        return "1".equals(request("pvp").trim());
    }

    public void setPVP(boolean pvp) {
        request("pvp " + (pvp ? "1" : "0"));
    }

    /** {@code World#getDifficulty}: своя у каждого мира. */
    public org.bukkit.Difficulty getDifficulty() {
        try {
            return org.bukkit.Difficulty.getByValue(Integer.parseInt(request("difficulty").trim()));
        } catch (NumberFormatException e) {
            return org.bukkit.Difficulty.NORMAL;
        }
    }

    public void setDifficulty(org.bukkit.Difficulty difficulty) {
        if (difficulty != null) {
            request("difficulty " + difficulty.getValue());
        }
    }

    /** {@code World#isClearWeather}: сейчас нет дождя и грозы. */
    public boolean isClearWeather() {
        return "1".equals(request("clearweather").trim());
    }
    public org.bukkit.block.Block getBlockAt(int x, int y, int z) {
        return new BlockImpl(api, x, y, z, null).api;
    }
    public org.bukkit.block.Block getBlockAt(Location l) {
        return getBlockAt(l.getBlockX(), l.getBlockY(), l.getBlockZ());
    }
    public org.bukkit.Material getType(int x, int y, int z) { return getBlockAt(x, y, z).getType(); }
    public void setType(int x, int y, int z, org.bukkit.Material m) { getBlockAt(x, y, z).setType(m); }

    /**
     * `World.save()`: просит сервер записать мир на диск.
     *
     * BlueMap зовёт его при включении, чтобы свойства мира точно были в
     * файле. Запись идёт в блокирующем пуле сервера (как автосейв), здесь
     * только просьба: иначе плагин ждал бы диск на своём потоке.
     */
    public void save() {
        Bridge.world("save");
    }

    public void save(boolean force) {
        save();
    }

    /** Автосохранение у нас всегда включено: раз в 30 с и по просьбе. */
    public boolean isAutoSave() { return true; }

    public void setAutoSave(boolean value) {
        // Выключить автосейв плагину нельзя: мир потерял бы данные при
        // аварии. Значение принимается молча, как в ваниле без правок.
    }

    // --- Сущности ---

    public Entity spawnEntity(Location l, org.bukkit.entity.EntityType type) {
        return spawnEntity(l, type, org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.CUSTOM, null);
    }

    public Entity spawnEntity(Location l, org.bukkit.entity.EntityType type, boolean randomize) {
        return spawnEntity(l, type);
    }

    public Entity spawnEntity(Location l, org.bukkit.entity.EntityType type,
            org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason reason) {
        return spawnEntity(l, type, reason, null);
    }

    public Entity spawnEntity(Location l, org.bukkit.entity.EntityType type,
            org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason reason,
            java.util.function.Consumer<? super Entity> init) {
        String s = MobImpl.species(type);
        if (s != null) {
            return MobImpl.spawn(this, l, s, reason == null ? org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.CUSTOM : reason, init);
        }
        if (!NonMobImpl.supported(type)) {
            throw new UnsupportedOperationException("chunkwake: spawnEntity " + type);
        }
        Entity e = NonMobImpl.spawn(this, l, type);
        if (init != null) {
            init.accept(e);
        }
        return e;
    }

    public <T extends Entity> T spawn(Location l, Class<T> type) {
        return spawn(l, type, (java.util.function.Consumer<? super T>) null);
    }

    public <T extends Entity> T spawn(Location l, Class<T> type, org.bukkit.util.Consumer<? super T> init) {
        java.util.function.Consumer<? super T> c = init == null ? null : init::accept;
        return spawn(l, type, c);
    }

    public <T extends Entity> T spawn(Location l, Class<T> type,
            org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason reason) {
        return spawn(l, type, reason, null);
    }

    public <T extends Entity> T spawn(Location l, Class<T> type,
            java.util.function.Consumer<? super T> init,
            org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason reason) {
        return spawn(l, type, reason, init);
    }

    public <T extends Entity> T spawn(Location l, Class<T> type, boolean randomize,
            java.util.function.Consumer<? super T> init) {
        return spawn(l, type, init);
    }

    /** {@code CraftRegionAccessor.createEntity}: вид по умолчанию для общих классов. */
    private static Class<? extends Entity> concrete(Class<? extends Entity> type) {
        if (type == org.bukkit.entity.AbstractArrow.class || type == org.bukkit.entity.TippedArrow.class) return org.bukkit.entity.Arrow.class;
        if (type == org.bukkit.entity.AbstractHorse.class) return org.bukkit.entity.Horse.class;
        if (type == org.bukkit.entity.AbstractCow.class) return org.bukkit.entity.Cow.class;
        if (type == org.bukkit.entity.AbstractCubeMob.class) return org.bukkit.entity.Slime.class;
        if (type == org.bukkit.entity.Fireball.class || type == org.bukkit.entity.SizedFireball.class) return org.bukkit.entity.LargeFireball.class;
        if (type == org.bukkit.entity.ThrownPotion.class) return org.bukkit.entity.SplashPotion.class;
        return type;
    }

    public <T extends Entity> T spawn(Location l, Class<T> type, java.util.function.Consumer<? super T> init) {
        return spawn(l, type, org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.CUSTOM, init);
    }

    public <T extends Entity> T spawn(Location l, Class<T> type,
            org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason reason,
            java.util.function.Consumer<? super T> init) {
        java.util.function.Consumer<? super Entity> c = init == null ? null : e -> init.accept(type.cast(e));
        Class<? extends Entity> concrete = concrete(type);
        String s = MobImpl.species(concrete);
        if (s != null) {
            return type.cast(MobImpl.spawn(this, l, s, reason == null ? org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.CUSTOM : reason, c));
        }
        org.bukkit.entity.EntityType et = NonMobImpl.type(concrete);
        if (et == null) {
            throw new UnsupportedOperationException("chunkwake: spawn " + type.getSimpleName());
        }
        return type.cast(spawnEntity(l, et, reason, c));
    }

    /** Игроки этого мира, как {@code CraftWorld.getPlayers}. */
    public List<Player> getPlayers() {
        List<Player> out = new ArrayList<>();
        for (Player p : server.getOnlinePlayers()) {
            if (p.getWorld() == api) {
                out.add(p);
            }
        }
        return out;
    }

    public int getPlayerCount() { return getPlayers().size(); }

    // --- звуки мира: Bukkit/Paper World.playSound/stopSound ---

    /** Ванильный радиус позиционного звука: 16 блоков, при volume > 1 — 16*volume. */
    private static double soundRange(float volume) {
        return volume > 1.0F ? 16.0D * volume : 16.0D;
    }

    private void playWorldSound(Object sound, Object source, double x, double y, double z,
            float volume, float pitch) {
        if (sound == null || source == null) {
            return;
        }
        double range = soundRange(volume);
        double rangeSq = range * range;
        for (Player p : getPlayers()) {
            Location at = p.getLocation();
            double dx = at.getX() - x;
            double dy = at.getY() - y;
            double dz = at.getZ() - z;
            PlayerImpl impl = server.playerImpl(p);
            if (impl != null && dx * dx + dy * dy + dz * dz <= rangeSq) {
                impl.worldSound(sound, source, x, y, z, volume, pitch);
            }
        }
    }

    /**
     * Звук сущности: Paper шлёт его трекерам сущности; в Java-мосте трекеров нет,
     * поэтому берём 48 блоков (радиус большинства сущностей) либо больше при volume > 1.
     */
    private void playEntitySound(Entity entity, Object sound, Object source,
            float volume, float pitch, long seed) {
        if (entity == null || sound == null || source == null || entity.getWorld() != api) {
            return;
        }
        Location at = entity.getLocation();
        double range = soundRange(volume);
        double rangeSq = range * range;
        for (Player p : getPlayers()) {
            PlayerImpl impl = server.playerImpl(p);
            if (impl != null && p.getLocation().distanceSquared(at) <= rangeSq) {
                impl.entitySound(entity.getEntityId(), sound, source, volume, pitch, seed);
            }
        }
    }

    public void playSound(Location loc, org.bukkit.Sound sound, float volume, float pitch) {
        playSound(loc, sound, org.bukkit.SoundCategory.MASTER, volume, pitch);
    }

    public void playSound(Location loc, String sound, float volume, float pitch) {
        playSound(loc, sound, org.bukkit.SoundCategory.MASTER, volume, pitch);
    }

    public void playSound(Location loc, org.bukkit.Sound sound,
            org.bukkit.SoundCategory category, float volume, float pitch) {
        playSound(loc, sound, category, volume, pitch, 0L);
    }

    public void playSound(Location loc, String sound,
            org.bukkit.SoundCategory category, float volume, float pitch) {
        playSound(loc, sound, category, volume, pitch, 0L);
    }

    public void playSound(Location loc, org.bukkit.Sound sound,
            org.bukkit.SoundCategory category, float volume, float pitch, long seed) {
        if (loc != null) {
            playWorldSound(sound, category, loc.getX(), loc.getY(), loc.getZ(), volume, pitch);
        }
    }

    public void playSound(Location loc, String sound,
            org.bukkit.SoundCategory category, float volume, float pitch, long seed) {
        if (loc != null) {
            playWorldSound(sound, category, loc.getX(), loc.getY(), loc.getZ(), volume, pitch);
        }
    }

    public void playSound(Entity entity, org.bukkit.Sound sound, float volume, float pitch) {
        playSound(entity, sound, org.bukkit.SoundCategory.MASTER, volume, pitch);
    }

    public void playSound(Entity entity, String sound, float volume, float pitch) {
        playSound(entity, sound, org.bukkit.SoundCategory.MASTER, volume, pitch);
    }

    public void playSound(Entity entity, org.bukkit.Sound sound,
            org.bukkit.SoundCategory category, float volume, float pitch) {
        playSound(entity, sound, category, volume, pitch, 0L);
    }

    public void playSound(Entity entity, String sound,
            org.bukkit.SoundCategory category, float volume, float pitch) {
        playSound(entity, sound, category, volume, pitch, 0L);
    }

    public void playSound(Entity entity, org.bukkit.Sound sound,
            org.bukkit.SoundCategory category, float volume, float pitch, long seed) {
        playEntitySound(entity, sound, category, volume, pitch, seed);
    }

    public void playSound(Entity entity, String sound,
            org.bukkit.SoundCategory category, float volume, float pitch, long seed) {
        playEntitySound(entity, sound, category, volume, pitch, seed);
    }

    public void playSound(net.kyori.adventure.sound.Sound sound) {
        if (sound == null) {
            return;
        }
        for (Player p : getPlayers()) {
            PlayerImpl impl = server.playerImpl(p);
            if (impl != null) {
                Location at = p.getLocation();
                impl.worldSound(sound, sound.source(), at.getX(), at.getY(), at.getZ(),
                        sound.volume(), sound.pitch());
            }
        }
    }

    public void playSound(net.kyori.adventure.sound.Sound sound, double x, double y, double z) {
        if (sound == null) {
            return;
        }
        playWorldSound(sound, sound.source(), x, y, z, sound.volume(), sound.pitch());
    }

    public void playSound(net.kyori.adventure.sound.Sound sound,
            io.papermc.paper.math.Position position) {
        if (sound != null && position != null) {
            playSound(sound, position.x(), position.y(), position.z());
        }
    }

    public void playSound(net.kyori.adventure.sound.Sound sound,
            net.kyori.adventure.sound.Sound.Emitter emitter) {
        if (sound == null) {
            return;
        }
        if (emitter == net.kyori.adventure.sound.Sound.Emitter.self()) {
            playSound(sound);
            return;
        }
        if (emitter instanceof Entity entity) {
            playEntitySound(entity, sound, sound.source(), sound.volume(), sound.pitch(), 0L);
            return;
        }
        throw new IllegalArgumentException(
                "Sound emitter must be an Entity or self(), but was: " + emitter);
    }

    public void stopSound(net.kyori.adventure.sound.SoundStop stop) {
        if (stop == null) {
            return;
        }
        for (Player p : getPlayers()) {
            p.stopSound(stop);
        }
    }

    public void stopSound(net.kyori.adventure.sound.Sound sound) {
        if (sound == null) {
            return;
        }
        for (Player p : getPlayers()) {
            p.stopSound(sound);
        }
    }

    // --- частицы: World.spawnParticle ---

    /** Общий путь мировых частиц: Rust сам фильтрует зрителей по измерению и радиусу. */
    private void spawnParticleWorld(Particle particle, double x, double y, double z, int count,
            double offsetX, double offsetY, double offsetZ, double speed,
            Object data, boolean force) {
        spawnParticleWorld(particle, x, y, z, count, offsetX, offsetY, offsetZ,
                speed, speed, speed, Particle.RandomizationType.DEFAULT, data, force);
    }

    private void spawnParticleWorld(Particle particle, double x, double y, double z, int count,
            double offsetX, double offsetY, double offsetZ,
            double speedX, double speedY, double speedZ,
            Particle.RandomizationType randomization, Object data, boolean force) {
        String line = ParticleWire.command(particle, x, y, z, count,
                offsetX, offsetY, offsetZ, speedX, speedY, speedZ, randomization, data, force);
        if (line != null) {
            request("fx " + line);
        }
    }

    public void spawnParticle(Particle particle, Location location, int count) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        spawnParticleWorld(particle, location.getX(), location.getY(), location.getZ(),
                count, 0.0, 0.0, 0.0, 0.0, null, false);
    }

    public void spawnParticle(Particle particle, double x, double y, double z, int count) {
        spawnParticleWorld(particle, x, y, z, count, 0.0, 0.0, 0.0, 0.0, null, false);
    }

    public <T> void spawnParticle(Particle particle, Location location, int count, T data) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        spawnParticleWorld(particle, location.getX(), location.getY(), location.getZ(),
                count, 0.0, 0.0, 0.0, 0.0, data, false);
    }

    public <T> void spawnParticle(Particle particle, double x, double y, double z, int count,
            T data) {
        spawnParticleWorld(particle, x, y, z, count, 0.0, 0.0, 0.0, 0.0, data, false);
    }

    public void spawnParticle(Particle particle, Location location, int count,
            double offsetX, double offsetY, double offsetZ) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        spawnParticleWorld(particle, location.getX(), location.getY(), location.getZ(),
                count, offsetX, offsetY, offsetZ, 0.0, null, false);
    }

    public void spawnParticle(Particle particle, double x, double y, double z, int count,
            double offsetX, double offsetY, double offsetZ) {
        spawnParticleWorld(particle, x, y, z, count,
                offsetX, offsetY, offsetZ, 0.0, null, false);
    }

    public <T> void spawnParticle(Particle particle, Location location, int count,
            double offsetX, double offsetY, double offsetZ, T data) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        spawnParticleWorld(particle, location.getX(), location.getY(), location.getZ(),
                count, offsetX, offsetY, offsetZ, 0.0, data, false);
    }

    public <T> void spawnParticle(Particle particle, double x, double y, double z, int count,
            double offsetX, double offsetY, double offsetZ, T data) {
        spawnParticleWorld(particle, x, y, z, count,
                offsetX, offsetY, offsetZ, 0.0, data, false);
    }

    public void spawnParticle(Particle particle, Location location, int count,
            double offsetX, double offsetY, double offsetZ, double speed) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        spawnParticleWorld(particle, location.getX(), location.getY(), location.getZ(),
                count, offsetX, offsetY, offsetZ, speed, null, false);
    }

    public void spawnParticle(Particle particle, double x, double y, double z, int count,
            double offsetX, double offsetY, double offsetZ, double speed) {
        spawnParticleWorld(particle, x, y, z, count,
                offsetX, offsetY, offsetZ, speed, null, false);
    }

    public <T> void spawnParticle(Particle particle, Location location, int count,
            double offsetX, double offsetY, double offsetZ, double speed, T data) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        spawnParticleWorld(particle, location.getX(), location.getY(), location.getZ(),
                count, offsetX, offsetY, offsetZ, speed, data, false);
    }

    public <T> void spawnParticle(Particle particle, double x, double y, double z, int count,
            double offsetX, double offsetY, double offsetZ, double speed, T data) {
        spawnParticleWorld(particle, x, y, z, count,
                offsetX, offsetY, offsetZ, speed, data, false);
    }

    public <T> void spawnParticle(Particle particle, Location location, int count,
            double offsetX, double offsetY, double offsetZ, double speed, T data, boolean force) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        spawnParticleWorld(particle, location.getX(), location.getY(), location.getZ(),
                count, offsetX, offsetY, offsetZ, speed, data, force);
    }

    public <T> void spawnParticle(Particle particle, double x, double y, double z, int count,
            double offsetX, double offsetY, double offsetZ, double speed, T data, boolean force) {
        spawnParticleWorld(particle, x, y, z, count,
                offsetX, offsetY, offsetZ, speed, data, force);
    }

    /**
     * Ядро Paper с явным списком получателей. Список {@code null} — все игроки
     * мира; {@code source} в мосте не влияет на видимость (трекеров нет).
     * {@code randomizationType} пока не передаётся в пакет (Rust шлёт DEFAULT).
     */
    public <T> void spawnParticle(Particle particle, List<Player> receivers, Player source,
            double x, double y, double z, int count,
            double offsetX, double offsetY, double offsetZ,
            double speedX, double speedY, double speedZ,
            T data, boolean force, Particle.RandomizationType randomizationType) {
        String line = ParticleWire.command(particle, x, y, z, count,
                offsetX, offsetY, offsetZ, speedX, speedY, speedZ,
                randomizationType, data, force);
        if (line == null) {
            return;
        }
        List<Player> viewers = receivers != null ? receivers : getPlayers();
        for (Player viewer : viewers) {
            if (viewer == null) {
                continue;
            }
            PlayerImpl impl = server.playerImpl(viewer);
            if (impl != null) {
                impl.sendParticleCommand(line);
            }
        }
    }

    // --- мировые эффекты: молния, взрыв, стрелы ---

    public void playEffect(Location location, org.bukkit.Effect effect, int data) {
        playEffect(location, effect, data, 64);
    }

    public <T> void playEffect(Location location, org.bukkit.Effect effect, T data, int radius) {
        int value = data instanceof Number number ? number.intValue() : 0;
        playEffect(location, effect, value, radius);
    }

    public void playEffect(Location location, org.bukkit.Effect effect, int data, int radius) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        if (effect == null) {
            throw new IllegalArgumentException("Effect cannot be null");
        }
        if (location.getWorld() == null) {
            throw new IllegalArgumentException("World of Location cannot be null");
        }
        request("fx effect " + effect.getId() + " " + location.getX() + " "
                + location.getY() + " " + location.getZ() + " " + data + " " + radius);
    }

    public org.bukkit.entity.FallingBlock spawnFallingBlock(Location l, org.bukkit.block.data.BlockData data) {
        if (l == null || data == null) {
            throw new IllegalArgumentException(l == null ? "Location cannot be null" : "BlockData cannot be null");
        }
        String[] f = request("entity falling " + l.getX() + " " + l.getY() + " " + l.getZ() + " "
                + data.getAsString()).trim().split(" ");
        if (f.length < 2) {
            throw new IllegalStateException("chunkwake: spawnFallingBlock " + data.getAsString());
        }
        return (org.bukkit.entity.FallingBlock) NonMobImpl.wrap(this, Integer.parseInt(f[0]),
                "minecraft:falling_block", java.util.UUID.fromString(f[1]), org.bukkit.entity.EntityType.FALLING_BLOCK);
    }

    @SuppressWarnings("deprecation")
    public org.bukkit.entity.FallingBlock spawnFallingBlock(Location l, org.bukkit.Material material, byte data) {
        if (material == null || !material.isBlock()) {
            throw new IllegalArgumentException("Material must be a block");
        }
        return spawnFallingBlock(l, org.bukkit.Bukkit.getUnsafe().fromLegacy(material, data));
    }

    @SuppressWarnings("deprecation")
    public org.bukkit.entity.FallingBlock spawnFallingBlock(Location l, org.bukkit.material.MaterialData data) {
        if (data == null) {
            throw new IllegalArgumentException("MaterialData cannot be null");
        }
        return spawnFallingBlock(l, data.getItemType(), data.getData());
    }

    public org.bukkit.entity.LightningStrike strikeLightning(Location loc) {
        return strikeLightning0(loc, false);
    }

    public org.bukkit.entity.LightningStrike strikeLightningEffect(Location loc) {
        return strikeLightning0(loc, true);
    }

    private org.bukkit.entity.LightningStrike strikeLightning0(Location loc, boolean effect) {
        if (loc == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        LightningStrikeImpl bolt = new LightningStrikeImpl(this, loc, effect);
        var event = new org.bukkit.event.weather.LightningStrikeEvent(
                api, (org.bukkit.entity.LightningStrike) bolt.api,
                org.bukkit.event.weather.LightningStrikeEvent.Cause.CUSTOM);
        server.api.getPluginManager().callEvent(event);
        if (event.isCancelled()) {
            return (org.bukkit.entity.LightningStrike) bolt.api;
        }
        String reply = request("fx lightning " + loc.getX() + " " + loc.getY() + " " + loc.getZ()
                + " " + (effect ? 1 : 0)).trim();
        if (!reply.isEmpty()) {
            try {
                bolt.id = Integer.parseInt(reply);
            } catch (NumberFormatException ignored) {
                // id нужен только для getEntityId; сам эффект уже создан
            }
        }
        return (org.bukkit.entity.LightningStrike) bolt.api;
    }

    /** Общая точка входа {@code createExplosion}; при разрушении блоков — Bukkit-событие. */
    private boolean explode(Location loc, float power, boolean setFire, boolean breakBlocks,
            Entity source) {
        if (loc == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        if (loc.getWorld() == null) {
            throw new IllegalArgumentException("World of Location cannot be null");
        }
        if (!breakBlocks) {
            request("fx explosion " + loc.getX() + " " + loc.getY() + " " + loc.getZ()
                    + " " + power + " " + (setFire ? 1 : 0) + " 0");
            return true;
        }
        String raw = requestLarge("fx explosion-blocks " + loc.getX() + " " + loc.getY()
                + " " + loc.getZ() + " " + power).trim();
        List<Block> blocks = new ArrayList<>();
        if (!raw.isEmpty()) {
            for (String item : raw.split(";")) {
                String[] f = item.split(",");
                if (f.length != 3) {
                    continue;
                }
                try {
                    blocks.add(api.getBlockAt(Integer.parseInt(f[0]),
                            Integer.parseInt(f[1]), Integer.parseInt(f[2])));
                } catch (NumberFormatException ignored) {
                    // Битый ответ Rust — событие получит уже разобранные клетки.
                }
            }
        }
        float yield = 0.3f;
        if (source != null) {
            var event = new org.bukkit.event.entity.EntityExplodeEvent(
                    source, loc, blocks, yield, org.bukkit.ExplosionResult.DESTROY_WITH_DECAY);
            server.api.getPluginManager().callEvent(event);
            if (event.isCancelled()) {
                return false;
            }
            blocks = event.blockList();
            yield = event.getYield();
        } else {
            var event = new org.bukkit.event.block.BlockExplodeEvent(
                    loc.getBlock(), loc.getBlock().getState(), blocks, yield,
                    org.bukkit.ExplosionResult.DESTROY_WITH_DECAY);
            server.api.getPluginManager().callEvent(event);
            if (event.isCancelled()) {
                return false;
            }
            blocks = event.blockList();
            yield = event.getYield();
        }
        StringBuilder list = new StringBuilder();
        for (Block block : blocks) {
            if (list.length() > 0) {
                list.append(';');
            }
            list.append(block.getX()).append(',').append(block.getY())
                    .append(',').append(block.getZ());
        }
        request("fx explosion-with " + loc.getX() + " " + loc.getY() + " " + loc.getZ()
                + " " + power + " " + (setFire ? 1 : 0) + " " + yield + " " + list);
        return true;
    }

    public boolean createExplosion(Location loc, float power) {
        return explode(loc, power, false, true, null);
    }

    public boolean createExplosion(Location loc, float power, boolean setFire) {
        return explode(loc, power, setFire, true, null);
    }

    public boolean createExplosion(Location loc, float power, boolean setFire, boolean breakBlocks) {
        return explode(loc, power, setFire, breakBlocks, null);
    }

    public boolean createExplosion(double x, double y, double z, float power) {
        return explode(new Location(api, x, y, z), power, false, true, null);
    }

    public boolean createExplosion(double x, double y, double z, float power, boolean setFire) {
        return explode(new Location(api, x, y, z), power, setFire, true, null);
    }

    public boolean createExplosion(double x, double y, double z, float power, boolean setFire,
            boolean breakBlocks) {
        return explode(new Location(api, x, y, z), power, setFire, breakBlocks, null);
    }

    public boolean createExplosion(Entity source, Location loc, float power) {
        return explode(loc, power, false, true, source);
    }

    public boolean createExplosion(Entity source, Location loc, float power, boolean setFire) {
        return explode(loc, power, setFire, true, source);
    }

    public boolean createExplosion(Entity source, Location loc, float power, boolean setFire,
            boolean breakBlocks) {
        return explode(loc, power, setFire, breakBlocks, source);
    }

    public boolean createExplosion(Entity source, Location loc, float power, boolean setFire,
            boolean breakBlocks, boolean excludeSource) {
        return explode(loc, power, setFire, breakBlocks, source);
    }

    public boolean createExplosion(Entity source, double x, double y, double z, float power) {
        return explode(new Location(api, x, y, z), power, false, true, source);
    }

    public boolean createExplosion(Entity source, double x, double y, double z, float power,
            boolean setFire) {
        return explode(new Location(api, x, y, z), power, setFire, true, source);
    }

    public boolean createExplosion(Entity source, double x, double y, double z, float power,
            boolean setFire, boolean breakBlocks) {
        return explode(new Location(api, x, y, z), power, setFire, breakBlocks, source);
    }

    public boolean createExplosion(Entity source, double x, double y, double z, float power,
            boolean setFire, boolean breakBlocks, boolean excludeSource) {
        return explode(new Location(api, x, y, z), power, setFire, breakBlocks, source);
    }

    public boolean createExplosion(Entity source, float power) {
        return source != null && explode(source.getLocation(), power, false, true, source);
    }

    public boolean createExplosion(Entity source, float power, boolean setFire) {
        return source != null && explode(source.getLocation(), power, setFire, true, source);
    }

    public boolean createExplosion(Entity source, float power, boolean setFire, boolean breakBlocks) {
        return source != null && explode(source.getLocation(), power, setFire, breakBlocks, source);
    }

    public org.bukkit.entity.Arrow spawnArrow(Location loc, org.bukkit.util.Vector direction,
            float speed, float spread) {
        return spawnArrow(loc, direction, speed, spread, org.bukkit.entity.Arrow.class);
    }

    public <T extends org.bukkit.entity.AbstractArrow> T spawnArrow(Location loc,
            org.bukkit.util.Vector direction, float speed, float spread, Class<T> clazz) {
        return ArrowSpawn.spawn(this, loc, direction, speed, spread, clazz);
    }

    public List<Entity> getEntities() {
        List<Entity> out = new ArrayList<>(getPlayers());
        out.addAll(MobImpl.all(this));
        out.addAll(NonMobImpl.all(this));
        return out;
    }

    /** Сущности, стоящие в столбце {@code [minX, maxX) × [minZ, maxZ)}: отбирает ядро. */
    List<Entity> entitiesIn(double minX, double minZ, double maxX, double maxZ) {
        List<Entity> out = new ArrayList<>();
        for (Player p : getPlayers()) {
            Location at = p.getLocation();
            if (at.getX() >= minX && at.getX() < maxX && at.getZ() >= minZ && at.getZ() < maxZ) {
                out.add(p);
            }
        }
        String area = " " + minX + " " + minZ + " " + maxX + " " + maxZ;
        out.addAll(MobImpl.all(this, area));
        out.addAll(NonMobImpl.all(this, area));
        return out;
    }

    public List<LivingEntity> getLivingEntities() {
        List<LivingEntity> out = new ArrayList<>(getPlayers());
        out.addAll(MobImpl.all(this));
        return out;
    }

    // ----- рейды

    public List<org.bukkit.Raid> getRaids() { return RaidImpl.all(this); }
    public boolean hasRaids() { return dim.equals(OVERWORLD); }

    public org.bukkit.Raid getRaid(int id) {
        return getRaids().stream().filter(r -> r.getId() == id).findFirst().orElse(null);
    }

    /** {@code Raids#getNearbyRaid}: ближайший активный в радиусе. */
    public org.bukkit.Raid locateNearestRaid(Location at, int radius) {
        org.bukkit.Raid best = null;
        double near = (double) radius * radius;
        for (var raid : getRaids()) {
            double d = raid.getLocation().distanceSquared(at);
            if (d < near) {
                best = raid;
                near = d;
            }
        }
        return best;
    }

    // ----- чанки и появление мобов

    /** Чанк сгенерирован: загружен или уже лежит на диске. */
    public boolean isChunkGenerated(int x, int z) {
        return isChunkLoaded(x, z) || "1".equals(request("wq generated " + x + " " + z).trim());
    }

    public Collection<Player> getPlayersSeeingChunk(int x, int z) {
        return getPlayers().stream().filter(p -> {
            Location l = p.getLocation();
            int far = p.getViewDistance() + 1;
            return Math.abs((l.getBlockX() >> 4) - x) <= far && Math.abs((l.getBlockZ() >> 4) - z) <= far;
        }).toList();
    }

    public Collection<Player> getPlayersSeeingChunk(org.bukkit.Chunk chunk) {
        return getPlayersSeeingChunk(chunk.getX(), chunk.getZ());
    }

    public boolean getAllowMonsters() {
        return Boolean.TRUE.equals(getGameRuleValue(org.bukkit.GameRules.SPAWN_MONSTERS))
                && getDifficulty() != org.bukkit.Difficulty.PEACEFUL && "1".equals(request("wq monsters").trim());
    }

    public boolean getAllowAnimals() { return "1".equals(request("wq animals").trim()); }
    public boolean canGenerateStructures() { return server.getGenerateStructures(); }

    /** Лимиты категорий: свои мира, затем {@code bukkit.yml}. */
    public int getSpawnLimit(org.bukkit.entity.SpawnCategory category) {
        return SpawnRules.limit(getKey().toString(), category);
    }
    public long getTicksPerSpawns(org.bukkit.entity.SpawnCategory category) {
        return SpawnRules.period(getKey().toString(), category);
    }
    public void setSpawnLimit(org.bukkit.entity.SpawnCategory category, int limit) {
        SpawnRules.set(getKey().toString(), category, "limit", limit);
    }
    public void setTicksPerSpawns(org.bukkit.entity.SpawnCategory category, int ticks) {
        SpawnRules.set(getKey().toString(), category, "period", ticks);
    }

    // ----- урон пустоты (`WorldInfo`, ванильные значения)


    @SafeVarargs
    public final Collection<Entity> getEntitiesByClass(Class<? extends Entity>... types) {
        return getEntitiesByClasses(types);
    }

    public <T extends Entity> Collection<T> getEntitiesByClass(Class<T> type) {
        List<T> out = new ArrayList<>();
        for (Entity e : onlyPlayers(type) ? getPlayers() : getEntities()) {
            if (type.isInstance(e)) {
                out.add(type.cast(e));
            }
        }
        return out;
    }

    public Collection<Entity> getNearbyEntities(Location l, double x, double y, double z) {
        return getNearbyEntities(new org.bukkit.util.BoundingBox(l.getX() - x, l.getY() - y, l.getZ() - z,
                l.getX() + x, l.getY() + y, l.getZ() + z), null);
    }

    public Collection<Entity> getNearbyEntities(Location l, double x, double y, double z,
            java.util.function.Predicate<? super Entity> filter) {
        return getNearbyEntities(new org.bukkit.util.BoundingBox(l.getX() - x, l.getY() - y, l.getZ() - z,
                l.getX() + x, l.getY() + y, l.getZ() + z), filter);
    }

    /** Как в ваниле: сущность входит, если её прямоугольник пересекает ящик. */
    public Collection<Entity> getNearbyEntities(org.bukkit.util.BoundingBox box,
            java.util.function.Predicate<? super Entity> filter) {
        List<Entity> out = playersIn(box);
        String area = EntityBoxes.area(box);
        out.addAll(MobImpl.all(this, area));
        out.addAll(NonMobImpl.all(this, area));
        if (filter != null) {
            out.removeIf(e -> !filter.test(e));
        }
        return out;
    }

    private List<Entity> playersIn(org.bukkit.util.BoundingBox box) {
        List<Entity> out = new ArrayList<>();
        for (Player p : getPlayers()) {
            if (p.getBoundingBox().overlaps(box)) {
                out.add(p);
            }
        }
        return out;
    }

    /** Поиск игроков рядом ({@code getNearbyPlayers}) не перебирает остальных сущностей. */
    public <T extends Entity> Collection<T> getNearbyEntitiesByType(Class<? extends T> type, Location l,
            double x, double y, double z, java.util.function.Predicate<? super T> filter) {
        var box = new org.bukkit.util.BoundingBox(l.getX() - x, l.getY() - y, l.getZ() - z,
                l.getX() + x, l.getY() + y, l.getZ() + z);
        Class<?> want = type == null ? Entity.class : type;
        List<T> out = new ArrayList<>();
        for (Entity e : onlyPlayers(want) ? playersIn(box) : getNearbyEntities(box, null)) {
            if (want.isInstance(e)) {
                @SuppressWarnings("unchecked")
                T near = (T) e;
                if (filter == null || filter.test(near)) {
                    out.add(near);
                }
            }
        }
        return out;
    }

    private static boolean onlyPlayers(Class<?> type) {
        return Player.class.isAssignableFrom(type);
    }

    // --- Лучи ---

    private Location at(io.papermc.paper.math.Position p) {
        if (p instanceof Location l) {
            return l;
        }
        return new Location(api, p.x(), p.y(), p.z());
    }

    public org.bukkit.util.RayTraceResult rayTraceBlocks(io.papermc.paper.math.Position start,
            org.bukkit.util.Vector direction, double max, org.bukkit.FluidCollisionMode fluid,
            boolean ignorePassable, java.util.function.Predicate<? super org.bukkit.block.Block> canCollide) {
        return RayTracing.blocks(api, at(start), direction, max, fluid, ignorePassable, canCollide);
    }

    public org.bukkit.util.RayTraceResult rayTraceEntities(io.papermc.paper.math.Position start,
            org.bukkit.util.Vector direction, double max, double raySize,
            java.util.function.Predicate<? super Entity> filter) {
        return RayTracing.entities(api, at(start), direction, max, raySize, filter);
    }

    public org.bukkit.util.RayTraceResult rayTrace(io.papermc.paper.math.Position start,
            org.bukkit.util.Vector direction, double max, org.bukkit.FluidCollisionMode fluid,
            boolean ignorePassable, double raySize, java.util.function.Predicate<? super Entity> entities,
            java.util.function.Predicate<? super org.bukkit.block.Block> blocks) {
        return RayTracing.both(api, at(start), direction, max, fluid, ignorePassable, raySize, entities, blocks);
    }

    public boolean lineOfSightExists(Location from, Location to) {
        return RayTracing.clearPath(from, to);
    }

    /** Коллизии блоков и лодок с шалкерами (`CollisionGetter.noCollision`). */
    public boolean hasCollisionsIn(org.bukkit.util.BoundingBox box) {
        // Заборы выше клетки: захватываем и слой под ящиком.
        for (int x = (int) Math.floor(box.getMinX()); x <= (int) Math.floor(box.getMaxX()); x++) {
            for (int y = (int) Math.floor(box.getMinY()) - 1; y <= (int) Math.floor(box.getMaxY()); y++) {
                for (int z = (int) Math.floor(box.getMinZ()); z <= (int) Math.floor(box.getMaxZ()); z++) {
                    for (var shape : getBlockAt(x, y, z).getCollisionShape().getBoundingBoxes()) {
                        if (shape.shift(x, y, z).overlaps(box)) {
                            return true;
                        }
                    }
                }
            }
        }
        return !getNearbyEntities(box, e -> e instanceof org.bukkit.entity.Boat
                || e instanceof org.bukkit.entity.Shulker).isEmpty();
    }

    // --- Блоки и биомы по координатам (`RegionAccessor`) ---

    public org.bukkit.block.data.BlockData getBlockData(int x, int y, int z) {
        return getBlockAt(x, y, z).getBlockData();
    }

    public void setBlockData(int x, int y, int z, org.bukkit.block.data.BlockData data) {
        getBlockAt(x, y, z).setBlockData(data);
    }

    public org.bukkit.block.BlockState getBlockState(int x, int y, int z) {
        return getBlockAt(x, y, z).getState();
    }

    public org.bukkit.block.Biome getBiome(int x, int y, int z) {
        return getBlockAt(x, y, z).getBiome();
    }

    public org.bukkit.block.Biome getComputedBiome(int x, int y, int z) {
        return getBiome(x, y, z);
    }

    public void setBiome(int x, int y, int z, org.bukkit.block.Biome biome) {
        if (biome == null) {
            throw new IllegalArgumentException("biome cannot be null");
        }
        request("blk setbiome " + x + " " + y + " " + z + " " + biome.getKey());
    }

    @Deprecated
    public void setBiome(int x, int z, org.bukkit.block.Biome biome) {
        for (int y = getMinHeight(); y < getMaxHeight(); y += 4) {
            setBiome(x, y, z, biome);
        }
    }

    public double getTemperature(int x, int y, int z) {
        return getBlockAt(x, y, z).getTemperature();
    }

    public double getHumidity(int x, int y, int z) {
        return getBlockAt(x, y, z).getHumidity();
    }

    public int getHighestBlockYAt(int x, int z, org.bukkit.HeightMap type) {
        String y = request("wq top " + x + " " + z + " " + type.name()).trim();
        return y.isEmpty() ? getMinHeight() - 1 : Integer.parseInt(y);
    }

    public int getHighestBlockYAt(int x, int z) {
        return getHighestBlockYAt(x, z, org.bukkit.HeightMap.MOTION_BLOCKING);
    }

    public int getHighestBlockYAt(Location l) {
        return getHighestBlockYAt(l.getBlockX(), l.getBlockZ());
    }

    public int getHighestBlockYAt(Location l, org.bukkit.HeightMap type) {
        return getHighestBlockYAt(l.getBlockX(), l.getBlockZ(), type);
    }

    public io.papermc.paper.world.MoonPhase getMoonPhase() {
        return io.papermc.paper.world.MoonPhase.getPhase(getFullTime() / 24_000L);
    }

    public boolean isFixedTime() { return getEnvironment() != World.Environment.NORMAL; }

    // --- Погода ---

    /** дождь, гроза, ясно, тики дождя, тики грозы. */
    private long[] weather() {
        String[] f = request("wq weather").split(" ");
        long[] out = new long[5];
        for (int i = 0; i < f.length && i < 5; i++) {
            out[i] = f[i].isEmpty() ? 0 : Long.parseLong(f[i]);
        }
        return out;
    }

    private void weather(long[] w) {
        request("wq setweather " + w[0] + " " + w[1] + " " + w[2] + " " + w[3] + " " + w[4]);
    }

    public boolean hasStorm() { return weather()[0] != 0; }
    public boolean isThundering() { return weather()[1] != 0; }
    public int getClearWeatherDuration() { return (int) weather()[2]; }
    public int getWeatherDuration() { return (int) weather()[3]; }
    public int getThunderDuration() { return (int) weather()[4]; }

    /** Как `CraftWorld.setStorm`: флаг и сброс таймеров дождя и ясной погоды. */
    public void setStorm(boolean storm) {
        long[] w = weather();
        w[0] = storm ? 1 : 0;
        w[2] = 0;
        w[3] = 0;
        weather(w);
    }

    public void setThundering(boolean thundering) {
        long[] w = weather();
        w[1] = thundering ? 1 : 0;
        w[2] = 0;
        w[4] = 0;
        weather(w);
    }

    public void setClearWeatherDuration(int ticks) {
        long[] w = weather();
        w[2] = ticks;
        weather(w);
    }

    public void setWeatherDuration(int ticks) {
        long[] w = weather();
        w[3] = ticks;
        weather(w);
    }

    public void setThunderDuration(int ticks) {
        long[] w = weather();
        w[4] = ticks;
        weather(w);
    }

    // --- Поиск (`/locate`) ---

    private Location locate(String kind, String key, Location origin) {
        String[] f = request("wq " + kind + " " + key + " " + origin.getBlockX() + " " + origin.getBlockY()
                + " " + origin.getBlockZ()).split(" ");
        return f.length == 3
                ? new Location(api, Integer.parseInt(f[0]), Integer.parseInt(f[1]), Integer.parseInt(f[2]))
                : null;
    }

    private static boolean inRadius(Location a, Location b, double blocks) {
        return Math.abs(a.getX() - b.getX()) <= blocks && Math.abs(a.getZ() - b.getZ()) <= blocks;
    }

    public org.bukkit.util.BiomeSearchResult locateNearestBiome(Location origin, int radius,
            int horizontalInterval, int verticalInterval, org.bukkit.block.Biome... biomes) {
        Location best = null;
        org.bukkit.block.Biome found = null;
        for (org.bukkit.block.Biome biome : biomes) {
            Location at = locate("biome", biome.getKey().toString(), origin);
            if (at != null && inRadius(at, origin, radius)
                    && (best == null || at.distanceSquared(origin) < best.distanceSquared(origin))) {
                best = at;
                found = biome;
            }
        }
        if (best == null) {
            return null;
        }
        Location location = best;
        org.bukkit.block.Biome biome = found;
        return Stub.of(org.bukkit.util.BiomeSearchResult.class, new Object() {
            public org.bukkit.block.Biome getBiome() { return biome; }
            public Location getLocation() { return location.clone(); }
        });
    }

    /** {@code radius} — в чанках, как у ванильного поиска структур. */
    public org.bukkit.util.StructureSearchResult locateNearestStructure(Location origin,
            org.bukkit.generator.structure.Structure structure, int radius, boolean findUnexplored) {
        Location at = locate("structure", structure.getKey().toString(), origin);
        if (at == null || !inRadius(at, origin, radius * 16.0)) {
            return null;
        }
        return Stub.of(org.bukkit.util.StructureSearchResult.class, new Object() {
            public org.bukkit.generator.structure.Structure getStructure() { return structure; }
            public Location getLocation() { return at.clone(); }
        });
    }

    // --- Чанки ---

    public org.bukkit.Chunk getChunkAt(org.bukkit.block.Block block) {
        return getChunkAt(block.getX() >> 4, block.getZ() >> 4);
    }

    public org.bukkit.Chunk getChunkAt(int x, int z, boolean generate) {
        return generate ? getChunkAt(x, z) : ChunkImpl.api(this, x, z);
    }

    public boolean isChunkLoaded(org.bukkit.Chunk chunk) { return isChunkLoaded(chunk.getX(), chunk.getZ()); }
    public boolean isChunkInUse(int x, int z) { return isChunkLoaded(x, z); }
    public void loadChunk(org.bukkit.Chunk chunk) { getChunkAt(chunk.getX(), chunk.getZ()); }
    public boolean unloadChunkRequest(int x, int z) { return unloadChunk(x, z); }

    public boolean loadChunk(int x, int z, boolean generate) {
        return "1".equals(request("loadchunk " + x + " " + z + (generate ? " 1" : " 0")).trim());
    }

    public void getChunkAtAsync(int x, int z, boolean generate, boolean urgent,
            java.util.function.Consumer<? super org.bukkit.Chunk> consumer) {
        loadAsync(x, z, generate, urgent, consumer);
    }

    public void getChunksAtAsync(int minX, int minZ, int maxX, int maxZ, boolean urgent, Runnable done) {
        int count = Math.max(maxX - minX + 1, 0) * Math.max(maxZ - minZ + 1, 0);
        if (count == 0) {
            done.run();
            return;
        }
        var left = new java.util.concurrent.atomic.AtomicInteger(count);
        for (int x = minX; x <= maxX; x++) {
            for (int z = minZ; z <= maxZ; z++) {
                loadAsync(x, z, true, urgent, chunk -> {
                    if (left.decrementAndGet() == 0) {
                        done.run();
                    }
                });
            }
        }
    }

    /** Счётчики зовут каждый тик (замеры плагинов): считает ядро, без обёрток и чтения чанков. */
    private int count(String what) { return Integer.parseInt(request("wq count " + what).trim()); }

    public int getChunkCount() { return count("chunks"); }
    public int getEntityCount() { return getPlayers().size() + count("entities"); }
    public int getTileEntityCount() { return count("tiles"); }

    public Collection<org.bukkit.Chunk> getIntersectingChunks(org.bukkit.util.BoundingBox box) {
        List<org.bukkit.Chunk> out = new ArrayList<>();
        for (int x = (int) Math.floor(box.getMinX()) >> 4; x <= (int) Math.floor(box.getMaxX()) >> 4; x++) {
            for (int z = (int) Math.floor(box.getMinZ()) >> 4; z <= (int) Math.floor(box.getMaxZ()) >> 4; z++) {
                out.add(ChunkImpl.api(this, x, z));
            }
        }
        return out;
    }

    public boolean isChunkForceLoaded(int x, int z) { return ChunkImpl.api(this, x, z).isForceLoaded(); }

    public void setChunkForceLoaded(int x, int z, boolean forced) {
        ChunkImpl.api(this, x, z).setForceLoaded(forced);
    }

    public Collection<org.bukkit.Chunk> getForceLoadedChunks() {
        List<org.bukkit.Chunk> out = new ArrayList<>();
        for (String line : request("wq forced").split("\n")) {
            String[] f = line.split(" ");
            if (f.length == 2) {
                var chunk = ChunkImpl.api(this, Integer.parseInt(f[0]), Integer.parseInt(f[1]));
                if (chunk.isForceLoaded()) {
                    out.add(chunk);
                }
            }
        }
        return out;
    }

    public boolean addPluginChunkTicket(int x, int z, org.bukkit.plugin.Plugin plugin) {
        return ChunkImpl.api(this, x, z).addPluginChunkTicket(plugin);
    }

    public boolean removePluginChunkTicket(int x, int z, org.bukkit.plugin.Plugin plugin) {
        return ChunkImpl.api(this, x, z).removePluginChunkTicket(plugin);
    }

    public Collection<org.bukkit.plugin.Plugin> getPluginChunkTickets(int x, int z) {
        return ChunkImpl.api(this, x, z).getPluginChunkTickets();
    }

    public void removePluginChunkTickets(org.bukkit.plugin.Plugin plugin) {
        for (var entry : getPluginChunkTickets().entrySet()) {
            if (entry.getKey() == plugin) {
                for (org.bukkit.Chunk chunk : entry.getValue()) {
                    chunk.removePluginChunkTicket(plugin);
                }
            }
        }
    }

    public java.util.Map<org.bukkit.plugin.Plugin, Collection<org.bukkit.Chunk>> getPluginChunkTickets() {
        java.util.Map<org.bukkit.plugin.Plugin, Collection<org.bukkit.Chunk>> out = new java.util.HashMap<>();
        ChunkImpl.forTickets(this, (chunk, plugins) -> {
            for (var plugin : plugins) {
                out.computeIfAbsent(plugin, k -> new ArrayList<>()).add(chunk);
            }
        });
        return out;
    }

    // --- Прочее ---

    /** Свои обзор и симуляция мира; -1 — из настроек сервера. */
    private volatile int ownView = -1;
    private volatile int ownSend = -1;
    private volatile int ownSimulation = -1;

    private static int distance(int value, String what) {
        if (value < 2 || value > 32) {
            throw new IllegalArgumentException(what + " " + value + " is out of range of [2, 32]");
        }
        return value;
    }

    /** Мир хранит дальности в ядре; игроки со своей дальностью её и сохраняют. */
    private void applyDistances() {
        int view = ownView > 0 && ownSend > 0 ? Math.min(ownView, ownSend) : Math.max(ownView, ownSend);
        request("wq distance " + Math.max(0, view) + " " + Math.max(0, ownSimulation));
        for (Player p : getPlayers()) {
            if (p.getViewDistance() == getViewDistance()) {
                Bridge.playerControl(p.getUniqueId(), "viewdistance");
            }
        }
    }

    public int getViewDistance() { return ownView > 0 ? ownView : server.getViewDistance(); }
    public void setViewDistance(int distance) {
        ownView = distance(distance, "View distance");
        applyDistances();
    }
    public int getSendViewDistance() { return ownSend > 0 ? ownSend : getViewDistance(); }
    public void setSendViewDistance(int distance) {
        ownSend = distance == -1 ? -1 : distance(distance, "Send view distance");
        applyDistances();
    }
    public int getSimulationDistance() {
        return ownSimulation > 0 ? ownSimulation : server.getSimulationDistance();
    }
    public void setSimulationDistance(int distance) {
        ownSimulation = distance(distance, "Simulation distance");
        applyDistances();
    }
    public boolean isHardcore() { return server.isHardcore(); }

    public boolean createExplosion(Location l, float power, boolean setFire, boolean breakBlocks,
            Entity source) {
        return explode(l, power, setFire, breakBlocks, source);
    }

    public boolean createExplosion(double x, double y, double z, float power, boolean setFire,
            boolean breakBlocks, Entity source) {
        return explode(new Location(api, x, y, z), power, setFire, breakBlocks, source);
    }

    public void sendPluginMessage(org.bukkit.plugin.Plugin source, String channel, byte[] message) {
        for (var player : getPlayers()) {
            player.sendPluginMessage(source, channel, message);
        }
    }

    public java.util.Set<String> getListeningPluginChannels() {
        java.util.Set<String> out = new java.util.HashSet<>();
        for (var player : getPlayers()) {
            out.addAll(player.getListeningPluginChannels());
        }
        return out;
    }

    /** Предмет на земле без разброса. */
    public org.bukkit.entity.Item dropItem(Location l, org.bukkit.inventory.ItemStack s) {
        return drop(l, s, false);
    }

    public org.bukkit.entity.Item dropItem(Location l, org.bukkit.inventory.ItemStack s,
            java.util.function.Consumer<? super org.bukkit.entity.Item> init) {
        org.bukkit.entity.Item item = drop(l, s, false);
        if (init != null) {
            init.accept(item);
        }
        return item;
    }

    public org.bukkit.entity.Item dropItemNaturally(Location l, org.bukkit.inventory.ItemStack s,
            java.util.function.Consumer<? super org.bukkit.entity.Item> init) {
        org.bukkit.entity.Item item = drop(l, s, true);
        if (init != null) {
            init.accept(item);
        }
        return item;
    }

    /** Предмет с разбросом, как из сломанного блока. */
    public org.bukkit.entity.Item dropItemNaturally(Location l, org.bukkit.inventory.ItemStack s) {
        return drop(l, s, true);
    }

    private org.bukkit.entity.Item drop(Location l, org.bukkit.inventory.ItemStack s, boolean natural) {
        String line = StackImpl.line(s);
        if (line == null) {
            throw new IllegalArgumentException("Cannot drop air");
        }
        String reply = request("dropitem " + l.getX() + " " + l.getY() + " " + l.getZ() + " " + (natural ? 1 : 0)
                + " " + line).trim();
        int space = reply.indexOf(' ');
        if (space < 0) {
            throw new IllegalStateException("chunkwake: dropItem failed: " + s);
        }
        return (org.bukkit.entity.Item) NonMobImpl.item(this, Integer.parseInt(reply.substring(0, space)));
    }

    @Override
    public String toString() {
        return "CraftWorld{name=" + getName() + "}";
    }
}
