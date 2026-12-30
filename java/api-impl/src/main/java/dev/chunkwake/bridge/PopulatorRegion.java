package dev.chunkwake.bridge;

import java.util.List;
import java.util.Random;
import java.util.function.Consumer;
import java.util.function.Predicate;
import org.bukkit.Chunk;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.TreeType;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockState;
import org.bukkit.block.Biome;
import org.bukkit.block.data.BlockData;
import org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason;
import org.bukkit.generator.BiomeProvider;
import org.bukkit.generator.ChunkGenerator;
import org.bukkit.generator.LimitedRegion;
import org.bukkit.generator.WorldInfo;

/**
 * {@link LimitedRegion} и legacy {@link Chunk} для {@link org.bukkit.generator.BlockPopulator}.
 * Как {@code CraftLimitedRegion} в Paper, регион — 3×3 чанка вокруг центра
 * (буфер 16 блоков в каждую сторону): чтение и запись идут в нужный чанк
 * подготовленной области, а не только в центральный {@link ChunkDataImpl}.
 * Вне области чтение даёт воздух, запись игнорируется.
 */
final class PopulatorRegion {
    /** {@code CraftLimitedRegion.getBuffer()} — ровно один чанк в сторону. */
    static final int BUFFER = 16;

    interface Chunks {
        ChunkDataImpl chunk(int cx, int cz);
    }

    private final World world;
    private final WorldInfo info;
    private final int cx;
    private final int cz;
    private final int minY;
    private final int maxY;
    private final BiomeProvider provider;
    private final Chunks chunks;
    private final ChunkDataImpl[] area = new ChunkDataImpl[9];
    private final List<Spawn> spawns = new java.util.ArrayList<>();
    private LimitedRegion regionProxy;

    /** Сущность популятора: в мир она попадёт вместе со своим чанком. */
    record Spawn(Location at, Class<? extends org.bukkit.entity.Entity> type, SpawnReason reason,
            Consumer<? super org.bukkit.entity.Entity> init) {
        boolean in(int cx, int cz) { return at.getBlockX() >> 4 == cx && at.getBlockZ() >> 4 == cz; }
    }

    List<Spawn> spawns() { return spawns; }
    private Chunk legacyChunk;

    PopulatorRegion(ChunkDataImpl center, World world, WorldInfo info, int cx, int cz,
            BiomeProvider provider, Chunks chunks) {
        this.world = world;
        this.info = info;
        this.cx = cx;
        this.cz = cz;
        this.minY = center.minY;
        this.maxY = center.maxY;
        this.provider = provider;
        this.chunks = chunks;
    }

    private boolean insideXZ(int x, int z) {
        return x >= cx * 16 - BUFFER && x < cx * 16 + 16 + BUFFER
                && z >= cz * 16 - BUFFER && z < cz * 16 + 16 + BUFFER;
    }

    private boolean inside(int x, int y, int z) {
        return insideXZ(x, z) && y >= minY && y < maxY;
    }

    /** Столбец области 3×3: популятор читает её поблочно, общий кэш искать дорого. */
    private ChunkDataImpl near(int x, int z) {
        int i = (z - cz + 1) * 3 + x - cx + 1;
        ChunkDataImpl chunk = area[i];
        if (chunk == null) {
            chunk = chunks.chunk(x, z);
            area[i] = chunk;
        }
        return chunk;
    }

    private int state(int x, int y, int z) {
        if (!inside(x, y, z)) {
            return 0;
        }
        ChunkDataImpl chunk = near(x >> 4, z >> 4);
        if (chunk == null) {
            return 0;
        }
        int lx = x & 15;
        int lz = z & 15;
        return chunk.blocks[(y - chunk.minY) * 256 + lz * 16 + lx] & 0xffff;
    }

    private void setState(int x, int y, int z, int state) {
        if (!inside(x, y, z)) {
            return;
        }
        ChunkDataImpl chunk = near(x >> 4, z >> 4);
        if (chunk == null) {
            return;
        }
        int lx = x & 15;
        int lz = z & 15;
        int at = (y - chunk.minY) * 256 + lz * 16 + lx;
        chunk.dropTile(at, state);
        chunk.blocks[at] = (char) state;
    }

    LimitedRegion limited() {
        if (regionProxy == null) {
            regionProxy = Stub.of(LimitedRegion.class, new LimitedDelegate());
        }
        return regionProxy;
    }

    Chunk legacyChunk() {
        if (legacyChunk == null) {
            legacyChunk = Stub.of(Chunk.class, new LegacyChunkDelegate());
        }
        return legacyChunk;
    }

