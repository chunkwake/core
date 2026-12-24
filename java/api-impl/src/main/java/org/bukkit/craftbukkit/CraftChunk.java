package org.bukkit.craftbukkit;

import net.minecraft.world.level.chunk.LevelChunk;

/** CraftBukkit {@code CraftChunk}: предок каждого {@link org.bukkit.Chunk} сервера. */
public abstract class CraftChunk implements org.bukkit.Chunk {
    /** Поле, которое ищет CraftEngine. */
    private Object level;
    private LevelChunk handle;

    protected CraftChunk() {
    }

    /** Конструктор 26.x: {@code CraftChunk(LevelChunk)}. */
    public CraftChunk(LevelChunk chunk) {
        this.handle = chunk;
    }

    public net.minecraft.world.level.chunk.LevelChunk getHandle(
            net.minecraft.world.level.chunk.status.ChunkStatus status) {
        if (this.handle == null) {
            this.handle = new LevelChunk();
        }
        return this.handle;
    }
}
