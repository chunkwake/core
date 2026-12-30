package dev.chunkwake.bridge;

import java.lang.reflect.Method;
import java.util.Base64;
import java.util.Random;
import java.util.concurrent.ConcurrentHashMap;
import org.bukkit.World;
import org.bukkit.block.Biome;
import org.bukkit.generator.BiomeProvider;
import org.bukkit.generator.ChunkGenerator;
import org.bukkit.generator.WorldInfo;

/**
 * Java-{@link ChunkGenerator} динамических миров: Rust при генерации чанка
 * синхронно зовёт {@link #generate(String)} у себя в потоке генерации.
 * Ответ — Base64 от {@code [флаги][состояния u16 BE][биомы u16 BE]}, где
 * флаг 1 — есть биомы (по 64 клетки 4×4×4 на секцию 16³).
 */
final class ChunkGeneratorHost {
    private ChunkGeneratorHost() {
    }

    private static final ConcurrentHashMap<String, Entry> ENTRIES = new ConcurrentHashMap<>();

    /** Биты флагов ответа генератора (младший бит занят признаком биомов). */
    static final int FLAG_DECORATIONS = 1 << 1;
    static final int FLAG_MOBS = 1 << 2;
    static final int FLAG_STRUCTURES = 1 << 3;

    private record Flags(boolean decorations, boolean mobs, boolean structures) {
        int bits() {
            return (decorations ? FLAG_DECORATIONS : 0)
                    | (mobs ? FLAG_MOBS : 0)
                    | (structures ? FLAG_STRUCTURES : 0);
        }

        String text() {
            return (decorations ? "1" : "0") + (mobs ? "1" : "0")
                    + (structures ? "1" : "0");
        }
    }

    private static final Flags NO_FLAGS = new Flags(false, false, false);

    /** Сколько чанков базового рельефа/популяторов держим в JVM-кэше мира. */
    private static final int MAX_CACHED_CHUNKS = 256;

    private static long chunkKey(int cx, int cz) {
        return ((long) cx << 32) ^ (cz & 0xffffffffL);
    }

    private static final class CachedChunk {
        final ChunkDataImpl data;
        boolean populated;
        java.util.List<PopulatorRegion.Spawn> spawns = java.util.List.of();
        long used;

        CachedChunk(ChunkDataImpl data) {
            this.data = data;
        }
    }

    private static final class Entry {
        final ChunkGenerator generator;
        final World world;
        final BiomeProvider creatorProvider;
        volatile BiomeProvider provider;
        volatile boolean providerResolved;
        volatile Boolean legacy;
        volatile java.util.List<org.bukkit.generator.BlockPopulator> populators;
        /**
         * Флаги {@code shouldGenerateDecorations/Mobs/Structures}: один ответ
         * на чанк, как в Paper (иначе повторный запрос к плагину зависел бы
         * от порядка вызовов Rust и мог измениться между соседними чанками).
         */
        private final ConcurrentHashMap<Long, Flags> flagCache = new ConcurrentHashMap<>();
        /**
         * Базовые столбцы и следы популяторов для буфера 16 (3×3 чанка).
         * Популятор чанка пишет в соседей, поэтому столбцы живут между
         * запросами Rust — как ProtoChunk-область в Paper.
         */
        private final java.util.HashMap<Long, CachedChunk> chunkCache =
                new java.util.HashMap<>();
        private long cacheClock;
        final Object generationLock = new Object();

        Entry(ChunkGenerator generator, World world, BiomeProvider creatorProvider) {
            this.generator = generator;
            this.world = world;
            this.creatorProvider = creatorProvider;
        }

        Flags flags(int cx, int cz) {
            long key = chunkKey(cx, cz);
            Flags cached = flagCache.get(key);
            if (cached != null) {
                return cached;
            }
            Flags computed = computeFlags(cx, cz);
            if (flagCache.size() >= 16384) {
                flagCache.clear();
            }
            Flags old = flagCache.putIfAbsent(key, computed);
            return old == null ? computed : old;
        }

        private Flags computeFlags(int cx, int cz) {
            if (!generator.isParallelCapable()) {
                synchronized (generator) {
                    return callFlags(cx, cz);
                }
            }
            return callFlags(cx, cz);
        }

