package dev.chunkwake.bridge;

import org.bukkit.ChunkSnapshot;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Biome;
import org.bukkit.block.data.BlockData;

/** {@code CraftChunk.getEmptyChunkSnapshot}: чанк из воздуха; биомы — мира. */
record EmptyChunk(World world, int x, int z, long time) implements ChunkSnapshot {
    EmptyChunk(World world, int x, int z) { this(world, x, z, world.getFullTime()); }

    @Override public int getX() { return x; }
    @Override public int getZ() { return z; }
    @Override public String getWorldName() { return world.getName(); }
    @Override public org.bukkit.NamespacedKey getWorldKey() { return world.getKey(); }
    @Override public Material getBlockType(int bx, int by, int bz) { return Material.AIR; }
    @Override public BlockData getBlockData(int bx, int by, int bz) { return Material.AIR.createBlockData(); }
    @Override public int getData(int bx, int by, int bz) { return 0; }
    @Override public int getBlockSkyLight(int bx, int by, int bz) { return world.hasSkyLight() ? 15 : 0; }
    @Override public int getBlockEmittedLight(int bx, int by, int bz) { return 0; }
    @Override public int getHighestBlockYAt(int bx, int bz) { return world.getMinHeight(); }
    @Override public Biome getBiome(int bx, int bz) { return getBiome(bx, 0, bz); }
    @Override public Biome getBiome(int bx, int by, int bz) {
        return world.getBiome((x << 4) + bx, by, (z << 4) + bz);
    }
    @Override public double getRawBiomeTemperature(int bx, int bz) { return getRawBiomeTemperature(bx, 0, bz); }
    @Override public double getRawBiomeTemperature(int bx, int by, int bz) {
        return world.getTemperature((x << 4) + bx, by, (z << 4) + bz);
    }
    @Override public long getCaptureFullTime() { return time; }
    @Override public boolean isSectionEmpty(int section) { return true; }
    @Override public boolean contains(BlockData block) { return block.getMaterial().isAir(); }
    @Override public boolean contains(Biome biome) { return getBiome(0, 0, 0).equals(biome); }
}