    /** Высота коробки вокруг корня: самые высокие деревья (мегатсуга, джунгли) ниже 40. */
    private static final int TREE_BELOW = 16;
    private static final int TREE_ABOVE = 64;

    /** Запрос {@code regiontree}: вся область популятора по горизонтали, блоки — сериями. */
    String treeRequest(Location at, long seed, String feature) {
        int x0 = cx * 16 - BUFFER;
        int z0 = cz * 16 - BUFFER;
        int width = 16 + 2 * BUFFER;
        int y0 = Math.max(minY, at.getBlockY() - TREE_BELOW);
        int y1 = Math.min(maxY, at.getBlockY() + TREE_ABOVE);
        StringBuilder out = new StringBuilder(4096).append("regiontree ").append(feature)
                .append(' ').append(seed).append(' ').append(at.getBlockX()).append(' ').append(at.getBlockY())
                .append(' ').append(at.getBlockZ()).append(' ').append(x0).append(' ').append(y0)
                .append(' ').append(z0).append(' ').append(width).append(' ').append(y1 - y0)
                .append(' ').append(width).append(' ').append(minY).append(' ').append(maxY - minY)
                .append('|');
        ChunkDataImpl[] area = new ChunkDataImpl[9];
        for (int i = 0; i < 9; i++) {
            area[i] = chunks.chunk(cx + i % 3 - 1, cz + i / 3 - 1);
        }
        int run = 0;
        int last = -1;
        for (int y = y0; y < y1; y++) {
            for (int z = 0; z < width; z++) {
                for (int c = 0; c < 3; c++) {
                    ChunkDataImpl chunk = area[(z >> 4) * 3 + c];
                    int row = (y - minY) * 256 + (z & 15) * 16;
                    for (int x = 0; x < 16; x++) {
                        int id = chunk == null ? 0 : chunk.blocks[row + x];
                        if (id != last) {
                            if (run > 0) {
                                out.append(run).append(' ').append(last).append(' ');
                            }
                            run = 0;
                            last = id;
                        }
                        run++;
                    }
                }
            }
        }
        return out.append(run).append(' ').append(last).toString();
    }

    private Block blockAt(int x, int y, int z) {
        return Stub.of(Block.class, new BlockDelegate(this, x, y, z));
    }

    /** `getTileEntities`: блоки области с block entity (центр ± {@code radius} чанков). */
    private List<BlockState> tileEntities(int radius) {
        java.util.ArrayList<BlockState> out = new java.util.ArrayList<>();
        for (int dz = -radius; dz <= radius; dz++) {
            for (int dx = -radius; dx <= radius; dx++) {
                int ccx = cx + dx;
                int ccz = cz + dz;
                ChunkDataImpl chunk = chunks.chunk(ccx, ccz);
                if (chunk == null) {
                    continue;
                }
                int x0 = ccx * 16;
                int z0 = ccz * 16;
                for (int y = chunk.minY; y < chunk.maxY; y++) {
                    int base = (y - chunk.minY) * 256;
                    for (int z = 0; z < 16; z++) {
                        for (int x = 0; x < 16; x++) {
                            int state = chunk.blocks[base + z * 16 + x] & 0xffff;
                            if (state != 0 && BlockDataImpl.hasBlockEntity(state)) {
                                out.add(snapshot(x0 + x, y, z0 + z, state).api());
                            }
                        }
                    }
                }
            }
        }
        return out;
    }

    private Biome biomeAt(int x, int y, int z) {
        if (inside(x, y, z)) {
            ChunkDataImpl chunk = chunks.chunk(x >> 4, z >> 4);
            if (chunk != null) {
                int qx = (x >> 2) & 3;
                int qz = (z >> 2) & 3;
                int qy = (y - chunk.minY) >> 2;
                Biome stored = chunk.biomeCell(qx, qy, qz);
                if (stored != null) {
                    return stored;
                }
            }
        }
        if (provider != null) {
            try {
                Biome biome = provider.getBiome(info, x, y, z);
                if (biome != null) {
                    return biome;
                }
            } catch (Throwable ignored) {
                // Ниже — обычный биом plains.
            }
        }
        return Biome.PLAINS;
    }

    private int highest(int x, int z) {
        if (!insideXZ(x, z)) {
            return minY;
        }
        ChunkDataImpl chunk = chunks.chunk(x >> 4, z >> 4);
        if (chunk == null) {
            return minY;
        }
        return chunk.getHeight(org.bukkit.HeightMap.WORLD_SURFACE, x & 15, z & 15) - 1;
    }

