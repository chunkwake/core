package net.minecraft.world.level.chunk;

/** NMS {@code ChunkSource} (базовый класс для ServerChunkCache). */
public abstract class ChunkSource implements AutoCloseable {
    public ChunkSource() {
    }

    /** {@code ChunkSource.getChunk(int, int, boolean)} (26.3, CraftEngine). */
    public net.minecraft.world.level.chunk.ChunkAccess getChunk(int x, int z, boolean load) {
        return null;
    }

    /** {@code ChunkSource.getChunk(int, int, ChunkStatus, boolean)} (CraftEngine). */
    public net.minecraft.world.level.chunk.ChunkAccess getChunk(int x, int z,
            net.minecraft.world.level.chunk.status.ChunkStatus status, boolean load) {
        return null;
    }

    /** {@code ChunkSource.getLightEngine()} (CraftEngine). */
    public net.minecraft.world.level.lighting.LevelLightEngine getLightEngine() {
        return new net.minecraft.world.level.lighting.LevelLightEngine();
    }

    @Override
    public void close() {
    }
}