        private Flags callFlags(int cx, int cz) {
            try {
                WorldInfo info = world;
                long seed = world.getSeed();
                Random decorations = new Random(
                        mthSeed(cx, "should-decoration".hashCode(), cz) ^ seed);
                boolean dec = generator.shouldGenerateDecorations(info, decorations, cx, cz);
                Random mobs = new Random(
                        mthSeed(cx, "should-mobs".hashCode(), cz) ^ seed);
                boolean mob = generator.shouldGenerateMobs(info, mobs, cx, cz);
                Random structures = new Random(
                        mthSeed(cx, "should-structures".hashCode(), cz) ^ seed);
                boolean str = generator.shouldGenerateStructures(info, structures, cx, cz);
                return new Flags(dec, mob, str);
            } catch (Throwable t) {
                Bridge.log(1, "ChunkGenerator " + generator.getClass().getName()
                        + " (" + cx + ", " + cz + "): shouldGenerate*: " + t);
                return NO_FLAGS;
            }
        }

        /** {@code Mth.getSeed} из ванили — тот же сид, что Paper даёт флагам. */
        private static long mthSeed(int x, int y, int z) {
            long l = (long) (x * 3129871) ^ (long) z * 116129781L ^ (long) y;
            l = l * l * 42317861L + l * 11L;
            return l >> 16;
        }

        java.util.List<org.bukkit.generator.BlockPopulator> populators() {
            java.util.List<org.bukkit.generator.BlockPopulator> list = populators;
            if (list == null) {
                synchronized (this) {
                    list = populators;
                    if (list == null) {
                        try {
                            java.util.List<org.bukkit.generator.BlockPopulator> raw =
                                    generator.getDefaultPopulators(world);
                            list = raw == null ? java.util.List.of()
                                    : raw.stream().filter(java.util.Objects::nonNull).toList();
                        } catch (Throwable t) {
                            Bridge.log(1, "ChunkGenerator " + generator.getClass().getName()
                                    + ": getDefaultPopulators: " + t);
                            list = java.util.List.of();
                        }
                        populators = list;
                    }
                }
            }
            return list;
        }

        BiomeProvider provider() {
            if (!providerResolved) {
                synchronized (this) {
                    if (!providerResolved) {
                        try {
                            provider = creatorProvider != null
                                    ? creatorProvider
                                    : generator.getDefaultBiomeProvider(world);
                        } catch (Throwable t) {
                            Bridge.log(1, "ChunkGenerator " + generator.getClass().getName()
                                    + ": getDefaultBiomeProvider: " + t);
                            provider = null;
                        }
                        providerResolved = true;
                    }
                }
            }
            return provider;
        }

        boolean legacyOverrides() {
            Boolean value = legacy;
            if (value == null) {
                try {
                    Method method = generator.getClass().getMethod("generateChunkData",
                            World.class, Random.class, int.class, int.class,
                            ChunkGenerator.BiomeGrid.class);
                    value = method.getDeclaringClass() != ChunkGenerator.class;
                } catch (Throwable t) {
                    value = false;
                }
                legacy = value;
            }
            return value;
        }
    }

    /** Зарегистрировать генератор для мира и включить его в Rust. */
    static void register(String key, ChunkGenerator generator, World world,
            BiomeProvider creatorProvider) {
        ENTRIES.put(key, new Entry(generator, world, creatorProvider));
        Bridge.world("generator " + key + " 1");
    }

    static ChunkGenerator generator(String key) {
        Entry e = ENTRIES.get(key);
        return e == null ? null : e.generator;
    }

    static BiomeProvider biomes(String key) {
        Entry e = ENTRIES.get(key);
        return e == null ? null : e.provider();
    }

    static java.util.List<org.bukkit.generator.BlockPopulator> populators(String key) {
        Entry e = ENTRIES.get(key);
        return e == null ? new java.util.ArrayList<>() : e.populators();
    }

    static void unregister(String key) {
        if (key != null) {
            ENTRIES.remove(key);
            Bridge.world("generator " + key + " 0");
        }
    }

    static ChunkDataImpl createChunkData(World world) {
        return new ChunkDataImpl(world);
    }

