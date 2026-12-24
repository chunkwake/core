package net.minecraft.server.level;

import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.chunk.LevelChunk;

/** NMS {@code ServerChunkCache}. */
public class ServerChunkCache extends net.minecraft.world.level.chunk.ChunkSource {
    /** {@code ServerChunkCache.randomState()} (CraftEngine). */
    public net.minecraft.world.level.chunk.RandomState randomState() {
        return null;
    }

    /** {@code ServerChunkCache.blockChanged(BlockPos)} (CraftEngine). */
    public void blockChanged(net.minecraft.core.BlockPos pos) {
    }

    /** {@code ServerChunkCache.getGenerator()} (CraftEngine). */
    public net.minecraft.world.level.chunk.ChunkGenerator getGenerator() {
        return null;
    }

    /** Поле, которое squaremap читает для плана рендера. */
    public net.minecraft.server.level.ChunkMap chunkMap;

    public LevelChunk getChunkNow(int x, int z) {
        return null;
    }

    public LevelChunk getChunk(int x, int z, Object status, boolean load) {
        return null;
    }

    public boolean hasChunk(int x, int z) {
        return false;
    }

    /** {@code ServerChunkCache.isChunkLoaded(int,int)} (Orebfuscator). */
    public boolean isChunkLoaded(int x, int z) {
        return false;
    }

    public net.minecraft.world.level.chunk.ChunkAccess getChunk(ChunkPos pos) {
        return null;
    }

    private final ServerLevel level;
    private net.minecraft.world.level.storage.SavedDataStorage dataStorage;

    public ServerChunkCache() {
        this(null);
    }

    public ServerChunkCache(ServerLevel level) {
        this.level = level;
        this.chunkMap = new ChunkMap(level);
    }

    /** Данные измерения: папка {@code data} мира. */
    public synchronized net.minecraft.world.level.storage.SavedDataStorage getDataStorage() {
        if (this.dataStorage == null) {
            java.nio.file.Path folder = this.level != null && this.level.getWorld() instanceof org.bukkit.World world
                    ? world.getWorldFolder().toPath() : java.nio.file.Path.of("world");
            this.dataStorage = new net.minecraft.world.level.storage.SavedDataStorage(folder.resolve("data"));
        }
        return this.dataStorage;
    }
}