    private final class LimitedDelegate {
        public int getMinHeight() { return minY; }
        public int getMaxHeight() { return maxY; }
        public boolean isInRegion(int x, int y, int z) { return inside(x, y, z); }
        public boolean isInRegion(Location loc) {
            // Мир точки `CraftLimitedRegion` не смотрит, у плагинов он бывает `null`.
            return loc != null && isInRegion(
                    loc.getBlockX(), loc.getBlockY(), loc.getBlockZ());
        }
        public int getBuffer() { return BUFFER; }
        public List<BlockState> getTileEntities() { return tileEntities(1); }
        public World getWorld() { return world; }
        public int getCenterChunkX() { return cx; }
        public int getCenterChunkZ() { return cz; }
        public BlockData getBlockData(int x, int y, int z) {
            return BlockDataImpl.fromId(state(x, y, z));
        }
        public Material getType(int x, int y, int z) {
            return BlockDataImpl.material(state(x, y, z));
        }
        public Biome getBiome(int x, int y, int z) { return biomeAt(x, y, z); }
        public Biome getComputedBiome(int x, int y, int z) { return biomeAt(x, y, z); }
        public void setBiome(int x, int y, int z, Biome biome) {
            if (!inside(x, y, z)) {
                return;
            }
            ChunkDataImpl chunk = chunks.chunk(x >> 4, z >> 4);
            if (chunk == null) {
                return;
            }
            int qx = (x >> 2) & 3;
            int qz = (z >> 2) & 3;
            int qy = (y - chunk.minY) >> 2;
            chunk.setBiomeCell(qx, qy, qz, biome);
        }
        public void setBlockData(int x, int y, int z, BlockData blockData) {
            setState(x, y, z, blockData == null ? 0 : BlockDataImpl.stateId(blockData));
        }
        public void setType(int x, int y, int z, Material material) {
            setState(x, y, z, material == null ? 0
                    : BlockDataImpl.stateId(material.createBlockData()));
        }
        public BlockState getBlockState(int x, int y, int z) {
            return snapshot(x, y, z, state(x, y, z)).api();
        }
        public void setBlockState(int x, int y, int z, BlockState blockState) {
            if (blockState != null) {
                setBlockData(x, y, z, blockState.getBlockData());
            }
        }
        public Block getBlockAt(int x, int y, int z) { return blockAt(x, y, z); }
        public int getHighestBlockYAt(int x, int z) { return highest(x, z); }
        public boolean generateTree(Location at, Random random, TreeType type) {
            return generateTree(at, random, type, (Predicate<? super BlockState>) null);
        }
        public boolean generateTree(Location at, Random random, TreeType type,
                Consumer<? super BlockState> each) {
            return generateTree(at, random, type, each == null ? null : state -> {
                each.accept(state);
                return true;
            });
        }
        public boolean generateTree(Location at, Random random, TreeType type,
                Predicate<? super BlockState> keep) {
            if (!isInRegion(at)) {
                throw new IllegalArgumentException("Coordinates " + at.getBlockX() + ", " + at.getBlockY()
                        + ", " + at.getBlockZ() + " are not in the region");
            }
            String[] f = Bridge.world(treeRequest(at, random.nextLong(), WorldMore.feature(type, false)))
                    .trim().split(" ");
            for (int i = 1; i + 3 < f.length; i += 4) {
                int x = Integer.parseInt(f[i]);
                int y = Integer.parseInt(f[i + 1]);
                int z = Integer.parseInt(f[i + 2]);
                int id = Integer.parseInt(f[i + 3]);
                if (keep == null) {
                    setState(x, y, z, id);
                    continue;
                }
                BlockSnapshots.State state = snapshot(x, y, z, id);
                if (keep.test(state.api())) {
                    setState(x, y, z, BlockDataImpl.stateId(state.data()));
                }
            }
            return f[0].equals("1");
        }
        // `CraftRegionAccessor.spawn`. Мир чанка ещё не видит, поэтому сущность
        // появится (и `init` сработает), когда чанк в него попадёт; ответ — null.
        public org.bukkit.entity.Entity spawnEntity(Location at, org.bukkit.entity.EntityType type) {
            return spawn(at, type.getEntityClass(), null, SpawnReason.CUSTOM);
        }
        public org.bukkit.entity.Entity spawnEntity(Location at, org.bukkit.entity.EntityType type,
                boolean randomize) {
            return spawnEntity(at, type);
        }
        public <T extends org.bukkit.entity.Entity> T spawn(Location at, Class<T> type) {
            return spawn(at, type, null, SpawnReason.CUSTOM);
        }
        public <T extends org.bukkit.entity.Entity> T spawn(Location at, Class<T> type,
                Consumer<? super T> init) {
            return spawn(at, type, init, SpawnReason.CUSTOM);
        }
        public <T extends org.bukkit.entity.Entity> T spawn(Location at, Class<T> type, boolean randomize,
                Consumer<? super T> init) {
            return spawn(at, type, init, SpawnReason.CUSTOM);
        }
        public <T extends org.bukkit.entity.Entity> T spawn(Location at, Class<T> type,
                Consumer<? super T> init, SpawnReason reason) {
            if (at == null || type == null) {
                throw new IllegalArgumentException((at == null ? "Location" : "Entity class") + " cannot be null");
            }
            if (!isInRegion(at)) {
                throw new IllegalArgumentException("Coordinates " + at.getBlockX() + ", " + at.getBlockY()
                        + ", " + at.getBlockZ() + " are not in the region");
            }
            Location own = at.clone();
            own.setWorld(world);
            spawns.add(new Spawn(own, type, reason, init == null ? null : e -> init.accept(type.cast(e))));
            return null;
        }
        public void scheduleBlockUpdate(int x, int y, int z) {}
        public void scheduleFluidUpdate(int x, int y, int z) {}
    }