    /** Сгенерировать чанк для Rust-запроса {@code <ключ> <cx> <cz>}. */
    static String generate(String arg) {
        String[] parts = arg.trim().split(" ");
        if (parts.length >= 4 && "flags".equals(parts[0])) {
            // `<flags> <ключ> <cx> <cz>`: только флаги shouldGenerate*, без
            // генерации чанка (нужны структурам/украшениям соседей).
            Entry entry = ENTRIES.get(parts[1]);
            if (entry == null) {
                return "";
            }
            try {
                int cx = Integer.parseInt(parts[2]);
                int cz = Integer.parseInt(parts[3]);
                return entry.flags(cx, cz).text();
            } catch (NumberFormatException e) {
                return "";
            }
        }
        if (parts.length < 3) {
            return "";
        }
        Entry entry = ENTRIES.get(parts[0]);
        if (entry == null) {
            return "";
        }
        int cx;
        int cz;
        try {
            cx = Integer.parseInt(parts[1]);
            cz = Integer.parseInt(parts[2]);
        } catch (NumberFormatException e) {
            return "";
        }
        try {
            synchronized (entry.generationLock) {
                if (!entry.generator.isParallelCapable()) {
                    synchronized (entry.generator) {
                        return generateChunk(entry, cx, cz);
                    }
                }
                return generateChunk(entry, cx, cz);
            }
        } catch (Throwable t) {
            Bridge.log(1, "ChunkGenerator " + entry.generator.getClass().getName()
                    + " (" + cx + ", " + cz + "): " + t);
            return "";
        }
    }

    private static CachedChunk cachedChunk(Entry entry, int cx, int cz) {
        long key = chunkKey(cx, cz);
        CachedChunk cached = entry.chunkCache.get(key);
        if (cached == null) {
            cached = new CachedChunk(generateBase(entry, cx, cz));
            entry.chunkCache.put(key, cached);
        }
        cached.used = ++entry.cacheClock;
        return cached;
    }

    /** Оставить в кэше текущую область 5×5 и вытеснить самые старые чанки. */
    private static void evictChunks(Entry entry, int cx, int cz) {
        while (entry.chunkCache.size() > MAX_CACHED_CHUNKS) {
            long oldestKey = 0;
            long oldestUsed = Long.MAX_VALUE;
            for (var e : entry.chunkCache.entrySet()) {
                long key = e.getKey();
                int kx = (int) (key >> 32);
                int kz = (int) key;
                if (Math.abs(kx - cx) <= 2 && Math.abs(kz - cz) <= 2) {
                    continue;
                }
                if (e.getValue().used < oldestUsed) {
                    oldestUsed = e.getValue().used;
                    oldestKey = key;
                }
            }
            if (oldestUsed == Long.MAX_VALUE) {
                break;
            }
            entry.chunkCache.remove(oldestKey);
        }
    }

    private static ChunkDataImpl generateBase(Entry entry, int cx, int cz) {
        World world = entry.world;
        ChunkDataImpl data = new ChunkDataImpl(world);
        // Сид стадий у Paper — `setLargeFeatureWithSalt(0, x, z, 0)`, без сида мира.
        long stage = (long) cx * 341873128712L + (long) cz * 132897987541L;
        ChunkGenerator generator = entry.generator;
        WorldInfo info = world;

        // Биомы у ванили готовы раньше рельефа: `ChunkData.getBiome` их видит.
        if (entry.provider() != null) {
            initBiomes(entry, data, cx, cz);
        }
        // `CustomChunkGenerator`: методы плагина зовутся всегда, а
        // `shouldGenerateNoise/Surface/Caves` решают только про ванильную
        // стадию под ними.
        generator.generateNoise(info, new Random(stage), cx, cz, data);
        generator.generateSurface(info, new Random(stage), cx, cz, data);
        generator.generateBedrock(info, new Random(stage), cx, cz, data);
        if (entry.legacyOverrides()) {
            BiomeGridImpl grid = new BiomeGridImpl();
            data.biomeGrid = grid;
            ChunkGenerator.ChunkData result =
                    generator.generateChunkData(world, new Random(stage), cx, cz, grid);
            if (result != null && result != data) {
                copyLegacy(result, data);
            }
        }
        generator.generateCaves(info, new Random(world.getSeed()), cx, cz, data);
        initBiomes(entry, data, cx, cz);
        return data;
    }

    private static void initBiomes(Entry entry, ChunkDataImpl data, int cx, int cz) {
        try {
            data.initBiomes(entry.provider(), entry.world, cx, cz);
        } catch (Throwable t) {
            Bridge.log(1, "ChunkGenerator " + entry.generator.getClass().getName()
                    + ": BiomeProvider: " + t);
        }
    }

    /** {@code WorldgenRandom.setDecorationSeed}: у каждого популятора свой, с одним сидом. */
    static Random decorationRandom(long seed, int cx, int cz) {
        Random random = new Random(seed);
        long x = random.nextLong() | 1L;
        long z = random.nextLong() | 1L;
        random.setSeed(cx * x + cz * z ^ seed);
        return random;
    }

