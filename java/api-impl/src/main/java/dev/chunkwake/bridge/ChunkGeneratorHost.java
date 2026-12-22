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

    private static final class Entry {
        final ChunkGenerator generator;
        final World world;
        final BiomeProvider creatorProvider;
        volatile BiomeProvider provider;
        volatile boolean providerResolved;
        volatile Boolean legacy;

        Entry(ChunkGenerator generator, World world, BiomeProvider creatorProvider) {
            this.generator = generator;
            this.world = world;
            this.creatorProvider = creatorProvider;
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
            if (entry.generator.isParallelCapable()) {
                return generateChunk(entry, cx, cz);
            }
            synchronized (entry.generator) {
                return generateChunk(entry, cx, cz);
            }
        } catch (Throwable t) {
            Bridge.log(1, "ChunkGenerator " + entry.generator.getClass().getName()
                    + " (" + cx + ", " + cz + "): " + t);
            return "";
        }
    }

    private static String generateChunk(Entry entry, int cx, int cz) {
        World world = entry.world;
        ChunkDataImpl data = new ChunkDataImpl(world);
        long seed = world.getSeed()
                + (long) cx * 341873128712L
                + (long) cz * 132897987541L;
        Random random = new Random(seed);
        ChunkGenerator generator = entry.generator;
        WorldInfo info = world;

        boolean modern = false;
        if (generator.shouldGenerateNoise(info, random, cx, cz)) {
            modern = true;
            generator.generateNoise(info, random, cx, cz, data);
        }
        if (generator.shouldGenerateSurface(info, random, cx, cz)) {
            modern = true;
            generator.generateSurface(info, random, cx, cz, data);
        }
        if (generator.shouldGenerateBedrock()) {
            modern = true;
            generator.generateBedrock(info, random, cx, cz, data);
        }
        if (generator.shouldGenerateCaves(info, random, cx, cz)) {
            modern = true;
            generator.generateCaves(info, random, cx, cz, data);
        }
        ChunkGeneratorHost.BiomeGridImpl grid = null;
        if (!modern && entry.legacyOverrides()) {
            grid = new BiomeGridImpl();
            data.biomeGrid = grid;
            ChunkGenerator.ChunkData result =
                    generator.generateChunkData(world, random, cx, cz, grid);
            if (result != null && result != data) {
                copyLegacy(result, data);
            }
        }
        return encode(data, entry, world, info, cx, cz, grid);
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

    private static String encode(ChunkDataImpl data, Entry entry, World world, WorldInfo info,
            int cx, int cz, BiomeGridImpl legacyGrid) {
        int height = data.height();
        char[] blocks = data.blocks;
        int sections = height / 16;
        short[] biomes = null;
        BiomeProvider provider = entry.provider();
        if (provider != null) {
            try {
                int vertical = height / 4;
                biomes = new short[vertical * 16];
                int minY = data.minY;
                int pos = 0;
                for (int yc = 0; yc < vertical; yc++) {
                    for (int z4 = 0; z4 < 4; z4++) {
                        for (int x4 = 0; x4 < 4; x4++) {
                            Biome biome = provider.getBiome(info,
                                    cx * 16 + x4 * 4,
                                    minY + yc * 4,
                                    cz * 16 + z4 * 4);
                            biomes[pos++] = (short) biomeId(biome);
                        }
                    }
                }
            } catch (Throwable t) {
                Bridge.log(1, "ChunkGenerator " + entry.generator.getClass().getName()
                        + ": BiomeProvider: " + t);
                biomes = null;
            }
        } else if (legacyGrid != null && legacyGrid.any()) {
            try {
                int vertical = height / 4;
                biomes = new short[vertical * 16];
                int pos = 0;
                for (int yc = 0; yc < vertical; yc++) {
                    for (int z4 = 0; z4 < 4; z4++) {
                        for (int x4 = 0; x4 < 4; x4++) {
                            biomes[pos++] = (short) biomeId(
                                    legacyGrid.getBiome(x4 * 4, z4 * 4));
                        }
                    }
                }
            } catch (Throwable t) {
                biomes = null;
            }
        }
        boolean hasBiomes = biomes != null;
        int stateCount = blocks.length;
        int biomeCount = hasBiomes ? sections * 64 : 0;
        byte[] raw = new byte[1 + stateCount * 2 + biomeCount * 2];
        raw[0] = (byte) (hasBiomes ? 1 : 0);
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

    private static int biomeId(Biome biome) {
        if (biome == null) {
            biome = Biome.PLAINS;
        }
        int id = biome.ordinal();
        return id < 0 ? Biome.PLAINS.ordinal() : id;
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