    private final class LegacyChunkDelegate {
        public int getX() { return cx; }
        public int getZ() { return cz; }
        public World getWorld() { return world; }
        public Block getBlock(int x, int y, int z) {
            return blockAt(cx * 16 + x, y, cz * 16 + z);
        }
        public boolean isLoaded() { return true; }
        public boolean load() { return false; }
        public boolean unload() { return false; }
        public boolean unload(boolean save) { return false; }
        public List<org.bukkit.block.BlockState> getTileEntities() { return tileEntities(0); }
        public List<org.bukkit.entity.Entity> getEntities() { return List.of(); }
        public List<org.bukkit.entity.Player> getPlayers() { return List.of(); }
    }

    private final class BlockDelegate {
        private final PopulatorRegion region;
        private final int x;
        private final int y;
        private final int z;

        BlockDelegate(PopulatorRegion region, int x, int y, int z) {
            this.region = region;
            this.x = x;
            this.y = y;
            this.z = z;
        }

        public int getX() { return x; }
        public int getY() { return y; }
        public int getZ() { return z; }
        public World getWorld() { return world; }
        public Location getLocation() { return new Location(world, x, y, z); }
        public Material getType() { return BlockDataImpl.material(region.state(x, y, z)); }
        public BlockData getBlockData() { return BlockDataImpl.fromId(region.state(x, y, z)); }
        public BlockState getState() { return region.snapshot(x, y, z, region.state(x, y, z)).api(); }
        public BlockState getState(boolean snapshot) { return getState(); }
        public void setType(Material material) {
            region.setState(x, y, z, material == null ? 0
                    : BlockDataImpl.stateId(material.createBlockData()));
        }
        public void setType(Material material, boolean physics) { setType(material); }
        public void setBlockData(BlockData data) {
            region.setState(x, y, z, data == null ? 0 : BlockDataImpl.stateId(data));
        }
        public void setBlockData(BlockData data, boolean physics) { setBlockData(data); }
        public boolean isEmpty() {
            Material type = getType();
            return type == Material.AIR || type == Material.CAVE_AIR || type == Material.VOID_AIR;
        }
    }

    /** Блок области для снимков ({@code CraftBlockState} с миром генерации). */
    private record At(PopulatorRegion region, int x, int y, int z) implements BlockSnapshots.Place {
        public World world() { return region.world; }
        public Block block() { return region.blockAt(x, y, z); }

        public boolean write(BlockSnapshots.State state, boolean force) {
            if (!force && BlockDataImpl.material(region.state(x, y, z)) != state.getType()) {
                return false;
            }
            region.setState(x, y, z, BlockDataImpl.stateId(state.data()));
            ChunkDataImpl chunk = region.inside(x, y, z) ? region.near(x >> 4, z >> 4) : null;
            if (chunk != null && state instanceof BlockSnapshots.Tile tile) {
                chunk.tile(x & 15, y, z & 15, PdcImpl.Nbt.encode(tile.collected()).toString());
            }
            return true;
        }
    }

    private BlockSnapshots.State snapshot(int x, int y, int z, int id) {
        ChunkDataImpl chunk = inside(x, y, z) ? near(x >> 4, z >> 4) : null;
        String nbt = chunk == null ? null : chunk.tile(x & 15, y, z & 15);
        return BlockSnapshots.inRegion(new At(this, x, y, z), BlockDataImpl.fromId(id), nbt == null
                ? new java.util.LinkedHashMap<>()
                : PdcImpl.Nbt.decode(com.google.gson.JsonParser.parseString(nbt).getAsJsonObject()));
    }
}