    private static void populateChunk(Entry entry, CachedChunk center, int cx, int cz) {
        java.util.List<org.bukkit.generator.BlockPopulator> populators = entry.populators();
        if (!populators.isEmpty()) {
            World world = entry.world;
            WorldInfo info = world;
            PopulatorRegion.Chunks chunks = (qx, qz) -> {
                CachedChunk cached = entry.chunkCache.get(chunkKey(qx, qz));
                return cached == null ? null : cached.data;
            };
            PopulatorRegion region = new PopulatorRegion(
                    center.data, world, info, cx, cz, entry.provider(), chunks);
            center.spawns = region.spawns();
            for (int i = 0; i < populators.size(); i++) {
                org.bukkit.generator.BlockPopulator populator = populators.get(i);
                Random randomPopulator = decorationRandom(world.getSeed(), cx, cz);
                try {
                    if (overrides(populator.getClass(), "populate",
                            WorldInfo.class, Random.class, int.class, int.class,
                            org.bukkit.generator.LimitedRegion.class)) {
                        populator.populate(info, randomPopulator, cx, cz, region.limited());
                    } else if (overrides(populator.getClass(), "populate",
                            World.class, Random.class, org.bukkit.Chunk.class)) {
                        populator.populate(world, randomPopulator, region.legacyChunk());
                    }
                } catch (Throwable t) {
                    Bridge.log(1, "BlockPopulator " + populator.getClass().getName()
                            + " (" + cx + ", " + cz + "): " + t);
                }
            }
        }
        center.populated = true;
    }

    /** Сущности популяторов этого и соседних чанков, стоящие в отдаваемом чанке. */
    private static void releaseSpawns(Entry entry, int cx, int cz) {
        java.util.List<PopulatorRegion.Spawn> ready = new java.util.ArrayList<>();
        for (int dx = -1; dx <= 1; dx++) {
            for (int dz = -1; dz <= 1; dz++) {
                for (var spawn : cachedChunk(entry, cx + dx, cz + dz).spawns) {
                    if (spawn.in(cx, cz)) {
                        ready.add(spawn);
                    }
                }
            }
        }
        WorldImpl world = ready.isEmpty() ? null : WorldImpl.of(entry.world);
        if (world == null) {
            return;
        }
        Bridge.server.scheduler().post(() -> world.loadAsync(cx, cz, true, false, chunk -> {
            for (var spawn : ready) {
                try {
                    world.spawn(spawn.at(), spawn.type(), spawn.reason(), spawn.init());
                } catch (Throwable t) {
                    Bridge.log(1, "LimitedRegion.spawn " + spawn.type().getSimpleName() + ": " + t);
                }
            }
        }));
    }

    /** Помощники, считающие рельеф соседних чанков: у Paper это потоки генерации. */
    private static final java.util.concurrent.ForkJoinPool BASES = new java.util.concurrent.ForkJoinPool(
            Math.clamp(Runtime.getRuntime().availableProcessors() / 4, 1, 4));

    /**
     * Базовый рельеф 5×5. Генератор с {@code isParallelCapable} зовётся из
     * нескольких потоков сразу, остальные — по одному чанку.
     */
    private static void prepareBases(Entry entry, int cx, int cz) {
        java.util.List<int[]> missing = new java.util.ArrayList<>();
        for (int dx = -2; dx <= 2; dx++) {
            for (int dz = -2; dz <= 2; dz++) {
                if (!entry.chunkCache.containsKey(chunkKey(cx + dx, cz + dz))) {
                    missing.add(new int[] {cx + dx, cz + dz});
                }
            }
        }
        if (missing.size() > 1 && BASES.getParallelism() > 1 && entry.generator.isParallelCapable()) {
            java.util.List<ChunkDataImpl> made = BASES.submit(() -> missing.parallelStream()
                    .map(at -> generateBase(entry, at[0], at[1])).toList()).join();
            for (int i = 0; i < made.size(); i++) {
                int[] at = missing.get(i);
                entry.chunkCache.put(chunkKey(at[0], at[1]), new CachedChunk(made.get(i)));
            }
        }
        for (int dx = -2; dx <= 2; dx++) {
            for (int dz = -2; dz <= 2; dz++) {
                cachedChunk(entry, cx + dx, cz + dz);
            }
        }
    }

    private static String generateChunk(Entry entry, int cx, int cz) {
        // Популятор чанка видит буфер 16 (радиус 1 чанка), поэтому для 3×3
        // центров вокруг запрошенного чанка нужен базовый рельеф 5×5.
        prepareBases(entry, cx, cz);
        // Перед отдачей чанка запускаем популяторы всех чанков, которые могут
        // в него писать (он сам и 8 соседей). Повторно они уже не запустятся,
        // а их записи в соседей сохраняются в кэше.
        for (int dx = -1; dx <= 1; dx++) {
            for (int dz = -1; dz <= 1; dz++) {
                CachedChunk n = cachedChunk(entry, cx + dx, cz + dz);
                if (!n.populated) {
                    populateChunk(entry, n, cx + dx, cz + dz);
                }
            }
        }
        CachedChunk center = cachedChunk(entry, cx, cz);
        releaseSpawns(entry, cx, cz);
        evictChunks(entry, cx, cz);
        return encode(center.data, cx, cz, entry.flags(cx, cz));
    }

