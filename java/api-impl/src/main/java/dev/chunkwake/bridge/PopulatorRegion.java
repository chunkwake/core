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
 * {@link LimitedRegion} и legacy {@link Chunk} для {@link org.bukkit.generator.BlockPopulator}
 * без буфера: чтение и запись идут в текущий {@link ChunkDataImpl}.
 * Методы вне центрального чанка возвращают воздух/ничего не делают.
 */
final class PopulatorRegion {
    private final ChunkDataImpl data;
    private final World world;
    private final WorldInfo info;
    private final int cx;
    private final int cz;
    private final BiomeProvider provider;
    private LimitedRegion regionProxy;
    private Chunk legacyChunk;

    PopulatorRegion(ChunkDataImpl data, World world, WorldInfo info, int cx, int cz,
            BiomeProvider provider) {
        this.data = data;
        this.world = world;
        this.info = info;
        this.cx = cx;
        this.cz = cz;
        this.provider = provider;
    }

    private boolean inside(int x, int y, int z) {
        int lx = x - cx * 16;
        int lz = z - cz * 16;
        return lx >= 0 && lx < 16 && lz >= 0 && lz < 16
                && y >= data.minY && y < data.maxY;
    }

    private int state(int x, int y, int z) {
        if (!inside(x, y, z)) {
            return 0;
        }
        int lx = x - cx * 16;
        int lz = z - cz * 16;
        return data.blocks[(y - data.minY) * 256 + lz * 16 + lx] & 0xffff;
    }

    private void setState(int x, int y, int z, int state) {
        if (inside(x, y, z)) {
            int lx = x - cx * 16;
            int lz = z - cz * 16;
            data.blocks[(y - data.minY) * 256 + lz * 16 + lx] = (char) state;
        }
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

    /** `getTileEntities`: блоки региона с block entity (пока только центр. чанк). */
    private List<BlockState> tileEntities() {
        java.util.ArrayList<BlockState> out = new java.util.ArrayList<>();
        int x0 = cx * 16;
        int z0 = cz * 16;
        for (int y = data.minY; y < data.maxY; y++) {
            for (int z = z0; z < z0 + 16; z++) {
                for (int x = x0; x < x0 + 16; x++) {
                    int state = state(x, y, z);
                    if (state != 0 && BlockDataImpl.hasBlockEntity(state)) {
                        out.add(Stub.of(BlockState.class, new StateDelegate(x, y, z)));
                    }
                }
            }
        }
        return out;
    }

    private Biome biomeAt(int x, int y, int z) {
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
        if (x < cx * 16 || x >= cx * 16 + 16 || z < cz * 16 || z >= cz * 16 + 16) {
            return data.minY;
        }
        return data.getHeight(org.bukkit.HeightMap.WORLD_SURFACE, x - cx * 16, z - cz * 16) - 1;
    }

    private final class LimitedDelegate {
        public int getMinHeight() { return data.minY; }
        public int getMaxHeight() { return data.maxY; }
        public boolean isInRegion(int x, int y, int z) { return inside(x, y, z); }
        public boolean isInRegion(Location loc) {
            return loc != null && loc.getWorld() == world && isInRegion(
                    loc.getBlockX(), loc.getBlockY(), loc.getBlockZ());
        }
        public int getBuffer() { return 0; }
        public List<BlockState> getTileEntities() { return tileEntities(); }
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
            // Биомы попадают в ответ только из BiomeProvider; отдельной
            // записи в ChunkData у Bukkit нет.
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
        public List<org.bukkit.block.BlockState> getTileEntities() { return tileEntities(); }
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
