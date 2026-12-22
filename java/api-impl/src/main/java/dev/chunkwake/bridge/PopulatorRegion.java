package dev.chunkwake.bridge;

import java.util.List;
import org.bukkit.Chunk;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockState;
import org.bukkit.block.Biome;
import org.bukkit.block.data.BlockData;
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
    private LimitedRegion regionProxy;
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

    private int state(int x, int y, int z) {
        if (!inside(x, y, z)) {
            return 0;
        }
        ChunkDataImpl chunk = chunks.chunk(x >> 4, z >> 4);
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
        ChunkDataImpl chunk = chunks.chunk(x >> 4, z >> 4);
        if (chunk == null) {
            return;
        }
        int lx = x & 15;
        int lz = z & 15;
        chunk.blocks[(y - chunk.minY) * 256 + lz * 16 + lx] = (char) state;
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
                                out.add(Stub.of(BlockState.class,
                                        new StateDelegate(x0 + x, y, z0 + z)));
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
            return loc != null && loc.getWorld() == world && isInRegion(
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
            return Stub.of(BlockState.class, new StateDelegate(x, y, z));
        }
        public void setBlockState(int x, int y, int z, BlockState blockState) {
            if (blockState != null) {
                setBlockData(x, y, z, blockState.getBlockData());
            }
        }
        public Block getBlockAt(int x, int y, int z) { return blockAt(x, y, z); }
        public int getHighestBlockYAt(int x, int z) { return highest(x, z); }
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

    private final class StateDelegate {
        private final int x;
        private final int y;
        private final int z;

        StateDelegate(int x, int y, int z) {
            this.x = x;
            this.y = y;
            this.z = z;
        }

        public int getX() { return x; }
        public int getY() { return y; }
        public int getZ() { return z; }
        public World getWorld() { return world; }
        public Location getLocation() { return new Location(world, x, y, z); }
        public Material getType() { return BlockDataImpl.material(state(x, y, z)); }
        public BlockData getBlockData() { return BlockDataImpl.fromId(state(x, y, z)); }
        public Block getBlock() { return blockAt(x, y, z); }
        public boolean update() { return true; }
        public boolean update(boolean force) { return true; }
        public boolean update(boolean force, boolean applyPhysics) { return true; }
    }
}