    private static boolean overrides(Class<?> type, String name, Class<?>... parameters) {
        try {
            return type.getMethod(name, parameters).getDeclaringClass()
                    != org.bukkit.generator.BlockPopulator.class;
        } catch (Throwable ignored) {
            return false;
        }
    }

    private static void copyLegacy(ChunkGenerator.ChunkData from, ChunkDataImpl to) {
        for (int y = to.minY; y < to.maxY; y++) {
            for (int z = 0; z < 16; z++) {
                for (int x = 0; x < 16; x++) {
                    to.setState(x, y, z, BlockDataImpl.stateId(from.getBlockData(x, y, z)));
                }
            }
        }
    }

    /** `chunkwake_bridge::CHUNK_FLAG_TILES` и `PLUGIN_TILES_LIMIT`. */
    private static final int FLAG_TILES = 1 << 4;
    private static final int TILES_LIMIT = 256 * 1024;

    /** Блок-сущности популяторов: строки {@code <номер блока> <NBT>}. */
    static byte[] tiles(ChunkDataImpl data, int cx, int cz) {
        java.io.ByteArrayOutputStream out = new java.io.ByteArrayOutputStream();
        for (var e : data.tiles().entrySet()) {
            byte[] line = (e.getKey() + " " + e.getValue() + "\n")
                    .getBytes(java.nio.charset.StandardCharsets.UTF_8);
            if (out.size() + line.length > TILES_LIMIT) {
                Bridge.log(1, "Block entities of generated chunk (" + cx + ", " + cz + ") exceed "
                        + TILES_LIMIT + " bytes, the rest is dropped");
                break;
            }
            out.writeBytes(line);
        }
        return out.toByteArray();
    }

    private static String encode(ChunkDataImpl data, int cx, int cz, Flags flags) {
        int height = data.height();
        char[] blocks = data.blocks;
        int sections = height / 16;
        short[] biomes = data.biomes;
        boolean hasBiomes = biomes != null;
        int stateCount = blocks.length;
        int biomeCount = hasBiomes ? sections * 64 : 0;
        byte[] tiles = tiles(data, cx, cz);
        byte[] raw = new byte[1 + stateCount * 2 + biomeCount * 2 + tiles.length];
        System.arraycopy(tiles, 0, raw, raw.length - tiles.length, tiles.length);
        raw[0] = (byte) ((hasBiomes ? 1 : 0) | (tiles.length > 0 ? FLAG_TILES : 0) | flags.bits());
        int pos = 1;
        for (int i = 0; i < stateCount; i++) {
            int state = blocks[i] & 0xffff;
            raw[pos++] = (byte) (state >>> 8);
            raw[pos++] = (byte) state;
        }
        if (hasBiomes) {
            for (int i = 0; i < biomeCount; i++) {
                int biome = biomes[i] & 0xffff;
                raw[pos++] = (byte) (biome >>> 8);
                raw[pos++] = (byte) biome;
            }
        }
        return Base64.getEncoder().encodeToString(raw);
    }

    /** Legacy {@link ChunkGenerator.BiomeGrid}: 16×16 биомов чанка. */
    static final class BiomeGridImpl implements ChunkGenerator.BiomeGrid {
        private final Biome[] cells = new Biome[256];
        private boolean any;

        boolean any() {
            return any;
        }

        private static int index(int x, int z) {
            if (x < 0 || x >= 16 || z < 0 || z >= 16) {
                return -1;
            }
            return z * 16 + x;
        }

        @Override public Biome getBiome(int x, int z) {
            int i = index(x, z);
            Biome biome = i < 0 ? null : cells[i];
            return biome == null ? Biome.PLAINS : biome;
        }

        @Override public Biome getBiome(int x, int y, int z) {
            return getBiome(x, z);
        }

        @Override public void setBiome(int x, int z, Biome biome) {
            int i = index(x, z);
            if (i >= 0) {
                cells[i] = biome;
                any = true;
            }
        }

        @Override public void setBiome(int x, int y, int z, Biome biome) {
            setBiome(x, z, biome);
        }
    }
}
